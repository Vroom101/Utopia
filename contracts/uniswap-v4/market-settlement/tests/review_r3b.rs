//! Re-review of the Review R3 fixes (findings N-1 to N-4). Each test asserts the CORRECT behavior, except
//! the one named `n4_residual_*`, which characterizes a documented limitation. TEST DOUBLE chain; nothing
//! here is Uniswap execution.
mod common;
use common::*;
use market_settlement::canon::{canon, hex32, sha256};
use market_settlement::core::*;
use market_settlement::fixtures::swap;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::TestChain;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn boot(tmp: &TempDir, port: TestChain, sched: &ShockSchedule) -> Orchestrator<TestChain> {
    Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), port).unwrap()
}

fn attempt_dir(tmp: &TempDir) -> PathBuf {
    tmp.path().join(hex::encode(identity(6).attempt_id))
}

fn header() -> AttemptHeader {
    AttemptHeader::from_identity(&identity(6))
}

/// Append a hash-chained record directly on disk, bypassing the journal's checks (a forged or foreign record).
fn forge(dir: &Path, last: &Record, kind: RecordKind, op: Option<&OperationId>, turn: Option<u32>, from: Option<State>,
    to: Option<State>, body: Value) -> Record {
    let mut rec = Record {
        v: VERSION.into(), seq: last.seq + 1, prev_hash: last.record_hash.clone(), record_hash: String::new(), kind,
        attempt_id: last.attempt_id.clone(), op_id: op.map(OperationId::hex), turn, from, to,
        wall_time_utc: "2026-12-04T00:00:00Z".into(), body,
    };
    rec.record_hash = rec.compute_hash();
    std::fs::write(dir.join(format!("{:010}.rec", rec.seq)), canon(&rec.to_json())).unwrap();
    rec
}

fn prepared_body(id: &OperationId, turn: u32) -> Value {
    let d = hex32(&[1; 32]);
    json!({"op": {"opId": id.hex(), "turn": turn, "pool": "RAW"}, "planDigest": d, "planOpIndex": 0,
        "prevStateDigest": d, "nextStateDigest": d})
}

/// Turn 2 sealed, planned and committed (no operation), with its checkpoint publication on disk.
fn committed_turn_2(j: &mut Journal) {
    let d = hex32(&[1; 32]);
    let app = [2u8; 32];
    let turn_dir = j.dir().join("turn");
    std::fs::create_dir_all(&turn_dir).unwrap();
    std::fs::write(turn_dir.join(format!("{:06}-{}.checkpoint", 2, hex::encode(app))), b"checkpoint").unwrap();
    j.append_turn(RecordKind::FramesSealed, Some(2), json!({"inputSha256": d, "frames": []})).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), json!({"planDigest": d})).unwrap();
    j.append_turn(RecordKind::TurnCommitted, Some(2), json!({"applicationId": hex32(&app), "stateDigest": d,
        "planDigest": d, "checkpointSha256": hex32(&sha256(&[b"checkpoint"]))})).unwrap();
}

// ---- N-1: a fence marker next to a FINISHED close is never read as a completed attempt ---------------

#[test]
fn n1_a_fence_marker_next_to_a_finished_close_is_refused_and_reported_fenced() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3b-n1"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &sched);
    orch.run_turn(&req).unwrap();
    orch.finish().unwrap();
    assert_eq!(orch.attempt_status(), AttemptStatus::Completed);
    verify_journal_dir(&attempt_dir(&tmp)).unwrap();
    // A marker without any fencing record: a fence whose record was lost, or an inconsistent directory.
    std::fs::write(attempt_dir(&tmp).join(FENCE_MARKER),
        canon(&json!({"reasonCode": "RECEIPT_DIVERGENCE", "evidence": "x"}))).unwrap();
    assert!(matches!(verify_journal_dir(&attempt_dir(&tmp)), Err(JournalError::Corrupt(_))),
        "the strict verifier refuses a marker that no fencing record explains");
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced, "the open handle must also see the fence marker");
    drop(orch);
    let mut orch = Orchestrator::resume(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), chain.clone()).unwrap();
    let records = orch.journal().unwrap().records().len();
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced, "never Completed while an unexplained fence marker exists");
    assert!(orch.run_turn(&req).is_err(), "a fenced attempt runs nothing");
    assert_eq!(orch.journal().unwrap().records().len(), records, "nothing written");
    assert_eq!(orch.spendable_backing(), 0);
    assert_eq!(orch.fund_replacement([0x99; 32]), Err(FundingError::SourceFenced));
}

#[test]
fn n1_reload_refuses_a_marker_that_would_restore_a_finished_close() {
    let tmp = TempDir::new("r3b-n1-invalid");
    let j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    let dir = j.dir().to_path_buf();
    drop(j);
    std::fs::write(dir.join(FENCE_MARKER), canon(&json!({"reasonCode": "FINISHED", "evidence": "x"}))).unwrap();
    assert!(matches!(verify_journal_dir(&dir), Err(JournalError::Corrupt(_))));
    assert!(matches!(Journal::open_existing(tmp.path(), &header()), Err(JournalError::Corrupt(_))));
    assert!(!dir.join("0000000001.rec").exists(), "reload must not publish a FINISHED close");
}

