//! Worker A independent re-review probes for F-A..F-E. Each probe PRINTS what it observes (run with
//! --nocapture); assertions are only used for setup steps that must succeed.
mod common;
use common::*;
use market_settlement::canon::{canon, hex32, sha256};
use market_settlement::core::OperationId;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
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
fn r<T>(x: Result<T, JournalError>) -> Result<(), JournalError> {
    x.map(|_| ())
}
fn publish(j: &mut Journal, turn: u32, app: &str) -> String {
    let dir = j.dir().join("turn");
    fs::create_dir_all(&dir).unwrap();
    let bytes = format!("checkpoint-{turn}");
    fs::write(dir.join(format!("{turn:06}-{app}.checkpoint")), bytes.as_bytes()).unwrap();
    hex32(&sha256(&[bytes.as_bytes()]))
}
fn commit(j: &mut Journal, turn: u32) -> Result<(), JournalError> {
    let digest = publish(j, turn, "app");
    r(j.append_turn(RecordKind::TurnCommitted, Some(turn), json!({"applicationId": "app", "stateDigest": "s",
        "planDigest": "plan", "checkpointSha256": digest})))
}
fn verify(dir: &Path) -> String {
    format!("{:?}", verify_journal_dir(dir).map(|rep| rep.records))
}
fn reload(root: &Path, h: &AttemptHeader) -> String {
    format!("{:?}", Journal::open_existing(root, h).map(|j| format!("records={} closed={} fenced={} last={:?}",
        j.records().len(), j.is_closed(), j.is_fenced(), j.records().last().map(|x| x.kind))))
}
/// Append a correctly chained and hashed record directly to disk (a forger with write access).
fn forge(dir: &Path, kind: RecordKind, turn: Option<u32>, op: Option<String>, from: Option<State>, to: Option<State>, body: Value) {
    let n = rec_count(dir);
    let last: Value = serde_json::from_slice(&fs::read(rec_path(dir, n - 1)).unwrap()).unwrap();
    let mut v = json!({"v": "market-journal/v1", "seq": n as u64, "prevHash": last["recordHash"], "kind": kind.name(),
        "attemptId": last["attemptId"], "opId": op, "turn": turn, "from": from.map(State::name), "to": to.map(State::name),
        "wallTimeUtc": "2026-12-05T00:00:00Z", "body": body});
    v["recordHash"] = json!(hex32(&sha256(&[canon(&v).as_bytes()])));
    fs::write(rec_path(dir, n), canon(&v)).unwrap();
}
fn rehash(v: &mut Value) {
    v.as_object_mut().unwrap().remove("recordHash");
    let h = hex32(&sha256(&[canon(v).as_bytes()]));
    v["recordHash"] = json!(h);
}

// ---------------------------------------------------------------------------------------------- F-A

/// A FINISHED close over a committed zero-operation Turn whose checkpoint publication is absent.
#[test]
fn pa1_journal_finished_over_unpublished_zero_op_commit() {
    for variant in ["no checkpointSha256", "checkpointSha256 of a file that does not exist"] {
        let tmp = TempDir::new("pa1");
        let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
        j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
        let mut body = json!({"applicationId": "app", "stateDigest": "s", "planDigest": "plan"});
        if variant.starts_with("checkpointSha256") {
            body["checkpointSha256"] = json!(hex32(&sha256(&[b"never written"])));
        }
        let c = r(j.append_turn(RecordKind::TurnCommitted, Some(2), body));
        let f = r(j.append_turn(RecordKind::AttemptClosed, None, fin()));
        println!("PA1 [{variant}] commit_append={c:?} finished_append={f:?} unpublished_turn={:?}", j.unpublished_turn());
        drop(j);
        println!("PA1 [{variant}] verify={}", verify(&dir));
        println!("PA1 [{variant}] reload={}", reload(tmp.path(), &hdr()));
    }
}

