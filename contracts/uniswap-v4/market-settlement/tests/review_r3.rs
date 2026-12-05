//! Review round 3 regressions (independent Claude review of Checkpoint 3, findings R-1 to R-9). Each
//! test asserts the CORRECT behavior. TEST DOUBLE chain; nothing here is Uniswap execution.
mod common;
use common::*;
use market_settlement::canon::{canon, hex32};
use market_settlement::core::*;
use market_settlement::fixtures::{swap, World};
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use market_settlement::port::{ExecutionCall, Lookup, PortError, SettlementPort, ShockLog, SignedTx};
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::TestChain;
use serde_json::{json, Value};
use std::ops::Range;
use std::sync::{Arc, Mutex};

fn boot<P: SettlementPort>(tmp: &TempDir, port: P, sched: &ShockSchedule) -> Orchestrator<P> {
    Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), port).unwrap()
}

fn attempt_dir(tmp: &TempDir) -> std::path::PathBuf {
    tmp.path().join(hex::encode(identity(6).attempt_id))
}

fn record_files(tmp: &TempDir) -> Vec<std::path::PathBuf> {
    let mut recs: Vec<_> = std::fs::read_dir(attempt_dir(tmp)).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rec")).collect();
    recs.sort();
    recs
}

fn ops_for(req: &Value, turn: u32, sched: &ShockSchedule) -> Vec<MarketOperation> {
    let plan = TurnPlan::new(turn, native(req)).unwrap();
    derive_operations(&plan, sched.scheduled(turn), &identity(6)).unwrap()
}

fn one_buy() -> (World, Value) {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    (w, req)
}

fn quarantined_with(result: &Result<impl std::fmt::Debug, SettleError>, reason: QuarantineReason) -> bool {
    matches!(result, Err(SettleError::Quarantined { reason: r, .. }) if *r == reason)
}

// ---- R-1: a lost journal is never silently recreated mid-attempt --------------------------------------

#[test]
fn r1_a_lost_journal_cannot_continue_the_attempt_mid_match() {
    let mut w = world(10_000_000);
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3-r1"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &sched);
    w.commit(&orch.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None)).unwrap().output);
    drop(orch);
    std::fs::remove_dir_all(attempt_dir(&tmp)).unwrap();
    let (calls, txs) = (chain.calls(), chain.tx_count());
    let mut orch = boot(&tmp, chain.clone(), &sched);
    let turn3 = orch.run_turn(&w.request(&[vec![swap("PART", "sell", 7, 0)]], None));
    assert!(matches!(turn3, Err(SettleError::Continuity { turn: 3, .. })), "{turn3:?}");
    assert!(orch.journal().unwrap().turn_record(RecordKind::FramesSealed, 3).is_none(), "nothing sealed");
    assert_eq!((chain.calls().sign, chain.tx_count()), (calls.sign, txs), "nothing signed or sent");
    let finished = orch.finish();
    assert!(finished.is_err(), "a recreated journal must not complete the attempt: {finished:?}");
    assert_ne!(orch.attempt_status(), AttemptStatus::Completed);
    assert_eq!(checkpoint_files(tmp.path(), 3), 0);
}

#[test]
fn r1_create_refuses_an_existing_journal_and_resume_refuses_a_missing_one() {
    let (mut w, req2) = one_buy();
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3-r1-api"), chain_for(&w));
    let cfg = || config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone());
    let header = AttemptHeader::from_identity(&identity(6));
    // Recovery of an attempt that never started: refused, and nothing is created.
    assert!(matches!(Orchestrator::resume(cfg(), chain.clone()), Err(SettleError::Journal(JournalError::Missing))));
    assert!(matches!(Journal::open_existing(tmp.path(), &header), Err(JournalError::Missing)));
    assert!(!attempt_dir(&tmp).exists(), "a refused resume creates nothing");
    let mut orch = Orchestrator::create(cfg(), chain.clone()).unwrap();
    w.commit(&orch.run_turn(&req2).unwrap().output);
    drop(orch);
    // A second "new attempt" on the same attempt id is refused.
    assert!(matches!(Orchestrator::create(cfg(), chain.clone()), Err(SettleError::Journal(JournalError::AlreadyExists))));
    assert!(matches!(Journal::create(tmp.path(), &header), Err(JournalError::AlreadyExists)));
    // Resume works while the journal exists, and refuses once it is lost.
    let mut orch = Orchestrator::resume(cfg(), chain.clone()).unwrap();
    w.commit(&orch.run_turn(&w.request(&[vec![]], None)).unwrap().output);
    drop(orch);
    std::fs::remove_dir_all(attempt_dir(&tmp)).unwrap();
    assert!(matches!(Orchestrator::resume(cfg(), chain.clone()), Err(SettleError::Journal(JournalError::Missing))));
    // An empty attempt directory (no record) is not a journal either.
    std::fs::create_dir_all(attempt_dir(&tmp)).unwrap();
    assert!(matches!(Journal::open_existing(tmp.path(), &header), Err(JournalError::Missing)));
}

