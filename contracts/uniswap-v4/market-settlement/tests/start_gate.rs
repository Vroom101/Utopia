//! U4 START gate: START_SEALED, `Orchestrator::settle_start` and `Orchestrator::require_start_gate`.
//! TestChain is a TEST DOUBLE: nothing here is Uniswap execution.
mod common;
use common::*;
use market_settlement::canon::{canon, hex32, sha256};
use market_settlement::core::*;
use market_settlement::fixtures::*;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::TestChain;
use serde_json::{json, Value};
use std::path::Path;

// ---- orchestrator fixtures ---------------------------------------------------------------------------

struct Case {
    world: World,
    /// The START dry request: the same Turn with every ACTIVE Seat sending WAIT only.
    dry: Value,
    /// The real request: the Agents' actions.
    real: Value,
    sched: ShockSchedule,
}

fn shock_case() -> Case {
    let world = world(10_000_000);
    let dry = world.request(&[], Some(("drain", 10)));
    let real = world.request(&[vec![swap("RAW", "buy", 100_400, 1), swap("PART", "sell", 7, 0)]], Some(("drain", 10)));
    Case { world, dry, real, sched: schedule(&[(2, false, 10)]) }
}

fn quiet_case() -> Case {
    let world = world(10_000_000);
    let dry = world.request(&[], None);
    let real = world.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    Case { world, dry, real, sched: schedule(&[]) }
}

fn boot(tmp: &TempDir, chain: &TestChain, case: &Case) -> Orchestrator<TestChain> {
    Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, case.sched.clone()), chain.clone()).unwrap()
}

fn gated(tmp: &TempDir, chain: &TestChain, case: &Case) -> Orchestrator<TestChain> {
    let mut orch = boot(tmp, chain, case);
    orch.require_start_gate();
    orch
}

fn attempt_dir(tmp: &TempDir) -> std::path::PathBuf {
    tmp.path().join(hex::encode(identity(6).attempt_id))
}

fn label(r: &Record) -> String {
    match r.to {
        Some(state) => state.name().to_string(),
        None => r.kind.name().to_string(),
    }
}

fn labels(j: &Journal) -> Vec<String> {
    j.records().iter().map(label).collect()
}

fn checkpoint_bytes(dir: &Path) -> Vec<u8> {
    let mut files: Vec<_> = std::fs::read_dir(dir.join("turn")).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "checkpoint")).collect();
    assert_eq!(files.len(), 1);
    std::fs::read(files.pop().unwrap()).unwrap()
}

fn shock_applied(output: &Value) -> Value {
    output["events"].as_array().unwrap().iter().find(|e| e["type"] == "SHOCK_APPLIED").unwrap()["payload"].clone()
}

fn interrupt_start(tmp: &TempDir, chain: &TestChain, case: &Case, point: MarketCheckpoint) {
    let mut orch = boot(tmp, chain, case);
    orch.set_checkpoint(Box::new(move |e| e.point == point));
    let err = orch.settle_start(&case.dry).unwrap_err();
    assert!(matches!(err, SettleError::Interrupted(p) if p == point), "{point:?}: {err:?}");
}

fn rec_paths(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rec")).collect();
    v.sort();
    v
}

/// Rewrite the journal's last record with `edit` applied and its hash recomputed (a tampered or
/// fabricated tail that is not torn).
fn rewrite_tail(dir: &Path, edit: impl FnOnce(&mut Value)) {
    let path = rec_paths(dir).pop().unwrap();
    let mut value: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("recordHash");
    edit(&mut value);
    let hash = hex32(&sha256(&[canon(&value).as_bytes()]));
    value["recordHash"] = json!(hash);
    std::fs::write(path, canon(&value)).unwrap();
}

/// Append a fabricated, correctly hash-chained record (it bypasses the writer's checks).
fn forge(dir: &Path, kind: &str, turn: Option<u32>, op: Option<&OperationId>, to: Option<&str>, body: Value) {
    let last: Value = serde_json::from_slice(&std::fs::read(rec_paths(dir).pop().unwrap()).unwrap()).unwrap();
    let seq = last["seq"].as_u64().unwrap() + 1;
    let mut value = json!({
        "v": VERSION, "seq": seq, "prevHash": last["recordHash"], "kind": kind, "attemptId": last["attemptId"],
        "opId": op.map(OperationId::hex), "turn": turn, "from": Value::Null, "to": to,
        "wallTimeUtc": "2026-12-05T00:00:00Z", "body": body,
    });
    let hash = hex32(&sha256(&[canon(&value).as_bytes()]));
    value["recordHash"] = json!(hash);
    std::fs::write(dir.join(format!("{seq:010}.rec")), canon(&value)).unwrap();
}

// ---- settle_start then run_turn ---------------------------------------------------------------------

