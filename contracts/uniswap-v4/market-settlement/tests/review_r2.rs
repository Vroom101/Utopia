//! Review round 2 regressions (F1 to F7, then G1 to G5). Each test asserts the CORRECT behavior. TEST DOUBLE chain;
//! nothing here is Uniswap execution.
mod common;
use common::*;
use market_settlement::canon::hex32;
use market_settlement::core::{MarketOperation, OperationId, Pool, ReceiptBody, Reserves, Word};
use market_settlement::fixtures::{swap, World};
use market_settlement::journal::{verify_journal_dir, AttemptHeader, Journal, QuarantineReason, RecordKind, State};
use market_settlement::orchestrator::*;
use market_settlement::port::{ExecutionCall, Lookup, PortError, SettlementPort, ShockLog, SignedTx};
use market_settlement::shocks::{gate_g3_finish, ShockSchedule};
use market_settlement::testchain::{Mine, TestChain};
use serde_json::{json, Value};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

fn boot<P: SettlementPort>(tmp: &TempDir, port: P, sched: &ShockSchedule) -> Orchestrator<P> {
    Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), port).unwrap()
}

fn journal_of(tmp: &TempDir) -> Journal {
    Journal::open_for_tests(tmp.path(), &AttemptHeader::from_identity(&identity(6)).with_first_turn(2)).unwrap()
}

fn one_buy() -> (World, Value) {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    (w, req)
}

fn is_view_mismatch(err: &SettleError) -> bool {
    matches!(err, SettleError::Quarantined { reason: QuarantineReason::ChainViewMismatch, .. })
}

// ---- F1: chain-view fence on resume, retry and new Turns ----------------------------------------------

#[test]
fn f1_a_class_b_retry_after_a_chain_reset_is_fenced_and_never_signs_or_commits() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r2-f1-classb"), chain_for(&w));
    chain.revert_next(None);
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    assert_eq!(orch.run_turn(&req).unwrap_err().class(), "B");
    drop(orch);
    chain.reset_unpersisted();
    let calls = chain.calls();
    let err = boot(&tmp, chain.clone(), &schedule(&[])).resume_turn(2).unwrap_err();
    assert!(is_view_mismatch(&err), "{err:?}");
    assert_eq!((chain.calls().sign, chain.calls().broadcast), (calls.sign, calls.broadcast), "nothing signed or sent");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0, "nothing committed");
}

#[test]
fn f1_a_torn_submitted_tail_on_a_different_chain_view_is_fenced() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r2-f1-tail"), chain_for(&w));
    chain.set_mine_mode(Mine::Manual);
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::AfterBroadcast));
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(MarketCheckpoint::AfterBroadcast))));
    let tail = orch.journal().unwrap().records().last().unwrap().clone();
    assert_eq!(tail.to, Some(State::Submitted));
    let path = orch.journal().unwrap().dir().join(format!("{:010}.rec", tail.seq));
    drop(orch);
    std::fs::write(&path, b"{").unwrap();
    chain.reset_unpersisted();
    chain.set_mine_mode(Mine::Instant);
    let calls = chain.calls();
    let err = boot(&tmp, chain.clone(), &schedule(&[])).resume_turn(2).unwrap_err();
    assert!(is_view_mismatch(&err), "{err:?}");
    assert_eq!((chain.calls().sign, chain.calls().broadcast), (calls.sign, calls.broadcast));
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

