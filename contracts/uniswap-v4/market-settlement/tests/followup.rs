//! Owner follow-up: (1) a crash between submission and recording the tx identity, (2) nothing is
//! published before every operation is confirmed. TEST DOUBLE chain: no Uniswap execution is claimed.
mod common;
use common::*;
use market_settlement::core::*;
use market_settlement::fixtures::*;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::{Mine, TestChain};
use serde_json::Value;

struct Scenario {
    req: Value,
    sched: ShockSchedule,
    world: World,
}

fn one_op() -> Scenario {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    Scenario { req, sched: schedule(&[]), world: w }
}

fn three_ops() -> Scenario {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1), swap("PART", "sell", 7, 0)]], Some(("drain", 10)));
    Scenario { req, sched: schedule(&[(2, false, 10)]), world: w }
}

fn ops_of(s: &Scenario) -> Vec<MarketOperation> {
    let plan = TurnPlan::new(2, native(&s.req)).unwrap();
    derive_operations(&plan, s.sched.scheduled(2), &identity(6)).unwrap()
}

fn boot(tmp: &TempDir, chain: &TestChain, s: &Scenario) -> Orchestrator<TestChain> {
    Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, s.sched.clone()), chain.clone()).unwrap()
}

fn journal_of(tmp: &TempDir, s: &Scenario) -> Journal {
    Journal::open_for_tests(tmp.path(), &AttemptHeader::from_identity(&config(tmp.path(), ProvenancePolicy::AllowTestDouble, s.sched.clone()).identity).with_first_turn(2)).unwrap()
}

fn interrupt(tmp: &TempDir, chain: &TestChain, s: &Scenario, point: MarketCheckpoint, op: Option<OperationId>) {
    let mut orch = boot(tmp, chain, s);
    orch.set_checkpoint(Box::new(move |e| e.point == point && (op.is_none() || e.op == op)));
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::Interrupted(p) if p == point), "{err:?}");
}

/// Remove the last `n` record files: the journal is then exactly as if those records were never written.
fn lose_last_records(tmp: &TempDir, n: usize) {
    let dir = tmp.path().join(hex::encode(identity(6).attempt_id));
    let mut recs: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rec")).collect();
    recs.sort();
    for path in recs.iter().rev().take(n) {
        std::fs::remove_file(path).unwrap();
    }
}

fn assert_no_duplicate_no_release(chain: &TestChain, tmp: &TempDir, op: &MarketOperation, committed: &CommittedTurn, s: &Scenario) {
    assert_eq!(chain.tx_count(), 1, "never a duplicate submission");
    assert_eq!(chain.execution_count(&op.id), 1, "one chain execution");
    let j = journal_of(tmp, s);
    let history = &j.op_view(&op.id).unwrap().history;
    assert!(!history.contains(&State::Released), "never released: {history:?}");
    assert_eq!(*history.last().unwrap(), State::Applied);
    assert_eq!(committed.output.to_string(), native(&s.req).to_string(), "byte-identical to native");
    assert_eq!(checkpoint_files(tmp.path(), 2), 1);
    verify_journal_dir(j.dir()).unwrap();
}

#[test]
fn crash_after_broadcast_with_the_tx_identity_never_recorded_adopts_the_mined_operation() {
    let s = one_op();
    let op = ops_of(&s).remove(0);
    let (tmp, chain) = (TempDir::new("fu-lost-mined"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterBroadcast, Some(op.id));
    lose_last_records(&tmp, 1); // the SUBMITTED record never reached the disk
    assert_eq!(journal_of(&tmp, &s).op_view(&op.id).unwrap().state, State::Reserved, "no tx hash is journaled");
    assert!(chain.consumed(&op.id) && chain.tx_count() == 1, "but the chain has the transaction");
    let calls = chain.calls();
    let mut orch = boot(&tmp, &chain, &s);
    let committed = orch.run_turn(&s.req).unwrap();
    drop(orch);
    assert_eq!(chain.calls().broadcast, calls.broadcast, "recovery found the operation by id and never broadcast");
    assert_eq!(chain.calls().sign, calls.sign, "nor signed a replacement");
    assert_no_duplicate_no_release(&chain, &tmp, &op, &committed, &s);
}

#[test]
fn crash_after_broadcast_with_the_tx_identity_never_recorded_waits_for_a_pending_transaction() {
    let s = one_op();
    let op = ops_of(&s).remove(0);
    let (tmp, chain) = (TempDir::new("fu-lost-pending"), chain_for(&s.world));
    chain.set_mine_mode(Mine::Manual);
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterBroadcast, Some(op.id));
    lose_last_records(&tmp, 1);
    assert_eq!((chain.tx_count(), chain.consumed(&op.id)), (1, false), "pending in the mempool");
    let mut orch = boot(&tmp, &chain, &s);
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::OutcomeUnknown { .. }), "{err:?}");
    assert_eq!(chain.tx_count(), 1, "no duplicate while pending");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
    assert!(!orch.journal().unwrap().op_view(&op.id).unwrap().history.contains(&State::Released));
    drop(orch);
    chain.mine_pending();
    let mut orch = boot(&tmp, &chain, &s);
    let committed = orch.run_turn(&s.req).unwrap();
    drop(orch);
    assert_no_duplicate_no_release(&chain, &tmp, &op, &committed, &s);
}

