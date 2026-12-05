//! Review R3d: regressions for the Workstream A re-review findings A-1, A-2 and A-3
//! (`docs/integrations/uniswap/evidence/U2_WORKSTREAM_A_FAE_REVIEW_REPORT.md`). Ported from the
//! reviewer's observation probes (`U2_WORKSTREAM_A_probes/probe_a.rs`: pa1, pa1b, pa2a, pa2b and the pe
//! variants "opId on FRAMES_SEALED" and "to on FRAMES_SEALED") as asserting tests.
mod common;

use common::{chain_for, config, identity, schedule, world, TempDir};
use market_settlement::canon::{canon, hex32, sha256};
use market_settlement::core::OperationId;
use market_settlement::journal::{verify_journal_dir, AttemptHeader, Journal, JournalError, RecordKind, State, FENCE_MARKER};
use market_settlement::orchestrator::{AttemptStatus, Orchestrator, ProvenancePolicy};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

fn hdr() -> AttemptHeader {
    AttemptHeader::from_identity(&identity(6)).with_first_turn(2)
}

fn frames() -> Value {
    json!({"inputSha256": "input", "frames": []})
}

fn plan() -> Value {
    json!({"planDigest": "plan"})
}

fn fin() -> Value {
    json!({"reasonCode": "FINISHED"})
}

fn fence() -> Value {
    json!({"reasonCode": "RECEIPT_DIVERGENCE", "evidence": "x"})
}

fn prepared(op: &OperationId, turn: u32) -> Value {
    json!({"op": {"opId": op.hex(), "turn": turn, "pool": "RAW"}, "planDigest": "plan", "planOpIndex": 0,
        "prevStateDigest": "prev", "nextStateDigest": "next"})
}

fn reserved() -> Value {
    json!({"reservedAsset": "GC", "reservedAmount": "1", "expectedReserveRevision": null, "fundingRef": null,
        "authorizationRef": null})
}

fn submitted() -> Value {
    json!({"txHash": "tx", "nonce": "1", "submissionSeq": 1, "signer": "s", "rawTx": "raw", "maxFeePerGas": "1",
        "gasLimit": "1", "chainViewId": "view"})
}

fn rec_path(dir: &Path, seq: usize) -> PathBuf {
    dir.join(format!("{seq:010}.rec"))
}

fn rec_count(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".rec")).count()
}

/// Publish Turn `turn`'s checkpoint for application "app" and return the TURN_COMMITTED body that binds it.
fn published_commit(j: &Journal, turn: u32) -> Value {
    let dir = j.dir().join("turn");
    fs::create_dir_all(&dir).unwrap();
    let bytes = format!("checkpoint-{turn}");
    fs::write(dir.join(format!("{turn:06}-app.checkpoint")), bytes.as_bytes()).unwrap();
    json!({"applicationId": "app", "stateDigest": "s", "planDigest": "plan",
        "checkpointSha256": hex32(&sha256(&[bytes.as_bytes()]))})
}

/// Append a correctly chained and hashed record directly to disk (a forger with write access).
fn forge(dir: &Path, kind: RecordKind, turn: Option<u32>, op: Option<String>, from: Option<State>, to: Option<State>,
    body: Value) {
    let n = rec_count(dir);
    let last: Value = serde_json::from_slice(&fs::read(rec_path(dir, n - 1)).unwrap()).unwrap();
    let mut v = json!({"v": "market-journal/v1", "seq": n as u64, "prevHash": last["recordHash"], "kind": kind.name(),
        "attemptId": last["attemptId"], "opId": op, "turn": turn, "from": from.map(State::name),
        "to": to.map(State::name), "wallTimeUtc": "2026-12-05T00:00:00Z", "body": body});
    v["recordHash"] = json!(hex32(&sha256(&[canon(&v).as_bytes()])));
    fs::write(rec_path(dir, n), canon(&v)).unwrap();
}

fn rehash(v: &mut Value) {
    v.as_object_mut().unwrap().remove("recordHash");
    let h = hex32(&sha256(&[canon(v).as_bytes()]));
    v["recordHash"] = json!(h);
}

// ---- A-1: append, reload and the strict verifier agree on a FINISHED journal --------------------------