#[test]
fn f1_a_new_turn_on_a_reset_chain_view_is_fenced_before_anything_is_journaled() {
    let (mut w, req2) = one_buy();
    let (tmp, chain) = (TempDir::new("r2-f1-newturn"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    w.commit(&orch.run_turn(&req2).unwrap().output);
    drop(orch);
    chain.reset_unpersisted();
    let err = boot(&tmp, chain.clone(), &schedule(&[])).run_turn(&w.request(&[vec![]], None)).unwrap_err();
    assert!(is_view_mismatch(&err), "{err:?}");
    assert!(journal_of(&tmp).turn_record(RecordKind::FramesSealed, 3).is_none());
    assert_eq!(checkpoint_files(tmp.path(), 3), 0);
}

// ---- F2: finish refuses while anything is open -------------------------------------------------------

#[test]
fn f2_finish_refuses_while_a_scheduled_shock_is_unresolved_and_the_turn_then_completes() {
    let w = world(10_000_000);
    let req = w.request(&[vec![]], Some(("drain", 10)));
    let sched = schedule(&[(2, false, 10)]);
    let (tmp, chain) = (TempDir::new("r2-f2"), chain_for(&w));
    chain.set_mine_mode(Mine::Manual);
    chain.timeout_next_broadcast_after_accept();
    let mut orch = boot(&tmp, chain.clone(), &sched);
    assert_eq!(orch.run_turn(&req).unwrap_err().class(), "C");
    let finished = orch.finish();
    assert!(finished.is_err(), "finish must refuse over an open operation: {finished:?}");
    assert_eq!(orch.attempt_status(), AttemptStatus::Active);
    assert!(!orch.journal().unwrap().is_closed());
    drop(orch);
    chain.mine_pending();
    let mut orch = boot(&tmp, chain.clone(), &sched);
    let committed = orch.resume_turn(2).unwrap();
    assert_eq!(committed.output.to_string(), native(&req).to_string());
    let report = orch.finish().unwrap();
    assert_eq!((report.last_turn, report.shock_logs), (2, 1));
}

#[test]
fn f2_finish_refuses_while_a_turn_is_sealed_but_not_committed() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r2-f2-sealed"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::AfterApplyBeforeJournal));
    assert!(orch.run_turn(&req).is_err());
    assert!(orch.finish().is_err(), "the Turn checkpoint exists but TURN_COMMITTED does not");
    assert!(!orch.journal().unwrap().is_closed());
}

// ---- F3: event cursor continuity --------------------------------------------------------------------

#[test]
fn f3_a_stale_last_event_sequence_is_refused_before_journaling() {
    let (mut w, req2) = one_buy();
    let (tmp, chain) = (TempDir::new("r2-f3"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    w.commit(&orch.run_turn(&req2).unwrap().output);
    let good = w.request(&[vec![swap("PART", "sell", 7, 0)]], None);
    let mut stale = good.clone();
    stale["lastEventSequence"] = req2["lastEventSequence"].clone();
    assert!(economy_engine::step(&stale).is_ok(), "the Engine itself accepts the stale cursor");
    let err = orch.run_turn(&stale).unwrap_err();
    assert!(matches!(err, SettleError::Continuity { .. }), "{err:?}");
    assert!(orch.journal().unwrap().turn_record(RecordKind::FramesSealed, 3).is_none());
    assert_eq!(chain.tx_count(), 1);
    assert_eq!(orch.run_turn(&good).unwrap().output.to_string(), native(&good).to_string());
}

// The ruleset is not a free cursor: the Engine validates it against its schema constants and against
// `prevState.rulesetSha256`, which the prior-state continuity check already covers.

// ---- F4: strict START ordering ----------------------------------------------------------------------

struct ShiftedShockLogs(TestChain);
impl SettlementPort for ShiftedShockLogs {
    fn is_test_double(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, PortError> { self.0.chain_view_id() }
    fn last_ordinal(&self) -> Result<u64, PortError> { self.0.last_ordinal() }
    fn head_block(&self) -> Result<u64, PortError> { self.0.head_block() }
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> { self.0.reserves(pool) }
    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> { self.0.sign(op, call) }
    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> { self.0.broadcast(tx, op) }
    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> { self.0.lookup(id) }
    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> {
        Ok(self.0.shock_logs(turns)?.into_iter().map(|mut l| { l.position += 1; l }).collect())
    }
}

#[test]
fn f4_a_shock_at_the_same_log_position_as_the_first_swap_fails_g2() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some(("drain", 10)));
    let (tmp, chain) = (TempDir::new("r2-f4"), chain_for(&w));
    let err = boot(&tmp, ShiftedShockLogs(chain.clone()), &schedule(&[(2, false, 10)])).run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. }), "{err:?}");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

// ---- F5: no panic on a request-derived overflow -----------------------------------------------------

#[test]
fn f5_a_maximal_prior_turn_is_an_error_not_a_panic_and_seals_nothing() {
    let w = world(10_000_000);
    let (tmp, chain) = (TempDir::new("r2-f5"), chain_for(&w));
    for prior in ["4294967295", "4294967294"] {
        let mut req = w.request(&[vec![]], None);
        req["prevState"]["turn"] = json!(prior);
        assert!(economy_engine::step(&req).is_err());
        let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| orch.run_turn(&req)));
        let err = result.unwrap_or_else(|_| panic!("prevState.turn {prior}: the orchestrator panicked"))
            .expect_err("an Engine-invalid request");
        assert!(matches!(err, SettleError::Engine { .. }), "{err:?}");
        assert!(!orch.journal().unwrap().records().iter().any(|r| r.kind == RecordKind::FramesSealed), "nothing sealed");
    }
    assert_eq!(chain.calls().total(), 0, "the port was never contacted");
}