#[test]
fn settle_start_then_run_turn_commits_exactly_what_legacy_run_turn_commits() {
    let case = shock_case();
    let (ltmp, lchain) = (TempDir::new("sg-legacy"), chain_for(&case.world));
    let mut legacy_orch = boot(&ltmp, &lchain, &case);
    let legacy = legacy_orch.run_turn(&case.real).unwrap();

    let (tmp, chain) = (TempDir::new("sg-gated"), chain_for(&case.world));
    let mut orch = gated(&tmp, &chain, &case);
    let start = orch.settle_start(&case.dry).unwrap();
    let reference = native(&case.real);
    let shock = shock_applied(&reference);
    let [raw, part] = case.world.pools();
    assert_eq!(start.turn, 2);
    assert_eq!(start.post_start, [Reserves { qty: dec(&shock["newReserveQty"]).unwrap(), mgc: raw.mgc }, part]);
    assert_eq!([chain.reserves_of(Pool::Raw), chain.reserves_of(Pool::Part)], start.post_start, "START reconciled on chain");
    let shock_id = start.shock_op.unwrap();
    assert!(start.shock_tx.is_some());
    assert_eq!(chain.execution_count(&shock_id), 1);
    assert_eq!(chain.all_shock_logs().len(), 1);
    {
        let j = orch.journal().unwrap();
        assert_eq!(j.op_view(&shock_id).unwrap().state, State::ConfirmedSuccess);
        assert!(j.turn_record(RecordKind::FramesSealed, 2).is_none(), "no Agent frame is sealed before START");
        let sealed = j.turn_record(RecordKind::StartSealed, 2).unwrap();
        assert_eq!(sealed["shockOpId"], json!(shock_id.hex()));
        assert_eq!(labels(j), ["ATTEMPT_OPEN", "START_SEALED", "PREPARED", "RESERVED", "SUBMITTED", "CONFIRMED_SUCCESS"]);
    }
    assert_eq!(orch.phase(), TurnPhase::StartSettled);

    let committed = orch.run_turn(&case.real).unwrap();
    assert_eq!(committed.output.to_string(), reference.to_string(), "byte-identical to a native step");
    assert_eq!(committed.output, legacy.output);
    assert_eq!((committed.plan_digest, committed.application_id), (legacy.plan_digest, legacy.application_id));
    assert_eq!(committed.op_ids, legacy.op_ids, "the same operations, the shock first");
    assert_eq!(committed.op_ids[0], shock_id);
    assert_eq!(chain.execution_count(&shock_id), 1, "the confirmed shock is never resubmitted");
    assert_eq!(chain.all_shock_logs().len(), 1);
    for pool in Pool::ALL {
        assert_eq!(chain.reserves_of(pool), lchain.reserves_of(pool));
    }
    let (j, lj) = (orch.journal().unwrap(), legacy_orch.journal().unwrap());
    assert_eq!(checkpoint_bytes(j.dir()), checkpoint_bytes(lj.dir()), "the same Turn publication");
    assert_eq!(j.turn_record(RecordKind::TurnCommitted, 2), lj.turn_record(RecordKind::TurnCommitted, 2));
    for id in &committed.op_ids {
        assert_eq!(j.op_view(id).unwrap().op, lj.op_view(id).unwrap().op, "identical operation JSON");
        assert_eq!(j.op_view(id).unwrap().state, State::Applied);
    }
    assert_eq!(labels(j), ["ATTEMPT_OPEN", "START_SEALED", "PREPARED", "RESERVED", "SUBMITTED", "CONFIRMED_SUCCESS",
        "FRAMES_SEALED", "PLAN_COMPUTED", "PREPARED", "PREPARED", "RESERVED", "SUBMITTED", "CONFIRMED_SUCCESS",
        "RESERVED", "SUBMITTED", "CONFIRMED_SUCCESS", "TURN_COMMITTED", "APPLIED", "APPLIED", "APPLIED"]);
    // One dense ordinal sequence shared by the START shock and the swaps, as in the legacy run.
    let ordinals = |j: &Journal| j.records().iter().filter(|r| r.to == Some(State::Reserved))
        .map(|r| r.body["ordinal"].clone()).collect::<Vec<_>>();
    assert_eq!(ordinals(j), [json!("1"), json!("2"), json!("3")]);
    assert_eq!(ordinals(j), ordinals(lj));
    assert_eq!(orch.phase_log().last(), Some(&TurnPhase::Committed));
    let report = verify_journal_dir(j.dir()).unwrap();
    let records = j.records().len();
    assert_eq!(report.records, records);
    drop(orch);
    let reopened = Journal::open_for_tests(tmp.path(), &AttemptHeader::from_identity(
        &config(tmp.path(), ProvenancePolicy::AllowTestDouble, case.sched.clone()).identity).with_first_turn(2)).unwrap();
    assert_eq!(reopened.records().len(), records, "reload accepts the journal the strict verifier accepts");
    drop(reopened);
    let mut again = gated(&tmp, &chain, &case);
    assert_eq!(again.run_turn(&case.real).unwrap().output, legacy.output, "replay of the committed Turn");
    assert_eq!(again.finish().unwrap().shock_logs, 1);
}

