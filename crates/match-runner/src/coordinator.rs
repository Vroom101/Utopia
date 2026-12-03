//! Durable coordination around a bound execution and independent replay adapter.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::util::{Result, RunnerError, canon, raw_sha};

mod storage;
pub mod native;

const MAX_ATTEMPTS: u8 = 3;

pub type Bytes = BTreeMap<String, Vec<u8>>;
pub type Inventory = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Complete(u8),
    Incomplete,
    Interrupted(u8),
    Exhausted,
    Rejected(String),
}

#[derive(Clone)]
pub struct Candidate {
    pub files: Bytes,
    pub void_reason: Option<String>,
}

pub trait Adapter: Sync {
    fn check_binding(&self) -> Result<()>;
    fn before_launch(&self) -> Result<()> {
        Ok(())
    }
    fn execute(&self, key: &str, input: &Value, attempt: u8, work: &Path) -> Result<Candidate>;
    fn replay(&self, key: &str, input: &Value, attempt: u8, candidate: &Candidate, prior: &[Candidate], work: &Path) -> Result<()>;
    fn void_attempt(&self, key: &str, input: &Value, attempt: u8, reason: &str) -> Result<Candidate>;

    fn recover(&self, _key: &str, _input: &Value, _attempt: u8, _work: &Path) -> Result<Option<Candidate>> {
        Ok(None)
    }

    fn stop_after(&self, _candidate: &Candidate) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checkpoint {
    Reserved,
    EvidenceWritten,
    BeforePublish,
    AfterPublish,
    BeforeAdmission,
    Admitted,
}

pub struct Coordinator {
    root: PathBuf,
    expected: Inventory,
    binding: String,
    workers: usize,
    _owner: File,
    operation: Mutex<()>,
}

impl Coordinator {
    pub fn open(root: &Path, anchor: &Value, expected: Inventory, workers: usize) -> Result<Self> {
        if !(1..=2).contains(&workers) || expected.is_empty() || expected.keys().any(|key| !valid_name(key)) {
            return Err(error("COORDINATOR_BINDING", "invalid worker count or key inventory"));
        }
        fs::create_dir_all(root)?;
        let owner = File::options().create(true).truncate(false).read(true).write(true).open(root.join("owner.lock"))?;
        owner.try_lock().map_err(|err| match err {
            std::fs::TryLockError::WouldBlock => error("COORDINATOR_BUSY", "another coordinator owns this directory"),
            std::fs::TryLockError::Error(err) => err.into(),
        })?;
        let binding = canon(&json!({"revision": 1, "anchor": anchor, "expected": expected}))?;
        let bound = root.join("binding.json");
        let keys = root.join("keys");
        if let Some(bytes) = read_optional(&bound)? {
            if bytes != binding {
                return Err(error("COORDINATOR_BINDING", "plan, executable/configuration binding, or inventory changed"));
            }
        } else {
            if keys.exists() {
                return Err(error("COORDINATOR_BINDING", "attempt storage exists without its immutable binding"));
            }
            storage::write_once(&bound, &binding)?;
        }
        fs::create_dir_all(&keys)?;
        let coordinator = Self { root: root.into(), expected, binding: raw_sha(&binding),
            workers, _owner: owner, operation: Mutex::new(()) };
        coordinator.check_keys()?;
        Ok(coordinator)
    }