// ---- R-2: finish sees chain activity after the last committed Turn and checks final reserves ------------

#[test]
fn r2_finish_refuses_an_unjournaled_shock_after_the_last_committed_turn() {
    let mut w = world(10_000_000);
    let sched = schedule(&[(2, false, 10), (3, true, 10)]);
    let (tmp, chain) = (TempDir::new("r3-r2-stray"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &sched);
    w.commit(&orch.run_turn(&w.request(&[vec![]], Some(("drain", 10)))).unwrap().output);
    let req3 = w.request(&[vec![]], Some(("inject", 10)));
    let shock3 = ops_for(&req3, 3, &sched).into_iter().find(MarketOperation::is_shock).unwrap();
    chain.inject_executed(&shock3, None);
    assert!(chain.consumed(&shock3.id));
    let finished = orch.finish();
    assert!(quarantined_with(&finished, QuarantineReason::ShockGateFailed), "{finished:?}");
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced);
}

#[test]
fn r2_finish_refuses_a_mined_shock_whose_turn_records_were_lost() {
    let mut w = world(10_000_000);
    let sched = schedule(&[(2, false, 10), (3, true, 10)]);
    let (tmp, chain) = (TempDir::new("r3-r2-lost"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &sched);
    w.commit(&orch.run_turn(&w.request(&[vec![]], Some(("drain", 10)))).unwrap().output);
    let before = record_files(&tmp).len();
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::AfterBroadcast));
    let interrupted = orch.run_turn(&w.request(&[vec![]], Some(("inject", 10))));
    assert!(matches!(interrupted, Err(SettleError::Interrupted(MarketCheckpoint::AfterBroadcast))));
    drop(orch);
    for path in &record_files(&tmp)[before..] {
        std::fs::remove_file(path).unwrap();
    }
    let mut orch = boot(&tmp, chain.clone(), &sched);
    let finished = orch.finish();
    assert!(quarantined_with(&finished, QuarantineReason::ShockGateFailed), "{finished:?}");
    assert_ne!(orch.attempt_status(), AttemptStatus::Completed);
}

#[test]
fn r2_finish_refuses_when_the_chain_reserves_differ_from_the_last_committed_state() {
    let (mut w, req2) = one_buy();
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3-r2-reserves"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &sched);
    w.commit(&orch.run_turn(&req2).unwrap().output);
    // An unjournaled swap (no shock log) moves the RAW pool after the last committed Turn.
    let stray = ops_for(&w.request(&[vec![swap("RAW", "sell", 5, 0)]], None), 3, &sched).remove(0);
    chain.inject_executed(&stray, None);
    assert_ne!(chain.reserves_of(Pool::Raw), w.pools()[0]);
    let finished = orch.finish();
    assert!(quarantined_with(&finished, QuarantineReason::ReserveDivergence), "{finished:?}");
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced);
}

// ---- R-3: an attempt-level quarantine survives a torn tail ------------------------------------------

#[test]
fn r3_a_torn_attempt_closed_tail_does_not_unfence_the_attempt() {
    let (w, req) = one_buy();
    let sched = schedule(&[]);
    let tmp = TempDir::new("r3-r3");
    let [raw, part] = w.pools();
    let bad = TestChain::new(31337, identity(6).hook, Reserves { qty: raw.qty + 1, mgc: raw.mgc }, part);
    let mut orch = boot(&tmp, bad, &sched);
    let err = orch.run_turn(&req);
    assert!(quarantined_with(&err, QuarantineReason::ReserveDivergence), "{err:?}");
    assert_eq!(orch.journal().unwrap().records().last().unwrap().kind, RecordKind::AttemptClosed);
    drop(orch);
    std::fs::write(record_files(&tmp).last().unwrap(), b"{").unwrap();
    let good = chain_for(&w);
    let mut orch = boot(&tmp, good.clone(), &sched);
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced, "the fence must survive the torn tail");
    let resumed = orch.resume_turn(2);
    assert!(resumed.is_err(), "a fenced attempt must not resume: {resumed:?}");
    assert_eq!(good.calls().sign, 0);
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

