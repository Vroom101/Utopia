//! Checkpoint 3 qualification: regressions for defects found in review, and rejection of stale or
//! mismatched settlement evidence through the REAL orchestrator boundary (journal on disk, restart by
//! reopening it). The port is the TEST DOUBLE `TestChain`, optionally wrapped by `Faulty`, a second
//! test double that rewrites what the chain reports. Nothing here is Uniswap execution.
mod common;
use common::*;
use market_settlement::core::*;
use market_settlement::fixtures::*;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use market_settlement::port::{ExecutionCall, Lookup, PortError, Preflight, SettlementPort, ShockLog, SignedTx};
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::TestChain;
use serde_json::Value;
use std::ops::Range;
use std::sync::{Arc, Mutex};

type ReceiptRewrite = Box<dyn Fn(Receipt) -> Receipt + Send>;
type LogRewrite = Box<dyn Fn(Vec<ShockLog>) -> Vec<ShockLog> + Send>;

#[derive(Default)]
struct Knobs {
    view_shift: bool,
    receipt: Option<ReceiptRewrite>,
    logs: Option<LogRewrite>,
}

/// TEST DOUBLE wrapper: delegates to `TestChain` and can misreport the chain view, receipts or logs.
#[derive(Clone)]
struct Faulty {
    inner: TestChain,
    knobs: Arc<Mutex<Knobs>>,
}

impl Faulty {
    fn new(inner: &TestChain) -> Faulty {
        Faulty { inner: inner.clone(), knobs: Arc::new(Mutex::new(Knobs::default())) }
    }
    fn shift_view(&self) {
        self.knobs.lock().unwrap().view_shift = true;
    }
    fn rewrite_receipts(&self, f: impl Fn(Receipt) -> Receipt + Send + 'static) {
        self.knobs.lock().unwrap().receipt = Some(Box::new(f));
    }
    fn rewrite_logs(&self, f: impl Fn(Vec<ShockLog>) -> Vec<ShockLog> + Send + 'static) {
        self.knobs.lock().unwrap().logs = Some(Box::new(f));
    }
}

impl SettlementPort for Faulty {
    fn is_test_double(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, PortError> {
        let view = self.inner.chain_view_id()?;
        Ok(if self.knobs.lock().unwrap().view_shift { [0xcd; 32] } else { view })
    }
    fn last_ordinal(&self) -> Result<u64, PortError> { self.inner.last_ordinal() }
    fn head_block(&self) -> Result<u64, PortError> { self.inner.head_block() }
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> {
        self.inner.reserves(pool)
    }
    fn preflight(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<Preflight, PortError> {
        self.inner.preflight(op, call)
    }
    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> {
        self.inner.sign(op, call)
    }
    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> {
        self.inner.broadcast(tx, op)
    }
    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> {
        match self.inner.lookup(id)? {
            Lookup::Confirmed(receipt) => Ok(Lookup::Confirmed(match &self.knobs.lock().unwrap().receipt {
                Some(f) => f(receipt),
                None => receipt,
            })),
            other => Ok(other),
        }
    }
    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> {
        let logs = self.inner.shock_logs(turns)?;
        Ok(match &self.knobs.lock().unwrap().logs {
            Some(f) => f(logs),
            None => logs,
        })
    }
}

fn boot<P: SettlementPort>(tmp: &TempDir, port: P, sched: &ShockSchedule) -> Orchestrator<P> {
    Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), port).unwrap()
}

fn journal_of(tmp: &TempDir, sched: ShockSchedule) -> Journal {
    Journal::open_for_tests(tmp.path(), &AttemptHeader::from_identity(&config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched).identity).with_first_turn(2)).unwrap()
}

fn ops_for(req: &Value, sched: &ShockSchedule, turn: u32) -> Vec<MarketOperation> {
    let plan = TurnPlan::new(turn, native(req)).unwrap();
    derive_operations(&plan, sched.scheduled(turn), &identity(6)).unwrap()
}