#[test]
fn an_unscheduled_turn_starts_without_a_transaction_and_commits_like_legacy() {
    let case = quiet_case();
    let (ltmp, lchain) = (TempDir::new("sg-quiet-legacy"), chain_for(&case.world));
    let legacy = boot(&ltmp, &lchain, &case).run_turn(&case.real).unwrap();
    let (tmp, chain) = (TempDir::new("sg-quiet"), chain_for(&case.world));
    let mut orch = gated(&tmp, &chain, &case);
    let start = orch.settle_start(&case.dry).unwrap();
    assert_eq!((start.turn, start.shock_op, start.shock_tx), (2, None, None));
    assert_eq!(start.post_start, case.world.pools(), "nothing moves at START");
    assert_eq!((chain.tx_count(), chain.calls().sign), (0, 0));
    assert!(chain.all_shock_logs().is_empty());
    let sealed = orch.journal().unwrap().turn_record(RecordKind::StartSealed, 2).unwrap().clone();
    assert!(sealed["shockOpId"].is_null());
    let again = orch.settle_start(&case.dry).unwrap();
    assert_eq!(again.post_start, start.post_start);
    assert_eq!(labels(orch.journal().unwrap()), ["ATTEMPT_OPEN", "START_SEALED"], "idempotent");
    let committed = orch.run_turn(&case.real).unwrap();
    assert_eq!(committed.output, legacy.output);
    assert_eq!(committed.application_id, legacy.application_id);
    assert_eq!(chain.reserves_of(Pool::Raw), lchain.reserves_of(Pool::Raw));
    verify_journal_dir(orch.journal().unwrap().dir()).unwrap();
}

#[test]
fn require_start_gate_refuses_run_turn_without_start_or_with_an_unconfirmed_shock() {
    let case = shock_case();
    let (tmp, chain) = (TempDir::new("sg-gate"), chain_for(&case.world));
    let mut orch = gated(&tmp, &chain, &case);
    let err = orch.run_turn(&case.real).unwrap_err();
    assert!(matches!(err, SettleError::ExecutionAuthorization(ref d) if d.contains("START_SEALED")), "{err:?}");
    assert_eq!(labels(orch.journal().unwrap()), ["ATTEMPT_OPEN"], "nothing journaled");
    assert_eq!(chain.tx_count(), 0);
    drop(orch);

    // START sealed, the shock reserved but not confirmed: still refused, no frame sealed.
    interrupt_start(&tmp, &chain, &case, MarketCheckpoint::AfterReserve);
    let mut orch = gated(&tmp, &chain, &case);
    let err = orch.run_turn(&case.real).unwrap_err();
    assert!(matches!(err, SettleError::ExecutionAuthorization(ref d) if d.contains("not confirmed")), "{err:?}");
    assert!(orch.journal().unwrap().turn_record(RecordKind::FramesSealed, 2).is_none());
    assert_eq!(chain.tx_count(), 0);
    orch.settle_start(&case.dry).unwrap();
    assert_eq!(orch.run_turn(&case.real).unwrap().output, native(&case.real));

    // Without the gate the legacy single-plan path is unchanged (no START_SEALED at all).
    let (tmp, chain) = (TempDir::new("sg-nogate"), chain_for(&case.world));
    let mut orch = boot(&tmp, &chain, &case);
    assert_eq!(orch.run_turn(&case.real).unwrap().output, native(&case.real));
    assert!(orch.journal().unwrap().turn_record(RecordKind::StartSealed, 2).is_none());
}

#[test]
fn a_real_plan_whose_shock_differs_from_the_sealed_start_is_quarantined() {
    let case = shock_case();
    // The journaled START shock is not the shock the real plan derives.
    let (tmp, chain) = (TempDir::new("sg-diff-op"), chain_for(&case.world));
    interrupt_start(&tmp, &chain, &case, MarketCheckpoint::BeforeReserve);
    rewrite_tail(&attempt_dir(&tmp), |rec| {
        assert_eq!(rec["to"], "PREPARED");
        rec["body"]["op"]["expectedNewQty"] = json!("1");
    });
    let mut orch = boot(&tmp, &chain, &case);
    let err = orch.run_turn(&case.real).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::PlanDigestMismatch, .. }), "{err:?}");
    assert_eq!(chain.tx_count(), 0);
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);

    // The real request does not continue the state START was sealed on.
    let (tmp, chain) = (TempDir::new("sg-diff-prev"), chain_for(&case.world));
    let mut orch = boot(&tmp, &chain, &case);
    orch.settle_start(&case.dry).unwrap();
    let other = world(9_000_000).request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some(("drain", 10)));
    let err = orch.run_turn(&other).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::PlanDigestMismatch, .. }), "{err:?}");
    assert_eq!(chain.tx_count(), 1, "only the START shock");

    // A different dry input for a sealed START.
    let (tmp, chain) = (TempDir::new("sg-diff-dry"), chain_for(&case.world));
    interrupt_start(&tmp, &chain, &case, MarketCheckpoint::BeforeReserve);
    let mut dry = case.dry.clone();
    dry["agentInputPayloadBytes"][0] = json!("999");
    let mut orch = boot(&tmp, &chain, &case);
    let err = orch.settle_start(&dry).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::PlanDigestMismatch, .. }), "{err:?}");
    assert_eq!(chain.tx_count(), 0);

    // A dry request carrying an Agent action is not a dry request.
    let (tmp, chain) = (TempDir::new("sg-not-dry"), chain_for(&case.world));
    let err = boot(&tmp, &chain, &case).settle_start(&case.real).unwrap_err();
    assert!(matches!(err, SettleError::ExecutionAuthorization(_)), "{err:?}");
    assert_eq!(chain.tx_count(), 0);
}

