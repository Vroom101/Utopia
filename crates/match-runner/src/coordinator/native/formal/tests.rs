use super::*;
use crate::util::canon;
use std::sync::atomic::{AtomicUsize, Ordering};

const REGISTER: &str = "reports/formal_dev_readiness/FINAL_EXECUTION_IDENTITY_REGISTER_rev3.json";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn temporary_run() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let base = std::env::var_os("PHASE_F_TEST_ROOT").map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("w3"));
    fs::create_dir_all(&base).unwrap();
    let root = base.join(format!("formal-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap();
    root.canonicalize().unwrap()
}

fn spec(root: &Path, synthetic: bool) -> PathBuf {
    let workspace = workspace();
    let mut spec = read(&workspace.join("reports/formal_dev_readiness/B3_CORRECTNESS_IDENTITIES.json"));
    let reviewed = read(&workspace.join("reports/owner_review/FORMAL_DEV_SCHEDULE_MANIFEST.json"));
    spec["plan"] = reviewed["plan"].clone();
    if synthetic {
        spec["plan"]["epoch"] = json!(SYNTHETIC_EPOCH.to_string());
    }
    let plan = canonical_codec::offline::Plan::parse(&canon(&spec["plan"]).unwrap()).unwrap();
    spec["planSha256"] = json!(plan.sha256);
    spec["armRootSha256"] = json!(plan.arm("ordinary").unwrap().root_sha256);
    spec["epoch"] = json!(plan.epoch.to_string());
    spec["executionIdentityRegisterPath"] = json!(workspace.join(REGISTER));
    let file = root.join("inputs.json");
    fs::write(&file, canon(&spec).unwrap()).unwrap();
    file
}

fn claim(native: &Native, root: &Path) -> Value {
    assert_eq!(native.plan.epoch, SYNTHETIC_EPOCH);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    json!({
        "decision": "SYNTHETIC_FORMAL_TEST_ONLY",
        "planSha256": native.plan.sha256,
        "armRootSha256": native.plan.arm("ordinary").unwrap().root_sha256,
        "specRawSha256": native.spec_file.sha,
        "coordinatorExecutableSha256": raw_sha(&fs::read(std::env::current_exe().unwrap()).unwrap()),
        "runDirectory": root.to_str().unwrap(),
        "workers": 2,
        "notBeforeUnixSeconds": now - 60,
        "dispatchDeadlineUnixSeconds": now + 1800,
        "expiresAtUnixSeconds": now + 2400,
    })
}

fn write_claim(root: &Path, value: &Value) -> PathBuf {
    assert_eq!(value["decision"], "SYNTHETIC_FORMAL_TEST_ONLY");
    assert_ne!(value["planSha256"], PLAN);
    let file = root.join("synthetic-claim.json");
    fs::write(&file, canon(value).unwrap()).unwrap();
    file
}

#[test]
fn synthetic_claim_requires_exact_register_digest() {
    let root = temporary_run();
    let native = Native::load(&spec(&root, true)).unwrap();
    let no_register = claim(&native, &root);
    let mut wrong_register = no_register.clone();
    wrong_register["executionIdentityRegisterSha256"] = json!("0".repeat(64));
    let outcomes = [no_register, wrong_register].map(|value| {
        Authorization::load(&native, &root, &write_claim(&root, &value)).err().map(|err| err.code)
    });
    assert_eq!(outcomes, [Some("FORMAL_EXECUTION_NOT_AUTHORIZED"); 2]);
}

#[test]
fn valid_synthetic_claim_binds_raw_rev3_register() {
    let root = temporary_run();
    let native = Native::load(&spec(&root, true)).unwrap();
    let mut bound = claim(&native, &root);
    bound["executionIdentityRegisterSha256"] = json!(raw_sha(&fs::read(workspace().join(REGISTER)).unwrap()));
    let native = native.authorize_formal(&root, &write_claim(&root, &bound))
        .unwrap_or_else(|error| panic!("valid synthetic register claim refused: {error}"));
    assert!(native.authorization.as_ref().unwrap().remaining(true).is_ok());
    assert_eq!(native.worker(KEY0, 1, &root).unwrap_err().code, "FORMAL_EXECUTION_NOT_AUTHORIZED");
    assert!(!root.join("native-match-started.json").exists());
}

mod synthetic;

use crate::coordinator::Candidate;
use crate::play::Played;
use std::fs::File;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

const BOUNDED_SHA: &str = "580a9169967b1d57c7f998ad60a0e931f7abcf9050cb10fae125107dd9500980";
const KEY0: &str = "ordinary-000000";

fn verified_binary() -> &'static Path {
    static IMAGE: OnceLock<PathBuf> = OnceLock::new();
    IMAGE.get_or_init(|| {
        let image = workspace().join(format!("logs/phaseD/verifier-{BOUNDED_SHA}.exe"));
        assert_eq!(raw_sha(&fs::read(&image).unwrap()), BOUNDED_SHA);
        image
    })
}