/// Nothing of `turn` was published and no operation was released.
fn assert_nothing_published(tmp: &TempDir, turn: u32, label: &str, sched: ShockSchedule) {
    assert_eq!(checkpoint_files(tmp.path(), turn), 0, "{label}: no Turn checkpoint");
    let j = journal_of(tmp, sched);
    assert!(j.turn_record(RecordKind::TurnCommitted, turn).is_none(), "{label}: no TURN_COMMITTED");
    for id in j.ops_of_turn(turn) {
        let history = &j.op_view(&id).unwrap().history;
        assert!(!history.contains(&State::Applied) && !history.contains(&State::Released), "{label}: {history:?}");
    }
}

fn quarantined_with(err: &SettleError, want: QuarantineReason) -> bool {
    matches!(err, SettleError::Quarantined { reason, .. } if *reason == want)
}

// ---- stale or mismatched receipts through the orchestrator ------------------------------------------

fn one_buy() -> (World, Value) {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    (w, req)
}

#[test]
fn a_receipt_for_another_operation_id_is_quarantined_and_nothing_is_published() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("q-other-id"), chain_for(&w));
    let port = Faulty::new(&chain);
    port.rewrite_receipts(|r| Receipt::new(r.provenance().clone(), OperationId([0x99; 32]), r.payload_commitment,
        r.position, r.body.clone(), r.metadata, r.finality_ref.clone()));
    let err = boot(&tmp, port, &schedule(&[])).run_turn(&req).unwrap_err();
    assert!(quarantined_with(&err, QuarantineReason::ReceiptDivergence), "{err:?}");
    assert_nothing_published(&tmp, 2, "other op id", schedule(&[]));
}

#[test]
fn a_receipt_with_another_payload_commitment_is_quarantined_and_nothing_is_published() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("q-other-payload"), chain_for(&w));
    let port = Faulty::new(&chain);
    port.rewrite_receipts(|r| Receipt::new(r.provenance().clone(), r.op_id, [0x98; 32], r.position, r.body.clone(), r.metadata,
        r.finality_ref.clone()));
    let err = boot(&tmp, port, &schedule(&[])).run_turn(&req).unwrap_err();
    assert!(quarantined_with(&err, QuarantineReason::SlotConsumedByOtherPayload), "{err:?}");
    assert_nothing_published(&tmp, 2, "other payload", schedule(&[]));
}

#[test]
fn a_stale_receipt_whose_pre_state_predates_the_planned_pre_state_is_quarantined() {
    // Two buys on RAW: the second op's receipt reports the reserves before the first op (stale).
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1), swap("RAW", "buy", 50_000, 1)]], None);
    let ops = ops_for(&req, &schedule(&[]), 2);
    let OpBody::Swap(first) = &ops[0].body else { panic!() };
    let (stale, second) = (first.previous, ops[1].id);
    let (tmp, chain) = (TempDir::new("q-stale"), chain_for(&w));
    let port = Faulty::new(&chain);
    port.rewrite_receipts(move |r| {
        if r.op_id != second {
            return r;
        }
        let ReceiptBody::Swap { seat, token_in, token_out, amount_in, amount_out, new, .. } = r.body else { panic!() };
        Receipt::new(r.provenance().clone(), r.op_id, r.payload_commitment, r.position,
            ReceiptBody::Swap { seat, token_in, token_out, amount_in, amount_out, previous: stale, new }, r.metadata, r.finality_ref.clone())
    });
    let err = boot(&tmp, port, &schedule(&[])).run_turn(&req).unwrap_err();
    assert!(quarantined_with(&err, QuarantineReason::ReceiptDivergence), "{err:?}");
    assert_nothing_published(&tmp, 2, "stale pre-state", schedule(&[]));
}