    pub fn run(&self, adapter: &impl Adapter, checkpoint: impl Fn(&str, u8, Checkpoint) -> bool + Sync)
        -> Result<BTreeMap<String, Status>> {
        let _operation = self.operation.lock().unwrap();
        adapter.check_binding()?;
        if raw_sha(&fs::read(self.root.join("binding.json"))?) != self.binding {
            return Err(error("COORDINATOR_BINDING", "stored binding changed"));
        }
        self.check_keys()?;
        // Inspect every key before resuming intake. A previously rejected or unresolved attempt
        // must be visible even when another worker closes intake.
        let initial = self.expected.keys().map(|key| {
            let status = self.inspect(key)?;
            Ok((key.clone(), status))
        }).collect::<Result<BTreeMap<_, _>>>()?;
        let queue = Mutex::new(initial.iter().filter(|(_, status)|
            matches!(status, Status::Incomplete | Status::Interrupted(_))));
        let mut stop = false;
        for (key, status) in &initial {
            stop |= match status {
                Status::Rejected(_) | Status::Exhausted => true,
                Status::Complete(attempt) => adapter.stop_after(&self.load(&self.attempt_dir(key, *attempt).join("final"), key, *attempt)?.0),
                _ => false,
            };
        }
        let closed = AtomicBool::new(stop);
        let results = Mutex::new(initial.clone());
        let failure = Mutex::new(None);
        std::thread::scope(|scope| {
            for _ in 0..self.workers {
                scope.spawn(|| loop {
                    let mut queue = queue.lock().unwrap();
                    if closed.load(Ordering::Acquire) {
                        break;
                    }
                    let Some((key, _)) = queue.next() else { break };
                    drop(queue);
                    match self.run_key(adapter, key, &checkpoint, &closed) {
                        Ok(status) => {
                            if !matches!(status, Status::Complete(_)) {
                                closed.store(true, Ordering::Release);
                            }
                            results.lock().unwrap().insert(key.clone(), status);
                        }
                        Err(err) => {
                            closed.store(true, Ordering::Release);
                            failure.lock().unwrap().get_or_insert(err);
                        }
                    }
                });
            }
        });
        self.check_keys()?;
        if let Some(err) = failure.into_inner().unwrap() {
            return Err(err);
        }
        Ok(results.into_inner().unwrap())
    }

    /// Resolve a known stopped worker only after an operator corroborates an eligible infrastructure
    /// failure and checks that no recoverable completion exists. The corroboration is retained.
    pub fn reconcile(&self, adapter: &impl Adapter, key: &str, reason: &str, record: &str) -> Result<()> {
        let _operation = self.operation.lock().unwrap();
        adapter.check_binding()?;
        if !canonical_codec::offline::VOID_REASONS.contains(&reason) || record.trim().is_empty() {
            return Err(error("COORDINATOR_RECONCILE", "an eligible reason and corroborating record are required"));
        }
        let Status::Interrupted(attempt) = self.inspect(key)? else {
            return Err(error("COORDINATOR_RECONCILE", "key has no unresolved attempt"));
        };
        let dir = self.attempt_dir(key, attempt);
        if !dir.join("launched.json").is_file() || self.recoverable(&dir)?.is_some()
            || adapter.recover(key, &self.expected[key], attempt, &dir.join("worker"))?.is_some() {
            return Err(error("COORDINATOR_RECONCILE", "unlaunched or recoverable attempts must resume"));
        }
        let decision = canon(&json!({"reason": reason, "corroboration": record}))?;
        let path = dir.join("reconciled.json");
        match read_optional(&path)? {
            Some(previous) if previous == decision => {}
            Some(_) => return Err(error("COORDINATOR_RECONCILE", "conflicting adjudication")),
            None => storage::write_once(&path, &decision)?,
        }
        let candidate = adapter.void_attempt(key, &self.expected[key], attempt, reason)?;
        if candidate.void_reason.as_deref() != Some(reason) {
            return Err(error("COORDINATOR_RECONCILE", "void evidence does not match adjudication"));
        }
        self.stage(&dir, key, attempt, &candidate)?;
        Ok(())
    }

    pub fn admitted(&self, key: &str) -> Result<Vec<Candidate>> {
        let _operation = self.operation.lock().unwrap();
        let Status::Complete(last) = self.inspect(key)? else {
            return Err(error("COORDINATOR_INCOMPLETE", "key has no admitted completion"));
        };
        (1..=last).map(|attempt| self.load(&self.attempt_dir(key, attempt).join("final"), key, attempt)
            .map(|(candidate, _)| candidate)).collect()
    }

    fn key_dir(&self, key: &str) -> PathBuf {
        self.root.join("keys").join(key)
    }

