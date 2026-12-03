use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use match_runner::Result;
use match_runner::coordinator::{Adapter, Candidate, Checkpoint, Status};
use match_runner::coordinator::native::Native;
use serde_json::{Value, json};

struct Synthetic<'a> {
    adapter: &'a Native,
    calls: AtomicUsize,
    archive: Option<&'a Path>,
}

fn test_root(prefix: &str) -> PathBuf {
    let base = std::env::var_os("PHASE_F_TEST_ROOT").map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("w3"));
    fs::create_dir_all(&base).unwrap();
    let root = base.join(format!("{prefix}-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    root.canonicalize().unwrap()
}

impl Adapter for Synthetic<'_> {
    fn check_binding(&self) -> Result<()> {
        self.adapter.check_binding()
    }

    fn execute(&self, key: &str, input: &Value, attempt: u8, _work: &Path) -> Result<Candidate> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(archive) = self.archive {
            let path = archive.join(key).join(attempt.to_string()).join("final");
            let mut files = std::collections::BTreeMap::new();
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let name = entry.file_name().into_string().unwrap();
                if name != "seal.json" {
                    files.insert(name, fs::read(entry.path())?);
                }
            }
            return Ok(Candidate { files, void_reason: None });
        }
        self.void_attempt(key, input, attempt, "HOST_CRASH")
    }

    fn replay(&self, _key: &str, _input: &Value, _attempt: u8, _candidate: &Candidate, _prior: &[Candidate], _work: &Path) -> Result<()> {
        Ok(())
    }

    fn void_attempt(&self, key: &str, input: &Value, attempt: u8, reason: &str) -> Result<Candidate> {
        self.adapter.void_attempt(key, input, attempt, reason)
    }
}

#[test]
fn bound_synthetic_epoch_resumes_and_publishes_identical_seal() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let workspace = repo.parent().unwrap();
    let root = test_root("synthetic");
    let source = workspace.join("reports/formal_dev_readiness/B3_CORRECTNESS_IDENTITIES.json");
    let mut spec: Value = serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
    spec["plan"]["epoch"] = json!("3900000777");
    let canonical = canonical_codec::canonicalize_json(&serde_json::to_vec(&spec["plan"]).unwrap()).unwrap();
    let plan = canonical_codec::offline::Plan::parse(&canonical).unwrap();
    spec["planSha256"] = json!(plan.sha256);
    let file = root.join("synthetic-spec.json");
    fs::write(&file, serde_json::to_vec(&spec).unwrap()).unwrap();
    let native = Native::load(&file).unwrap();
    let adapter = Synthetic { adapter: &native, calls: AtomicUsize::new(0), archive: None };
    assert_eq!(native.inventory().unwrap().len(), 3);
    {
        let coordinator = native.open(&root, 1).unwrap();
        let state = coordinator.run(&adapter, |_, _, step| step == Checkpoint::Reserved).unwrap();
        assert_eq!(state.values().next(), Some(&Status::Interrupted(1)));
        assert_eq!(adapter.calls.load(Ordering::SeqCst), 0);
    }
    let coordinator = native.open(&root, 1).unwrap();
    let state = coordinator.run(&adapter, |_, _, step| step == Checkpoint::Admitted).unwrap();
    assert_eq!(state.values().next(), Some(&Status::Interrupted(1)));
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 1);
    let first = native.export_sealed(&coordinator, &root).unwrap();
    assert_eq!(first, native.export_sealed(&coordinator, &root).unwrap());
    assert_eq!(first["coverageComplete"], false);
    assert_eq!(first["inventorySha256"].as_str().unwrap().len(), 64);
    println!("SYNTHETIC_EXPORT_ROOT={}", root.display());
}

#[test]
fn retained_completion_double_publishes_complete_seal() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let workspace = repo.parent().unwrap();
    let source = workspace.join("reports/formal_dev_readiness/B3_CORRECTNESS_IDENTITIES.json");
    let native = Native::load(&source).unwrap();
    let archive = workspace.join("logs/phaseB/serial/keys");
    let adapter = Synthetic { adapter: &native, calls: AtomicUsize::new(0), archive: Some(&archive) };
    let root = test_root("archived-double");
    let coordinator = native.open(&root, 2).unwrap();
    assert!(coordinator.run(&adapter, |_, _, _| false).unwrap().values().all(|state| *state == Status::Complete(1)));
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 3);
    let seal = native.export_sealed(&coordinator, &root).unwrap();
    assert_eq!(seal["coverageComplete"], true);
    assert_eq!(seal, native.export_sealed(&coordinator, &root).unwrap());
    assert!(coordinator.run(&adapter, |_, _, _| false).unwrap().values().all(|state| *state == Status::Complete(1)));
    assert_eq!(adapter.calls.load(Ordering::SeqCst), 3);
    println!("ARCHIVED_DOUBLE_EXPORT_ROOT={}", root.display());
}