/// pa1, variant "checkpointSha256 of a file that does not exist": a zero-operation Turn is committed with
/// the digest of a checkpoint that was never published. FINISHED is refused on append with nothing written;
/// the same FINISHED forged on disk is refused by the strict verifier AND by reload.
#[test]
fn a1_finished_is_refused_while_a_committed_turn_is_unpublished() {
    let tmp = TempDir::new("r3d-a1");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
    j.append_turn(RecordKind::TurnCommitted, Some(2), json!({"applicationId": "app", "stateDigest": "s",
        "planDigest": "plan", "checkpointSha256": hex32(&sha256(&[b"never written"]))})).unwrap();
    assert_eq!(j.unpublished_turn(), Some(2));
    let before = rec_count(&dir);
    let finished = j.append_turn(RecordKind::AttemptClosed, None, fin()).map(|r| r.seq);
    assert!(matches!(finished, Err(JournalError::Corrupt(_))), "FINISHED over an unpublished Turn: {finished:?}");
    assert_eq!(rec_count(&dir), before, "a refused FINISHED writes nothing");
    assert!(!j.is_closed());
    drop(j);
    forge(&dir, RecordKind::AttemptClosed, None, None, None, None, fin());
    assert!(matches!(verify_journal_dir(&dir).map(|r| r.records), Err(JournalError::Corrupt(_))));
    let reloaded = Journal::open_existing(tmp.path(), &hdr()).map(|j| j.records().len());
    assert!(matches!(reloaded, Err(JournalError::Corrupt(_))), "reload must refuse what the verifier refuses: {reloaded:?}");
}

/// pa1, variant "no checkpointSha256": TURN_COMMITTED must carry the checkpoint digest as a string, on
/// append, on reload and in the strict verifier.
#[test]
fn a1_turn_committed_requires_a_checkpoint_digest() {
    for digest in [None, Some(Value::Null), Some(json!(7))] {
        let tmp = TempDir::new("r3d-a1-digest");
        let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
        j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
        let mut body = json!({"applicationId": "app", "stateDigest": "s", "planDigest": "plan"});
        if let Some(digest) = digest.clone() {
            body["checkpointSha256"] = digest;
        }
        let before = rec_count(&dir);
        let committed = j.append_turn(RecordKind::TurnCommitted, Some(2), body.clone()).map(|r| r.seq);
        assert_eq!(committed, Err(JournalError::MissingField { kind: "TURN_COMMITTED", field: "checkpointSha256" }),
            "digest {digest:?}");
        assert_eq!(rec_count(&dir), before, "a refused record writes nothing");
        drop(j);
        forge(&dir, RecordKind::TurnCommitted, Some(2), None, None, None, body);
        assert!(verify_journal_dir(&dir).is_err(), "verifier, digest {digest:?}");
        assert!(Journal::open_existing(tmp.path(), &hdr()).is_err(), "reload, digest {digest:?}");
        // and with FINISHED after it (the shape the reviewer observed being accepted on reload)
        forge(&dir, RecordKind::AttemptClosed, None, None, None, None, fin());
        assert!(verify_journal_dir(&dir).is_err());
        assert!(Journal::open_existing(tmp.path(), &hdr()).is_err());
    }
}

/// pa1b: an attempt completed normally, then its last (zero-operation) checkpoint is lost. The attempt is
/// closed, so the Turn can never be replayed: resume fails closed instead of reporting Completed.
#[test]
fn a1_resume_of_a_finished_attempt_with_a_lost_zero_op_checkpoint_fails_closed() {
    let mut w = world(10_000_000);
    let tmp = TempDir::new("r3d-a1-resume");
    let sched = schedule(&[]);
    let chain = chain_for(&w);
    let mut o = Orchestrator::create(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), chain.clone())
        .unwrap();
    let out = o.run_turn(&w.request(&[vec![]], None)).unwrap();
    assert!(out.op_ids.is_empty(), "a zero-operation Turn");
    w.commit(&out.output);
    assert_eq!(o.finish().unwrap().last_turn, 2);
    assert_eq!(o.attempt_status(), AttemptStatus::Completed);
    let dir = o.journal().unwrap().dir().to_path_buf();
    drop(o);
    // Control: intact, the completed attempt verifies and resumes as Completed.
    assert!(verify_journal_dir(&dir).is_ok());
    let o = Orchestrator::resume(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), chain.clone())
        .unwrap();
    assert_eq!(o.attempt_status(), AttemptStatus::Completed);
    drop(o);
    for e in fs::read_dir(dir.join("turn")).unwrap() {
        fs::remove_file(e.unwrap().path()).unwrap();
    }
    assert!(matches!(verify_journal_dir(&dir).map(|r| r.records), Err(JournalError::Corrupt(_))));
    match Orchestrator::resume(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched), chain) {
        Ok(o) => panic!("resume accepted a FINISHED attempt whose checkpoint is lost: status {:?}", o.attempt_status()),
        Err(e) => assert!(format!("{e:?}").contains("Corrupt"), "{e:?}"),
    }
}

// ---- A-2: a fenced open handle takes only fencing records ---------------------------------------------