    fn attempt_dir(&self, key: &str, attempt: u8) -> PathBuf {
        self.key_dir(key).join(attempt.to_string())
    }

    fn check_keys(&self) -> Result<()> {
        for item in fs::read_dir(self.root.join("keys"))? {
            let item = item?;
            if !item.file_type()?.is_dir() || !item.file_name().to_str()
                .is_some_and(|name| self.expected.contains_key(name)) {
                return Err(error("COORDINATOR_COVERAGE", "observed unknown or invalid key directory"));
            }
        }
        Ok(())
    }

    fn inspect(&self, key: &str) -> Result<Status> {
        if !self.expected.contains_key(key) {
            return Err(error("COORDINATOR_COVERAGE", "unknown logical key"));
        }
        match self.inspect_key(key) {
            Ok(status) => Ok(status),
            Err(err) if err.code != "IO" => Ok(Status::Rejected(err.code.into())),
            Err(err) => Err(err),
        }
    }

    fn inspect_key(&self, key: &str) -> Result<Status> {
        let key_dir = self.key_dir(key);
        if !key_dir.try_exists()? {
            return Ok(Status::Incomplete);
        }
        let mut observed = Vec::new();
        for entry in fs::read_dir(key_dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let attempt = name.to_str().and_then(|text| text.parse::<u8>().ok())
                .filter(|attempt| (1..=MAX_ATTEMPTS).contains(attempt) && name == attempt.to_string().as_str());
            match attempt {
                Some(attempt) if entry.file_type()?.is_dir() => observed.push(attempt),
                _ => return Err(error("COORDINATOR_ATTEMPT_ORDER", "invalid attempt path")),
            }
        }
        observed.sort_unstable();
        let mut status = Status::Incomplete;
        for (index, attempt) in observed.into_iter().enumerate() {
            if usize::from(attempt) != index + 1 || status != Status::Incomplete {
                return Err(error("COORDINATOR_ATTEMPT_ORDER", "gap or subsequent attempt after an unresolved or completed attempt"));
            }
            let dir = self.attempt_dir(key, attempt);
            let reservation = self.reservation(key, attempt)?;
            let launched = read_optional(&dir.join("launched.json"))?;
            let admitted = read_optional(&dir.join("admitted.json"))?;
            let candidate = self.recoverable(&dir)?;
            if let Some(bytes) = read_optional(&dir.join("reserved.json"))? {
                if bytes != reservation {
                    return Err(error("COORDINATOR_BINDING", "reservation does not match bound input"));
                }
            } else if launched.is_some() || candidate.is_some() || admitted.is_some() {
                return Err(error("COORDINATOR_ATTEMPT_ORDER", "attempt lacks durable reservation"));
            }
            if let Some(path) = candidate {
                if launched.as_deref() != Some(reservation.as_slice()) {
                    return Err(error("COORDINATOR_ATTEMPT_ORDER", "evidence lacks bound launch record"));
                }
                let (evidence, seal) = self.load(&path, key, attempt)?;
                if let Some(admitted) = admitted {
                    if path != dir.join("final") || admitted != seal.as_bytes() {
                        return Err(error("COORDINATOR_EVIDENCE", "completion journal disagrees with published evidence"));
                    }
                    status = if evidence.void_reason.is_none() { Status::Complete(attempt) }
                        else if attempt == MAX_ATTEMPTS { Status::Exhausted } else { Status::Incomplete };
                    continue;
                }
            } else if admitted.is_some() {
                return Err(error("COORDINATOR_EVIDENCE", "admission exists without evidence"));
            }
            if launched.is_some_and(|bytes| bytes != reservation) {
                return Err(error("COORDINATOR_BINDING", "launch record disagrees with reservation"));
            }
            status = match read_optional(&dir.join("replay-error.json"))? {
                Some(bytes) => Status::Rejected(canonical_codec::parse_json(&bytes)?["code"]
                    .as_str().ok_or_else(|| error("COORDINATOR_EVIDENCE", "invalid replay rejection"))?.into()),
                None => Status::Interrupted(attempt),
            };
        }
        Ok(status)
    }