#[test]
fn r3_a_torn_operation_quarantine_tail_keeps_the_attempt_fenced() {
    let tmp = TempDir::new("r3-r3-op");
    let header = AttemptHeader::from_identity(&identity(6));
    let id = OperationId([0x5b; 32]);
    let d = hex32(&[1; 32]);
    {
        let mut j = Journal::open_for_tests(tmp.path(), &header).unwrap();
        // Re-review N-2: an operation is PREPARED only in a sealed, planned Turn.
        j.append_turn(RecordKind::FramesSealed, Some(2), json!({"inputSha256": d, "frames": []})).unwrap();
        j.append_turn(RecordKind::PlanComputed, Some(2), json!({"planDigest": d})).unwrap();
        j.transition(&id, State::Prepared, json!({"op": {"opId": id.hex(), "turn": 2, "pool": "RAW"}, "planDigest": d,
            "planOpIndex": 0, "prevStateDigest": d, "nextStateDigest": d})).unwrap();
        j.transition(&id, State::Quarantined, json!({"reasonCode": "RECEIPT_DIVERGENCE", "evidence": "x"})).unwrap();
        assert!(j.is_quarantined());
    }
    std::fs::write(record_files(&tmp).last().unwrap(), b"{").unwrap();
    let j = Journal::open_for_tests(tmp.path(), &header).unwrap();
    assert!(j.is_quarantined() || j.is_closed(), "the quarantine must survive the torn tail");
}

// ---- R-4: TURN_COMMITTED needs a sealed, fully settled Turn that continues the committed Turns ---------

fn unresolved_turn(tmp: &TempDir) -> (Journal, String) {
    let mut j = Journal::open_for_tests(tmp.path(), &AttemptHeader::from_identity(&identity(6))).unwrap();
    let id = OperationId([0x5a; 32]);
    let d = hex32(&[1; 32]);
    j.append_turn(RecordKind::FramesSealed, Some(2), json!({"inputSha256": d, "frames": []})).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), json!({"planDigest": d})).unwrap();
    j.transition(&id, State::Prepared, json!({"op": {"opId": id.hex(), "turn": 2, "pool": "RAW"}, "planDigest": d,
        "planOpIndex": 0, "prevStateDigest": d, "nextStateDigest": d})).unwrap();
    j.transition(&id, State::Reserved, json!({"reservedAsset": "GC", "reservedAmount": "1", "expectedReserveRevision": null,
        "fundingRef": null, "authorizationRef": null})).unwrap();
    j.transition(&id, State::Submitted, json!({"submissionSeq": 1, "signer": null, "nonce": "0", "txHash": d, "rawTx": "0x00",
        "maxFeePerGas": "1", "gasLimit": "1", "chainViewId": d})).unwrap();
    j.transition(&id, State::OutcomeUnknown, json!({"unknownReason": "TIMEOUT", "lastLookup": null})).unwrap();
    (j, d)
}

#[test]
fn r4_the_journal_refuses_turn_committed_over_an_unresolved_operation() {
    let tmp = TempDir::new("r3-r4-api");
    let (mut j, d) = unresolved_turn(&tmp);
    let before = j.records().len();
    let committed = j.append_turn(RecordKind::TurnCommitted, Some(2), json!({"applicationId": d, "stateDigest": d, "planDigest": d}));
    assert!(committed.is_err(), "TURN_COMMITTED over an OUTCOME_UNKNOWN operation");
    assert_eq!(j.records().len(), before, "a refused record writes nothing");
}

#[test]
fn r4_the_verifier_and_reload_refuse_a_forged_turn_committed_over_an_unresolved_operation() {
    let tmp = TempDir::new("r3-r4-verify");
    let (j, d) = unresolved_turn(&tmp);
    let last = j.records().last().unwrap().clone();
    let dir = j.dir().to_path_buf();
    drop(j);
    let mut forged = Record {
        v: VERSION.into(), seq: last.seq + 1, prev_hash: last.record_hash.clone(), record_hash: String::new(),
        kind: RecordKind::TurnCommitted, attempt_id: last.attempt_id.clone(), op_id: None, turn: Some(2), from: None, to: None,
        wall_time_utc: "2026-12-04T00:00:00Z".into(),
        body: json!({"applicationId": d, "stateDigest": d, "planDigest": d}),
    };
    forged.record_hash = forged.compute_hash();
    std::fs::write(dir.join(format!("{:010}.rec", forged.seq)), canon(&forged.to_json())).unwrap();
    assert!(verify_journal_dir(&dir).is_err(), "the independent verifier must refuse");
    // The forged record is the tail and verifies by hash: reload must fail closed, not accept it.
    let reopened = Journal::open_for_tests(tmp.path(), &AttemptHeader::from_identity(&identity(6)));
    assert!(reopened.is_err(), "reload must refuse");
}