fn approval(native: &Native, root: &Path) -> PathBuf {
    let mut value = claim(native, root);
    value["executionIdentityRegisterSha256"] = json!(raw_sha(&fs::read(workspace().join(REGISTER)).unwrap()));
    write_claim(root, &value)
}

#[derive(Default)]
struct DispatchLog {
    calls: Mutex<BTreeMap<String, Vec<u8>>>,
    running: AtomicUsize,
    max_running: AtomicUsize,
}

struct Active<'a>(&'a AtomicUsize);

impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Double<'a> {
    native: &'a Native,
    log: &'a DispatchLog,
    crash: bool,
    retry: bool,
    reject: Option<&'a str>,
    dispatch_now: Option<SystemTime>,
    fixtures: Option<PathBuf>,
}

impl<'a> Double<'a> {
    fn new(native: &'a Native, log: &'a DispatchLog) -> Self {
        Self { native, log, crash: false, retry: false, reject: None, dispatch_now: None,
            fixtures: std::env::var_os("PHASE_F_SYNTHETIC_FIXTURES").map(PathBuf::from) }
    }
}

impl Adapter for Double<'_> {
    fn check_binding(&self) -> Result<()> {
        self.native.check_binding()
    }

    fn before_launch(&self) -> Result<()> {
        self.native.authorization.as_ref().unwrap()
            .remaining_at(true, self.dispatch_now.unwrap_or_else(SystemTime::now)).map(|_| ())
    }

    fn execute(&self, key: &str, input: &Value, attempt: u8, _work: &Path) -> Result<Candidate> {
        assert_eq!(self.native.execution_mode(), "SYNTHETIC_FORMAL_TEST_ONLY");
        let running = self.log.running.fetch_add(1, Ordering::SeqCst) + 1;
        let _active = Active(&self.log.running);
        self.log.max_running.fetch_max(running, Ordering::SeqCst);
        self.log.calls.lock().unwrap().entry(key.into()).or_default().push(attempt);
        if self.crash && key == KEY0 {
            return Err(error("WORKER_EXIT", "synthetic worker interruption after launch record"));
        }
        if self.retry && key == KEY0 {
            return self.void_attempt(key, input, attempt, "HOST_CRASH");
        }

        // Rotations change the assignments and manifest, while the Scenario/Tier
        // dynamics of this double depend only on the Scenario seed and Tier.
        static PLAYED: [OnceLock<Played>; 72] = [const { OnceLock::new() }; 72];
        let context = self.native.context(key, attempt)?;
        let mut files = if let Some(fixtures) = &self.fixtures {
            let final_ = fixtures.join(key).join(attempt.to_string()).join("final");
            let files = super::super::WIRE_FILES.iter().chain(&super::super::HOST_FILES).map(|name| {
                Ok((name.to_string(), fs::read(final_.join(name))?))
            }).collect::<Result<BTreeMap<_, _>>>()?;
            assert_eq!(files["offline-match-manifest.json"], context.manifest_bytes());
            assert_eq!(canonical_codec::parse_json(&files["producer.json"])?["executionMode"],
                "SYNTHETIC_FORMAL_TEST_ONLY");
            files
        } else {
            let manifest = &context.manifest().document;
            let group = context.manifest().match_index() as usize / 6;
            let played = PLAYED[group].get_or_init(|| synthetic::play(&self.native.rules, manifest).unwrap());
            let mut files = super::super::flatten(&context, context.completed_files(played)?)?;
            files.insert("seat-rows.json".into(), canon(&json!(context.seat_rows(played)))?);
            files.insert("producer.json".into(), canon(&json!({"faults": [], "syntheticTimeouts": 6,
                "executionMode": "SYNTHETIC_FORMAL_TEST_ONLY", "nativeProcessSpawns": 0}))?);
            files.insert("delivered.jsonl".into(), Vec::new());
            files
        };
        if self.reject == Some(key) {
            files.get_mut("trace.jsonl").unwrap()[0] = b'!';
        }
        Ok(Candidate { files, void_reason: None })
    }

    fn replay(&self, key: &str, _input: &Value, attempt: u8, candidate: &Candidate, prior: &[Candidate], work: &Path) -> Result<()> {
        self.native.replay_using(key, attempt, candidate, prior, work, |dir| {
            let status = Command::new(verified_binary())
                .stdin(File::open(dir.join("request.json"))?)
                .stdout(File::create_new(dir.join("response.json"))?)
                .stderr(Stdio::null())
                .status()?;
            if !status.success() {
                return Err(error("VERIFIER_PROCESS", status.to_string()));
            }
            Ok(())
        })
    }

    fn void_attempt(&self, key: &str, input: &Value, attempt: u8, reason: &str) -> Result<Candidate> {
        self.native.void_attempt(key, input, attempt, reason)
    }
}