#[test]
fn rpc_timeout_after_the_node_accepted_is_reconciled_by_lookup_without_a_duplicate() {
    let s = one_op();
    let op = ops_of(&s).remove(0);
    let (tmp, chain) = (TempDir::new("fu-timeout"), chain_for(&s.world));
    chain.timeout_next_broadcast_after_accept();
    let mut orch = boot(&tmp, &chain, &s);
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::OutcomeUnknown { .. }), "the caller cannot know: {err:?}");
    assert_eq!(orch.journal().unwrap().op_view(&op.id).unwrap().state, State::OutcomeUnknown);
    assert_eq!(chain.tx_count(), 1, "the node had accepted it");
    drop(orch);
    let mut orch = boot(&tmp, &chain, &s);
    let committed = orch.run_turn(&s.req).unwrap();
    assert_eq!(orch.journal().unwrap().op_view(&op.id).unwrap().submissions, 1, "no second SUBMITTED");
    drop(orch);
    assert_no_duplicate_no_release(&chain, &tmp, &op, &committed, &s);
}

#[test]
fn rpc_timeout_with_the_identity_records_also_lost_is_still_found_by_operation_id() {
    let s = one_op();
    let op = ops_of(&s).remove(0);
    let (tmp, chain) = (TempDir::new("fu-timeout-lost"), chain_for(&s.world));
    chain.timeout_next_broadcast_after_accept();
    let mut orch = boot(&tmp, &chain, &s);
    assert!(matches!(orch.run_turn(&s.req).unwrap_err(), SettleError::OutcomeUnknown { .. }));
    drop(orch);
    lose_last_records(&tmp, 2); // OUTCOME_UNKNOWN and SUBMITTED
    assert_eq!(journal_of(&tmp, &s).op_view(&op.id).unwrap().state, State::Reserved);
    let mut orch = boot(&tmp, &chain, &s);
    let committed = orch.run_turn(&s.req).unwrap();
    drop(orch);
    assert_no_duplicate_no_release(&chain, &tmp, &op, &committed, &s);
}

#[test]
fn an_adopted_pending_transaction_that_reverts_is_never_resubmitted_or_released() {
    let s = one_op();
    let ops = ops_of(&s);
    let op = &ops[0];
    let (tmp, chain) = (TempDir::new("fu-adopted-revert"), chain_for(&s.world));
    chain.set_mine_mode(Mine::Manual);
    chain.timeout_next_broadcast_after_accept();
    let mut orch = boot(&tmp, &chain, &s);
    assert!(matches!(orch.run_turn(&s.req), Err(SettleError::OutcomeUnknown { .. })));
    drop(orch);
    lose_last_records(&tmp, 2);
    assert!(journal_of(&tmp, &s).op_view(&op.id).unwrap().last_submitted.is_none());
    let calls = chain.calls();

    let mut orch = boot(&tmp, &chain, &s);
    assert!(matches!(orch.run_turn(&s.req), Err(SettleError::OutcomeUnknown { .. })));
    chain.revert_next(None);
    chain.mine_pending();
    chain.set_mine_mode(Mine::Instant);
    for _ in 0..2 {
        assert!(orch.run_turn(&s.req).is_err());
    }
    drop(orch);

    assert_eq!(chain.calls().sign, calls.sign);
    assert_eq!(chain.calls().broadcast, calls.broadcast);
    assert_eq!(chain.tx_count(), 1);
    assert_eq!(chain.execution_count(&op.id), 0);
    assert!(!journal_of(&tmp, &s).op_view(&op.id).unwrap().history.contains(&State::Released));
    assert_unpublished(&tmp, &s, &ops, "adopted transaction reverted", false);
}

const PER_OP: [MarketCheckpoint; 6] = [
    MarketCheckpoint::BeforeReserve, MarketCheckpoint::AfterReserve, MarketCheckpoint::BeforeJournalSubmitted,
    MarketCheckpoint::BeforeBroadcast, MarketCheckpoint::AfterBroadcast, MarketCheckpoint::AfterMined,
];

