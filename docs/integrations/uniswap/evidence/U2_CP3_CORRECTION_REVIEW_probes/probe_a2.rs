//! Checkpoint 3 gate re-review (A-1..A-3 correction) probes. Each probe PRINTS what it observes
//! (run with --nocapture); assertions are used only for setup steps.
mod common;
use common::*;
use market_settlement::canon::{canon, hex32, sha256};
use market_settlement::core::*;
use market_settlement::fixtures::*;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::{Mine, TestChain};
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
fn rec_path(dir: &Path, seq: usize) -> PathBuf {
    dir.join(format!("{seq:010}.rec"))
}
fn rec_count(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".rec")).count()
}
fn r<T>(x: Result<T, JournalError>) -> Result<(), JournalError> {
    x.map(|_| ())
}
fn verify(dir: &Path) -> String {
    format!("{:?}", verify_journal_dir(dir).map(|rep| rep.records))
}
fn reload(root: &Path, h: &AttemptHeader) -> String {
    format!("{:?}", Journal::open_existing(root, h).map(|j| format!("records={} closed={} fenced={} last={:?}",
        j.records().len(), j.is_closed(), j.is_fenced(), j.records().last().map(|x| (x.kind, x.body.get("restoredFrom").cloned())))))
}
fn forge(dir: &Path, kind: RecordKind, turn: Option<u32>, op: Option<String>, from: Option<State>, to: Option<State>, body: Value) {
    let n = rec_count(dir);
    let last: Value = serde_json::from_slice(&fs::read(rec_path(dir, n - 1)).unwrap()).unwrap();
    let mut v = json!({"v": "market-journal/v1", "seq": n as u64, "prevHash": last["recordHash"], "kind": kind.name(),
        "attemptId": last["attemptId"], "opId": op, "turn": turn, "from": from.map(State::name), "to": to.map(State::name),
        "wallTimeUtc": "2026-12-05T00:00:00Z", "body": body});
    v["recordHash"] = json!(hex32(&sha256(&[canon(&v).as_bytes()])));
    fs::write(rec_path(dir, n), canon(&v)).unwrap();
}
fn jdir(tmp: &TempDir) -> PathBuf {
    tmp.path().join(hex::encode(identity(6).attempt_id))
}
fn cfg(tmp: &TempDir, sched: &ShockSchedule) -> Config {
    config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone())
}
fn status(tmp: &TempDir, chain: &TestChain, sched: &ShockSchedule) -> String {
    match Orchestrator::resume(cfg(tmp, sched), chain.clone()) {
        Ok(o) => format!("Ok(status={:?} spendable={})", o.attempt_status(), o.spendable_backing()),
        Err(e) => format!("Err({e:?})"),
    }
}

/// Envelope shape of every record on disk, by kind: (kind, opId?, turn?, from?, to?).
fn envelope_census(dir: &Path) -> (std::collections::BTreeMap<String, usize>, Vec<String>) {
    let mut census = std::collections::BTreeMap::new();
    let mut violations = Vec::new();
    let mut files: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rec")).collect();
    files.sort();
    for p in files {
        let v: Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
        let kind = v["kind"].as_str().unwrap().to_string();
        let shape = format!("{kind} opId={} turn={} from={} to={}", !v["opId"].is_null(), !v["turn"].is_null(),
            !v["from"].is_null(), !v["to"].is_null());
        let op_ok = if kind == "OP_TRANSITION" { !v["opId"].is_null() && !v["to"].is_null() }
            else { v["opId"].is_null() && v["from"].is_null() && v["to"].is_null() };
        let turn_ok = matches!(kind.as_str(), "FRAMES_SEALED" | "PLAN_COMPUTED" | "TURN_COMMITTED") == !v["turn"].is_null();
        if !(op_ok && turn_ok) {
            violations.push(format!("{}: {shape}", p.display()));
        }
        if kind == "TURN_COMMITTED" && !v["body"]["checkpointSha256"].is_string() {
            violations.push(format!("{}: TURN_COMMITTED without string checkpointSha256", p.display()));
        }
        *census.entry(shape).or_insert(0) += 1;
    }
    (census, violations)
}

