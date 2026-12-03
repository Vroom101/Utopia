use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use canonical_codec::offline::{self as wire, AttemptRecord};
use serde_json::{Value, json};

use super::{Adapter, Coordinator, Native, Status, canon, error, raw_sha, storage};
use crate::Result;

const MAX_WIRE_BYTES: usize = 8 << 20;
const JOURNALS: [&str; 7] = [
    "reserved.json", "launched.json", "admitted.json", "interrupted.json",
    "reconciled.json", "replay-error.json", "final/seal.json",
];

struct Staging {
    root: PathBuf,
    entries: BTreeMap<String, (String, usize)>,
}

impl Staging {
    fn write(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        if self.entries.contains_key(name) {
            return Err(error("SEALED_EXPORT_CONFLICT", name));
        }
        if name.starts_with("offline-calibration/") && bytes.len() > MAX_WIRE_BYTES {
            return Err(error("SEALED_EXPORT_WIRE_LIMIT", name));
        }
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().expect("export file parent"))?;
        storage::write_new(&path, bytes)?;
        self.entries.insert(name.into(), (raw_sha(bytes), bytes.len()));
        Ok(())
    }

    fn publish(self, path: &Path, seal: &[u8]) -> Result<()> {
        storage::write_new(&self.root.join("seal.json"), seal)?;
        if path.try_exists()? {
            let conflict = || error("SEALED_EXPORT_CONFLICT", "existing export differs from admitted evidence");
            if fs::read(path.join("seal.json"))? != seal {
                return Err(conflict());
            }
            let mut entries = self.entries;
            entries.insert("seal.json".into(), (raw_sha(seal), seal.len()));
            check_existing(path, "", &mut entries)?;
            if !entries.is_empty() {
                return Err(conflict());
            }
            fs::remove_dir_all(self.root)?;
            return Ok(());
        }
        storage::publish(&self.root, path)
    }
}

fn check_existing(root: &Path, prefix: &str, entries: &mut BTreeMap<String, (String, usize)>) -> Result<()> {
    let conflict = || error("SEALED_EXPORT_CONFLICT", "existing export has an unexpected path or changed bytes");
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name().into_string().map_err(|_| conflict())?;
        let path = format!("{prefix}{name}");
        let metadata = fs::symlink_metadata(entry.path())?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(conflict());
            }
        }
        if metadata.is_dir() {
            let prefix = format!("{path}/");
            if !entries.range(prefix.clone()..).next().is_some_and(|(name, _)| name.starts_with(&prefix)) {
                return Err(conflict());
            }
            check_existing(&entry.path(), &prefix, entries)?;
        } else if metadata.is_file() {
            let (sha, size) = entries.remove(&path).ok_or_else(conflict)?;
            if metadata.len() != size as u64 || raw_sha(&fs::read(entry.path())?) != sha {
                return Err(conflict());
            }
        } else {
            return Err(conflict());
        }
    }
    Ok(())
}

fn disposition(status: Status) -> Value {
    match status {
        Status::Complete(attempt) => json!({"state": "COMPLETE", "acceptedAttempt": attempt}),
        Status::Incomplete => json!({"state": "INCOMPLETE"}),
        Status::Interrupted(attempt) => json!({"state": "INTERRUPTED", "attempt": attempt}),
        Status::Exhausted => json!({"state": "RETRIES_EXHAUSTED"}),
        Status::Rejected(code) => json!({"state": "REJECTED", "code": code}),
    }
}

fn export_worker_records(staging: &mut Staging, directory: &Path, base: &str) -> Result<()> {
    if !directory.is_dir() {
        return Ok(());
    }
    let mut proof = None;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || !entry.file_name().to_string_lossy().starts_with("replay-") {
            continue;
        }
        if let Some(bytes) = super::super::read_optional(&entry.path().join("proof.json"))? {
            if proof.as_ref().is_some_and(|previous| previous != &bytes) {
                return Err(error("SEALED_EXPORT_CONFLICT", "multiple different replay proofs for a single attempt"));
            }
            proof = Some(bytes);
        }
    }
    if let Some(bytes) = proof {
        staging.write(&format!("host/journal/{base}/independent-proof.json"), &bytes)?;
    }
    if let Some(bytes) = super::super::read_optional(&directory.join("job.json"))? {
        staging.write(&format!("host/performance/{base}/native-job.json"), &bytes)?;
    }
    Ok(())
}