#[test]
fn settle_start_reconciles_the_chain_before_and_after_the_shock() {
    use market_settlement::testchain::ShockTamper;
    let case = shock_case();
    // Pre-START divergence: refused before anything is sealed or signed.
    let drifted = case.world.clone().with_pool(Pool::Part, Reserves { qty: 1_499, mgc: 43_200_000 });
    let (tmp, chain) = (TempDir::new("sg-pre"), chain_for(&drifted));
    let mut orch = boot(&tmp, &chain, &case);
    let err = orch.settle_start(&case.dry).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ReserveDivergence, .. }), "{err:?}");
    assert_eq!(chain.tx_count(), 0);
    assert!(orch.journal().unwrap().turn_record(RecordKind::StartSealed, 2).is_none());

    // The shock's log must be on chain (G1) before START is settled.
    let (tmp, chain) = (TempDir::new("sg-g1"), chain_for(&case.world));
    chain.tamper_shock_logs(ShockTamper::Hide);
    let mut orch = boot(&tmp, &chain, &case);
    let err = orch.settle_start(&case.dry).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. }), "{err:?}");
    assert!(orch.journal().unwrap().turn_record(RecordKind::FramesSealed, 2).is_none());

    // Post-START divergence of a sealed START (an execution outside the journal moved PART).
    let quiet = quiet_case();
    let (tmp, chain) = (TempDir::new("sg-post"), chain_for(&quiet.world));
    let mut orch = boot(&tmp, &chain, &quiet);
    orch.settle_start(&quiet.dry).unwrap();
    let req = quiet.world.request(&[vec![swap("PART", "sell", 7, 0)]], None);
    let identity = config(tmp.path(), ProvenancePolicy::AllowTestDouble, quiet.sched.clone()).identity;
    let raw = quiet.world.pools()[0];
    let stray = derive_operations_from(&TurnPlan::new(2, native(&req)).unwrap(), None, &identity, 0, raw.mgc).unwrap().remove(0);
    chain.inject_executed(&stray, None);
    let err = orch.settle_start(&quiet.dry).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ReserveDivergence, .. }), "{err:?}");
}

#[test]
fn a_crash_at_every_start_boundary_recovers_with_exactly_one_shock() {
    use MarketCheckpoint::*;
    let case = shock_case();
    for point in [BeforeReserve, AfterReserve, BeforeJournalSubmitted, BeforeBroadcast, AfterBroadcast, AfterMined] {
        let (tmp, chain) = (TempDir::new("sg-crash"), chain_for(&case.world));
        interrupt_start(&tmp, &chain, &case, point);
        let mut orch = gated(&tmp, &chain, &case);
        let start = orch.settle_start(&case.dry).unwrap_or_else(|e| panic!("{point:?}: {e:?}"));
        let shock = start.shock_op.unwrap();
        assert_eq!(chain.execution_count(&shock), 1, "{point:?}");
        assert_eq!(chain.accepted_tx_hashes().len(), 1, "{point:?}");
        let records = orch.journal().unwrap().records().len();
        drop(orch);
        // A crash after START_SEALED and the confirmation, before FRAMES_SEALED: settle_start again,
        // then run_turn with the same Agent inputs.
        let mut orch = gated(&tmp, &chain, &case);
        assert_eq!(orch.settle_start(&case.dry).unwrap().post_start, start.post_start);
        assert_eq!(orch.journal().unwrap().records().len(), records, "{point:?}: nothing appended");
        let committed = orch.run_turn(&case.real).unwrap();
        assert_eq!(committed.output.to_string(), native(&case.real).to_string(), "{point:?}");
        assert_eq!(chain.execution_count(&shock), 1, "{point:?}");
        assert_eq!(chain.all_shock_logs().len(), 1, "{point:?}");
        let history = &orch.journal().unwrap().op_view(&shock).unwrap().history;
        assert_eq!(history.iter().filter(|s| **s == State::ConfirmedSuccess).count(), 1, "{point:?}");
        assert_eq!(*history.last().unwrap(), State::Applied);
        verify_journal_dir(orch.journal().unwrap().dir()).unwrap();
    }
}