// ----------------------------------------------------------------------------------------------------
// Q1: OUTCOME_UNKNOWN, then a fence on resume (chain reset => CHAIN_VIEW_MISMATCH), then resume again.
#[test]
fn q1_outcome_unknown_then_fence_then_resume() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let sched = schedule(&[]);
    let tmp = TempDir::new("q1");
    let chain = chain_for(&w);
    chain.set_mine_mode(Mine::Manual);
    chain.timeout_next_broadcast_after_accept();
    let mut o = Orchestrator::create(cfg(&tmp, &sched), chain.clone()).unwrap();
    println!("Q1 run1={:?}", o.run_turn(&req).map(|c| c.turn));
    drop(o);
    chain.reset_unpersisted();
    let mut o = Orchestrator::resume(cfg(&tmp, &sched), chain.clone()).unwrap();
    let e = o.run_turn(&req).map(|c| c.turn);
    println!("Q1 run2 after chain reset={e:?}");
    println!("Q1 status={:?} records tail={:?}", o.attempt_status(),
        o.journal().unwrap().records().iter().rev().take(3).map(|r| (r.kind, r.to, r.body["reasonCode"].clone())).collect::<Vec<_>>());
    println!("Q1 run3 same handle={:?}", o.run_turn(&req).map(|c| c.turn));
    println!("Q1 finish same handle={:?}", o.finish().map(|f| f.last_turn));
    drop(o);
    println!("Q1 verify={}", verify(&jdir(&tmp)));
    println!("Q1 resume={}", status(&tmp, &chain, &sched));
    let mut o = Orchestrator::resume(cfg(&tmp, &sched), chain.clone()).unwrap();
    println!("Q1 run after resume={:?}", o.run_turn(&req).map(|c| c.turn));
    let (census, bad) = envelope_census(&jdir(&tmp));
    println!("Q1 envelope census={census:?} violations={bad:?}");
}

// Q1b: as Q1, but the fencing record write fails after the marker is published (same handle cannot
// proceed); a later resume restores the close from the marker.
#[test]
fn q1b_fencing_write_fails_then_resume_restores() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let sched = schedule(&[]);
    let tmp = TempDir::new("q1b");
    let chain = chain_for(&w);
    chain.set_mine_mode(Mine::Manual);
    chain.timeout_next_broadcast_after_accept();
    let mut o = Orchestrator::create(cfg(&tmp, &sched), chain.clone()).unwrap();
    println!("Q1b run1={:?}", o.run_turn(&req).map(|c| c.turn));
    drop(o);
    chain.reset_unpersisted();
    let dir = jdir(&tmp);
    let mut o = Orchestrator::resume(cfg(&tmp, &sched), chain.clone()).unwrap();
    let next = rec_count(&dir);
    fs::create_dir(rec_path(&dir, next)).unwrap();
    let e = o.run_turn(&req).map(|c| c.turn);
    println!("Q1b run2 with blocked fencing record={e:?}");
    println!("Q1b marker={} is_fenced={} quarantined={} closed={} status={:?}", dir.join(FENCE_MARKER).exists(),
        o.journal().unwrap().is_fenced(), o.journal().unwrap().is_quarantined(), o.journal().unwrap().is_closed(), o.attempt_status());
    let n = rec_count(&dir);
    println!("Q1b run3 same handle={:?} records_written={}", o.run_turn(&req).map(|c| c.turn), rec_count(&dir) - n);
    println!("Q1b finish same handle={:?}", o.finish().map(|f| f.last_turn));
    drop(o);
    fs::remove_dir(rec_path(&dir, next)).unwrap();
    println!("Q1b verify before resume={}", verify(&dir));
    println!("Q1b resume={}", status(&tmp, &chain, &sched));
    println!("Q1b verify after resume={}", verify(&dir));
    println!("Q1b reload={}", reload(tmp.path(), &hdr()));
}

