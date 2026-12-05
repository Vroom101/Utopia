//! Crash recovery at the seven journal boundaries, by fault injection. Recovery here means LOCAL
//! crash recovery of the orchestrator against an in-memory TEST DOUBLE chain. No public-chain
//! finality, reorg or Uniswap execution is claimed (`finality_ref` stays null).
mod common;
use common::*;
use market_settlement::core::*;
use market_settlement::fixtures::*;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::TestChain;
use serde_json::Value;

struct Scenario {
    name: &'static str,
    req: Value,
    sched: ShockSchedule,
    world: World,
}

fn s1() -> Scenario {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    Scenario { name: "one-op", req, sched: schedule(&[]), world: w }
}

fn s3() -> Scenario {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1), swap("PART", "sell", 7, 0)]], Some(("drain", 10)));
    Scenario { name: "shock+2swaps", req, sched: schedule(&[(2, false, 10)]), world: w }
}

fn plan_ops(s: &Scenario) -> Vec<MarketOperation> {
    let plan = TurnPlan::new(2, native(&s.req)).unwrap();
    derive_operations(&plan, s.sched.scheduled(2), &identity(6)).unwrap()
}

fn boot(tmp: &TempDir, chain: &TestChain, s: &Scenario) -> Orchestrator<TestChain> {
    Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, s.sched.clone()), chain.clone()).unwrap()
}

fn interrupt(tmp: &TempDir, chain: &TestChain, s: &Scenario, point: MarketCheckpoint, op: Option<OperationId>) {
    let mut orch = boot(tmp, chain, s);
    orch.set_checkpoint(Box::new(move |e| e.point == point && (op.is_none() || e.op == op)));
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::Interrupted(p) if p == point), "{err:?}");
}

fn journal_of(tmp: &TempDir, s: &Scenario) -> Journal {
    Journal::open_for_tests(tmp.path(), &AttemptHeader::from_identity(&config(tmp.path(), ProvenancePolicy::AllowTestDouble, s.sched.clone()).identity).with_first_turn(2)).unwrap()
}

fn count_to(j: &Journal, op: &OperationId, state: State) -> usize {
    j.records().iter().filter(|r| r.op_id.as_deref() == Some(&op.hex()) && r.to == Some(state)).count()
}

fn state_of(tmp: &TempDir, s: &Scenario, op: &OperationId) -> State {
    journal_of(tmp, s).op_view(op).unwrap().state
}

/// The generic acceptance of the journal specification, section 10.
fn assert_recovered_like_native(tmp: &TempDir, chain: &TestChain, s: &Scenario, ops: &[MarketOperation]) -> CommittedTurn {
    let mut orch = boot(tmp, chain, s);
    let committed = orch.run_turn(&s.req).unwrap();
    let expected = native(&s.req);
    assert_eq!(committed.output.to_string(), expected.to_string(), "{}: byte-identical to an uninterrupted run", s.name);
    for op in ops {
        assert_eq!(chain.execution_count(&op.id), 1, "{}: one chain execution per operation", s.name);
        let history = &orch.journal().unwrap().op_view(&op.id).unwrap().history;
        assert!(!history.contains(&State::Released), "no RELEASED: {history:?}");
        assert_eq!(*history.last().unwrap(), State::Applied);
    }
    assert_eq!(checkpoint_files(tmp.path(), 2), 1, "{}: one ledger application", s.name);
    assert_eq!(fee_transfers(&committed.output), fee_transfers(&expected), "fee charged once");
    assert_eq!(count_events(&committed.output, "SWAP_EXECUTED"), count_events(&expected, "SWAP_EXECUTED"), "one event sequence");
    verify_journal_dir(orch.journal().unwrap().dir()).unwrap();
    let [raw, part] = [Pool::Raw, Pool::Part].map(|p| Reserves::from_json(&expected["state"]["pools"][p.name()]).unwrap());
    assert_eq!((chain.reserves_of(Pool::Raw), chain.reserves_of(Pool::Part)), (raw, part));
    // recovery twice: nothing changes
    let (txs, records) = (chain.tx_count(), orch.journal().unwrap().records().len());
    drop(orch);
    let mut again = boot(tmp, chain, s);
    let second = again.run_turn(&s.req).unwrap();
    assert_eq!(second.output.to_string(), committed.output.to_string());
    assert_eq!(second.application_id, committed.application_id);
    assert_eq!(chain.tx_count(), txs, "a second recovery sends nothing");
    assert_eq!(again.journal().unwrap().records().len(), records, "and appends nothing");
    committed
}