#[test]
fn a_receipt_of_an_earlier_turn_presented_for_a_new_operation_is_quarantined() {
    let (mut w, req2) = one_buy();
    let (tmp, chain) = (TempDir::new("q-old-turn"), chain_for(&w));
    let port = Faulty::new(&chain);
    let committed = boot(&tmp, port.clone(), &schedule(&[])).run_turn(&req2).unwrap();
    w.commit(&committed.output);
    let Lookup::Confirmed(old) = chain.lookup(&committed.op_ids[0]).unwrap() else { panic!() };
    let req3 = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    port.rewrite_receipts(move |_| old.clone()); // the chain answers every lookup with the Turn 2 receipt
    let err = boot(&tmp, port, &schedule(&[])).run_turn(&req3).unwrap_err();
    assert!(quarantined_with(&err, QuarantineReason::UnjournaledSubmission)
        || quarantined_with(&err, QuarantineReason::ReceiptDivergence), "{err:?}");
    assert_nothing_published(&tmp, 3, "earlier turn receipt", schedule(&[]));
}

// ---- D2: the chain view is re-checked at commit -------------------------------------------------------

#[test]
fn a_different_chain_view_at_commit_blocks_publication_even_with_an_identical_receipt() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("q-view-commit"), chain_for(&w));
    let port = Faulty::new(&chain);
    let mut orch = boot(&tmp, port.clone(), &schedule(&[]));
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::BeforeApply));
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(MarketCheckpoint::BeforeApply))));
    drop(orch);
    port.shift_view(); // the node now reports another genesis: its receipts are not the journaled view's
    let err = boot(&tmp, port, &schedule(&[])).run_turn(&req).unwrap_err();
    assert!(quarantined_with(&err, QuarantineReason::ChainViewMismatch), "{err:?}");
    assert_nothing_published(&tmp, 2, "view changed before commit", schedule(&[]));
}

#[test]
fn a_changed_receipt_on_the_same_chain_view_blocks_the_commit() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("q-changed-receipt"), chain_for(&w));
    let port = Faulty::new(&chain);
    let mut orch = boot(&tmp, port.clone(), &schedule(&[]));
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::BeforeApply));
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(MarketCheckpoint::BeforeApply))));
    drop(orch);
    // Same view and same planned amounts, but another settlement event than the journaled confirmation.
    port.rewrite_receipts(|r| Receipt::new(r.provenance().clone(), r.op_id, r.payload_commitment, r.position + 1000,
        r.body.clone(), r.metadata, r.finality_ref.clone()));
    let err = boot(&tmp, port, &schedule(&[])).run_turn(&req).unwrap_err();
    assert!(quarantined_with(&err, QuarantineReason::ChainViewInconsistent), "{err:?}");
    assert_nothing_published(&tmp, 2, "changed receipt", schedule(&[]));
}

// ---- D3: Turn continuity ------------------------------------------------------------------------------

#[test]
fn a_later_turn_is_refused_while_an_earlier_turn_is_fenced_on_an_unknown_outcome() {
    // Turn 2's swap is mined but the RPC timed out: the journal holds OUTCOME_UNKNOWN.
    let (w, req2) = one_buy();
    let (tmp, chain) = (TempDir::new("q-continuity"), chain_for(&w));
    chain.timeout_next_broadcast_after_accept();
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    assert!(matches!(orch.run_turn(&req2), Err(SettleError::OutcomeUnknown { .. })));
    // A host that took the PREDICTED Turn 2 output as committed asks for Turn 3 (no market operation).
    let mut predicted = w.clone();
    predicted.commit(&native(&req2));
    let req3 = predicted.request(&[vec![]], None);
    let err = orch.run_turn(&req3).unwrap_err();
    assert!(matches!(err, SettleError::Continuity { .. }), "{err:?}");
    drop(orch);
    assert_nothing_published(&tmp, 3, "turn 3 on a predicted turn 2", schedule(&[]));
    assert_nothing_published(&tmp, 2, "turn 2 still fenced", schedule(&[]));
    assert!(journal_of(&tmp, schedule(&[])).turn_record(RecordKind::FramesSealed, 3).is_none(), "nothing journaled for turn 3");
    // turn 2 recovers normally, then turn 3 proceeds
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    let committed = orch.run_turn(&req2).unwrap();
    assert_eq!(committed.output.to_string(), native(&req2).to_string());
    assert_eq!(orch.run_turn(&req3).unwrap().output.to_string(), native(&req3).to_string());
}