// ---- F6: the previous Turn's ledger publication must exist ------------------------------------------

#[test]
fn f6_the_next_turn_is_refused_when_the_previous_checkpoint_is_missing_or_different() {
    // A Turn without operations: with an APPLIED operation the journal itself is refused (G4 below).
    let mut w = world(10_000_000);
    let req2 = w.request(&[vec![]], None);
    let (tmp, chain) = (TempDir::new("r2-f6"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    w.commit(&orch.run_turn(&req2).unwrap().output);
    let file = std::fs::read_dir(orch.journal().unwrap().dir().join("turn")).unwrap().next().unwrap().unwrap().path();
    drop(orch);
    let original = std::fs::read(&file).unwrap();
    let req3 = w.request(&[vec![]], None);
    for (label, damage) in [("missing", None), ("different", Some(b"{\"tampered\":true}".to_vec()))] {
        match &damage {
            None => std::fs::remove_file(&file).unwrap(),
            Some(bytes) => std::fs::write(&file, bytes).unwrap(),
        }
        let err = boot(&tmp, chain.clone(), &schedule(&[])).run_turn(&req3).unwrap_err();
        assert!(matches!(err, SettleError::Continuity { .. }), "{label}: {err:?}");
        assert!(journal_of(&tmp).turn_record(RecordKind::FramesSealed, 3).is_none(), "{label}");
        let _ = std::fs::remove_file(&file);
    }
    // Replaying Turn 2 republishes the identical checkpoint; then Turn 3 proceeds.
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    orch.resume_turn(2).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), original);
    assert_eq!(orch.run_turn(&req3).unwrap().output.to_string(), native(&req3).to_string());
}

// ---- F7 (found while fixing F1): an attempt-level quarantine is Fenced, not Completed ----------------

#[test]
fn f7_an_attempt_level_quarantine_reports_fenced_backing_not_a_completed_attempt() {
    let (w, req) = one_buy();
    let tmp = TempDir::new("r2-f7");
    let [raw, part] = w.pools();
    let chain = TestChain::new(31337, identity(6).hook, Reserves { qty: raw.qty + 1, mgc: raw.mgc }, part);
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ReserveDivergence, .. }), "{err:?}");
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced);
    assert_eq!(orch.fund_replacement([9; 32]), Err(FundingError::SourceFenced));
    drop(orch);
    assert_eq!(boot(&tmp, chain, &schedule(&[])).attempt_status(), AttemptStatus::Fenced);
}

// =====================================================================================================
// Review round 2b (G1 to G5). Each test asserts the CORRECT behavior.
// =====================================================================================================

/// TestChain wrapper with the review's fault knobs: a node reset (or a lying signer) inside `sign`, a
/// shock receipt moved away from its log, and shock logs that share one log position.
#[derive(Clone)]
struct Probe {
    chain: TestChain,
    reset_on_sign: Arc<AtomicBool>,
    sign_on_view: Arc<Mutex<Option<Word>>>,
    shock_receipt_shift: u64,
    tie_shock_logs: Arc<AtomicBool>,
}

impl Probe {
    fn new(chain: TestChain) -> Probe {
        Probe { chain, reset_on_sign: Default::default(), sign_on_view: Default::default(), shock_receipt_shift: 0,
            tie_shock_logs: Default::default() }
    }
}

