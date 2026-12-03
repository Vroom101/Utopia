use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use match_runner::coordinator::{Adapter, Candidate, Checkpoint, Coordinator, Status};
use match_runner::{Result, RunnerError};
use serde_json::{Value, json};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!("phase-b-recovery-{}-{}", std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn open(&self, keys: &[&str], workers: usize) -> Result<Coordinator> {
        Coordinator::open(&self.0, &json!({"plan":"synthetic", "image":"a", "config":"b"}),
            keys.iter().map(|key| (key.to_string(), json!({"seed": key}))).collect(), workers)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[derive(Default)]
struct Double {
    calls: Mutex<Vec<(String, Value, u8)>>,
    finished: (Mutex<Vec<String>>, Condvar),
    mode: &'static str,
    change: AtomicBool,
}

impl Adapter for Double {
    fn check_binding(&self) -> Result<()> {
        if self.change.load(Ordering::SeqCst) {
            return Err(RunnerError::new("IMAGE_OR_CONFIG_CHANGED", "synthetic binding mismatch"));
        }
        Ok(())
    }

    fn execute(&self, key: &str, input: &Value, attempt: u8, _work: &Path) -> Result<Candidate> {
        self.calls.lock().unwrap().push((key.into(), input.clone(), attempt));
        match self.mode {
            "crash" => return Err(RunnerError::new("WORKER_EXIT", "synthetic crash before evidence")),
            "cap" => return Err(RunnerError::new("RESOURCE_INTERRUPTED", "synthetic Job cap interruption")),
            "void" => return self.void_attempt(key, input, attempt, "HOST_CRASH"),
            "order" => {
                let (done, ready) = &self.finished;
                let mut done = done.lock().unwrap();
                if key == "a" {
                    let (next, _) = ready.wait_timeout_while(done, Duration::from_secs(3), |done| done.is_empty()).unwrap();
                    done = next;
                }
                done.push(key.into());
                ready.notify_all();
            }
            _ => {}
        }
        Ok(Candidate { files: BTreeMap::from([("score".into(), b"-350".to_vec())]), void_reason: None })
    }

    fn replay(&self, _key: &str, _input: &Value, _attempt: u8, candidate: &Candidate, _prior: &[Candidate], _work: &Path) -> Result<()> {
        if self.mode == "disagree" || candidate.files["score"] == b"forged" {
            return Err(RunnerError::new("VERIFIER_DISAGREEMENT", "synthetic independent mismatch"));
        }
        Ok(())
    }

    fn void_attempt(&self, _key: &str, _input: &Value, _attempt: u8, reason: &str) -> Result<Candidate> {
        Ok(Candidate { files: BTreeMap::from([("score".into(), b"no outcome".to_vec())]), void_reason: Some(reason.into()) })
    }
}

fn stop_at(point: Checkpoint) -> impl Fn(&str, u8, Checkpoint) -> bool {
    move |_, _, current| current == point
}

fn carry_on(_: &str, _: u8, _: Checkpoint) -> bool {
    false
}

fn interrupted(c: &Coordinator, d: &Double, point: Checkpoint) {
    assert_eq!(c.run(d, stop_at(point)).unwrap()["a"], Status::Interrupted(1));
}

#[test]
fn interruption_before_launch_reuses_unlaunched_reservation() {
    let dir = Scratch::new();
    let d = Double::default();
    interrupted(&dir.open(&["a"], 1).unwrap(), &d, Checkpoint::Reserved);
    assert!(d.calls.lock().unwrap().is_empty());
    assert_eq!(dir.open(&["a"], 1).unwrap().run(&d, carry_on).unwrap()["a"], Status::Complete(1));
    assert_eq!(d.calls.lock().unwrap()[0].2, 1);
}

#[test]
fn worker_crash_blocks_until_reconciled() {
    let dir = Scratch::new();
    let crash = Double { mode: "crash", ..Default::default() };
    assert_eq!(dir.open(&["a"], 1).unwrap().run(&crash, carry_on).unwrap()["a"], Status::Interrupted(1));
    let clean = Double::default();
    let resumed = dir.open(&["a"], 1).unwrap();
    assert_eq!(resumed.run(&clean, carry_on).unwrap()["a"], Status::Interrupted(1));
    assert!(clean.calls.lock().unwrap().is_empty());
    resumed.reconcile(&clean, "a", "HOST_CRASH", "confirmed abnormal worker exit").unwrap();
    assert_eq!(resumed.run(&clean, carry_on).unwrap()["a"], Status::Complete(2));
    assert_eq!(clean.calls.lock().unwrap()[0].1, crash.calls.lock().unwrap()[0].1);
}

fn resume_published_or_staged(point: Checkpoint) {
    let dir = Scratch::new();
    let d = Double::default();
    interrupted(&dir.open(&["a"], 1).unwrap(), &d, point);
    let resumed = dir.open(&["a"], 1).unwrap();
    assert_eq!(resumed.run(&d, carry_on).unwrap()["a"], Status::Complete(1));
    assert_eq!(d.calls.lock().unwrap().len(), 1);
}

#[test]
fn crash_after_evidence_write_recovers_sealed_bytes() {
    resume_published_or_staged(Checkpoint::EvidenceWritten);
}

#[test]
fn crash_on_either_side_of_atomic_publication() {
    resume_published_or_staged(Checkpoint::BeforePublish);
    resume_published_or_staged(Checkpoint::AfterPublish);
}

#[test]
fn crash_before_completion_journal_persistence() {
    resume_published_or_staged(Checkpoint::BeforeAdmission);
}

#[test]
fn restart_with_existing_completed_bytes_does_not_reexecute() {
    let dir = Scratch::new();
    let d = Double::default();
    for _ in 0..2 {
        assert_eq!(dir.open(&["a"], 1).unwrap().run(&d, carry_on).unwrap()["a"], Status::Complete(1));
    }
    assert_eq!(d.calls.lock().unwrap().len(), 1);
}

#[test]
fn duplicate_reservation_is_exclusive() {
    let dir = Scratch::new();
    let d = Double::default();
    let c = dir.open(&["a"], 2).unwrap();
    interrupted(&c, &d, Checkpoint::Reserved);
    assert_eq!(dir.open(&["a"], 2).err().expect("duplicate coordinator must be excluded").code, "COORDINATOR_BUSY");
    assert_eq!(c.run(&d, carry_on).unwrap()["a"], Status::Complete(1));
}

#[test]
fn conflicting_duplicate_completion_cannot_replace_final() {
    let dir = Scratch::new();
    let d = Double::default();
    interrupted(&dir.open(&["a"], 1).unwrap(), &d, Checkpoint::AfterPublish);
    let attempt = dir.0.join("keys/a/1");
    let duplicate = attempt.join("pending-conflict");
    fs::create_dir(&duplicate).unwrap();
    fs::copy(attempt.join("final/seal.json"), duplicate.join("seal.json")).unwrap();
    fs::write(duplicate.join("score"), b"forged").unwrap();
    let result = dir.open(&["a"], 1).unwrap().run(&d, carry_on).unwrap();
    assert!(matches!(result["a"], Status::Rejected(_)));
    assert_eq!(fs::read(attempt.join("final/score")).unwrap(), b"-350");
}

#[test]
fn out_of_order_worker_completion_preserves_key_order() {
    let dir = Scratch::new();
    let d = Double { mode: "order", ..Default::default() };
    let result = dir.open(&["a", "b"], 2).unwrap().run(&d, carry_on).unwrap();
    assert_eq!(*d.finished.0.lock().unwrap(), ["b", "a"]);
    assert_eq!(result.into_iter().collect::<Vec<_>>(), [("a".into(), Status::Complete(1)), ("b".into(), Status::Complete(1))]);
}

#[test]
fn unfavorable_valid_result_is_final() {
    let dir = Scratch::new();
    let d = Double::default();
    assert_eq!(dir.open(&["a"], 1).unwrap().run(&d, carry_on).unwrap()["a"], Status::Complete(1));
    assert_eq!(fs::read(dir.0.join("keys/a/1/final/score")).unwrap(), b"-350");
    assert_eq!(d.calls.lock().unwrap().len(), 1);
}

#[test]
fn changed_executable_or_configuration_stops_before_launch() {
    let dir = Scratch::new();
    let d = Double::default();
    interrupted(&dir.open(&["a"], 1).unwrap(), &d, Checkpoint::Reserved);
    d.change.store(true, Ordering::SeqCst);
    assert_eq!(dir.open(&["a"], 1).unwrap().run(&d, carry_on).unwrap_err().code, "IMAGE_OR_CONFIG_CHANGED");
    assert!(d.calls.lock().unwrap().is_empty());
    assert_eq!(dir.open(&["b"], 1).err().expect("changed inventory").code, "COORDINATOR_BINDING");
}

#[test]
fn retry_exhaustion_is_incomplete_after_two_retries() {
    let dir = Scratch::new();
    let d = Double { mode: "void", ..Default::default() };
    for _ in 0..2 {
        assert_eq!(dir.open(&["a"], 1).unwrap().run(&d, carry_on).unwrap()["a"], Status::Exhausted);
    }
    let calls = d.calls.lock().unwrap();
    assert_eq!(calls.iter().map(|c| c.2).collect::<Vec<_>>(), [1, 2, 3]);
    assert!(calls.iter().all(|c| c.1 == calls[0].1));
}

#[test]
fn corrupt_evidence_never_becomes_a_retry() {
    let dir = Scratch::new();
    let d = Double::default();
    interrupted(&dir.open(&["a"], 1).unwrap(), &d, Checkpoint::AfterPublish);
    fs::write(dir.0.join("keys/a/1/final/score"), b"forged").unwrap();
    assert!(matches!(dir.open(&["a"], 1).unwrap().run(&d, carry_on).unwrap()["a"], Status::Rejected(_)));
    assert_eq!(d.calls.lock().unwrap().len(), 1);
}

#[test]
fn resource_cap_interruption_keeps_reservation_unresolved() {
    let dir = Scratch::new();
    let d = Double { mode: "cap", ..Default::default() };
    for _ in 0..2 {
        assert_eq!(dir.open(&["a"], 1).unwrap().run(&d, carry_on).unwrap()["a"], Status::Interrupted(1));
    }
    assert_eq!(d.calls.lock().unwrap().len(), 1);
}

#[test]
fn independent_verifier_disagreement_blocks_admission() {
    let dir = Scratch::new();
    let d = Double { mode: "disagree", ..Default::default() };
    let c = dir.open(&["a"], 1).unwrap();
    for _ in 0..2 {
        assert_eq!(c.run(&d, carry_on).unwrap()["a"], Status::Rejected("VERIFIER_DISAGREEMENT".into()));
    }
    assert_eq!(d.calls.lock().unwrap().len(), 1);
}