// Q1c: op quarantine path via the orchestrator (op QUARANTINED then ATTEMPT_CLOSED) where the
// QUARANTINED record write fails first; the same handle retries quarantine via a direct API call
// sequence identical to Orchestrator::quarantine (transition QUARANTINED, then close).
#[test]
fn q1c_quarantine_op_then_close_and_retry() {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let sched = schedule(&[]);
    let tmp = TempDir::new("q1c");
    let chain = chain_for(&w);
    chain.perturb_next_out(1); // receipt divergence => quarantine(Some(op))
    let dir = jdir(&tmp);
    let mut o = Orchestrator::create(cfg(&tmp, &sched), chain.clone()).unwrap();
    let e = o.run_turn(&req);
    println!("Q1c run={:?}", e.as_ref().map(|c| c.turn).map_err(|e| format!("{e:?}")));
    let tail: Vec<_> = o.journal().unwrap().records().iter().rev().take(2).map(|r| (r.kind, r.to)).collect();
    println!("Q1c tail={tail:?} status={:?}", o.attempt_status());
    drop(o);
    println!("Q1c verify={} resume={}", verify(&dir), status(&tmp, &chain, &sched));

    // Same op path, failing QUARANTINED write, then direct retry of the orchestrator's two writes.
    let tmp = TempDir::new("q1c2");
    let chain = chain_for(&w);
    chain.perturb_next_out(1);
    let dir = jdir(&tmp);
    let mut o = Orchestrator::create(cfg(&tmp, &sched), chain.clone()).unwrap();
    // Interrupt right after mining so the next run resolves and quarantines.
    o.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::AfterMined));
    println!("Q1c2 run1={:?}", o.run_turn(&req).map(|c| c.turn).map_err(|e| format!("{e:?}")));
    drop(o);
    let mut o = Orchestrator::resume(cfg(&tmp, &sched), chain.clone()).unwrap();
    let next = rec_count(&dir);
    fs::create_dir(rec_path(&dir, next)).unwrap();
    println!("Q1c2 run2 blocked={:?}", o.run_turn(&req).map(|c| c.turn).map_err(|e| format!("{e:?}")));
    println!("Q1c2 marker={} fenced={} quarantined={}", dir.join(FENCE_MARKER).exists(), o.journal().unwrap().is_fenced(),
        o.journal().unwrap().is_quarantined());
    drop(o);
    fs::remove_dir(rec_path(&dir, next)).unwrap();
    let j = Journal::open_existing(tmp.path(), &hdr()).unwrap();
    println!("Q1c2 reopened closed={} fenced={} last={:?}", j.is_closed(), j.is_fenced(),
        j.records().last().map(|x| (x.kind, x.body.get("restoredFrom").cloned())));
    drop(j);
    println!("Q1c2 verify={}", verify(&dir));

    // Direct-API retry on one handle: marker published, QUARANTINED fails, retry QUARANTINED, then close.
    let tmp = TempDir::new("q1c3");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    let op = OperationId([3; 32]);
    j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
    j.transition(&op, State::Prepared, json!({"op": {"opId": op.hex(), "turn": 2, "pool": "RAW"}, "planDigest": "plan",
        "planOpIndex": 0, "prevStateDigest": "p", "nextStateDigest": "n"})).unwrap();
    let next = j.records().len();
    fs::create_dir(rec_path(&dir, next)).unwrap();
    println!("Q1c3 quarantine#1={:?}", r(j.transition(&op, State::Quarantined, fence())));
    fs::remove_dir(rec_path(&dir, next)).unwrap();
    println!("Q1c3 retry QUARANTINED={:?}", r(j.transition(&op, State::Quarantined, fence())));
    println!("Q1c3 then fencing close={:?}",
        r(j.append_turn(RecordKind::AttemptClosed, None, json!({"reasonCode": "JOURNAL_CORRUPT", "evidence": "y"}))));
    println!("Q1c3 marker content={}", String::from_utf8_lossy(&fs::read(dir.join(FENCE_MARKER)).unwrap()));
    drop(j);
    println!("Q1c3 verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
}