#[test]
fn n1_finish_refuses_when_a_fence_marker_appears_before_close() {
    let w = world(10_000_000);
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3b-n1-before-close"), chain_for(&w));
    let mut orch = boot(&tmp, chain, &sched);
    orch.run_turn(&w.request(&[vec![]], None)).unwrap();
    let records = orch.journal().unwrap().records().len();
    std::fs::write(attempt_dir(&tmp).join(FENCE_MARKER),
        canon(&json!({"reasonCode": "RECEIPT_DIVERGENCE", "evidence": "x"}))).unwrap();
    assert!(orch.finish().is_err());
    assert_eq!(orch.journal().unwrap().records().len(), records, "finish must not write a close");
}

// ---- N-2: no new operation in a committed Turn, and none before the Turn is sealed and planned -------

#[test]
fn n2_the_journal_refuses_prepared_for_an_already_committed_turn() {
    let tmp = TempDir::new("r3b-n2-api");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    committed_turn_2(&mut j);
    let before = j.records().len();
    let id = OperationId([0x5c; 32]);
    let prepared = j.transition(&id, State::Prepared, prepared_body(&id, 2));
    assert!(prepared.is_err(), "PREPARED into committed Turn 2: {prepared:?}");
    assert_eq!(j.records().len(), before, "a refused record writes nothing");
    assert!(j.op_view(&id).is_none());
    verify_journal_dir(j.dir()).unwrap();
}

#[test]
fn n2_prepared_needs_the_turns_sealed_frames_and_plan() {
    let tmp = TempDir::new("r3b-n2-seal");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    let d = hex32(&[1; 32]);
    let id = OperationId([0x5d; 32]);
    assert!(matches!(j.transition(&id, State::Prepared, prepared_body(&id, 2)),
        Err(JournalError::MissingTurnRecord { kind: "FRAMES_SEALED", turn: 2 })));
    j.append_turn(RecordKind::FramesSealed, Some(2), json!({"inputSha256": d, "frames": []})).unwrap();
    assert!(matches!(j.transition(&id, State::Prepared, prepared_body(&id, 2)),
        Err(JournalError::MissingTurnRecord { kind: "PLAN_COMPUTED", turn: 2 })));
    j.append_turn(RecordKind::PlanComputed, Some(2), json!({"planDigest": d})).unwrap();
    j.transition(&id, State::Prepared, prepared_body(&id, 2)).unwrap();
}

#[test]
fn n2_the_verifier_and_reload_refuse_a_forged_operation_in_a_committed_turn() {
    let tmp = TempDir::new("r3b-n2-forged");
    let (dir, last) = {
        let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
        committed_turn_2(&mut j);
        (j.dir().to_path_buf(), j.records().last().unwrap().clone())
    };
    verify_journal_dir(&dir).unwrap();
    let id = OperationId([0x5c; 32]);
    let prepared = forge(&dir, &last, RecordKind::OpTransition, Some(&id), None, None, Some(State::Prepared), prepared_body(&id, 2));
    forge(&dir, &prepared, RecordKind::OpTransition, Some(&id), None, Some(State::Prepared), Some(State::Reserved),
        json!({"reservedAsset": "GC", "reservedAmount": "1", "expectedReserveRevision": null, "fundingRef": null,
            "authorizationRef": null}));
    assert!(verify_journal_dir(&dir).is_err(), "the independent verifier must refuse");
    assert!(Journal::open_for_tests(tmp.path(), &header()).is_err(), "reload must fail closed");
}

#[test]
fn n2_an_out_of_range_operation_turn_cannot_alias_a_sealed_and_planned_turn() {
    let tmp = TempDir::new("r3b-n2-turn-range");
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    let d = hex32(&[1; 32]);
    j.append_turn(RecordKind::FramesSealed, Some(2), json!({"inputSha256": d, "frames": []})).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), json!({"planDigest": d})).unwrap();
    let id = OperationId([0x5e; 32]);
    let mut body = prepared_body(&id, 2);
    body["op"]["turn"] = json!(u64::from(u32::MAX) + 3);
    let dir = j.dir().to_path_buf();
    let last = j.records().last().unwrap().clone();
    let rejected = j.transition(&id, State::Prepared, body.clone());
    assert!(rejected.is_err(), "out-of-range PREPARED Turn was accepted: {rejected:?}");
    assert_eq!(j.records().last().unwrap().seq, last.seq);
    drop(j);
    forge(&dir, &last, RecordKind::OpTransition, Some(&id), None, None, Some(State::Prepared), body);
    assert!(verify_journal_dir(&dir).is_err());
    assert!(Journal::open_existing(tmp.path(), &header()).is_err());
}

// ---- N-3: finish checks the publication of EVERY committed Turn, not only the last one ---------------