/// Orchestrator: a completed attempt whose last (zero-operation) checkpoint is deleted afterwards.
#[test]
fn pa1b_orchestrator_completed_then_zero_op_checkpoint_lost() {
    let mut w = world(10_000_000);
    let tmp = TempDir::new("pa1b");
    let sched = schedule(&[]);
    let chain = chain_for(&w);
    let mut o = Orchestrator::create(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), chain.clone()).unwrap();
    let out = o.run_turn(&w.request(&[vec![]], None)).unwrap();
    println!("PA1b turn={} ops={}", out.turn, out.op_ids.len());
    w.commit(&out.output);
    println!("PA1b finish={:?} status={:?}", o.finish().map(|f| f.last_turn), o.attempt_status());
    let dir = o.journal().unwrap().dir().to_path_buf();
    drop(o);
    println!("PA1b verify before deletion={}", verify(&dir));
    for e in fs::read_dir(dir.join("turn")).unwrap() {
        fs::remove_file(e.unwrap().path()).unwrap();
    }
    println!("PA1b verify after deletion={}", verify(&dir));
    match Orchestrator::resume(config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone()), chain.clone()) {
        Ok(o) => println!("PA1b resume=Ok status={:?} unpublished_turn={:?}", o.attempt_status(), o.journal().unwrap().unpublished_turn()),
        Err(e) => println!("PA1b resume=Err({e:?})"),
    }
}