impl SettlementPort for Probe {
    fn is_test_double(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, PortError> { self.chain.chain_view_id() }
    fn last_ordinal(&self) -> Result<u64, PortError> { self.chain.last_ordinal() }
    fn head_block(&self) -> Result<u64, PortError> { self.chain.head_block() }
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> { self.chain.reserves(pool) }
    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> {
        if self.reset_on_sign.swap(false, Ordering::SeqCst) {
            self.chain.reset_unpersisted();
        }
        let mut tx = self.chain.sign(op, call)?;
        if let Some(view) = *self.sign_on_view.lock().unwrap() {
            tx.chain_view_id = view;
        }
        Ok(tx)
    }
    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> { self.chain.broadcast(tx, op) }
    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> {
        let mut found = self.chain.lookup(id)?;
        if let Lookup::Confirmed(receipt) = &mut found {
            if matches!(receipt.body, ReceiptBody::Shock { .. }) {
                receipt.position += self.shock_receipt_shift;
            }
        }
        Ok(found)
    }
    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> {
        let mut logs = self.chain.shock_logs(turns)?;
        if self.tie_shock_logs.load(Ordering::SeqCst) {
            logs.iter_mut().for_each(|log| log.position = 10);
        }
        Ok(logs)
    }
}

fn history_of(tmp: &TempDir, turn: u32) -> Vec<State> {
    let j = journal_of(tmp);
    let id = j.ops_of_turn(turn)[0];
    j.op_view(&id).unwrap().history.clone()
}

// ---- G1: every submission is on the attempt's chain view ---------------------------------------------

#[test]
fn g1_a_node_reset_during_signing_is_fenced_before_the_submission_is_journaled_or_broadcast() {
    let (w, req) = one_buy();
    let tmp = TempDir::new("r2b-g1-reset");
    let probe = Probe::new(chain_for(&w));
    probe.reset_on_sign.store(true, Ordering::SeqCst);
    let mut orch = boot(&tmp, probe.clone(), &schedule(&[]));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(is_view_mismatch(&err), "{err:?}");
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced);
    drop(orch);
    assert_eq!(probe.chain.calls().broadcast, 0, "nothing broadcast");
    let history = history_of(&tmp, 2);
    assert!(!history.contains(&State::Submitted), "no SUBMITTED on another view: {history:?}");
    assert_eq!(history.last(), Some(&State::Quarantined));
    assert_eq!(checkpoint_files(tmp.path(), 2), 0, "nothing committed");
}

#[test]
fn g1_a_transaction_signed_for_another_chain_view_is_never_journaled_or_broadcast() {
    let (w, req) = one_buy();
    let tmp = TempDir::new("r2b-g1-signer");
    let probe = Probe::new(chain_for(&w));
    *probe.sign_on_view.lock().unwrap() = Some([0xEE; 32]);
    let err = boot(&tmp, probe.clone(), &schedule(&[])).run_turn(&req).unwrap_err();
    assert!(is_view_mismatch(&err), "{err:?}");
    assert_eq!(probe.chain.calls().broadcast, 0);
    assert!(!history_of(&tmp, 2).contains(&State::Submitted));
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

// ---- G2: finish runs the chain-view fence ------------------------------------------------------------

#[test]
fn g2_finish_after_a_node_reset_fences_the_attempt_instead_of_completing_it() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r2b-g2-reset"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    let committed = orch.run_turn(&req).unwrap();
    drop(orch);
    chain.reset_unpersisted();
    assert!(!chain.consumed(&committed.op_ids[0]), "the reset lost the swap");
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    let err = orch.finish().unwrap_err();
    assert!(is_view_mismatch(&err), "{err:?}");
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced);
    assert_eq!(orch.spendable_backing(), 0);
}

#[test]
fn g2_finish_with_the_port_unreachable_is_class_b_and_changes_nothing() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r2b-g2-offline"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    orch.run_turn(&req).unwrap();
    let records = orch.journal().unwrap().records().len();
    chain.set_offline(true);
    let err = orch.finish().unwrap_err();
    assert_eq!(err.class(), "B", "{err:?}");
    assert_eq!(orch.journal().unwrap().records().len(), records, "nothing written");
    assert_eq!(orch.attempt_status(), AttemptStatus::Active);
    chain.set_offline(false);
    orch.finish().unwrap();
    assert_eq!(orch.attempt_status(), AttemptStatus::Completed);
}

// ---- G3 / G5: shock log and confirmed shock receipt agree; G3 positions strictly increase -----------

#[test]
fn g3_a_shock_receipt_at_another_position_than_its_log_fails_the_shock_gate() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some(("drain", 10)));
    let tmp = TempDir::new("r2b-g3");
    let mut probe = Probe::new(chain_for(&w));
    probe.shock_receipt_shift = 1000;
    let err = boot(&tmp, probe.clone(), &schedule(&[(2, false, 10)])).run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. }), "{err:?}");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0, "nothing committed");
}

#[test]
fn g5_finish_refuses_two_shock_logs_at_the_same_position() {
    let mut w = world(10_000_000);
    let tmp = TempDir::new("r2b-g5");
    let probe = Probe::new(chain_for(&w));
    let sched = schedule(&[(2, false, 10), (3, true, 10)]);
    let mut orch = boot(&tmp, probe.clone(), &sched);
    w.commit(&orch.run_turn(&w.request(&[vec![]], Some(("drain", 10)))).unwrap().output);
    orch.run_turn(&w.request(&[vec![]], Some(("inject", 10)))).unwrap();
    probe.tie_shock_logs.store(true, Ordering::SeqCst);
    let err = orch.finish().unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. }), "{err:?}");
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced);
    let tied = [(2, 10), (3, 10)].map(|(turn, position)| ShockLog {
        turn, inject: turn == 3, magnitude_percent: 10, requested: 0, realized: 0, previous_qty: 0, new_qty: 0, position });
    assert!(gate_g3_finish(&sched.truncate(3), &tied).is_err(), "G3 needs strictly increasing positions");
}