fn authorize(root: &Path, inputs: &Path, claim: &Path) -> Native {
    Native::load(inputs).unwrap().authorize_formal(root, claim).unwrap()
}

fn assert_no_native_worker(root: &Path, calls: &DispatchLog) {
    for (key, attempts) in calls.calls.lock().unwrap().iter() {
        for attempt in attempts {
            let work = root.join("keys").join(key).join(attempt.to_string()).join("worker");
            assert!(!work.join("native-match-started.json").exists());
        }
    }
}

#[test]
fn synthetic_schedule_resumes_all_432_without_duplicates_or_export_drift() {
    let root = temporary_run();
    let input = spec(&root, true);
    let approval = approval(&Native::load(&input).unwrap(), &root);
    let resumed = DispatchLog::default();
    for (key, point) in [(KEY0, Checkpoint::Reserved), ("ordinary-000029", Checkpoint::EvidenceWritten),
        ("ordinary-000151", Checkpoint::AfterPublish), ("ordinary-000301", Checkpoint::Admitted)] {
        let native = authorize(&root, &input, &approval);
        let (statuses, seal) = native.run_formal_with(&root, &Double::new(&native, &resumed),
            |id, _, checkpoint| id == key && checkpoint == point).unwrap();
        assert_eq!(statuses.len(), 432);
        assert_eq!(statuses[key], Status::Interrupted(1));
        assert_eq!(seal["coverageComplete"], false);
    }
    let native = authorize(&root, &input, &approval);
    let (statuses, seal) = native.run_formal_with(&root, &Double::new(&native, &resumed), |_, _, _| false).unwrap();
    assert!(statuses.values().all(|status| *status == Status::Complete(1)));
    assert_eq!(seal["coverageComplete"], true);
    assert_eq!(resumed.max_running.load(Ordering::SeqCst), 2);
    assert_eq!(resumed.calls.lock().unwrap().len(), 432);
    assert!(resumed.calls.lock().unwrap().values().all(|calls| calls.as_slice() == [1]));
    assert_no_native_worker(&root, &resumed);
    drop(native);

    // Reuse the exact root, spec, image and claim anchors for the uninterrupted
    // comparison. Retain the previous evidence under a sibling directory.
    let resumed_root = root.with_extension("resumed");
    super::super::storage::publish(&root, &resumed_root).unwrap();
    fs::create_dir(&root).unwrap();
    fs::copy(resumed_root.join("inputs.json"), &input).unwrap();
    fs::copy(resumed_root.join("synthetic-claim.json"), &approval).unwrap();
    let native = authorize(&root, &input, &approval);
    let uninterrupted = DispatchLog::default();
    let (fresh, fresh_seal) = native.run_formal_with(&root, &Double::new(&native, &uninterrupted), |_, _, _| false).unwrap();
    assert_eq!(fresh, statuses);
    assert_eq!(*uninterrupted.calls.lock().unwrap(), *resumed.calls.lock().unwrap());
    assert_eq!(uninterrupted.max_running.load(Ordering::SeqCst), 2);
    assert_eq!(fresh_seal, seal);
    assert_eq!(fs::read(root.join("sealed-export/seal.json")).unwrap(),
        fs::read(resumed_root.join("sealed-export/seal.json")).unwrap());
    assert_no_native_worker(&root, &uninterrupted);
    println!("SYNTHETIC_FULL_ROOT={} INDEPENDENT_WORKER_LIMIT=2 INVENTORY={}", root.display(), seal["inventorySha256"]);
}