fn assert_unpublished(tmp: &TempDir, s: &Scenario, ops: &[MarketOperation], label: &str, checkpoint_published: bool) {
    let j = journal_of(tmp, s);
    assert!(j.turn_record(RecordKind::TurnCommitted, 2).is_none(), "{label}: no TURN_COMMITTED record");
    for op in ops {
        let view = j.op_view(&op.id).unwrap();
        assert_ne!(view.state, State::Applied, "{label}: no APPLIED record");
        assert!(!view.history.contains(&State::Applied), "{label}");
    }
    assert_eq!(checkpoint_files(tmp.path(), 2), usize::from(checkpoint_published), "{label}: Turn checkpoint");
}

#[test]
fn nothing_is_published_before_every_operation_is_confirmed_at_every_interruption_stage() {
    let s = three_ops();
    let ops = ops_of(&s);
    assert_eq!(ops.len(), 3);
    for (index, op) in ops.iter().enumerate() {
        for point in PER_OP {
            let label = format!("op {index} {point:?}");
            let (tmp, chain) = (TempDir::new("fu-unpublished"), chain_for(&s.world));
            interrupt(&tmp, &chain, &s, point, Some(op.id)); // run_turn returned Err: no committed state
            assert_unpublished(&tmp, &s, &ops, &label, false);
            let j = journal_of(&tmp, &s);
            let confirmed = ops.iter().filter(|o| matches!(j.op_view(&o.id).unwrap().state, State::ConfirmedSuccess)).count();
            assert!(confirmed < ops.len(), "{label}: the Turn is not fully confirmed");
            drop(j);
            // recovery then publishes exactly once
            let committed = boot(&tmp, &chain, &s).run_turn(&s.req).unwrap();
            assert_eq!(committed.output.to_string(), native(&s.req).to_string(), "{label}");
            assert_eq!(checkpoint_files(tmp.path(), 2), 1, "{label}");
        }
    }
    for point in [MarketCheckpoint::BeforeApply, MarketCheckpoint::AfterApplyBeforeJournal] {
        let label = format!("{point:?}");
        let (tmp, chain) = (TempDir::new("fu-unpublished-all"), chain_for(&s.world));
        interrupt(&tmp, &chain, &s, point, None);
        // every operation is CONFIRMED_SUCCESS and reconciled; the journal still publishes nothing
        assert_unpublished(&tmp, &s, &ops, &label, point == MarketCheckpoint::AfterApplyBeforeJournal);
        let j = journal_of(&tmp, &s);
        assert!(ops.iter().all(|o| j.op_view(&o.id).unwrap().state == State::ConfirmedSuccess), "{label}");
    }
}

#[test]
fn a_later_contract_rejection_never_publishes_the_earlier_confirmed_operations() {
    let s = three_ops();
    let ops = ops_of(&s);
    let (tmp, chain) = (TempDir::new("fu-later-reject"), chain_for(&s.world));
    let (hook, first) = (chain.clone(), ops[0].id);
    let mut orch = boot(&tmp, &chain, &s);
    orch.set_checkpoint(Box::new(move |e| {
        if e.point == MarketCheckpoint::AfterMined && e.op == Some(first) {
            hook.revert_next(Some("SLIPPAGE")); // the second operation will be rejected
        }
        false
    }));
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ContractRejectedNativeValid, .. }), "{err:?}");
    drop(orch);
    assert_unpublished(&tmp, &s, &ops, "later rejection", false);
    let j = journal_of(&tmp, &s);
    assert_eq!(j.op_view(&ops[0].id).unwrap().state, State::ConfirmedSuccess, "confirmed but never applied");
    assert_eq!(j.op_view(&ops[1].id).unwrap().state, State::Quarantined);
    assert_eq!(chain.execution_count(&ops[0].id), 1);
}

#[test]
fn a_changed_confirmation_with_matching_plan_amounts_blocks_turn_publication() {
    let s = one_op();
    let ops = ops_of(&s);
    let op = &ops[0];
    let (tmp, chain) = (TempDir::new("fu-changed-confirmation"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::BeforeApply, None);
    let original_position = chain.position_of(&op.id).unwrap();
    assert_eq!(journal_of(&tmp, &s).op_view(&op.id).unwrap().state, State::ConfirmedSuccess);

    // The replacement observation agrees with the Engine amounts but identifies a different event.
    chain.reset_unpersisted();
    chain.inject_executed(op, None);
    assert_ne!(chain.position_of(&op.id).unwrap(), original_position);

    // The reset node has a new chain view, which the commit-time view check catches first. The same
    // view with a different event is `qualification::a_changed_receipt_on_the_same_chain_view_blocks_the_commit`.
    let result = boot(&tmp, &chain, &s).run_turn(&s.req);
    assert!(matches!(result, Err(SettleError::Quarantined {
        reason: QuarantineReason::ChainViewMismatch, ..
    })), "a different settlement event must block the commit: {result:?}");
    assert_unpublished(&tmp, &s, &ops, "changed confirmation", false);
}