// ----------------------------------------------------------------------------------------------------
// Q2: every record kind the orchestrator writes, across ops, a shock, a zero-op Turn, OUTCOME_UNKNOWN,
// interrupted recovery and finish: census of envelope shapes + verify + reload + resume Completed.
#[test]
fn q2_orchestrator_envelope_census_full_match() {
    let mut w = world(10_000_000);
    let sched = schedule(&[(2, false, 10)]);
    let tmp = TempDir::new("q2");
    let chain = chain_for(&w);
    let dir = jdir(&tmp);
    // Turn 2: swap RAW, swap PART, scheduled shock; crash after the first broadcast, then resume.
    let req2 = w.request(&[vec![swap("RAW", "buy", 100_400, 1), swap("PART", "sell", 7, 0)]], Some(("drain", 10)));
    let mut o = Orchestrator::create(cfg(&tmp, &sched), chain.clone()).unwrap();
    o.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::AfterBroadcast));
    println!("Q2 t2 interrupted={:?}", o.run_turn(&req2).map(|c| c.turn).map_err(|e| format!("{e:?}")));
    drop(o);
    let mut o = Orchestrator::resume(cfg(&tmp, &sched), chain.clone()).unwrap();
    let out = o.run_turn(&req2).unwrap();
    println!("Q2 t2 ops={}", out.op_ids.len());
    w.commit(&out.output);
    // Turn 3: zero operations.
    let req3 = w.request(&[vec![]], None);
    let out = o.run_turn(&req3).unwrap();
    println!("Q2 t3 ops={}", out.op_ids.len());
    w.commit(&out.output);
    // Turn 4: one op, OUTCOME_UNKNOWN (timeout after accept), then the retry settles it.
    chain.timeout_next_broadcast_after_accept();
    let req4 = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    println!("Q2 t4 run1={:?}", o.run_turn(&req4).map(|c| c.turn).map_err(|e| format!("{e:?}")));
    let out = o.run_turn(&req4).unwrap();
    println!("Q2 t4 ops={}", out.op_ids.len());
    w.commit(&out.output);
    // Replay of committed Turn 3 (zero-op) after deleting its checkpoint, before finish.
    let t3: Vec<_> = fs::read_dir(dir.join("turn")).unwrap().map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("000003-")).collect();
    for p in &t3 { fs::remove_file(p).unwrap(); }
    drop(o);
    let mut o = Orchestrator::resume(cfg(&tmp, &sched), chain.clone()).unwrap();
    println!("Q2 finish with t3 unpublished={:?}", o.finish().map(|f| f.last_turn).map_err(|e| format!("{e:?}")));
    println!("Q2 resume_turn(3) replay={:?}", o.resume_turn(3).map(|c| c.turn).map_err(|e| format!("{e:?}")));
    println!("Q2 finish={:?} status={:?}", o.finish().map(|f| f.last_turn).map_err(|e| format!("{e:?}")), o.attempt_status());
    drop(o);
    let (census, bad) = envelope_census(&dir);
    for (shape, n) in &census { println!("Q2 census {shape}: {n}"); }
    println!("Q2 envelope violations={bad:?}");
    println!("Q2 verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
    println!("Q2 resume={}", status(&tmp, &chain, &sched));
}