impl Native {
    /// Stream admitted evidence one logical Match at a time into the existing wire layout.
    /// Everything else is sealed as host evidence beside the wire directory.
    pub fn export_sealed(&self, coordinator: &Coordinator, root: &Path) -> Result<Value> {
        let _operation = coordinator.operation.lock().unwrap();
        self.check_binding()?;
        let binding = fs::read(root.join("binding.json"))?;
        if root != coordinator.root || raw_sha(&binding) != coordinator.binding || self.inventory()? != coordinator.expected {
            return Err(error("COORDINATOR_BINDING", "export must use the coordinator's immutable inputs"));
        }
        coordinator.check_keys()?;
        let mut staging = Staging { root: storage::unique_dir(root, "export-stage")?, entries: BTreeMap::new() };
        staging.write(wire::PLAN_PATH, &self.plan.canonical_bytes())?;
        staging.write(wire::RULESET_PATH, &self.rules_bytes)?;
        staging.write("host/binding.json", &binding)?;
        let mut ledger: BTreeMap<_, BTreeMap<u32, Vec<AttemptRecord>>> = BTreeMap::new();
        let mut statuses = BTreeMap::new();
        let mut runtime_fault = false;
        for (id, key) in &self.keys {
            let status = coordinator.inspect(id)?;
            let mut attempts = Vec::new();
            for attempt in 1..=3 {
                let dir = coordinator.attempt_dir(id, attempt);
                for name in JOURNALS {
                    if let Some(bytes) = super::super::read_optional(&dir.join(name))? {
                        staging.write(&format!("host/journal/{id}/{attempt}/{name}"), &bytes)?;
                    }
                }
                export_worker_records(&mut staging, &dir.join("worker"), &format!("{id}/{attempt}"))?;
                if dir.join("admitted.json").is_file() {
                    let (candidate, _) = coordinator.load(&dir.join("final"), id, attempt)?;
                    runtime_fault |= self.stop_after(&candidate);
                    for name in super::HOST_FILES {
                        if let Some(bytes) = candidate.files.get(name) {
                            staging.write(&format!("host/records/{id}/{attempt}/{name}"), bytes)?;
                        }
                    }
                    attempts.push(candidate);
                }
            }
            if !attempts.is_empty() {
                let result = self.outcome(id, &attempts)?;
                for (path, bytes) in result.files {
                    staging.write(&path, &bytes)?;
                }
                ledger.entry(key.arm_id.clone()).or_default().insert(key.match_index(), result.attempts);
            }
            statuses.insert(id, disposition(status));
        }
        for arm in &self.plan.arms {
            let rows = ledger.remove(&arm.id).unwrap_or_default();
            let (document, _) = wire::build_ledger(&self.plan.sha256, &arm.id, &arm.root_sha256, self.plan.stage, &rows)?;
            staging.write(&format!("{}{}/attempt-ledger.json", wire::ARM_DIR_PREFIX, arm.root_sha256), &canon(&document)?)?;
        }
        let wire_rows = staging.entries.iter().filter(|(name, _)| name.starts_with("offline-calibration/"))
            .map(|(path, (sha, _))| json!({"path": path, "sha256": sha})).collect::<Vec<_>>();
        let inventory = json!({"schemaRevision": wire::REVISION, "planSha256": self.plan.sha256, "files": wire_rows});
        let inventory_sha = hex::encode(wire::typed_digest("OFFLINE_CAL_INVENTORY", &inventory)?);
        staging.write(wire::INVENTORY_PATH, &canon(&inventory)?)?;
        staging.write("host/dispositions.json", &canon(&json!(statuses))?)?;
        let complete = statuses.values().all(|status| status["state"] == "COMPLETE");
        let mut seal = json!({
            "format": "offline-coordinator-sealed-export-1", "planSha256": self.plan.sha256,
            "inventorySha256": inventory_sha, "coverageComplete": complete, "runtimeFault": runtime_fault,
            "files": staging.entries.iter().map(|(path, (sha, size))|
                json!({"path": path, "sha256": sha, "bytes": size.to_string()})).collect::<Vec<_>>(),
        });
        if self.authorization.is_some() {
            seal["executionMode"] = json!(self.execution_mode());
        }
        let seal = canon(&seal)?;
        let seal_sha = raw_sha(&seal);
        let name = if complete { "sealed-export".into() } else { format!("sealed-incomplete-{seal_sha}") };
        staging.publish(&root.join(&name), &seal)?;
        Ok(json!({"directory": name, "sealSha256": seal_sha, "inventorySha256": inventory_sha,
            "coverageComplete": complete, "runtimeFault": runtime_fault}))
    }
}