#[test]
fn r4_turn_committed_needs_the_sealed_frames_and_the_next_turn_number() {
    let tmp = TempDir::new("r3-r4-order");
    let mut j = Journal::open_for_tests(tmp.path(), &AttemptHeader::from_identity(&identity(6))).unwrap();
    let d = hex32(&[1; 32]);
    // Review R3d (A-1): TURN_COMMITTED names its checkpoint digest (`checkpointSha256`, a string).
    let commit = |turn| json!({"applicationId": d, "stateDigest": d, "planDigest": d, "turn": turn, "checkpointSha256": d});
    // no FRAMES_SEALED for Turn 2
    assert!(matches!(j.append_turn(RecordKind::TurnCommitted, Some(2), commit(2)),
        Err(JournalError::MissingTurnRecord { kind: "FRAMES_SEALED", turn: 2 })));
    j.append_turn(RecordKind::FramesSealed, Some(2), json!({"inputSha256": d, "frames": []})).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), json!({"planDigest": d})).unwrap();
    j.append_turn(RecordKind::TurnCommitted, Some(2), commit(2)).unwrap();
    // Turn 4 skips Turn 3
    assert!(matches!(j.append_turn(RecordKind::FramesSealed, Some(4), json!({"inputSha256": d, "frames": []})),
        Err(JournalError::TurnOutOfOrder { turn: 4, last: 2 })));
}

// ---- R-5: a class B retry looks the slot up and re-checks the pre-state before signing ----------------

#[derive(Clone)]
struct Trace(TestChain, Arc<Mutex<Vec<&'static str>>>);

impl Trace {
    fn log(&self, call: &'static str) {
        self.1.lock().unwrap().push(call);
    }
}

impl SettlementPort for Trace {
    fn is_test_double(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, PortError> { self.log("view"); self.0.chain_view_id() }
    fn last_ordinal(&self) -> Result<u64, PortError> { self.0.last_ordinal() }
    fn head_block(&self) -> Result<u64, PortError> { self.0.head_block() }
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> { self.log("reserves"); self.0.reserves(pool) }
    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> { self.log("sign"); self.0.sign(op, call) }
    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> { self.log("broadcast"); self.0.broadcast(tx, op) }
    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> { self.log("lookup"); self.0.lookup(id) }
    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> { self.log("shock_logs"); self.0.shock_logs(turns) }
}

fn class_b(tmp: &TempDir, chain: &TestChain, req: &Value) {
    chain.revert_next(None);
    let mut orch = boot(tmp, chain.clone(), &schedule(&[]));
    assert_eq!(orch.run_turn(req).unwrap_err().class(), "B");
}

#[test]
fn r5_a_class_b_retry_never_signs_into_a_slot_consumed_since_the_failure() {
    let (w, req) = one_buy();
    let op = ops_for(&req, 2, &schedule(&[])).remove(0);
    let (tmp, chain) = (TempDir::new("r3-r5-consumed"), chain_for(&w));
    class_b(&tmp, &chain, &req);
    chain.inject_executed(&op, None);
    let calls = chain.calls();
    let retried = boot(&tmp, chain.clone(), &schedule(&[])).resume_turn(2);
    assert!(quarantined_with(&retried, QuarantineReason::UnjournaledSubmission), "{retried:?}");
    assert_eq!((chain.calls().sign, chain.calls().broadcast), (calls.sign, calls.broadcast), "nothing signed or sent");
    assert_eq!(chain.execution_count(&op.id), 1);
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

#[test]
fn r5_a_class_b_retry_looks_up_and_checks_the_pre_state_before_signing() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r3-r5-order"), chain_for(&w));
    class_b(&tmp, &chain, &req);
    let trace = Trace(chain.clone(), Default::default());
    let committed = boot(&tmp, trace.clone(), &schedule(&[])).resume_turn(2).unwrap();
    assert_eq!(committed.output.to_string(), native(&req).to_string());
    let calls = trace.1.lock().unwrap().clone();
    let sign_at = calls.iter().position(|c| *c == "sign").expect("the retry signs");
    let last_lookup = calls[..sign_at].iter().rposition(|c| *c == "lookup").expect("a lookup before signing");
    assert!(calls[last_lookup..sign_at].contains(&"reserves"), "pre-state read after the lookup and before signing: {calls:?}");
}

#[test]
fn r5_a_class_b_retry_on_a_moved_pool_is_quarantined_before_signing() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("r3-r5-moved"), chain_for(&w));
    class_b(&tmp, &chain, &req);
    // Another (unjournaled) execution moved RAW; the retried swap's planned pre-state no longer holds. The
    // first intent is rejected for slippage (no operation), so the sell is intent 2: another operation id.
    let moved = w.request(&[vec![swap("RAW", "buy", 100_400, 1_000_000), swap("RAW", "sell", 5, 0)]], None);
    let other = ops_for(&moved, 2, &schedule(&[])).pop().unwrap();
    assert_ne!(other.id, ops_for(&req, 2, &schedule(&[]))[0].id);
    chain.inject_executed(&other, None);
    assert_ne!(chain.reserves_of(Pool::Raw), w.pools()[0], "RAW moved");
    let calls = chain.calls();
    let retried = boot(&tmp, chain.clone(), &schedule(&[])).resume_turn(2);
    assert!(quarantined_with(&retried, QuarantineReason::ReserveDivergence), "{retried:?}");
    assert_eq!((chain.calls().sign, chain.calls().broadcast), (calls.sign, calls.broadcast), "nothing signed or sent");
}