#[test]
fn every_boundary_for_first_and_last_operation_recovers_to_the_native_result() {
    use MarketCheckpoint::*;
    for make in [s1 as fn() -> Scenario, s3] {
        let s = make();
        let ops = plan_ops(&s);
        for point in [BeforeReserve, AfterReserve, BeforeJournalSubmitted, BeforeBroadcast, AfterBroadcast, AfterMined] {
            for target in [0, ops.len() - 1] {
                let (tmp, chain) = (TempDir::new("matrix"), chain_for(&s.world));
                interrupt(&tmp, &chain, &s, point, Some(ops[target].id));
                assert_recovered_like_native(&tmp, &chain, &s, &ops);
            }
        }
        for point in [BeforeApply, AfterApplyBeforeJournal] {
            let (tmp, chain) = (TempDir::new("matrix-apply"), chain_for(&s.world));
            interrupt(&tmp, &chain, &s, point, None);
            assert_recovered_like_native(&tmp, &chain, &s, &ops);
        }
    }
}

#[test]
fn boundary_1_before_reservation() {
    let s = s3();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b1"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::BeforeReserve, Some(ops[0].id));
    let j = journal_of(&tmp, &s);
    assert_eq!(j.op_view(&ops[0].id).unwrap().state, State::Prepared);
    assert!(!chain.consumed(&ops[0].id));
    assert_eq!(chain.tx_count(), 0);
    for op in &ops {
        assert_eq!(count_to(&j, &op.id, State::Prepared), 1, "exactly one PREPARED per op");
    }
    drop(j);
    let committed = assert_recovered_like_native(&tmp, &chain, &s, &ops);
    let sealed = journal_of(&tmp, &s).turn_record(RecordKind::PlanComputed, 2).unwrap()["planDigest"].clone();
    assert_eq!(sealed, serde_json::json!(hex32(&committed.plan_digest)), "the recomputed plan digest equals the journaled one");
}

#[test]
fn boundary_2_after_reservation() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b2"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterReserve, Some(ops[0].id));
    let j = journal_of(&tmp, &s);
    assert_eq!(j.op_view(&ops[0].id).unwrap().state, State::Reserved);
    assert_eq!(chain.tx_count(), 0);
    assert_eq!(count_to(&j, &ops[0].id, State::Reserved), 1);
    let reservation = &j.op_view(&ops[0].id).unwrap().last_body;
    assert_eq!((reservation["reservedAsset"].as_str(), reservation["reservedAmount"].as_str()), (Some("GC"), Some("100400")));
    drop(j);
    assert_recovered_like_native(&tmp, &chain, &s, &ops);
    assert_eq!(count_to(&journal_of(&tmp, &s), &ops[0].id, State::Reserved), 1, "the reservation is reused, never doubled");
}

#[test]
fn boundary_3_before_submission_rebroadcasts_the_same_bytes() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b3"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::BeforeBroadcast, Some(ops[0].id));
    let j = journal_of(&tmp, &s);
    let view = j.op_view(&ops[0].id).unwrap();
    assert_eq!(view.state, State::Submitted, "tx identity is journaled before broadcast");
    assert_eq!(chain.tx_count(), 0);
    let first_hash = view.last_submitted.as_ref().unwrap()["txHash"].clone();
    drop(j);
    assert_recovered_like_native(&tmp, &chain, &s, &ops);
    let j = journal_of(&tmp, &s);
    let hashes: Vec<Value> = j.records().iter().filter(|r| r.to == Some(State::Submitted)).map(|r| r.body["txHash"].clone()).collect();
    assert_eq!(hashes, vec![first_hash.clone(), first_hash], "same tx hash after recovery");
    assert_eq!(chain.accepted_tx_hashes().len(), 1);
    assert_eq!(chain.execution_count(&ops[0].id), 1);
}

#[test]
fn boundary_3_variant_signed_but_the_submitted_record_was_never_written() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b3v"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::BeforeJournalSubmitted, Some(ops[0].id));
    assert_eq!(state_of(&tmp, &s, &ops[0].id), State::Reserved);
    assert_eq!((chain.tx_count(), chain.nonce()), (0, 0), "no tx in the node and the nonce is unchanged");
    assert_recovered_like_native(&tmp, &chain, &s, &ops);
}