/// pa2a: a fence marker appears on disk while a handle is open. Every non-fencing record is refused
/// (`Quarantined`) with nothing written, even where it is otherwise valid. Fencing records still work.
#[test]
fn a2_a_marker_on_disk_refuses_every_non_fencing_append() {
    // Shape 1: Turn 2 committed with op a CONFIRMED_SUCCESS, so APPLIED(a) and FRAMES_SEALED(3) are valid.
    let tmp = TempDir::new("r3d-a2a-1");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    let a = OperationId([3; 32]);
    j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
    j.transition(&a, State::Prepared, prepared(&a, 2)).unwrap();
    j.transition(&a, State::Reserved, reserved()).unwrap();
    j.transition(&a, State::Submitted, submitted()).unwrap();
    j.transition(&a, State::ConfirmedSuccess, json!({"receipt": {}})).unwrap();
    let commit = published_commit(&j, 2);
    j.append_turn(RecordKind::TurnCommitted, Some(2), commit.clone()).unwrap();
    fs::write(dir.join(FENCE_MARKER), canon(&fence())).unwrap();
    assert!(j.is_fenced());
    let n = rec_count(&dir);
    let applied = json!({"applicationId": "app", "turnCheckpointDigest": commit["checkpointSha256"], "nextStateDigest": "next"});
    assert_eq!(j.transition(&a, State::Applied, applied).map(|r| r.seq), Err(JournalError::Quarantined), "APPLIED");
    assert_eq!(j.append_turn(RecordKind::FramesSealed, Some(3), frames()).map(|r| r.seq), Err(JournalError::Quarantined),
        "FRAMES_SEALED");
    assert_eq!(rec_count(&dir), n, "refused records write nothing");
    assert_eq!(j.op_view(&a).unwrap().state, State::ConfirmedSuccess);
    // The fencing close is accepted.
    j.append_turn(RecordKind::AttemptClosed, None, fence()).unwrap();
    drop(j);
    assert!(verify_journal_dir(&dir).is_ok());
    let r = Journal::open_existing(tmp.path(), &hdr()).unwrap();
    assert!(r.is_closed() && r.is_fenced());
    assert!(!r.records().iter().any(|rec| rec.to == Some(State::Applied)), "no APPLIED after the fence point");

    // Shape 2: Turn 2 open with op a SUBMITTED, so CONFIRMED_SUCCESS(a), OUTCOME_UNKNOWN(a) and PREPARED(b)
    // are valid.
    let tmp = TempDir::new("r3d-a2a-2");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    let b = OperationId([4; 32]);
    j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
    j.transition(&a, State::Prepared, prepared(&a, 2)).unwrap();
    j.transition(&a, State::Reserved, reserved()).unwrap();
    j.transition(&a, State::Submitted, submitted()).unwrap();
    fs::write(dir.join(FENCE_MARKER), canon(&fence())).unwrap();
    let n = rec_count(&dir);
    assert_eq!(j.transition(&a, State::ConfirmedSuccess, json!({"receipt": {}})).map(|r| r.seq),
        Err(JournalError::Quarantined), "CONFIRMED_SUCCESS");
    assert_eq!(j.transition(&a, State::OutcomeUnknown, json!({"unknownReason": "TIMEOUT", "lastLookup": null}))
        .map(|r| r.seq), Err(JournalError::Quarantined), "OUTCOME_UNKNOWN");
    assert_eq!(j.transition(&b, State::Prepared, prepared(&b, 2)).map(|r| r.seq), Err(JournalError::Quarantined),
        "PREPARED");
    assert!(j.append_turn(RecordKind::AttemptClosed, None, fin()).is_err(), "FINISHED");
    assert_eq!(rec_count(&dir), n, "refused records write nothing");
    // The orchestrator's quarantine path (op QUARANTINED, then a fencing close) still works.
    j.transition(&a, State::Quarantined, fence()).unwrap();
    j.append_turn(RecordKind::AttemptClosed, None, fence()).unwrap();
    drop(j);
    assert!(verify_journal_dir(&dir).is_ok());
    let r = Journal::open_existing(tmp.path(), &hdr()).unwrap();
    assert!(r.is_closed() && r.is_fenced() && r.is_quarantined());
}