// ---- R-6: G2 strict order, end to end with a consistent port -------------------------------------------

/// Reports every swap receipt at the position of the Turn's shock log (a tie), consistently.
#[derive(Clone)]
struct TieSwapToShock(TestChain);

impl SettlementPort for TieSwapToShock {
    fn is_test_double(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, PortError> { self.0.chain_view_id() }
    fn last_ordinal(&self) -> Result<u64, PortError> { self.0.last_ordinal() }
    fn head_block(&self) -> Result<u64, PortError> { self.0.head_block() }
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> { self.0.reserves(pool) }
    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> { self.0.sign(op, call) }
    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> { self.0.broadcast(tx, op) }
    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> {
        Ok(match self.0.lookup(id)? {
            Lookup::Confirmed(r) if matches!(r.body, ReceiptBody::Swap { .. }) => {
                let shock = self.0.all_shock_logs().first().map(|l| l.position).unwrap_or(r.position);
                Lookup::Confirmed(Receipt::new(r.provenance().clone(), r.op_id, r.payload_commitment, shock, r.body.clone(), r.metadata, None))
            }
            other => other,
        })
    }
    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> { self.0.shock_logs(turns) }
}

#[test]
fn r6_a_swap_at_the_same_log_position_as_the_shock_fails_g2() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some(("drain", 10)));
    let (tmp, chain) = (TempDir::new("r3-r6"), chain_for(&w));
    let result = boot(&tmp, TieSwapToShock(chain.clone()), &schedule(&[(2, false, 10)])).run_turn(&req);
    assert!(quarantined_with(&result, QuarantineReason::ShockGateFailed), "{result:?}");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

// ---- R-7: u64 values are decimal strings in journal records --------------------------------------------

#[derive(Clone)]
struct FarPositions(TestChain);
const FAR: u64 = 1 << 60;