    fn run_key(&self, adapter: &impl Adapter, key: &str, checkpoint: &impl Fn(&str, u8, Checkpoint) -> bool, closed: &AtomicBool)
        -> Result<Status> {
        let input = &self.expected[key];
        fs::create_dir_all(self.key_dir(key))?;
        let mut prior = Vec::new();
        for attempt in 1..=MAX_ATTEMPTS {
            let dir = self.attempt_dir(key, attempt);
            fs::create_dir_all(&dir)?;
            let reservation = self.reservation(key, attempt)?;
            let reserved = dir.join("reserved.json");
            let launched = dir.join("launched.json");
            let admitted = dir.join("admitted.json");
            let final_path = dir.join("final");
            let work = dir.join("worker");
            if !reserved.try_exists()? {
                storage::write_once(&reserved, &reservation)?;
            }
            if checkpoint(key, attempt, Checkpoint::Reserved) {
                return Ok(Status::Interrupted(attempt));
            }
            let pending = match self.recoverable(&dir)? {
                Some(path) => path,
                None => {
                    let candidate = if launched.try_exists()? {
                        let Some(candidate) = adapter.recover(key, input, attempt, &work)? else {
                            return Ok(Status::Interrupted(attempt));
                        };
                        candidate
                    } else {
                        if closed.load(Ordering::Acquire) {
                            return Ok(Status::Interrupted(attempt));
                        }
                        adapter.check_binding()?;
                        adapter.before_launch()?;
                        fs::create_dir_all(&work)?;
                        storage::write_once(&launched, &reservation)?;
                        match adapter.execute(key, input, attempt, &work) {
                            Ok(candidate) => candidate,
                            Err(err) => {
                                storage::write_once(&dir.join("interrupted.json"), &canon(&json!({"code": err.code, "reason": err.reason}))?)?;
                                return Ok(Status::Interrupted(attempt));
                            }
                        }
                    };
                    let pending = self.stage(&dir, key, attempt, &candidate)?;
                    if checkpoint(key, attempt, Checkpoint::EvidenceWritten) {
                        return Ok(Status::Interrupted(attempt));
                    }
                    pending
                }
            };
            let (candidate, seal) = self.load(&pending, key, attempt)?;
            if pending != final_path {
                if checkpoint(key, attempt, Checkpoint::BeforePublish) {
                    return Ok(Status::Interrupted(attempt));
                }
                storage::publish(&pending, &final_path)?;
                if checkpoint(key, attempt, Checkpoint::AfterPublish) {
                    return Ok(Status::Interrupted(attempt));
                }
            }
            if !admitted.try_exists()? {
                fs::create_dir_all(&work)?;
                if let Err(err) = adapter.replay(key, input, attempt, &candidate, &prior, &work) {
                    if matches!(err.code, "IO" | "WORKER_EXIT" | "WORKER_JOB_SETUP" | "RESOURCE_INTERRUPTED" | "FORMAL_EXECUTION_NOT_AUTHORIZED") {
                        let trace = storage::unique_dir(&work, "replay-interrupted")?;
                        storage::write_once(&trace.join("error.json"), &canon(&json!({"code": err.code, "reason": err.reason}))?)?;
                        return Ok(Status::Interrupted(attempt));
                    }
                    storage::write_once(&dir.join("replay-error.json"), &canon(&json!({"code": err.code, "reason": err.reason}))?)?;
                    return Ok(Status::Rejected(err.code.into()));
                }
                if checkpoint(key, attempt, Checkpoint::BeforeAdmission) {
                    return Ok(Status::Interrupted(attempt));
                }
                storage::write_once(&admitted, seal.as_bytes())?;
                if checkpoint(key, attempt, Checkpoint::Admitted) {
                    return Ok(Status::Interrupted(attempt));
                }
            }
            if candidate.void_reason.is_none() {
                if adapter.stop_after(&candidate) {
                    closed.store(true, Ordering::Release);
                }
                return Ok(Status::Complete(attempt));
            }
            prior.push(candidate);
        }
        Ok(Status::Exhausted)
    }