#[test]
fn unresolved_launch_requires_reconciliation_and_retry_limit_survives_restart() {
    let root = temporary_run();
    let input = spec(&root, true);
    let approval = approval(&Native::load(&input).unwrap(), &root);
    let log = DispatchLog::default();
    for crash in [true, false] {
        let native = authorize(&root, &input, &approval);
        let mut adapter = Double::new(&native, &log);
        adapter.crash = crash;
        let (status, _) = native.run_formal_with(&root, &adapter, |_, _, _| false).unwrap();
        assert_eq!(status[KEY0], Status::Interrupted(1));
        assert_eq!(log.calls.lock().unwrap()[KEY0], [1]);
    }
    let native = authorize(&root, &input, &approval);
    let mut retry = Double::new(&native, &log);
    retry.retry = true;
    assert_eq!(native.reconcile_formal_with(&root, &retry, KEY0, "HOST_CRASH", "").unwrap_err().code,
        "COORDINATOR_RECONCILE");
    native.reconcile_formal_with(&root, &retry, KEY0, "HOST_CRASH", "Test double exited before writing a receipt").unwrap();
    let (status, _) = native.run_formal_with(&root, &retry,
        |key, attempt, point| key == KEY0 && attempt == 2 && point == Checkpoint::Admitted).unwrap();
    assert_eq!(status[KEY0], Status::Interrupted(2));
    assert_eq!(log.calls.lock().unwrap()[KEY0], [1, 2]);
    let native = authorize(&root, &input, &approval);
    let mut retry = Double::new(&native, &log);
    retry.retry = true;
    for _ in 0..2 {
        let (status, seal) = native.run_formal_with(&root, &retry, |_, _, _| false).unwrap();
        assert_eq!(status[KEY0], Status::Exhausted);
        assert_eq!(seal["coverageComplete"], false);
        assert_eq!(read(&root.join(seal["directory"].as_str().unwrap()).join("host/dispositions.json"))[KEY0]["state"],
            "RETRIES_EXHAUSTED");
        assert_eq!(log.calls.lock().unwrap()[KEY0], [1, 2, 3]);
    }
    assert_no_native_worker(&root, &log);
}