// ---- G4: APPLIED needs its Turn's commit record and publication --------------------------------------

#[test]
fn g4_applied_without_the_turn_commit_record_is_refused_and_the_turn_still_recovers() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r2b-g4-record"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    orch.set_checkpoint(Box::new(|cp| cp.point == MarketCheckpoint::BeforeApply));
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(MarketCheckpoint::BeforeApply))));
    drop(orch);
    let mut journal = journal_of(&tmp);
    let id = journal.ops_of_turn(2)[0];
    let digest = hex32(&[7; 32]);
    let forged = journal.transition(&id, State::Applied,
        json!({"applicationId": digest, "turnCheckpointDigest": digest, "nextStateDigest": digest}));
    assert!(forged.is_err(), "APPLIED without TURN_COMMITTED must be refused");
    let dir = journal.dir().to_path_buf();
    drop(journal);
    verify_journal_dir(&dir).unwrap();
    assert_eq!(journal_of(&tmp).op_view(&id).unwrap().state, State::ConfirmedSuccess);
    let committed = boot(&tmp, chain.clone(), &schedule(&[])).resume_turn(2).unwrap();
    assert_eq!(committed.output.to_string(), native(&req).to_string());
    assert_eq!(journal_of(&tmp).op_view(&id).unwrap().state, State::Applied);
    verify_journal_dir(&dir).unwrap();
}

#[test]
fn g4_an_applied_turn_whose_checkpoint_is_missing_or_different_refuses_the_journal() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r2b-g4-file"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    orch.run_turn(&req).unwrap();
    let dir = orch.journal().unwrap().dir().to_path_buf();
    drop(orch);
    let file = std::fs::read_dir(dir.join("turn")).unwrap().next().unwrap().unwrap().path();
    let original = std::fs::read(&file).unwrap();
    let header = AttemptHeader::from_identity(&identity(6)).with_first_turn(2);
    for (label, damage) in [("missing", None), ("different", Some(b"{\"tampered\":true}".to_vec()))] {
        match &damage {
            None => std::fs::remove_file(&file).unwrap(),
            Some(bytes) => std::fs::write(&file, bytes).unwrap(),
        }
        assert!(Journal::open_for_tests(tmp.path(), &header).is_err(), "{label}: reload must refuse");
        assert!(verify_journal_dir(&dir).is_err(), "{label}: the verifier must refuse");
        let booted = Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[])), chain.clone());
        assert!(booted.is_err(), "{label}: the orchestrator must refuse");
        std::fs::write(&file, &original).unwrap();
        verify_journal_dir(&dir).unwrap();
    }
}

#[test]
fn g4_boundary_7_recovery_still_completes_the_journal_from_the_checkpoint() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r2b-g4-b7"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    orch.set_checkpoint(Box::new(|cp| cp.point == MarketCheckpoint::AfterApplyBeforeJournal));
    assert!(orch.run_turn(&req).is_err());
    drop(orch);
    assert_eq!(checkpoint_files(tmp.path(), 2), 1);
    assert!(journal_of(&tmp).turn_record(RecordKind::TurnCommitted, 2).is_none());
    let committed = boot(&tmp, chain.clone(), &schedule(&[])).resume_turn(2).unwrap();
    assert_eq!(committed.output.to_string(), native(&req).to_string());
    assert_eq!(history_of(&tmp, 2).last(), Some(&State::Applied));
    verify_journal_dir(journal_of(&tmp).dir()).unwrap();
}

// ---- Known behavior: an excessive event cursor is an Engine error, nothing is published ------------

#[test]
fn an_excessive_event_cursor_is_an_engine_error_and_publishes_nothing() {
    let (w, mut req) = one_buy();
    req["lastEventSequence"] = json!(u64::MAX.to_string());
    let (tmp, chain) = (TempDir::new("r2b-cursor"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &schedule(&[]));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(&err, SettleError::Engine { code, .. } if code == "ARITHMETIC_OVERFLOW"), "{err:?}");
    assert_eq!(orch.journal().unwrap().records().len(), 1, "the header only");
    assert_eq!((chain.calls().sign, chain.calls().broadcast, chain.tx_count()), (0, 0, 0), "nothing signed or sent");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}