    fn reservation(&self, key: &str, attempt: u8) -> Result<Vec<u8>> {
        canon(&json!({"binding": self.binding, "key": key, "attempt": attempt, "input": self.expected[key]}))
    }

    fn recoverable(&self, dir: &Path) -> Result<Option<PathBuf>> {
        let mut ready = None;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err(error("COORDINATOR_EVIDENCE", "invalid attempt entry"));
            };
            if name == "final" || (name.starts_with("pending-") && entry.path().join("seal.json").try_exists()?) {
                if !entry.file_type()?.is_dir() || ready.replace(entry.path()).is_some() {
                    return Err(error("COORDINATOR_CONFLICT", "competing sealed attempt evidence"));
                }
            } else if !name.starts_with("pending-") && !name.starts_with("txn-") && !matches!(name,
                "worker" | "reserved.json" | "launched.json" | "interrupted.json" | "admitted.json"
                | "replay-error.json" | "reconciled.json")
            {
                return Err(error("COORDINATOR_EVIDENCE", "unexpected attempt entry"));
            }
        }
        Ok(ready)
    }

    fn stage(&self, dir: &Path, key: &str, attempt: u8, candidate: &Candidate) -> Result<PathBuf> {
        if candidate.files.is_empty() || candidate.files.keys().any(|name| !valid_name(name) || name == "seal.json")
            || candidate.void_reason.as_deref().is_some_and(|reason| !canonical_codec::offline::VOID_REASONS.contains(&reason))
        {
            return Err(error("COORDINATOR_EVIDENCE", "invalid candidate listing or infrastructure reason"));
        }
        let pending = storage::unique_dir(dir, "pending")?;
        for (name, bytes) in &candidate.files {
            storage::write_new(&pending.join(name), bytes)?;
        }
        let hashes: BTreeMap<_, _> = candidate.files.iter().map(|(name, bytes)| (name, raw_sha(bytes))).collect();
        let seal = canon(&json!({"binding": self.binding, "key": key, "attempt": attempt, "hashes": hashes,
            "voidReason": candidate.void_reason}))?;
        storage::write_once(&pending.join("seal.json"), &seal)?;
        storage::sync_dir(&pending)?;
        Ok(pending)
    }

    fn load(&self, path: &Path, key: &str, attempt: u8) -> Result<(Candidate, String)> {
        let corrupt = || error("COORDINATOR_EVIDENCE", "seal or evidence listing/hash mismatch");
        let seal = read_optional(&path.join("seal.json"))?.ok_or_else(corrupt)?;
        let value = canonical_codec::parse_json(&seal).map_err(|_| corrupt())?;
        let hashes = value["hashes"].as_object().ok_or_else(corrupt)?;
        if value["binding"] != self.binding || value["key"] != key || value["attempt"] != attempt || hashes.is_empty() {
            return Err(corrupt());
        }
        let void_reason = match &value["voidReason"] {
            Value::Null => None,
            Value::String(reason) if canonical_codec::offline::VOID_REASONS.contains(&reason.as_str()) => Some(reason.clone()),
            _ => return Err(corrupt()),
        };
        let mut files = Bytes::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| corrupt())?;
            if !entry.file_type()?.is_file() || !valid_name(&name) {
                return Err(corrupt());
            }
            if name == "seal.json" {
                continue;
            }
            let bytes = fs::read(entry.path())?;
            if hashes.get(&name).and_then(Value::as_str) != Some(&raw_sha(&bytes)) {
                return Err(corrupt());
            }
            files.insert(name, bytes);
        }
        if files.len() != hashes.len() {
            return Err(corrupt());
        }
        Ok((Candidate { files, void_reason }, raw_sha(&seal)))
    }
}

fn valid_name(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        && !name.ends_with('.')
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn error(code: &'static str, reason: impl Into<String>) -> RunnerError {
    RunnerError::new(code, reason)
}