impl SettlementPort for FarPositions {
    fn is_test_double(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, PortError> { self.0.chain_view_id() }
    fn last_ordinal(&self) -> Result<u64, PortError> { self.0.last_ordinal() }
    fn head_block(&self) -> Result<u64, PortError> { self.0.head_block() }
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> { self.0.reserves(pool) }
    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> { self.0.sign(op, call) }
    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> { self.0.broadcast(tx, op) }
    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> {
        Ok(match self.0.lookup(id)? {
            Lookup::Confirmed(r) => Lookup::Confirmed(Receipt::new(r.provenance().clone(), r.op_id, r.payload_commitment,
                r.position + FAR, r.body.clone(), r.metadata, None)),
            other => other,
        })
    }
    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> {
        Ok(self.0.shock_logs(turns)?.into_iter().map(|mut l| { l.position += FAR; l }).collect())
    }
}

#[test]
fn r7_u64_record_fields_are_decimal_strings_and_large_positions_still_commit() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some(("drain", 10)));
    let (tmp, chain) = (TempDir::new("r3-r7"), chain_for(&w));
    let committed = boot(&tmp, FarPositions(chain.clone()), &schedule(&[(2, false, 10)])).run_turn(&req).unwrap();
    assert_eq!(committed.output.to_string(), native(&req).to_string());
    let records: Vec<Value> = record_files(&tmp).iter()
        .map(|p| serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()).collect();
    let mut receipts = 0;
    for record in &records {
        let body = &record["body"];
        if let Some(receipt) = body.get("receipt") {
            receipts += 1;
            assert!(receipt["position"].is_string(), "position {}", receipt["position"]);
            assert!(receipt["position"].as_str().unwrap().parse::<u64>().unwrap() > FAR);
        }
        if record["to"] == "SUBMITTED" {
            for field in ["nonce", "gasLimit"] {
                assert!(body[field].is_string() || body[field].is_null(), "{field} {}", body[field]);
            }
        }
    }
    assert_eq!(receipts, 2, "one shock and one swap receipt");
    for path in record_files(&tmp) {
        let text = std::fs::read_to_string(path).unwrap();
        for key in ["\"position\":", "\"blockNumber\":", "\"logIndex\":", "\"nonce\":", "\"gasLimit\":"] {
            for (at, _) in text.match_indices(key) {
                let next = text[at + key.len()..].chars().next().unwrap();
                assert!(!next.is_ascii_digit(), "{key} is an unquoted JSON number in {text}");
            }
        }
    }
}

// ---- R-8: a derivation error journals nothing and leaves no open Turn -----------------------------------

#[test]
fn r8_a_derivation_error_seals_nothing_and_the_turn_runs_with_corrected_inputs() {
    let seat = market_settlement::fixtures::SeatSetup::cash(10_000_000);
    let w = World::new(&[seat, seat]);
    let intent = swap("RAW", "buy", 100_400, 1);
    let req = w.request(&[vec![], vec![intent.clone()]], None);
    let tmp = TempDir::new("r3-r8");
    let chain = chain_for(&w);
    let one_seat = || {
        let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
        cfg.identity = identity(1); // Seat 1 is absent from the bound registry.
        cfg
    };
    let mut orch = Orchestrator::new_for_tests(one_seat(), chain.clone()).unwrap();
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Derive(_)), "{err:?}");
    let j = orch.journal().unwrap();
    assert!(j.turn_record(RecordKind::FramesSealed, 2).is_none(), "nothing sealed");
    assert!(j.turn_record(RecordKind::PlanComputed, 2).is_none(), "no plan journaled");
    assert_eq!(orch.attempt_status(), AttemptStatus::Active);
    assert_eq!(chain.calls().sign, 0);
    drop(orch);
    let mut orch = Orchestrator::resume(one_seat(), chain.clone()).unwrap();
    let req = w.request(&[vec![intent], vec![]], None);
    assert_eq!(orch.run_turn(&req).unwrap().output.to_string(), native(&req).to_string());
    orch.finish().unwrap();
    assert_eq!(orch.attempt_status(), AttemptStatus::Completed);
}

// ---- R-9: finish checks the publication of every committed Turn ------------------------------------------

#[test]
fn r9_finish_refuses_while_a_committed_zero_operation_turn_lacks_its_checkpoint() {
    let mut w = world(10_000_000);
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3-r9"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &sched);
    w.commit(&orch.run_turn(&w.request(&[vec![]], None)).unwrap().output);
    drop(orch);
    let turn_dir = attempt_dir(&tmp).join("turn");
    for entry in std::fs::read_dir(&turn_dir).unwrap() {
        std::fs::remove_file(entry.unwrap().path()).unwrap();
    }
    assert!(verify_journal_dir(&attempt_dir(&tmp)).is_err(), "the strict verifier refuses a missing publication");
    let mut orch = boot(&tmp, chain.clone(), &sched);
    let records = orch.journal().unwrap().records().len();
    let finished = orch.finish();
    assert!(finished.is_err(), "{finished:?}");
    assert_ne!(orch.attempt_status(), AttemptStatus::Completed);
    assert_eq!(orch.journal().unwrap().records().len(), records, "nothing written");
    // Replaying the Turn republishes the identical checkpoint; then the attempt completes.
    orch.resume_turn(2).unwrap();
    orch.finish().unwrap();
    assert_eq!(orch.attempt_status(), AttemptStatus::Completed);
    verify_journal_dir(&attempt_dir(&tmp)).unwrap();
}