#[test]
fn a_crash_between_start_sealed_and_the_shock_prepared_record_recovers() {
    let case = shock_case();
    let (tmp, chain) = (TempDir::new("sg-torn"), chain_for(&case.world));
    interrupt_start(&tmp, &chain, &case, MarketCheckpoint::BeforeReserve);
    // The PREPARED record never became durable.
    std::fs::remove_file(rec_paths(&attempt_dir(&tmp)).pop().unwrap()).unwrap();
    let mut orch = gated(&tmp, &chain, &case);
    assert_eq!(labels(orch.journal().unwrap()), ["ATTEMPT_OPEN", "START_SEALED"]);
    let start = orch.settle_start(&case.dry).unwrap();
    assert_eq!(chain.execution_count(&start.shock_op.unwrap()), 1);
    assert_eq!(orch.run_turn(&case.real).unwrap().output, native(&case.real));
}

#[test]
fn a_second_turn_with_start_continues_the_ledger_and_the_shared_ordinals() {
    let case = quiet_case();
    let (tmp, chain) = (TempDir::new("sg-two"), chain_for(&case.world));
    let sched = schedule(&[(3, true, 10)]);
    let cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone());
    let mut orch = Orchestrator::new_for_tests(cfg, chain.clone()).unwrap();
    orch.require_start_gate();
    let mut w = case.world.clone();
    orch.settle_start(&w.request(&[], None)).unwrap();
    let one = orch.run_turn(&case.real).unwrap();
    w.commit(&one.output);
    // Turn 3 cannot START before Turn 2 is committed (already is), and Turn 4 cannot START now.
    let mut skip = w.clone();
    skip.commit(&native(&w.request(&[], Some(("inject", 10)))));
    assert!(matches!(orch.settle_start(&skip.request(&[], None)), Err(SettleError::Continuity { .. })));
    let start = orch.settle_start(&w.request(&[], Some(("inject", 10)))).unwrap();
    let real = w.request(&[vec![swap("RAW", "sell", 5, 0)]], Some(("inject", 10)));
    let two = orch.run_turn(&real).unwrap();
    assert_eq!(two.output, native(&real));
    assert_eq!(two.op_ids[0], start.shock_op.unwrap());
    let ordinals: Vec<_> = orch.journal().unwrap().records().iter().filter(|r| r.to == Some(State::Reserved))
        .map(|r| r.body["ordinal"].as_str().unwrap().to_string()).collect();
    assert_eq!(ordinals, ["1", "2", "3"]);
    assert_eq!(orch.finish().unwrap().shock_logs, 1);
}

#[test]
fn finish_refuses_an_open_start() {
    let case = quiet_case();
    let (tmp, chain) = (TempDir::new("sg-finish"), chain_for(&case.world));
    let mut orch = gated(&tmp, &chain, &case);
    let mut w = case.world.clone();
    orch.settle_start(&case.dry).unwrap();
    let one = orch.run_turn(&case.real).unwrap();
    w.commit(&one.output);
    orch.settle_start(&w.request(&[], None)).unwrap();
    assert!(matches!(orch.finish(), Err(SettleError::Unfinished { turn: 3, .. })));
    assert!(!orch.journal().unwrap().is_closed());
}

// ---- journal rules (synthetic records) -------------------------------------------------------------

fn header() -> AttemptHeader {
    AttemptHeader::from_identity(&identity(2)).with_first_turn(2)
}

fn op(n: u8) -> OperationId {
    OperationId([n; 32])
}

const SWAP: u8 = 1;
const SHOCK: u8 = 2;

fn body(state: State, id: &OperationId, op_type: u8) -> Value {
    let mut map = serde_json::Map::new();
    for field in required_fields(state) {
        map.insert((*field).into(), json!("x"));
    }
    if state == State::Prepared {
        map.insert("op".into(), json!({"opId": id.hex(), "opType": op_type, "turn": 2, "pool": "RAW"}));
        map.insert("planOpIndex".into(), json!(0));
    }
    Value::Object(map)
}

fn walk(j: &mut Journal, id: &OperationId, op_type: u8, states: &[State]) {
    for s in states {
        j.transition(id, *s, body(*s, id, op_type)).unwrap_or_else(|e| panic!("{s:?}: {e:?}"));
    }
}

fn start_body(shock: Option<&OperationId>) -> Value {
    json!({"dryInputSha256": "x", "prevStateDigest": "x", "startDigest": "x", "chainViewId": "x",
        "shockOpId": shock.map(OperationId::hex)})
}