// ----------------------------------------------------------------------------------------------------
// Q3: Publications::Committed on reload of FINISHED journals: multi-Turn legit FINISHED resumes Completed;
// a fenced (non-FINISHED close) journal with a lost zero-op checkpoint keeps loading (Fenced).
#[test]
fn q3_closed_journal_publication_scope() {
    let mut w = world(10_000_000);
    let sched = schedule(&[]);
    let tmp = TempDir::new("q3");
    let chain = chain_for(&w);
    let dir = jdir(&tmp);
    let mut o = Orchestrator::create(cfg(&tmp, &sched), chain.clone()).unwrap();
    for intents in [vec![], vec![swap("RAW", "buy", 100_400, 1)], vec![]] {
        let out = o.run_turn(&w.request(&[intents], None)).unwrap();
        w.commit(&out.output);
    }
    println!("Q3 finish={:?}", o.finish().map(|f| f.last_turn).map_err(|e| format!("{e:?}")));
    drop(o);
    println!("Q3 verify={} resume={}", verify(&dir), status(&tmp, &chain, &sched));
    // Lose Turn 2 (zero-op, not the last) checkpoint.
    for e in fs::read_dir(dir.join("turn")).unwrap() {
        let p = e.unwrap().path();
        if p.file_name().unwrap().to_string_lossy().starts_with("000002-") { fs::remove_file(p).unwrap(); }
    }
    println!("Q3 after losing t2: verify={} resume={}", verify(&dir), status(&tmp, &chain, &sched));

    // Fenced journal (quarantined close) with a lost zero-op checkpoint.
    let mut w = world(10_000_000);
    let tmp = TempDir::new("q3f");
    let chain = chain_for(&w);
    let dir = jdir(&tmp);
    let mut o = Orchestrator::create(cfg(&tmp, &sched), chain.clone()).unwrap();
    let out = o.run_turn(&w.request(&[vec![]], None)).unwrap();
    w.commit(&out.output);
    chain.perturb_next_out(1);
    println!("Q3f t3 run={:?}", o.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None)).map(|c| c.turn).map_err(|e| format!("{e:?}")));
    drop(o);
    for e in fs::read_dir(dir.join("turn")).unwrap() { fs::remove_file(e.unwrap().path()).unwrap(); }
    println!("Q3f verify={} resume={}", verify(&dir), status(&tmp, &chain, &sched));
}

// ----------------------------------------------------------------------------------------------------
// Q4: marker race end states (marker created right after the per-append stat): non-fencing record and
// FINISHED. Also a marker that is a directory, and open_for_tests over a marker with no records.
#[test]
fn q4_marker_race_end_states() {
    // (a) PLAN_COMPUTED written, then marker appears (as if created between stat and write).
    let tmp = TempDir::new("q4a");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
    fs::write(dir.join(FENCE_MARKER), canon(&fence())).unwrap();
    println!("Q4a next append={:?}", r(j.append_turn(RecordKind::TurnCommitted, Some(2),
        json!({"applicationId": "a", "stateDigest": "s", "planDigest": "p", "checkpointSha256": "c"}))));
    drop(j);
    println!("Q4a verify before reload={}", verify(&dir));
    println!("Q4a reload={}", reload(tmp.path(), &hdr()));
    println!("Q4a verify after reload={}", verify(&dir));

    // (b) a legit FINISHED via the orchestrator, then marker appears.
    let mut w = world(10_000_000);
    let sched = schedule(&[]);
    let tmp = TempDir::new("q4b");
    let chain = chain_for(&w);
    let dir = jdir(&tmp);
    let mut o = Orchestrator::create(cfg(&tmp, &sched), chain.clone()).unwrap();
    let out = o.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None)).unwrap();
    w.commit(&out.output);
    println!("Q4b finish={:?}", o.finish().map(|f| f.last_turn).map_err(|e| format!("{e:?}")));
    drop(o);
    fs::write(dir.join(FENCE_MARKER), canon(&fence())).unwrap();
    println!("Q4b verify={} reload={} resume={}", verify(&dir), reload(tmp.path(), &hdr()), status(&tmp, &chain, &sched));

    // (c) marker path is a directory.
    let tmp = TempDir::new("q4c");
    let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    fs::create_dir(dir.join(FENCE_MARKER)).unwrap();
    println!("Q4c is_fenced={} append={:?}", j.is_fenced(), r(j.append_turn(RecordKind::FramesSealed, Some(2), frames())));
    println!("Q4c fencing close={:?}", r(j.append_turn(RecordKind::AttemptClosed, None, fence())));
    drop(j);
    println!("Q4c verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));

    // (d) open_for_tests over a marker with no records (behaviour change of A-2 at ATTEMPT_OPEN).
    let tmp = TempDir::new("q4d");
    let dir = tmp.path().join(hex::encode(identity(6).attempt_id));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(FENCE_MARKER), canon(&fence())).unwrap();
    println!("Q4d open_for_tests={:?}", Journal::open_for_tests(tmp.path(), &hdr()).map(|j| j.records().len()));
    println!("Q4d create={:?}", Journal::create(tmp.path(), &hdr()).map(|j| j.records().len()));
    println!("Q4d open_existing={:?}", Journal::open_existing(tmp.path(), &hdr()).map(|j| j.records().len()));
    println!("Q4d rec files after={}", rec_count(&dir));
}