#[test]
fn a_next_turn_whose_prior_state_is_not_the_committed_state_is_refused() {
    let (mut w, req2) = one_buy();
    let (tmp, chain) = (TempDir::new("q-prev-state"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    let committed = orch.run_turn(&req2).unwrap();
    w.commit(&committed.output);
    // A conserving forgery: 1 GC moved from the FEE sink to Seat 0. The Engine accepts it as input.
    let mut forged = w.request(&[vec![]], None);
    let bump = |v: &Value, d: i128| Value::String((v.as_str().unwrap().parse::<i128>().unwrap() + d).to_string());
    forged["prevState"]["seats"][0]["cashMgc"] = bump(&forged["prevState"]["seats"][0]["cashMgc"], 1000);
    forged["prevState"]["sinks"]["FEE"] = bump(&forged["prevState"]["sinks"]["FEE"], -1000);
    assert!(economy_engine::step(&forged).is_ok(), "the forged prior state is Engine-valid");
    let err = orch.run_turn(&forged).unwrap_err();
    assert!(matches!(err, SettleError::Continuity { .. }), "{err:?}");
    let skipped = {
        let mut ahead = w.clone();
        ahead.commit(&native(&w.request(&[vec![]], None)));
        ahead.request(&[vec![]], None) // turn 4 while turn 3 was never run
    };
    assert!(matches!(orch.run_turn(&skipped).unwrap_err(), SettleError::Continuity { .. }));
    assert!(!orch.journal().unwrap().is_quarantined(), "a refused request does not end the attempt");
    let req3 = w.request(&[vec![]], None);
    assert_eq!(orch.run_turn(&req3).unwrap().output.to_string(), native(&req3).to_string());
}

// ---- D4: replay of a committed Turn is read-only ------------------------------------------------------

#[test]
fn replaying_an_older_committed_turn_after_the_chain_moved_on_is_read_only() {
    let (mut w, req2) = one_buy();
    let (tmp, chain) = (TempDir::new("q-replay"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    let c2 = orch.run_turn(&req2).unwrap();
    w.commit(&c2.output);
    let req3 = w.request(&[vec![swap("RAW", "sell", 5, 0)]], None);
    orch.run_turn(&req3).unwrap();
    drop(orch);
    let (txs, records) = (chain.tx_count(), journal_of(&tmp, schedule(&[])).records().len());
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    let again = orch.run_turn(&req2).unwrap();
    assert_eq!(again.output.to_string(), c2.output.to_string());
    assert_eq!(again.application_id, c2.application_id);
    assert!(!orch.journal().unwrap().is_quarantined());
    assert_eq!((chain.tx_count(), orch.journal().unwrap().records().len()), (txs, records), "nothing sent or written");
}

// ---- D8: an Engine-invalid request seals nothing ------------------------------------------------------

#[test]
fn an_engine_invalid_request_seals_nothing_and_the_corrected_request_then_settles() {
    let (w, req) = one_buy();
    let mut bad = req.clone();
    bad["agentInputs"] = serde_json::json!([]);
    bad["agentInputPayloadBytes"] = serde_json::json!([]);
    let (tmp, chain) = (TempDir::new("q-engine-error"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    assert!(matches!(orch.run_turn(&bad).unwrap_err(), SettleError::Engine { .. }));
    assert!(orch.journal().unwrap().turn_record(RecordKind::FramesSealed, 2).is_none(), "an invalid request is not sealed");
    let committed = orch.run_turn(&req).unwrap();
    assert_eq!(committed.output.to_string(), native(&req).to_string());
}

// ---- D6: the START shock log must equal the plan before commit ---------------------------------------

#[test]
fn a_shock_log_that_differs_from_the_plan_fails_the_precommit_gate() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some(("drain", 10)));
    let sched = schedule(&[(2, false, 10)]);
    let (tmp, chain) = (TempDir::new("q-shock-log"), chain_for(&w));
    let port = Faulty::new(&chain);
    port.rewrite_logs(|logs| logs.into_iter().map(|mut l| { l.realized += 1; l }).collect());
    let err = boot(&tmp, port, &sched).run_turn(&req).unwrap_err();
    assert!(quarantined_with(&err, QuarantineReason::ShockGateFailed), "{err:?}");
    assert_nothing_published(&tmp, 2, "shock log differs", sched.clone());
}

// ---- D7: the attempt id is bound into every operation id through the match domain ----------------------

#[test]
fn an_identity_whose_match_domain_is_not_derived_from_the_attempt_is_refused() {
    let (w, _) = one_buy();
    let tmp = TempDir::new("q-domain");
    let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let (mut binding, accounts) = market_settlement::fixtures::test_binding(6);
    binding.attempt_id = [0x5a; 32]; // a different attempt under the same match domain
    cfg.identity = DeploymentIdentity::new(binding, accounts).unwrap();
    let result = Orchestrator::new_for_tests(cfg, chain_for(&w));
    assert!(result.is_err(), "the match domain must be derived from the attempt id");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0, "no journal is opened");
}

// ---- X10: fee once, attempts native, one execution per op, across a Match with a crash every Turn --------

#[test]
fn a_match_with_a_crash_in_every_turn_charges_each_fee_once_and_equals_one_native_run() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use MarketCheckpoint::*;
    let points = [BeforeReserve, AfterReserve, BeforeJournalSubmitted, BeforeBroadcast, AfterBroadcast, AfterMined,
        BeforeApply, AfterApplyBeforeJournal];
    let start = World::new(&[
        SeatSetup { cash: 10_000_000, raw: 60, part: 30, goods: 0 },
        SeatSetup { cash: 10_000_000, raw: 20, part: 10, goods: 0 },
    ]);
    let shock_turn = 4;
    let sched = schedule(&[(shock_turn, false, 10)]);
    let (tmp, chain) = (TempDir::new("q-x10"), chain_for(&start));
    let (mut nw, mut ow) = (start.clone(), start);
    let mut all_ops = Vec::new();
    for (i, point) in points.into_iter().enumerate() {
        let turn = 2 + i as u32;
        let intents = vec![
            vec![swap("RAW", "buy", 100_400, 1), swap("RAW", "sell", 81, 0)],      // accepted, QTY_CAP
            vec![swap("PART", "buy", 150_000, 1), swap("RAW", "buy", 1_000_001, 0)], // accepted, INPUT_CAP
        ];
        let shock = (turn == shock_turn).then_some(("drain", 10));
        let req = ow.request(&intents, shock);
        assert_eq!(req, nw.request(&intents, shock));
        let native_out = native(&req);
        nw.commit(&native_out);

        let fired = Arc::new(AtomicBool::new(false));
        let mut orch = boot(&tmp, chain.clone(), &sched);
        let flag = fired.clone();
        orch.set_checkpoint(Box::new(move |e| e.point == point && !flag.swap(true, Ordering::SeqCst)));
        let err = orch.run_turn(&req).unwrap_err();
        assert!(matches!(err, SettleError::Interrupted(p) if p == point), "turn {turn}: {err:?}");
        drop(orch); // crash: the next orchestrator recovers from the on-disk journal only

        let mut orch = boot(&tmp, chain.clone(), &sched);
        let committed = orch.run_turn(&req).unwrap_or_else(|e| panic!("turn {turn} {point:?}: {e:?}"));
        assert_eq!(committed.output.to_string(), native_out.to_string(), "turn {turn} {point:?}");
        let charged = native_out["events"].as_array().unwrap().iter().filter(|e| e["type"] == "ACTION_ACCEPTED"
            || (e["type"] == "ACTION_REJECTED" && e["payload"]["code"] != "NO_FEE_CASH")).count();
        assert_eq!(fee_transfers(&committed.output), charged, "turn {turn}: one fee per intent that reached resolution");
        assert_eq!(count_events(&committed.output, "ACTION_REJECTED"), 2, "turn {turn}");
        assert_eq!(checkpoint_files(tmp.path(), turn), 1, "turn {turn}: applied once");
        all_ops.extend(committed.op_ids.iter().copied());
        ow.commit(&committed.output);
        drop(orch);
    }
    assert_eq!(nw.state().to_string(), ow.state().to_string(), "final ledger equals one native run");
    for seat in 0..2 {
        assert_eq!(nw.state()["seats"][seat]["attemptsUsed"], ow.state()["seats"][seat]["attemptsUsed"]);
    }
    assert_eq!(chain.tx_count(), all_ops.len(), "one chain transaction per planned operation");
    for id in &all_ops {
        assert_eq!(chain.execution_count(id), 1);
    }
    let mut orch = boot(&tmp, chain.clone(), &sched);
    orch.finish().unwrap();
    verify_journal_dir(orch.journal().unwrap().dir()).unwrap();
}

// ---- the window between signing and the SUBMITTED record -------------------------------------------

#[test]
fn a_signed_transaction_the_journal_never_recorded_that_reaches_the_chain_is_adopted_never_duplicated() {
    use market_settlement::testchain::Mine;
    for mine in [Mine::Instant, Mine::Manual] {
        let (w, req) = one_buy();
        let op = ops_for(&req, &schedule(&[]), 2).remove(0);
        let (tmp, chain) = (TempDir::new("q-leaked"), chain_for(&w));
        chain.set_mine_mode(mine);
        let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
        orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::BeforeJournalSubmitted));
        assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(MarketCheckpoint::BeforeJournalSubmitted))));
        drop(orch);
        assert_eq!(journal_of(&tmp, schedule(&[])).op_view(&op.id).unwrap().state, State::Reserved, "the journal has no tx identity");
        // The port held a signed transaction the journal does not know, and it reaches the node anyway.
        let call = ExecutionCall::for_operation(&identity(6), &schedule(&[]), &op, 16).unwrap();
        let leaked = chain.sign(&op, &call).unwrap();
        chain.broadcast(&leaked, &op).unwrap();
        let calls = chain.calls();

        let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
        if mine == Mine::Manual {
            // Pending: adopted by lookup, the Turn stays fenced, nothing new is signed or sent.
            assert!(matches!(orch.run_turn(&req), Err(SettleError::OutcomeUnknown { .. })), "{mine:?}");
            chain.mine_pending();
        }
        let committed = orch.run_turn(&req).unwrap_or_else(|e| panic!("{mine:?}: {e:?}"));
        assert_eq!(committed.output.to_string(), native(&req).to_string());
        assert_eq!((chain.calls().sign, chain.calls().broadcast), (calls.sign, calls.broadcast), "{mine:?}: no resend");
        assert_eq!((chain.tx_count(), chain.execution_count(&op.id)), (1, 1), "{mine:?}");
        let j = orch.journal().unwrap();
        let view = j.op_view(&op.id).unwrap();
        assert_eq!(view.submissions, 1);
        assert_eq!(view.last_submitted.as_ref().unwrap()["recoveredByLookup"], true);
        assert!(!view.history.contains(&State::Released));
    }
}