fn seal(j: &mut Journal, turn: u32) {
    j.append_turn(RecordKind::FramesSealed, Some(turn), json!({"inputSha256": "x", "frames": []})).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(turn), json!({"planDigest": "x"})).unwrap();
}

fn commit(j: &mut Journal, turn: u32) -> Value {
    let bytes = format!("checkpoint {turn}");
    let app = format!("{turn:064x}");
    std::fs::create_dir_all(j.dir().join("turn")).unwrap();
    std::fs::write(j.dir().join("turn").join(format!("{turn:06}-{app}.checkpoint")), &bytes).unwrap();
    let body = json!({"applicationId": format!("0x{app}"), "stateDigest": "x", "planDigest": "x",
        "checkpointSha256": hex32(&sha256(&[bytes.as_bytes()]))});
    j.append_turn(RecordKind::TurnCommitted, Some(turn), body.clone()).unwrap();
    body
}

fn applied(committed: &Value) -> Value {
    json!({"applicationId": committed["applicationId"], "turnCheckpointDigest": committed["checkpointSha256"],
        "nextStateDigest": "x"})
}

const SETTLE: [State; 3] = [State::Reserved, State::Submitted, State::ConfirmedSuccess];

/// Reload and the strict verifier must refuse the same fabricated record with the same error.
fn both_refuse(tmp: &TempDir) -> JournalError {
    let reload = Journal::open_for_tests(tmp.path(), &header()).err().expect("reload refuses");
    let verify = verify_journal_dir(&tmp.path().join(hex::encode(header().attempt_id))).err().expect("verifier refuses");
    assert_eq!(reload, verify, "reload and the strict verifier agree");
    reload
}

#[test]
fn journal_accepts_start_then_the_shock_then_frames_plan_swaps_and_commit() {
    let tmp = TempDir::new("sgj-accept");
    let (s, a) = (op(0x51), op(0x52));
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::StartSealed, Some(2), start_body(Some(&s))).unwrap();
    walk(&mut j, &s, SHOCK, &[State::Prepared]);
    walk(&mut j, &s, SHOCK, &SETTLE);
    seal(&mut j, 2);
    walk(&mut j, &a, SWAP, &[State::Prepared]);
    walk(&mut j, &a, SWAP, &SETTLE);
    let committed = commit(&mut j, 2);
    j.transition(&s, State::Applied, applied(&committed)).unwrap();
    j.transition(&a, State::Applied, applied(&committed)).unwrap();
    // An unscheduled Turn: START names no operation.
    j.append_turn(RecordKind::StartSealed, Some(3), start_body(None)).unwrap();
    let records = j.records().len();
    assert_eq!(j.ops_of_turn(2), [s, a]);
    drop(j);
    let report = verify_journal_dir(&tmp.path().join(hex::encode(header().attempt_id))).unwrap();
    assert_eq!((report.records, report.operations), (records, 2));
    assert_eq!(Journal::open_for_tests(tmp.path(), &header()).unwrap().records().len(), records);
}

#[test]
fn journal_refuses_start_after_frames_twice_after_commit_or_after_a_fence() {
    // After FRAMES_SEALED.
    let tmp = TempDir::new("sgj-after-frames");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    seal(&mut j, 2);
    let err = j.append_turn(RecordKind::StartSealed, Some(2), start_body(None)).unwrap_err();
    assert!(matches!(err, JournalError::StartOrder { turn: 2, .. }), "{err:?}");
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "START_SEALED", Some(2), None, None, start_body(None));
    assert!(matches!(both_refuse(&tmp), JournalError::StartOrder { turn: 2, .. }));

    // Twice.
    let tmp = TempDir::new("sgj-dup");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::StartSealed, Some(2), start_body(None)).unwrap();
    let err = j.append_turn(RecordKind::StartSealed, Some(2), start_body(None)).unwrap_err();
    assert_eq!(err, JournalError::DuplicateTurnRecord { kind: "START_SEALED", turn: 2 });
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "START_SEALED", Some(2), None, None, start_body(None));
    assert_eq!(both_refuse(&tmp), JournalError::DuplicateTurnRecord { kind: "START_SEALED", turn: 2 });

    // After TURN_COMMITTED.
    let tmp = TempDir::new("sgj-after-commit");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    seal(&mut j, 2);
    commit(&mut j, 2);
    let err = j.append_turn(RecordKind::StartSealed, Some(2), start_body(None)).unwrap_err();
    assert!(matches!(err, JournalError::StartOrder { turn: 2, .. }), "{err:?}");
    // Nor a later Turn out of order.
    let err = j.append_turn(RecordKind::StartSealed, Some(4), start_body(None)).unwrap_err();
    assert_eq!(err, JournalError::TurnOutOfOrder { turn: 4, last: 2 });
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "START_SEALED", Some(2), None, None, start_body(None));
    assert!(matches!(both_refuse(&tmp), JournalError::StartOrder { turn: 2, .. }));

    // After a fence (an operation QUARANTINED, or a non-FINISHED ATTEMPT_CLOSED).
    let tmp = TempDir::new("sgj-fence");
    let s = op(0x61);
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::StartSealed, Some(2), start_body(Some(&s))).unwrap();
    walk(&mut j, &s, SHOCK, &[State::Prepared]);
    j.transition(&s, State::Quarantined, json!({"reasonCode": "SHOCK_GATE_FAILED", "evidence": "x"})).unwrap();
    assert!(j.is_fenced());
    assert_eq!(j.append_turn(RecordKind::StartSealed, Some(3), start_body(None)).unwrap_err(), JournalError::Quarantined);
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "START_SEALED", Some(3), None, None, start_body(None));
    assert_eq!(both_refuse(&tmp), JournalError::Quarantined);

    let tmp = TempDir::new("sgj-closed");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::AttemptClosed, None, json!({"reasonCode": "RETRY_EXHAUSTED", "evidence": "x"})).unwrap();
    assert!(j.append_turn(RecordKind::StartSealed, Some(2), start_body(None)).is_err());
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "START_SEALED", Some(2), None, None, start_body(None));
    assert_eq!(both_refuse(&tmp), JournalError::AttemptClosed);
}