#[test]
fn boundary_3_torn_submitted_record_proves_no_broadcast_happened() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b3t"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::BeforeBroadcast, Some(ops[0].id));
    let dir = tmp.path().join(hex::encode(identity(6).attempt_id));
    let mut recs: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rec")).collect();
    recs.sort();
    let tail = recs.last().unwrap();
    let bytes = std::fs::read(tail).unwrap();
    std::fs::write(tail, &bytes[..bytes.len() / 3]).unwrap();
    assert_eq!(chain.tx_count(), 0, "R3: the lost record guarded an action that never ran");
    assert_recovered_like_native(&tmp, &chain, &s, &ops);
}

#[test]
fn boundary_4_after_broadcast_with_the_receipt_unread() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b4"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterBroadcast, Some(ops[0].id));
    assert_eq!(state_of(&tmp, &s, &ops[0].id), State::Submitted);
    assert!(chain.consumed(&ops[0].id), "the tx was mined while the journal still says SUBMITTED");
    assert_recovered_like_native(&tmp, &chain, &s, &ops);
    assert_eq!(count_to(&journal_of(&tmp, &s), &ops[0].id, State::Submitted), 1, "no resubmission of a mined success");
    // a forced duplicate submit cannot execute twice
    assert_eq!(chain.force_duplicate(&ops[0]), Some("OperationAlreadyConsumed".to_string()));
    assert_eq!(chain.execution_count(&ops[0].id), 1);
}

#[test]
fn boundary_4_dropped_transaction_is_unknown_never_released_then_rebroadcast_after_a_lookup() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b4drop"), chain_for(&s.world));
    chain.drop_next_broadcast();
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterBroadcast, Some(ops[0].id));
    assert!(!chain.consumed(&ops[0].id));
    assert_recovered_like_native(&tmp, &chain, &s, &ops);
    let j = journal_of(&tmp, &s);
    let history = &j.op_view(&ops[0].id).unwrap().history;
    assert!(history.contains(&State::OutcomeUnknown) && !history.contains(&State::Released), "{history:?}");
}

#[test]
fn boundary_4_rpc_timeout_holds_the_fence_and_never_releases() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b4rpc"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterBroadcast, Some(ops[0].id));
    chain.set_offline(true);
    let mut orch = boot(&tmp, &chain, &s);
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::OutcomeUnknown { .. } | SettleError::Infrastructure { .. }), "{err:?}");
    let state = orch.journal().unwrap().op_view(&ops[0].id).unwrap().state;
    assert!(matches!(state, State::Submitted | State::OutcomeUnknown), "{state:?}");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
    drop(orch);
    chain.set_offline(false);
    assert_recovered_like_native(&tmp, &chain, &s, &ops);
}

#[test]
fn boundary_4_node_restart_without_persistence_is_detected_and_quarantined() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b4reset"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterBroadcast, Some(ops[0].id));
    chain.reset_unpersisted();
    let mut orch = boot(&tmp, &chain, &s);
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ChainViewMismatch, .. }), "{err:?}");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

#[test]
fn boundary_5_after_contract_success_before_the_journal_catches_up() {
    let s = s3();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b5"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterMined, Some(ops[1].id));
    let j = journal_of(&tmp, &s);
    assert_eq!(j.op_view(&ops[1].id).unwrap().state, State::Submitted);
    assert!(chain.consumed(&ops[1].id) && !chain.consumed(&ops[2].id), "chain ahead of the journal by exactly one operation");
    drop(j);
    let committed = assert_recovered_like_native(&tmp, &chain, &s, &ops);
    let j = journal_of(&tmp, &s);
    assert_eq!(count_to(&j, &ops[1].id, State::Submitted), 1, "never a second SUBMITTED");
    let receipt = j.op_view(&ops[1].id).unwrap().receipt.clone().unwrap();
    let swap_event = committed.output["events"].as_array().unwrap().iter().find(|e| e["type"] == "SWAP_EXECUTED").unwrap();
    assert_eq!(receipt["amountOut"], swap_event["payload"]["amountOut"], "receipt equals the native plan");
}

#[test]
fn boundary_6_before_local_ledger_application() {
    let s = s3();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b6"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::BeforeApply, None);
    let j = journal_of(&tmp, &s);
    for op in &ops {
        assert_eq!(j.op_view(&op.id).unwrap().state, State::ConfirmedSuccess);
    }
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
    drop(j);
    let txs = chain.tx_count();
    assert_recovered_like_native(&tmp, &chain, &s, &ops);
    assert_eq!(chain.tx_count(), txs, "no new chain tx during recovery");
}