/// Fence marker present on disk while a handle is open: are non-FINISHED (economic) records refused?
#[test]
fn pa2a_external_marker_then_economic_appends() {
    let tmp = TempDir::new("pa2a");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    fs::write(dir.join(FENCE_MARKER), br#"{"reasonCode":"RECEIPT_DIVERGENCE","evidence":"x"}"#).unwrap();
    println!("PA2a is_fenced={}", j.is_fenced());
    let op = OperationId([3; 32]);
    println!("PA2a plan={:?}", r(j.append_turn(RecordKind::PlanComputed, Some(2), plan())));
    println!("PA2a prepared={:?}", r(j.transition(&op, State::Prepared, prepared(&op, 2))));
    println!("PA2a reserved={:?}", r(j.transition(&op, State::Reserved, reserved())));
    println!("PA2a submitted={:?}", r(j.transition(&op, State::Submitted, submitted())));
    println!("PA2a confirmed={:?}", r(j.transition(&op, State::ConfirmedSuccess, json!({"receipt": {}}))));
    println!("PA2a turn_committed={:?}", commit(&mut j, 2));
    let digest = j.turn_record(RecordKind::TurnCommitted, 2).map(|c| c["checkpointSha256"].clone());
    println!("PA2a applied={:?}", r(j.transition(&op, State::Applied, json!({"applicationId": "app",
        "turnCheckpointDigest": digest, "nextStateDigest": "next"}))));
    let n = rec_count(&dir);
    println!("PA2a finished={:?} rec_files_before={n} after={}", r(j.append_turn(RecordKind::AttemptClosed, None, fin())), rec_count(&dir));
    drop(j);
    println!("PA2a verify(before reload)={}", verify(&dir));
    println!("PA2a reload={}", reload(tmp.path(), &hdr()));
    println!("PA2a verify(after reload)={}", verify(&dir));
}

/// The handle itself publishes the marker, the fencing record write then fails; the same handle keeps
/// accepting economic records for the operation that was being quarantined.
#[test]
fn pa2b_failed_fencing_record_then_same_handle_applies() {
    let tmp = TempDir::new("pa2b");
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
    let q = r(j.transition(&op, State::Quarantined, json!({"reasonCode": "RECEIPT_DIVERGENCE", "evidence": "x"})));
    fs::remove_dir(rec_path(&dir, next)).unwrap();
    println!("PA2b quarantine_append={q:?} marker_exists={} is_fenced={} is_quarantined={}",
        dir.join(FENCE_MARKER).exists(), j.is_fenced(), j.is_quarantined());
    println!("PA2b confirmed={:?}", r(j.transition(&op, State::ConfirmedSuccess, json!({"receipt": {}}))));
    println!("PA2b turn_committed={:?}", commit(&mut j, 2));
    let digest = j.turn_record(RecordKind::TurnCommitted, 2).map(|c| c["checkpointSha256"].clone());
    println!("PA2b applied={:?}", r(j.transition(&op, State::Applied, json!({"applicationId": "app",
        "turnCheckpointDigest": digest, "nextStateDigest": "next"}))));
    println!("PA2b seal next turn={:?}", r(j.append_turn(RecordKind::FramesSealed, Some(3), frames())));
    println!("PA2b finished={:?}", r(j.append_turn(RecordKind::AttemptClosed, None, fin())));
    drop(j);
    println!("PA2b reload={}", reload(tmp.path(), &hdr()));
    println!("PA2b verify(after reload)={}", verify(&dir));
    let j = Journal::open_existing(tmp.path(), &hdr()).unwrap();
    println!("PA2b op history after reload={:?}", j.op_view(&op).map(|v| v.history.iter().map(|s| s.name()).collect::<Vec<_>>()));
}

/// Refused FINISHED leaves no file; the refused state cannot be followed by a duplicate application.
#[test]
fn pa3_refused_finished_leaves_no_trace_and_no_duplicate_application() {
    let tmp = TempDir::new("pa3");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    let op = OperationId([3; 32]);
    j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
    j.transition(&op, State::Prepared, prepared(&op, 2)).unwrap();
    j.transition(&op, State::Reserved, reserved()).unwrap();
    j.transition(&op, State::Submitted, submitted()).unwrap();
    j.transition(&op, State::ConfirmedSuccess, json!({"receipt": {}})).unwrap();
    commit(&mut j, 2).unwrap();
    let files = |d: &Path| { let mut v: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect(); v.sort(); v };
    let before = files(&dir);
    let f = r(j.append_turn(RecordKind::AttemptClosed, None, fin()));
    let after = files(&dir);
    println!("PA3 finished(confirmed-only)={f:?} files_unchanged={} marker={}", before == after, dir.join(FENCE_MARKER).exists());
    println!("PA3 duplicate TURN_COMMITTED={:?}", r(j.append_turn(RecordKind::TurnCommitted, Some(2), json!({"applicationId": "app2", "stateDigest": "s", "planDigest": "plan", "checkpointSha256": "x"}))));
    let digest = j.turn_record(RecordKind::TurnCommitted, 2).map(|c| c["checkpointSha256"].clone());
    let applied = json!({"applicationId": "app", "turnCheckpointDigest": digest, "nextStateDigest": "next"});
    println!("PA3 APPLIED wrong app={:?}", r(j.transition(&op, State::Applied, json!({"applicationId": "app2", "turnCheckpointDigest": digest, "nextStateDigest": "next"}))));
    println!("PA3 APPLIED={:?}", r(j.transition(&op, State::Applied, applied.clone())));
    println!("PA3 APPLIED again={:?}", r(j.transition(&op, State::Applied, applied)));
    println!("PA3 FINISHED now={:?}", r(j.append_turn(RecordKind::AttemptClosed, None, fin())));
    println!("PA3 any record after FINISHED={:?}", r(j.append_turn(RecordKind::FramesSealed, Some(3), frames())));
    drop(j);
    println!("PA3 verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
    // N-1 shape: a marker appears beside the valid FINISHED close.
    fs::write(dir.join(FENCE_MARKER), br#"{"reasonCode":"RECEIPT_DIVERGENCE","evidence":"x"}"#).unwrap();
    println!("PA3 marker beside FINISHED: verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
}

/// FINISHED variants forged on disk.
#[test]
fn pa3b_forged_finished_variants() {
    for scenario in ["sealed+planned no commit", "commit then sealed-only 3", "commit then sealed+planned 3 with PREPARED op",
        "commit + RELEASED op", "commit, op CONFIRMED_FAILURE B"] {
        let tmp = TempDir::new("pa3b");
        let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        let op = OperationId([3; 32]);
        j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
        j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
        match scenario {
            "sealed+planned no commit" => {}
            "commit then sealed-only 3" => { commit(&mut j, 2).unwrap(); j.append_turn(RecordKind::FramesSealed, Some(3), frames()).unwrap(); }
            "commit then sealed+planned 3 with PREPARED op" => {
                commit(&mut j, 2).unwrap();
                j.append_turn(RecordKind::FramesSealed, Some(3), frames()).unwrap();
                j.append_turn(RecordKind::PlanComputed, Some(3), plan()).unwrap();
                j.transition(&op, State::Prepared, prepared(&op, 3)).unwrap();
            }
            "commit + RELEASED op" => {
                j.transition(&op, State::Prepared, prepared(&op, 2)).unwrap();
                j.transition(&op, State::Released, json!({"releaseProof": "p"})).unwrap();
                println!("PA3b [{scenario}] commit with released op={:?}", commit(&mut j, 2));
            }
            "commit, op CONFIRMED_FAILURE B" => {
                j.transition(&op, State::Prepared, prepared(&op, 2)).unwrap();
                j.transition(&op, State::Reserved, reserved()).unwrap();
                j.transition(&op, State::Submitted, submitted()).unwrap();
                j.transition(&op, State::ConfirmedFailure, json!({"failureClass": "B", "revertSelector": null, "evidence": "e", "fenceProof": "f"})).unwrap();
                println!("PA3b [{scenario}] commit={:?}", commit(&mut j, 2));
            }
            _ => unreachable!(),
        }
        let a = r(j.append_turn(RecordKind::AttemptClosed, None, fin()));
        drop(j);
        forge(&dir, RecordKind::AttemptClosed, None, None, None, None, fin());
        println!("PA3b [{scenario}] append={a:?} forged: verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
    }
}

// ---------------------------------------------------------------------------------------------- F-B

#[test]
fn pb_turn_order_variants() {
    let op = OperationId([3; 32]);
    let cases: Vec<(&str, bool, Vec<&str>, RecordKind, Option<u32>, Option<u32>)> = vec![
        // (name, commit turn 2 first, extra setup, kind, record turn, PREPARED op turn)
        ("seal N+2 after commit", true, vec![], RecordKind::FramesSealed, Some(4), None),
        ("seal 3 while 2 open", false, vec!["seal2", "plan2"], RecordKind::FramesSealed, Some(3), None),
        ("seal 3 while 2 sealed only", false, vec!["seal2"], RecordKind::FramesSealed, Some(3), None),
        ("re-seal committed 2", true, vec![], RecordKind::FramesSealed, Some(2), None),
        ("seal turn null", false, vec![], RecordKind::FramesSealed, None, None),
        ("seal before firstTurn", false, vec![], RecordKind::FramesSealed, Some(1), None),
        ("plan 3 unsealed", true, vec![], RecordKind::PlanComputed, Some(3), None),
        ("plan committed 2 again", true, vec![], RecordKind::PlanComputed, Some(2), None),
        ("plan 2 before seal", false, vec![], RecordKind::PlanComputed, Some(2), None),
        ("commit 2 without plan", false, vec!["seal2"], RecordKind::TurnCommitted, Some(2), None),
        ("commit 3 unsealed", true, vec![], RecordKind::TurnCommitted, Some(3), None),
        ("PREPARED sealed unplanned", false, vec!["seal2"], RecordKind::OpTransition, None, Some(2)),
        ("PREPARED next unsealed", true, vec![], RecordKind::OpTransition, None, Some(3)),
        ("PREPARED committed turn", true, vec![], RecordKind::OpTransition, None, Some(2)),
    ];
    for (name, commit2, setup, kind, turn, op_turn) in cases {
        let tmp = TempDir::new("pb");
        let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        if commit2 || setup.contains(&"seal2") {
            j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
        }
        if commit2 || setup.contains(&"plan2") {
            j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
        }
        if commit2 {
            commit(&mut j, 2).unwrap();
        }
        let body = match kind {
            RecordKind::FramesSealed => frames(),
            RecordKind::PlanComputed => plan(),
            RecordKind::TurnCommitted => json!({"applicationId": "app", "stateDigest": "s", "planDigest": "plan"}),
            _ => prepared(&op, op_turn.unwrap()),
        };
        let n = rec_count(&dir);
        let a = if kind == RecordKind::OpTransition { r(j.transition(&op, State::Prepared, body.clone())) }
            else { r(j.append_turn(kind, turn, body.clone())) };
        let no_trace = rec_count(&dir) == n;
        drop(j);
        if a.is_ok() {
            println!("PB [{name}] append=ACCEPTED verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
            continue;
        }
        if kind == RecordKind::OpTransition {
            forge(&dir, kind, None, Some(op.hex()), None, Some(State::Prepared), body);
        } else {
            forge(&dir, kind, turn, None, None, None, body);
        }
        println!("PB [{name}] append={a:?} no_trace={no_trace} forged: verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
    }
    // Legacy header without firstTurn: the first sealed Turn is free (documented); only one may be open.
    let tmp = TempDir::new("pb-legacy");
    let legacy = AttemptHeader::from_identity(&identity(6));
    let mut j = Journal::create(tmp.path(), &legacy).unwrap();
    println!("PB [legacy] seal 7={:?} seal 8={:?}", r(j.append_turn(RecordKind::FramesSealed, Some(7), frames())),
        r(j.append_turn(RecordKind::FramesSealed, Some(8), frames())));
}

// ---------------------------------------------------------------------------------------------- F-C

#[test]
fn pc_create_with_surviving_artifacts() {
    let cases = ["evidence/turn-000002-input.json", "quarantine/0000000003.rec", "attempt.fenced", "attempt.fenced/ (dir)",
        "turn/000002-app.checkpoint", "turn/000002-app.checkpoint/ (dir)", "turn/notes.txt", "turn/txn-1-2",
        "evidence/sub/file (nested)", "turn/sub/000002-app.checkpoint (nested)", "empty turn/ evidence/ quarantine/",
        "root/other.json", "0000000005.rec only (gap)"];
    for case in cases {
        let tmp = TempDir::new("pc");
        let j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        drop(j);
        fs::remove_file(rec_path(&dir, 0)).unwrap();
        let spec = case.split(' ').next().unwrap();
        match case {
            "empty turn/ evidence/ quarantine/" => { fs::create_dir_all(dir.join("turn")).unwrap(); }
            "root/other.json" => fs::write(dir.join("other.json"), b"x").unwrap(),
            "0000000005.rec only (gap)" => fs::write(rec_path(&dir, 5), b"x").unwrap(),
            c if c.contains("(dir)") => fs::create_dir_all(dir.join(spec.trim_end_matches('/'))).unwrap(),
            _ => {
                let p = dir.join(spec);
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(&p, b"artifact").unwrap();
            }
        }
        let created = Journal::create(tmp.path(), &hdr().clone().with_first_turn(3)).map(|j| j.records().len());
        println!("PC [{case}] Journal::create={created:?} rec0_exists_after={}", rec_path(&dir, 0).exists());
    }
}

// ---------------------------------------------------------------------------------------------- F-D

#[test]
fn pd_first_turn_text_variants() {
    let variants: Vec<Value> = vec![json!("2"), json!("+2"), json!("02"), json!("-0"), json!(" 2"), json!("2 "), json!("2.0"),
        json!("4294967296"), json!("\u{ff12}"), json!("\u{0662}"), json!(""), json!("0x2"), json!(2), json!(null), json!("2\u{0}")];
    for value in variants {
        let tmp = TempDir::new("pd");
        let j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        let mut rec = j.records()[0].to_json();
        drop(j);
        rec["body"]["firstTurn"] = value.clone();
        rehash(&mut rec);
        fs::write(rec_path(&dir, 0), canon(&rec)).unwrap();
        println!("PD [{value}] verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
    }
    // "0" is canonical: positive control.
    let tmp = TempDir::new("pd0");
    let h0 = AttemptHeader::from_identity(&identity(6)).with_first_turn(0);
    let j = Journal::create(tmp.path(), &h0).unwrap();
    let dir = j.dir().to_path_buf();
    drop(j);
    println!("PD [\"0\" control] verify={} reload={}", verify(&dir), reload(tmp.path(), &h0));
}

// ---------------------------------------------------------------------------------------------- F-E

#[test]
fn pe_record_byte_variants() {
    let variants = ["control", "reordered keys", "pretty", "trailing LF", "trailing CRLF", "BOM", "dup turn same",
        "dup turn 3 then 2", "turn string", "turn -1", "turn 2.0", "turn 2e0 raw", "turn 2^32+2 rehashed", "extra field rehashed",
        "escaped kind", "seq string", "uppercase recordHash", "opId on FRAMES_SEALED", "to on FRAMES_SEALED"];
    for tail in [true, false] {
        for variant in variants {
            let tmp = TempDir::new("pe");
            let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
            let dir = j.dir().to_path_buf();
            let mut rec = j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap().to_json();
            if !tail {
                j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
            }
            drop(j);
            let original = canon(&rec);
            let bytes: Vec<u8> = match variant {
                "control" => original.clone().into_bytes(),
                "reordered keys" => {
                    // move "v" first
                    let mut s = String::from("{\"v\":\"market-journal/v1\",");
                    s.push_str(&original[1..].replace(",\"v\":\"market-journal/v1\"", ""));
                    s.into_bytes()
                }
                "pretty" => serde_json::to_string_pretty(&rec).unwrap().into_bytes(),
                "trailing LF" => format!("{original}\n").into_bytes(),
                "trailing CRLF" => format!("{original}\r\n").into_bytes(),
                "BOM" => { let mut b = vec![0xEF, 0xBB, 0xBF]; b.extend(original.as_bytes()); b }
                "dup turn same" => original.replacen("\"turn\":2", "\"turn\":2,\"turn\":2", 1).into_bytes(),
                "dup turn 3 then 2" => original.replacen("\"turn\":2", "\"turn\":3,\"turn\":2", 1).into_bytes(),
                "turn string" => { rec["turn"] = json!("2"); rehash(&mut rec); canon(&rec).into_bytes() }
                "turn -1" => { rec["turn"] = json!(-1); rehash(&mut rec); canon(&rec).into_bytes() }
                "turn 2.0" => { rec["turn"] = json!(2.0); rehash(&mut rec); canon(&rec).into_bytes() }
                "turn 2e0 raw" => original.replacen("\"turn\":2", "\"turn\":2e0", 1).into_bytes(),
                "turn 2^32+2 rehashed" => { rec["turn"] = json!(u64::from(u32::MAX) + 3); rehash(&mut rec); canon(&rec).into_bytes() }
                "extra field rehashed" => { rec["extra"] = json!(1); rehash(&mut rec); canon(&rec).into_bytes() }
                "escaped kind" => original.replacen("\"FRAMES_SEALED\"", "\"\\u0046RAMES_SEALED\"", 1).into_bytes(),
                "seq string" => { rec["seq"] = json!("1"); rehash(&mut rec); canon(&rec).into_bytes() }
                "uppercase recordHash" => { let h = rec["recordHash"].as_str().unwrap().to_uppercase().replacen("0X", "0x", 1); rec["recordHash"] = json!(h); canon(&rec).into_bytes() }
                "opId on FRAMES_SEALED" => { rec["opId"] = json!(OperationId([9; 32]).hex()); rehash(&mut rec); canon(&rec).into_bytes() }
                "to on FRAMES_SEALED" => { rec["to"] = json!("APPLIED"); rec["from"] = json!("PREPARED"); rehash(&mut rec); canon(&rec).into_bytes() }
                _ => unreachable!(),
            };
            fs::write(rec_path(&dir, 1), &bytes).unwrap();
            let v = verify(&dir);
            let l = reload(tmp.path(), &hdr());
            let moved = dir.join("quarantine").join("0000000001.rec").exists();
            println!("PE [tail={tail}] [{variant}] verify={v} reload={l} tail_moved_to_quarantine={moved}");
        }
    }
}