#[test]
fn journal_refuses_a_swap_under_start_only_and_a_shock_that_is_not_the_named_first_operation() {
    // A swap needs FRAMES_SEALED and PLAN_COMPUTED, START or not.
    let tmp = TempDir::new("sgj-swap");
    let (s, a) = (op(0x71), op(0x72));
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::StartSealed, Some(2), start_body(Some(&s))).unwrap();
    walk(&mut j, &s, SHOCK, &[State::Prepared]);
    walk(&mut j, &s, SHOCK, &SETTLE);
    let err = j.transition(&a, State::Prepared, body(State::Prepared, &a, SWAP)).unwrap_err();
    assert_eq!(err, JournalError::MissingTurnRecord { kind: "FRAMES_SEALED", turn: 2 });
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "OP_TRANSITION", None, Some(&a), Some("PREPARED"), body(State::Prepared, &a, SWAP));
    assert_eq!(both_refuse(&tmp), JournalError::MissingTurnRecord { kind: "FRAMES_SEALED", turn: 2 });

    // The named shock must be the Turn's first operation: a swap first is refused...
    let tmp = TempDir::new("sgj-first");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::StartSealed, Some(2), start_body(Some(&s))).unwrap();
    let err = j.transition(&a, State::Prepared, body(State::Prepared, &a, SWAP)).unwrap_err();
    assert!(matches!(err, JournalError::IllegalTransition { .. }), "{err:?}");
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "OP_TRANSITION", None, Some(&a), Some("PREPARED"), body(State::Prepared, &a, SWAP));
    assert!(matches!(both_refuse(&tmp), JournalError::IllegalTransition { .. }));

    // ...as is another shock than the named one...
    let tmp = TempDir::new("sgj-late");
    let other = op(0x73);
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::StartSealed, Some(2), start_body(Some(&s))).unwrap();
    let err = j.transition(&other, State::Prepared, body(State::Prepared, &other, SHOCK)).unwrap_err();
    assert!(matches!(err, JournalError::IllegalTransition { .. }), "another shock is not the named one: {err:?}");
    // ...and a second shock after the named one, frames and plan sealed.
    walk(&mut j, &s, SHOCK, &[State::Prepared]);
    walk(&mut j, &s, SHOCK, &SETTLE);
    seal(&mut j, 2);
    let err = j.transition(&other, State::Prepared, body(State::Prepared, &other, SHOCK)).unwrap_err();
    assert!(matches!(err, JournalError::IllegalTransition { .. }), "a second shock: {err:?}");
    walk(&mut j, &a, SWAP, &[State::Prepared]);
    drop(j);

    // ...and a shock under START that names no operation.
    let tmp = TempDir::new("sgj-unnamed");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::StartSealed, Some(2), start_body(None)).unwrap();
    let err = j.transition(&s, State::Prepared, body(State::Prepared, &s, SHOCK)).unwrap_err();
    assert_eq!(err, JournalError::MissingTurnRecord { kind: "FRAMES_SEALED", turn: 2 });
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "OP_TRANSITION", None, Some(&s), Some("PREPARED"), body(State::Prepared, &s, SHOCK));
    assert_eq!(both_refuse(&tmp), JournalError::MissingTurnRecord { kind: "FRAMES_SEALED", turn: 2 });

    // START_SEALED carries a Turn and no operation envelope.
    let tmp = TempDir::new("sgj-envelope");
    let j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    let dir = j.dir().to_path_buf();
    drop(j);
    forge(&dir, "START_SEALED", Some(2), Some(&s), None, start_body(None));
    assert!(matches!(both_refuse(&tmp), JournalError::Corrupt(_)));
    let tmp = TempDir::new("sgj-noturn");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    assert_eq!(j.append_turn(RecordKind::StartSealed, None, start_body(None)).unwrap_err(),
        JournalError::MissingField { kind: "START_SEALED", field: "turn" });
    let mut missing = start_body(None);
    missing.as_object_mut().unwrap().remove("shockOpId");
    assert_eq!(j.append_turn(RecordKind::StartSealed, Some(2), missing).unwrap_err(),
        JournalError::MissingField { kind: "START_SEALED", field: "shockOpId" });
}