// ----------------------------------------------------------------------------------------------------
// Q5: A-3 forged variants beyond review_r3d (tail records, rehashed): verifier and reload.
#[test]
fn q5_envelope_variants() {
    let a = OperationId([3; 32]);
    let variants: Vec<(&str, RecordKind, Option<u32>, Option<String>, Option<State>, Option<State>, Value)> = vec![
        ("opId on ATTEMPT_CLOSED", RecordKind::AttemptClosed, None, Some(a.hex()), None, None, fence()),
        ("to on ATTEMPT_CLOSED", RecordKind::AttemptClosed, None, None, None, Some(State::Quarantined), fence()),
        ("from on PLAN_COMPUTED", RecordKind::PlanComputed, Some(2), None, Some(State::Prepared), None, plan()),
        ("turn 0 on OP_TRANSITION", RecordKind::OpTransition, Some(0), Some(a.hex()), None, Some(State::Prepared),
            json!({"op": {"opId": a.hex(), "turn": 2, "pool": "RAW"}, "planDigest": "plan", "planOpIndex": 0,
                "prevStateDigest": "p", "nextStateDigest": "n"})),
        ("control PLAN_COMPUTED", RecordKind::PlanComputed, Some(2), None, None, None, plan()),
        ("control PREPARED", RecordKind::OpTransition, None, Some(a.hex()), None, Some(State::Prepared),
            json!({"op": {"opId": a.hex(), "turn": 2, "pool": "RAW"}, "planDigest": "plan", "planOpIndex": 0,
                "prevStateDigest": "p", "nextStateDigest": "n"})),
    ];
    for (name, kind, turn, op, from, to, body) in variants {
        let tmp = TempDir::new("q5");
        let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
        let dir = j.dir().to_path_buf();
        j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
        if kind == RecordKind::OpTransition {
            j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
        }
        drop(j);
        forge(&dir, kind, turn, op, from, to, body);
        println!("Q5 [{name}] verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
    }
    // turn on ATTEMPT_OPEN (seq 0): build a fresh journal, rewrite record 0 with turn=2, rehash, re-chain nothing after.
    let tmp = TempDir::new("q5-open");
    let j = Journal::create(tmp.path(), &hdr()).unwrap();
    let dir = j.dir().to_path_buf();
    let mut v = j.records()[0].to_json();
    drop(j);
    v["turn"] = json!(2);
    v.as_object_mut().unwrap().remove("recordHash");
    v["recordHash"] = json!(hex32(&sha256(&[canon(&v).as_bytes()])));
    fs::write(rec_path(&dir, 0), canon(&v)).unwrap();
    println!("Q5 [turn on ATTEMPT_OPEN] verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
}

// ----------------------------------------------------------------------------------------------------
// Q6: checkpointSha256 type edge cases on append; exactly-once with a string but wrong digest.
#[test]
fn q6_checkpoint_digest_edges() {
    for digest in [json!(""), json!("not-hex"), json!(["0x00"]), json!({"a": 1}), json!(true)] {
        let tmp = TempDir::new("q6");
        let mut j = Journal::create(tmp.path(), &hdr()).unwrap();
        j.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
        j.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
        let c = r(j.append_turn(RecordKind::TurnCommitted, Some(2),
            json!({"applicationId": "a", "stateDigest": "s", "planDigest": "p", "checkpointSha256": digest.clone()})));
        let f = r(j.append_turn(RecordKind::AttemptClosed, None, fin()));
        let dir = j.dir().to_path_buf();
        drop(j);
        println!("Q6 [{digest}] commit={c:?} finished={f:?} verify={} reload={}", verify(&dir), reload(tmp.path(), &hdr()));
    }
}