#[test]
fn absolute_dispatch_deadline_survives_restart_without_a_launch_or_retry() {
    let root = temporary_run();
    let input = spec(&root, true);
    let approval = approval(&Native::load(&input).unwrap(), &root);
    let log = DispatchLog::default();
    let native = authorize(&root, &input, &approval);
    let (status, _) = native.run_formal_with(&root, &Double::new(&native, &log),
        |_, _, point| point == Checkpoint::Reserved).unwrap();
    assert_eq!(status[KEY0], Status::Interrupted(1));
    let deadline = native.authorization.as_ref().unwrap().dispatch_end;
    drop(native);

    let native = authorize(&root, &input, &approval);
    assert_eq!(native.authorization.as_ref().unwrap().dispatch_end, deadline);
    let mut adapter = Double::new(&native, &log);
    adapter.dispatch_now = Some(deadline);
    assert_eq!(native.run_formal_with(&root, &adapter, |_, _, _| false).unwrap_err().code,
        "FORMAL_EXECUTION_NOT_AUTHORIZED");
    assert!(log.calls.lock().unwrap().is_empty());
    let key = root.join("keys").join(KEY0);
    assert!(key.join("1/reserved.json").is_file());
    for path in ["1/launched.json", "1/interrupted.json", "1/reconciled.json", "1/admitted.json", "2"] {
        assert!(!key.join(path).exists(), "{path}");
    }
    let authorization = native.authorization.as_ref().unwrap();
    assert!(authorization.remaining_at(false, deadline).is_ok());
    assert_eq!(authorization.remaining_at(false, authorization.expiry).unwrap_err().code,
        "FORMAL_EXECUTION_NOT_AUTHORIZED");
}

#[test]
fn approval_and_register_bytes_are_rechecked_before_launch() {
    let root = temporary_run();
    let inputs = spec(&root, true);
    let register = root.join("test-register.json");
    fs::copy(workspace().join(REGISTER), &register).unwrap();
    let mut spec = read(&inputs);
    spec["executionIdentityRegisterPath"] = json!(register);
    fs::write(&inputs, canon(&spec).unwrap()).unwrap();
    let approval = approval(&Native::load(&inputs).unwrap(), &root);
    let native = authorize(&root, &inputs, &approval);
    let log = DispatchLog::default();
    let double = Double::new(&native, &log);
    for path in [&register, &approval] {
        let bytes = fs::read(path).unwrap();
        let mut mutated = bytes.clone();
        mutated.push(b' ');
        fs::write(path, mutated).unwrap();
        assert_eq!(double.before_launch().unwrap_err().code, "FORMAL_EXECUTION_NOT_AUTHORIZED");
        fs::write(path, bytes).unwrap();
        double.before_launch().unwrap();
    }
}

#[test]
fn late_independent_replay_failure_leaves_an_incomplete_sealed_population() {
    let root = temporary_run();
    let input = spec(&root, true);
    let approval = approval(&Native::load(&input).unwrap(), &root);
    let log = DispatchLog::default();
    let native = authorize(&root, &input, &approval);
    let mut double = Double::new(&native, &log);
    let last = "ordinary-000006";
    double.reject = Some(last);
    let (status, seal) = native.run_formal_with(&root, &double, |_, _, _| false).unwrap();
    assert_eq!(status[last], Status::Rejected("VERIFIER_DISAGREEMENT".into()));
    assert!(status.values().filter(|s| **s == Status::Complete(1)).count() >= 5);
    assert!(!seal["coverageComplete"].as_bool().unwrap());
    assert!(!root.join("sealed-export").exists());
    let (resumed, repeat_seal) = native.run_formal_with(&root, &double, |_, _, _| false).unwrap();
    assert_eq!(resumed, status);
    assert_eq!(seal, repeat_seal);
    assert_no_native_worker(&root, &log);
    println!("SYNTHETIC_LATE_FAILURE_ROOT={} DIRECTORY={}", root.display(), seal["directory"].as_str().unwrap());
}