#[test]
fn boundary_7_after_application_before_journal_completion() {
    let s = s3();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("b7"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterApplyBeforeJournal, None);
    assert_eq!(checkpoint_files(tmp.path(), 2), 1, "the checkpoint is the single linearization point");
    let j = journal_of(&tmp, &s);
    assert!(j.turn_record(RecordKind::TurnCommitted, 2).is_none());
    assert_eq!(j.op_view(&ops[0].id).unwrap().state, State::ConfirmedSuccess);
    drop(j);
    let committed = assert_recovered_like_native(&tmp, &chain, &s, &ops);
    let j = journal_of(&tmp, &s);
    let id = hex32(&committed.application_id);
    assert_eq!(j.turn_record(RecordKind::TurnCommitted, 2).unwrap()["applicationId"], serde_json::json!(id));
    for op in &ops {
        assert_eq!(j.op_view(&op.id).unwrap().last_body["applicationId"], serde_json::json!(id));
    }
}

#[test]
fn a_conflicting_checkpoint_under_the_same_turn_is_an_application_conflict() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("conflict"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterApplyBeforeJournal, None);
    let dir = tmp.path().join(hex::encode(identity(6).attempt_id)).join("turn");
    let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&file, b"{\"tampered\":true}").unwrap();
    let mut orch = boot(&tmp, &chain, &s);
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ApplicationConflict, .. }), "{err:?}");
    let _ = ops;
}

#[test]
fn a_second_orchestrator_is_refused_while_the_first_holds_the_journal() {
    let s = s1();
    let (tmp, chain) = (TempDir::new("lock"), chain_for(&s.world));
    let _first = boot(&tmp, &chain, &s);
    let second = Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, s.sched.clone()), chain.clone());
    assert!(matches!(second, Err(SettleError::Journal(JournalError::LockHeld))));
}

#[test]
fn a_forged_consumption_with_another_payload_is_quarantined_on_recovery() {
    let s = s1();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("forged"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::BeforeBroadcast, Some(ops[0].id));
    chain.inject_executed(&ops[0], Some([0xee; 32]));
    let mut orch = boot(&tmp, &chain, &s);
    let err = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::SlotConsumedByOtherPayload, .. }), "{err:?}");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

#[test]
fn resume_turn_recovers_from_the_sealed_input_without_asking_the_caller_again() {
    let s = s3();
    let ops = plan_ops(&s);
    let (tmp, chain) = (TempDir::new("resume"), chain_for(&s.world));
    interrupt(&tmp, &chain, &s, MarketCheckpoint::AfterMined, Some(ops[0].id));
    let mut orch = boot(&tmp, &chain, &s);
    let committed = orch.resume_turn(2).unwrap();
    assert_eq!(committed.output.to_string(), native(&s.req).to_string());
    assert_eq!(chain.execution_count(&ops[0].id), 1);
}

#[test]
fn a_crash_after_commit_before_the_next_turn_is_a_read_only_check() {
    let s = s1();
    let (tmp, chain) = (TempDir::new("after-commit"), chain_for(&s.world));
    let mut orch = boot(&tmp, &chain, &s);
    let committed = orch.run_turn(&s.req).unwrap();
    let (txs, records) = (chain.tx_count(), orch.journal().unwrap().records().len());
    drop(orch);
    let mut orch = boot(&tmp, &chain, &s);
    let again = orch.run_turn(&s.req).unwrap();
    assert_eq!(again.state_digest, committed.state_digest);
    assert_eq!((chain.tx_count(), orch.journal().unwrap().records().len()), (txs, records));
}

#[test]
fn mutation_m19_a_different_application_filename_for_this_turn_blocks_publication() {
    let s = s1();
    let (tmp, chain) = (TempDir::new("m19-conflicting-name"), chain_for(&s.world));
    let mut orch = boot(&tmp, &chain, &s);
    let dir = orch.journal().unwrap().dir().join("turn");
    std::fs::create_dir_all(&dir).unwrap();
    let conflict = dir.join(format!("000002-{}.checkpoint", hex::encode([0xc7; 32])));
    std::fs::write(&conflict, b"prior application").unwrap();
    let error = orch.run_turn(&s.req).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::ApplicationConflict, ref detail, .. }
        if detail.contains("already applies this Turn")), "{error:?}");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no second application published");
    assert_eq!(std::fs::read(conflict).unwrap(), b"prior application");
}