#[test]
fn journal_refuses_frames_before_the_named_start_shock_is_confirmed() {
    let frames = json!({"inputSha256": "x", "frames": []});
    for (tag, states) in [("sgj-frames-none", &[][..]), ("sgj-frames-prepared", &[State::Prepared][..]),
        ("sgj-frames-submitted", &[State::Prepared, State::Reserved, State::Submitted][..])]
    {
        let tmp = TempDir::new(tag);
        let s = op(0x81);
        let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
        j.append_turn(RecordKind::StartSealed, Some(2), start_body(Some(&s))).unwrap();
        walk(&mut j, &s, SHOCK, states);
        let err = j.append_turn(RecordKind::FramesSealed, Some(2), frames.clone()).unwrap_err();
        assert!(matches!(err, JournalError::StartOrder { turn: 2, .. }), "{tag}: {err:?}");
        let dir = j.dir().to_path_buf();
        drop(j);
        forge(&dir, "FRAMES_SEALED", Some(2), None, None, frames.clone());
        assert!(matches!(both_refuse(&tmp), JournalError::StartOrder { turn: 2, .. }), "{tag}");
    }
    // A START without a shock does not hold frames back, and a legacy Turn has no START at all.
    let tmp = TempDir::new("sgj-frames-quiet");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    j.append_turn(RecordKind::StartSealed, Some(2), start_body(None)).unwrap();
    seal(&mut j, 2);
}

#[test]
fn a_real_plan_whose_start_phase_differs_from_start_sealed_is_quarantined() {
    // Same prior state and no shock, but the real request's Scenario context changes the START events
    // (the NPC demand allocation): the observations the Agents saw are not the ones START sealed.
    let case = quiet_case();
    let (tmp, chain) = (TempDir::new("sg-start-digest"), chain_for(&case.world));
    let mut orch = gated(&tmp, &chain, &case);
    orch.settle_start(&case.dry).unwrap();
    let mut real = case.real.clone();
    let allocations = real["scenarioContext"]["allocations"].as_array_mut().unwrap();
    let (from, to) = (allocations.iter().position(|a| a["assignedQty"] != "0").unwrap(),
        allocations.iter().position(|a| a["assignedQty"] == "0").unwrap());
    let moved = allocations[from]["assignedQty"].clone();
    allocations[from]["assignedQty"] = json!("0");
    allocations[to]["assignedQty"] = moved;
    assert_ne!(native(&real)["events"], native(&case.real)["events"], "the fixture changes the START events");
    let err = orch.run_turn(&real).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::PlanDigestMismatch, .. }), "{err:?}");
    assert!(orch.journal().unwrap().turn_record(RecordKind::FramesSealed, 2).is_none());
    assert_eq!(chain.tx_count(), 0);
}

#[test]
fn settle_start_refuses_native_mode_a_sealed_turn_and_the_turn_after_an_open_start() {
    let case = shock_case();
    let (tmp, chain) = (TempDir::new("sg-native"), chain_for(&case.world));
    let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, case.sched.clone());
    cfg.mode = MarketMode::NativeReference;
    let mut native_orch = Orchestrator::new_for_tests(cfg, chain.clone()).unwrap();
    assert!(matches!(native_orch.settle_start(&case.dry), Err(SettleError::ExecutionAuthorization(_))));

    // Legacy single-plan Turn already sealed and committed: its START can no longer be settled.
    let (tmp, chain) = (TempDir::new("sg-closed"), chain_for(&case.world));
    let mut orch = boot(&tmp, &chain, &case);
    orch.run_turn(&case.real).unwrap();
    let records = orch.journal().unwrap().records().len();
    assert!(matches!(orch.settle_start(&case.dry), Err(SettleError::Continuity { turn: 2, .. })));
    assert_eq!(orch.journal().unwrap().records().len(), records, "nothing journaled");
    assert_eq!(chain.tx_count(), 3);
}

#[test]
fn journal_refuses_finished_with_an_open_start() {
    let tmp = TempDir::new("sgj-finished");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    seal(&mut j, 2);
    commit(&mut j, 2);
    j.append_turn(RecordKind::StartSealed, Some(3), start_body(None)).unwrap();
    let err = j.append_turn(RecordKind::AttemptClosed, None, json!({"reasonCode": "FINISHED"})).unwrap_err();
    assert_eq!(err, JournalError::MissingTurnRecord { kind: "TURN_COMMITTED", turn: 3 });
}