#[test]
fn n3_finish_refuses_while_an_earlier_committed_turn_lacks_its_checkpoint() {
    let mut w = world(10_000_000);
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3b-n3"), chain_for(&w));
    let mut orch = boot(&tmp, chain.clone(), &sched);
    w.commit(&orch.run_turn(&w.request(&[vec![]], None)).unwrap().output);
    w.commit(&orch.run_turn(&w.request(&[vec![]], None)).unwrap().output);
    drop(orch);
    // Turn 2's publication is lost; Turn 3 (the last committed Turn) keeps its own.
    for entry in std::fs::read_dir(attempt_dir(&tmp).join("turn")).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap().to_string_lossy().starts_with("000002-") {
            std::fs::remove_file(path).unwrap();
        }
    }
    assert_eq!(checkpoint_files(tmp.path(), 3), 1);
    let mut orch = boot(&tmp, chain.clone(), &sched);
    let records = orch.journal().unwrap().records().len();
    let finished = orch.finish();
    assert!(matches!(finished, Err(SettleError::Unfinished { turn: 2, .. })), "{finished:?}");
    assert_eq!(orch.journal().unwrap().records().len(), records, "nothing written");
    assert_eq!(orch.attempt_status(), AttemptStatus::Active);
}

// ---- N-4: the attempt's first Turn is bound into ATTEMPT_OPEN ---------------------------------------

#[test]
fn n4_attempt_open_binds_the_first_turn_and_resume_refuses_another_one() {
    let mut w = world(10_000_000);
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3b-n4-bind"), chain_for(&w));
    let cfg = |first_turn| Config { first_turn, ..config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()) };
    let mut orch = Orchestrator::create(cfg(2), chain.clone()).unwrap();
    assert_eq!(orch.journal().unwrap().records()[0].body["firstTurn"], json!("2"));
    assert_eq!(orch.journal().unwrap().first_turn(), Some(2));
    w.commit(&orch.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None)).unwrap().output);
    drop(orch);
    // A host restarted with another first Turn cannot reuse the journal.
    let moved = Orchestrator::resume(cfg(3), chain.clone());
    assert!(matches!(moved, Err(SettleError::FirstTurnMismatch { configured: 3, binding: 2 })), "{:?}", moved.err());
    let mut orch = Orchestrator::resume(cfg(2), chain.clone()).unwrap();
    w.commit(&orch.run_turn(&w.request(&[vec![]], None)).unwrap().output);
    orch.finish().unwrap();
    verify_journal_dir(&attempt_dir(&tmp)).unwrap();
}

#[test]
fn n4_the_first_committed_turn_must_be_the_declared_first_turn() {
    let tmp = TempDir::new("r3b-n4-first");
    let declared = header().with_first_turn(3);
    let d = hex32(&[1; 32]);
    let frames = json!({"inputSha256": d, "frames": []});
    let commit = json!({"applicationId": d, "stateDigest": d, "planDigest": d});
    let (dir, last) = {
        let mut j = Journal::open_for_tests(tmp.path(), &declared).unwrap();
        let before = j.records().len();
        let refused = j.append_turn(RecordKind::FramesSealed, Some(2), frames.clone()).map(|r| r.seq);
        assert_eq!(refused, Err(JournalError::FirstTurnMismatch { turn: 2, first: 3 }));
        assert_eq!(j.records().len(), before, "a refused record writes nothing");
        (j.dir().to_path_buf(), j.records().last().unwrap().clone())
    };
    // Forge the whole Turn on disk: verifier and reload refuse it at FRAMES_SEALED.
    let last = forge(&dir, &last, RecordKind::FramesSealed, None, Some(2), None, None, frames);
    let last = forge(&dir, &last, RecordKind::PlanComputed, None, Some(2), None, None, json!({"planDigest": d}));
    forge(&dir, &last, RecordKind::TurnCommitted, None, Some(2), None, None, commit);
    assert!(matches!(verify_journal_dir(&dir), Err(JournalError::FirstTurnMismatch { turn: 2, first: 3 })));
    assert!(matches!(Journal::open_existing(tmp.path(), &declared), Err(JournalError::FirstTurnMismatch { turn: 2, first: 3 })));
}

/// Loss of the directory does not let the host move the first Turn declared by the binding.
#[test]
fn n4_a_lost_journal_cannot_be_recreated_with_a_moved_first_turn() {
    let mut w = world(10_000_000);
    let sched = schedule(&[]);
    let (tmp, chain) = (TempDir::new("r3b-n4-residual"), chain_for(&w));
    let cfg = |first_turn| Config { first_turn, ..config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()) };
    let mut orch = Orchestrator::create(cfg(2), chain.clone()).unwrap();
    w.commit(&orch.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None)).unwrap().output);
    w.commit(&orch.run_turn(&w.request(&[vec![]], None)).unwrap().output);
    drop(orch);
    std::fs::remove_dir_all(attempt_dir(&tmp)).unwrap();
    assert!(matches!(Orchestrator::resume(cfg(2), chain.clone()), Err(SettleError::Journal(JournalError::Missing))));
    assert!(matches!(Orchestrator::create(cfg(4), chain.clone()),
        Err(SettleError::FirstTurnMismatch { configured: 4, binding: 2 })));
    assert!(!attempt_dir(&tmp).exists());
}