/// pa2b: the handle publishes the fence marker to quarantine an operation, then the QUARANTINED record
/// fails to write. The same handle must not then confirm, commit, apply or open a new Turn; it may retry
/// the fencing record. After reload no operation of the fenced attempt is APPLIED.
#[test]
fn a2_a_failed_fencing_record_leaves_the_handle_fenced() {
    let tmp = TempDir::new("r3d-a2b");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    let op = OperationId([3; 32]);
    j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
    j.transition(&op, State::Prepared, prepared(&op, 2)).unwrap();
    j.transition(&op, State::Reserved, reserved()).unwrap();
    j.transition(&op, State::Submitted, submitted()).unwrap();
    let next = j.records().len();
    fs::create_dir(rec_path(&dir, next)).unwrap(); // makes the fencing record's publication fail
    let q = j.transition(&op, State::Quarantined, fence()).map(|r| r.seq);
    fs::remove_dir(rec_path(&dir, next)).unwrap();
    assert!(matches!(q, Err(JournalError::Io(_))), "{q:?}");
    assert!(dir.join(FENCE_MARKER).exists() && j.is_fenced() && !j.is_quarantined());
    let n = rec_count(&dir);
    assert_eq!(j.transition(&op, State::ConfirmedSuccess, json!({"receipt": {}})).map(|r| r.seq),
        Err(JournalError::Quarantined), "CONFIRMED_SUCCESS");
    assert_eq!(rec_count(&dir), n);
    // Even had it been confirmed, nothing would commit or apply: the Turn stays unsettled, the attempt fenced.
    let commit = published_commit(&j, 2);
    assert!(j.append_turn(RecordKind::TurnCommitted, Some(2), commit).is_err(), "TURN_COMMITTED");
    assert!(j.append_turn(RecordKind::FramesSealed, Some(3), frames()).is_err(), "FRAMES_SEALED of the next Turn");
    assert_eq!(rec_count(&dir), n, "refused records write nothing");
    // The fencing record can be retried.
    j.transition(&op, State::Quarantined, fence()).unwrap();
    drop(j);
    let r = Journal::open_existing(tmp.path(), &hdr()).unwrap();
    assert!(r.is_fenced() && r.is_quarantined());
    assert_eq!(r.op_view(&op).unwrap().history,
        vec![State::Prepared, State::Reserved, State::Submitted, State::Quarantined]);
    drop(r);
    assert!(verify_journal_dir(&dir).is_ok());
}

// ---- A-3: envelope fields that do not belong to the record's kind must be null ------------------------

/// pe variants "opId on FRAMES_SEALED" and "to on FRAMES_SEALED" (tail record, rehashed), plus `turn` on
/// OP_TRANSITION and ATTEMPT_CLOSED. Verifier and reload both refuse; the API refuses on append.
#[test]
fn a3_envelope_fields_of_another_kind_are_refused() {
    type Edit = fn(&mut Value);
    let variants: [(&str, Edit); 4] = [
        ("opId on FRAMES_SEALED", |r| r["opId"] = json!(OperationId([9; 32]).hex())),
        ("to on FRAMES_SEALED", |r| { r["to"] = json!("APPLIED"); r["from"] = json!("PREPARED"); }),
        ("to only on FRAMES_SEALED", |r| r["to"] = json!("APPLIED")),
        ("from only on FRAMES_SEALED", |r| r["from"] = json!("PREPARED")),
    ];
    for (name, edit) in variants {
        let tmp = TempDir::new("r3d-a3");
        let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        let mut rec = j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap().to_json();
        drop(j);
        // control: the untouched record verifies
        assert!(verify_journal_dir(&dir).is_ok(), "{name} control");
        edit(&mut rec);
        rehash(&mut rec);
        fs::write(rec_path(&dir, 1), canon(&rec)).unwrap();
        assert!(matches!(verify_journal_dir(&dir).map(|r| r.records), Err(JournalError::Corrupt(_))), "{name}: verifier");
        let reloaded = Journal::open_existing(tmp.path(), &hdr()).map(|j| j.records().len());
        assert!(matches!(reloaded, Err(JournalError::Corrupt(_))), "{name}: reload {reloaded:?}");
    }

    // `turn` on an OP_TRANSITION or an ATTEMPT_CLOSED, forged on disk.
    let a = OperationId([3; 32]);
    for name in ["turn on OP_TRANSITION", "turn on ATTEMPT_CLOSED"] {
        let tmp = TempDir::new("r3d-a3-turn");
        let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
        j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
        drop(j);
        if name == "turn on OP_TRANSITION" {
            forge(&dir, RecordKind::OpTransition, Some(2), Some(a.hex()), None, Some(State::Prepared), prepared(&a, 2));
        } else {
            forge(&dir, RecordKind::AttemptClosed, Some(2), None, None, None, fence());
        }
        assert!(matches!(verify_journal_dir(&dir).map(|r| r.records), Err(JournalError::Corrupt(_))), "{name}: verifier");
        let reloaded = Journal::open_existing(tmp.path(), &hdr()).map(|j| j.records().len());
        assert!(matches!(reloaded, Err(JournalError::Corrupt(_))), "{name}: reload {reloaded:?}");
    }

    // The append API takes a `turn` for any kind: the same rule refuses it, writing nothing.
    let tmp = TempDir::new("r3d-a3-append");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let before = j.records().len();
    assert!(matches!(j.append_turn(RecordKind::AttemptClosed, Some(2), fence()), Err(JournalError::Corrupt(_))));
    assert_eq!(j.records().len(), before);
    assert!(!j.is_closed());
}
