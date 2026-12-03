//! Production adapters for offline-cal-2. Recovery metadata stays outside the wire bundle.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use canonical_codec::offline::{self as wire, AttemptRecord, Disposition, MatchKey, Plan};
use serde_json::{Value, json};

use crate::offline::{self, AttemptResult, Dispatch, LogicalOutcome, OfflineExecutionContext};
use crate::play::Played;
use crate::util::{Result, canon, num, raw_sha, typed_for};

use super::{Adapter, Bytes, Candidate, Coordinator, Inventory, Status, error, storage};

mod job;
mod formal;
mod export;
pub use formal::unauthorized;

const HOST_FILES: [&str; 3] = ["producer.json", "seat-rows.json", "delivered.jsonl"];
const WIRE_FILES: [&str; 5] = [
    "offline-match-manifest.json", "trace.jsonl", "agent-inputs.json",
    "observation-sidecar.json", "byte-counter-sidecar.json",
];
const SEAT_FIELDS: [&str; 8] = ["seatId", "lineupSlot", "policyId", "policyIdentitySha256",
    "calibrationRole", "profitMgc", "finalMarkMgc", "attemptsUsed"];

struct BoundFile {
    path: PathBuf,
    sha: String,
}

impl BoundFile {
    fn parse(value: &Value) -> Result<Self> {
        let path = PathBuf::from(string(value, "path")?);
        if !path.is_absolute() {
            return Err(error("COORDINATOR_BINDING", "input paths must be absolute"));
        }
        Ok(Self { path, sha: string(value, "sha256")?.to_owned() })
    }

    fn read(&self) -> Result<Vec<u8>> {
        let bytes = fs::read(&self.path)?;
        if raw_sha(&bytes) != self.sha {
            return Err(error("COORDINATOR_BINDING", format!("exact bytes changed at {}", self.path.display())));
        }
        Ok(bytes)
    }

    fn lock(&self) -> Result<File> {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        Ok(options.open(&self.path)?)
    }
}

pub struct Native {
    spec: Value,
    spec_file: BoundFile,
    plan: Plan,
    rules: Value,
    rules_bytes: Vec<u8>,
    rules_file: BoundFile,
    image: BoundFile,
    verifier: BoundFile,
    source: BoundFile,
    build_inputs: BoundFile,
    lockfile: BoundFile,
    configs: BTreeMap<String, BoundFile>,
    keys: BTreeMap<String, MatchKey>,
    authorization: Option<formal::Authorization>,
    _image_lock: File,
    _verifier_lock: File,
}

impl Native {
    pub fn load(spec_path: &Path) -> Result<Self> {
        let spec_path = spec_path.canonicalize()?;
        let bytes = fs::read(&spec_path)?;
        let spec_file = BoundFile { path: spec_path, sha: raw_sha(&bytes) };
        let spec = canonical_codec::parse_json(&bytes)?;
        let plan = Plan::parse(&canon(&spec["plan"])?)?;
        if plan.stage != 2 || plan.sha256 != string(&spec, "planSha256")? {
            return Err(error("COORDINATOR_BINDING", "stage or external plan anchor does not match"));
        }
        let image = BoundFile::parse(&spec["image"])?;
        let verifier = BoundFile::parse(&spec["verifier"])?;
        let image_lock = image.lock()?;
        let verifier_lock = verifier.lock()?;
        let rules_file = BoundFile::parse(&spec["ruleset"])?;
        let rules_bytes = rules_file.read()?;
        let rules = canonical_codec::validate_json::retail_anchored("ruleset", &rules_bytes, "0.9")?;
        let source = BoundFile::parse(&spec["sourceArchive"])?;
        let build_inputs = BoundFile::parse(&spec["buildInputs"])?;
        let lockfile = BoundFile::parse(&spec["cargoLock"])?;
        let mut configs = BTreeMap::new();
        let config_map = spec["configurations"].as_object().ok_or_else(|| error("COORDINATOR_BINDING", "missing configuration listing"))?;
        if config_map.len() != plan.policies.len() {
            return Err(error("COORDINATOR_BINDING", "configuration listing differs from plan policies"));
        }
        for policy in &plan.policies {
            let configuration = BoundFile::parse(&spec["configurations"][&policy.id])?;
            let provenance = &policy.document["provenance"];
            if configuration.sha != policy.configuration_sha256 || image.sha != policy.executable_sha256
                || provenance["sourceArtifactSha256"] != source.sha || provenance["cargoLockSha256"] != lockfile.sha
                || provenance["buildInputsSha256"] != build_inputs.sha || policy.selector.as_deref() != Some(policy.id.as_str())
            {
                return Err(error("COORDINATOR_BINDING", format!("artifact or selector binding differs for {}", policy.id)));
            }
            configs.insert(policy.id.clone(), configuration);
        }
        let keys = offline::enumerate(&plan).into_iter()
            .map(|key| (format!("{}-{:06}", key.arm_id, key.match_index()), key)).collect();
        let native = Self { spec, spec_file, plan, rules, rules_bytes, rules_file, image,
            verifier, source, build_inputs, lockfile, configs, keys, authorization: None,
            _image_lock: image_lock, _verifier_lock: verifier_lock };
        native.check_binding()?;
        Ok(native)
    }

    /// Derives manifests only. This does not start a policy or allocate an attempt.
    pub fn inventory(&self) -> Result<Inventory> {
        self.keys.iter().map(|(id, key)| {
            let context = OfflineExecutionContext::derive(&self.plan, &self.rules, key, 1)?;
            let manifest = context.manifest();
            Ok((id.clone(), json!({
                "manifest": manifest.document,
                "manifestTypedSha256": manifest.sha256,
                "manifestRawSha256": raw_sha(context.manifest_bytes()),
                "matchEvidenceId": manifest.evidence_id,
            })))
        }).collect()
    }

    pub fn open(&self, root: &Path, workers: usize) -> Result<Coordinator> {
        let executable = std::env::current_exe()?;
        let mut anchor = json!({"spec": self.spec, "specRawSha256": self.spec_file.sha,
            "coordinatorExecutableSha256": raw_sha(&fs::read(executable)?)});
        if let Some(authorization) = &self.authorization {
            anchor["approvalRawSha256"] = json!(authorization.digest());
            anchor["executionIdentityRegisterSha256"] = json!(authorization.register_digest());
            anchor["executionMode"] = json!(self.execution_mode());
        }
        Coordinator::open(root, &anchor, self.inventory()?, workers)
    }

    pub fn preflight(&self, root: &Path, workers: usize) -> Result<Value> {
        job::preflight(root, workers)
    }

    pub fn qualification_plan(&self) -> bool {
        self.plan.purpose == "CORRECTNESS_FIXTURE" && self.plan.epoch != 777001 && self.keys.len() == 3
            && self.keys.values().map(|key| key.tier).collect::<BTreeSet<_>>() == BTreeSet::from([0, 1, 2])
    }

    fn context(&self, key: &str, attempt: u8) -> Result<OfflineExecutionContext<'_>> {
        let key = self.keys.get(key).ok_or_else(|| error("COORDINATOR_COVERAGE", "unknown logical key"))?;
        OfflineExecutionContext::derive(&self.plan, &self.rules, key, attempt)
    }

    fn command(&self, mode: &str, dir: &Path) -> Result<Command> {
        let mut command = Command::new(std::env::current_exe()?);
        command.arg(mode).arg(&self.spec_file.path).arg(&self.spec_file.sha).arg(dir);
        command.current_dir(dir).env_clear().env("SystemRoot", string(&self.spec, "systemRoot")?);
        if let Some(authorization) = &self.authorization {
            authorization.inherit(&mut command);
        }
        Ok(command)
    }

    pub fn worker(&self, key: &str, attempt: u8, work: &Path) -> Result<()> {
        self.require_native_mode()?;
        self.launch_limit(true)?;
        let context = self.context(key, attempt)?;
        let executables = self.plan.policies.iter().map(|policy| (policy.id.clone(), self.image.path.clone())).collect();
        let mut dispatch = Dispatch::new_in(&self.plan, executables, work)?;
        dispatch.bind_configurations(&self.plan)?;
        let native = offline::native_runner(&self.rules, &dispatch, true);
        let mut native = native;
        // This marker precedes the first possible genuine Match launch and makes the budget
        // count conservative if the worker is terminated in its final pre-launch instructions.
        storage::write_once(&work.join("native-match-started.json"), &canon(&json!({
            "planSha256": self.plan.sha256, "key": key, "attempt": attempt,
            "imageSha256": self.image.sha, "workerPid": std::process::id(),
        }))?)?;
        let mut candidate = match native(&context)? {
            AttemptResult::Infrastructure(reason) => self.void_attempt(key, &Value::Null, attempt, reason)?,
            AttemptResult::Completed(played) => {
                let mut files = flatten(&context, context.completed_files(&played)?)?;
                let (summary, delivered) = capture(&self.rules, &self.plan, &context, &played)?;
                files.insert("producer.json".into(), canon(&summary)?);
                files.insert("seat-rows.json".into(), canon(&json!(context.seat_rows(&played)))?);
                files.insert("delivered.jsonl".into(), delivered);
                Candidate { files, void_reason: None }
            }
        };
        let result = storage::unique_dir(work, "receipt")?;
        for (name, bytes) in &candidate.files {
            storage::write_new(&result.join(name), bytes)?;
        }
        let hashes: BTreeMap<_, _> = std::mem::take(&mut candidate.files).into_iter()
            .map(|(name, bytes)| (name, raw_sha(&bytes))).collect();
        storage::write_once(&result.join("receipt.json"), &canon(&json!({
            "hashes": hashes, "voidReason": candidate.void_reason, "key": key, "attempt": attempt,
        }))?)?;
        storage::publish(&result, &work.join("produced"))
    }

    pub fn verify_worker(&self, work: &Path) -> Result<()> {
        self.launch_limit(false)?;
        self.verifier.read()?;
        let output = File::options().write(true).create_new(true).open(work.join("response.json"))?;
        let child_stdout = output.try_clone()?;
        let status = Command::new(&self.verifier.path).env_clear().env("SystemRoot", string(&self.spec, "systemRoot")?)
            .current_dir(work).stdin(File::open(work.join("request.json"))?).stdout(child_stdout)
            .stderr(Stdio::inherit()).status()?;
        output.sync_all()?;
        if !status.success() {
            return Err(error("VERIFIER_PROCESS", format!("verifier exited with {status}")));
        }
        Ok(())
    }

    fn outcome(&self, id: &str, attempts: &[Candidate]) -> Result<LogicalOutcome> {
        let mut records = Vec::new();
        let mut files = BTreeMap::new();
        let mut rows = Vec::new();
        let mut accepted = None;
        for (index, candidate) in attempts.iter().enumerate() {
            let attempt = (index + 1) as u8;
            let context = self.context(id, attempt)?;
            let folder = context.folder();
            let read = |name: &str| candidate.files.get(name).map(Vec::as_slice)
                .ok_or_else(|| error("COORDINATOR_EVIDENCE", format!("missing {name}")));
            let finished = candidate.void_reason.is_none();
            let wire_names = if finished { &WIRE_FILES[..] } else { &WIRE_FILES[..2] };
            let expected_names = wire_names.iter().chain(if finished { &HOST_FILES[..] } else { &[] })
                .copied().collect::<BTreeSet<_>>();
            if accepted.is_some() || expected_names != candidate.files.keys().map(String::as_str).collect()
                || read("offline-match-manifest.json")? != context.manifest_bytes()
            {
                return Err(error("COORDINATOR_EVIDENCE", "attempt listing or manifest differs from bound execution"));
            }
            for name in wire_names {
                files.insert(format!("{folder}/{name}"), read(name)?.to_vec());
            }
            if finished {
                accepted = Some(attempt);
                rows = canonical_codec::parse_json(read("seat-rows.json")?)?.as_array()
                    .filter(|rows| rows.len() == 6).ok_or_else(|| error("COORDINATOR_EVIDENCE", "expected six producer Seat rows"))?.clone();
            }
            let sidecars = if finished { Some([raw_sha(read(WIRE_FILES[2])?),
                raw_sha(read(WIRE_FILES[3])?), raw_sha(read(WIRE_FILES[4])?)]) } else { None };
            let terminal_rows = finished.then(|| Value::Array(rows.iter().map(|row| json!({
                "seatId": row["seatId"], "profitMgc": row["profitMgc"], "attemptsUsed": row["attemptsUsed"],
            })).collect()));
            records.push(AttemptRecord { attempt, disposition: if finished { Disposition::Completed } else { Disposition::Voided },
                void_reason: candidate.void_reason.clone(), manifest_raw_sha256: raw_sha(read(WIRE_FILES[0])?),
                trace_raw_sha256: raw_sha(read(WIRE_FILES[1])?), sidecars, terminal_rows });
        }
        let key = self.keys[id].clone();
        let arm_root = self.plan.arm(&key.arm_id).expect("validated plan arm").root_sha256.clone();
        Ok(LogicalOutcome { key, arm_root, files, attempts: records, accepted, rows, a5_row: None, pids: Vec::new() })
    }

    /// Export an admitted small correctness population through the existing exact-coverage assembler.
    pub fn export_qualification(&self, coordinator: &Coordinator, status: &BTreeMap<String, Status>, root: &Path) -> Result<Value> {
        if !self.qualification_plan() || status.len() != self.keys.len() || status.values().any(|s| !matches!(s, Status::Complete(_))) {
            return Err(error("COORDINATOR_INCOMPLETE", "qualification export requires the exact admitted correctness population"));
        }
        let mut outcomes = Vec::new();
        let mut records = Vec::new();
        for id in self.keys.keys() {
            let attempts = coordinator.admitted(id)?;
            let selected = attempts.last().expect("complete key has evidence");
            let outcome = self.outcome(id, &attempts)?;
            records.push(json!({"key": id, "selectedAttempt": outcome.accepted, "rows": outcome.rows,
                "producer": canonical_codec::parse_json(&selected.files["producer.json"])?}));
            outcomes.push(outcome);
        }
        let files = offline::export_bundle(&self.plan, &self.rules_bytes, &outcomes)?;
        let summary = json!({"planSha256": self.plan.sha256, "records": records,
            "inventoryRawSha256": raw_sha(&files[wire::INVENTORY_PATH])});
        let staging = storage::unique_dir(root, "export")?;
        for (name, bytes) in &files {
            let path = staging.join(name);
            fs::create_dir_all(path.parent().expect("wire file parent"))?;
            storage::write_new(&path, bytes)?;
        }
        storage::write_new(&staging.join("summary.json"), &canon(&summary)?)?;
        storage::publish(&staging, &root.join("qualification-export"))?;
        Ok(summary)
    }
}

impl Adapter for Native {
    fn check_binding(&self) -> Result<()> {
        if std::env::var("SystemRoot").ok().as_deref() != Some(string(&self.spec, "systemRoot")?) {
            return Err(error("COORDINATOR_BINDING", "SystemRoot launch environment changed"));
        }
        self.spec_file.read()?;
        self.rules_file.read()?;
        self.image.read()?;
        self.verifier.read()?;
        self.source.read()?;
        self.build_inputs.read()?;
        self.lockfile.read()?;
        for file in self.configs.values() {
            file.read()?;
        }
        Ok(())
    }

    fn before_launch(&self) -> Result<()> {
        self.launch_limit(true).map(|_| ())
    }

    fn execute(&self, key: &str, input: &Value, attempt: u8, work: &Path) -> Result<Candidate> {
        self.require_native_mode()?;
        if self.qualification_plan() && attempt != 1 {
            return Err(error("QUALIFICATION_BUDGET", "predeclared correctness run allows one genuine execution per key per pass"));
        }
        job::preflight(work, 1)?;
        let mut command = self.command("worker", work)?;
        command.arg(key).arg(attempt.to_string());
        job::run(&mut command, work, self.launch_limit(true)?)?;
        self.recover(key, input, attempt, work)?.ok_or_else(|| error("WORKER_EXIT", "worker exited without a durable receipt"))
    }

    fn recover(&self, key: &str, _input: &Value, attempt: u8, work: &Path) -> Result<Option<Candidate>> {
        let final_path = work.join("produced");
        let path = if final_path.try_exists()? {
            final_path
        } else {
            let mut prepared = None;
            if !work.try_exists()? {
                return Ok(None);
            }
            for entry in fs::read_dir(work)? {
                let entry = entry?;
                if entry.file_name().to_string_lossy().starts_with("receipt-") && entry.path().join("receipt.json").try_exists()?
                    && prepared.replace(entry.path()).is_some()
                {
                    return Err(error("COORDINATOR_CONFLICT", "multiple sealed worker receipts"));
                }
            }
            let Some(prepared) = prepared else { return Ok(None) };
            prepared
        };
        let receipt = canonical_codec::parse_json(&fs::read(path.join("receipt.json"))?)?;
        let bad = || error("COORDINATOR_EVIDENCE", "worker receipt does not match its listing or reservation");
        if receipt["key"] != key || receipt["attempt"] != attempt {
            return Err(bad());
        }
        let hashes = receipt["hashes"].as_object().ok_or_else(bad)?;
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let name = entry.file_name().into_string().map_err(|_| bad())?;
            if !entry.file_type()?.is_file() {
                return Err(bad());
            }
            if name == "receipt.json" {
                continue;
            }
            let bytes = fs::read(entry.path())?;
            if hashes.get(&name).and_then(Value::as_str) != Some(&raw_sha(&bytes)) {
                return Err(bad());
            }
            files.insert(name, bytes);
        }
        if files.len() != hashes.len() {
            return Err(bad());
        }
        let void_reason = match &receipt["voidReason"] {
            Value::String(reason) if wire::VOID_REASONS.contains(&reason.as_str()) => Some(reason.clone()),
            Value::Null => None,
            _ => return Err(bad()),
        };
        Ok(Some(Candidate { files, void_reason }))
    }

    fn replay(&self, key: &str, _input: &Value, attempt: u8, candidate: &Candidate, prior: &[Candidate], work: &Path) -> Result<()> {
        self.replay_using(key, attempt, candidate, prior, work, |dir| {
            job::run(&mut self.command("verifier", dir)?, dir, self.launch_limit(false)?)
        })
    }

    fn void_attempt(&self, key: &str, _input: &Value, attempt: u8, reason: &str) -> Result<Candidate> {
        let context = self.context(key, attempt)?;
        Ok(Candidate { files: flatten(&context, context.voided_files(reason)?)?, void_reason: Some(reason.into()) })
    }

    fn stop_after(&self, candidate: &Candidate) -> bool {
        candidate.files.get("producer.json").is_some_and(|bytes| {
            canonical_codec::parse_json(bytes).map_or(true, |summary| summary["faults"] != json!([]))
        })
    }
}

impl Native {
    fn replay_using(&self, key: &str, attempt: u8, candidate: &Candidate, prior: &[Candidate], work: &Path,
        verify: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        self.check_binding()?;
        let attempts = prior.iter().chain([candidate]).cloned().collect::<Vec<_>>();
        let outcome = self.outcome(key, &attempts)?;
        let files = offline::assemble_bundle(&self.plan, &self.rules_bytes, std::slice::from_ref(&outcome), false)?;
        let inventory = canonical_codec::parse_json(&files[wire::INVENTORY_PATH])?;
        let inventory_sha = hex::encode(wire::typed_digest("OFFLINE_CAL_INVENTORY", &inventory)?);
        let bundle: BTreeMap<_, _> = files.iter().map(|(path, bytes)| (path, crate::base64(bytes))).collect();
        let dir = storage::unique_dir(work, "replay")?;
        let request = serde_json::to_vec(&json!({"schemaVersion":"0.9", "op":"verifyOfflineCalibration",
            "input":{"bundle": bundle, "planSha256":self.plan.sha256, "inventorySha256": inventory_sha}}))?;
        storage::write_new(&dir.join("request.json"), &request)?;
        verify(&dir)?;
        let response = fs::read(dir.join("response.json"))?;
        let report = canonical_codec::parse_json(&response)?;
        let output = &report["output"];
        let wrong = || error("VERIFIER_DISAGREEMENT", format!("independent report disagrees for {key} attempt {attempt}; see {}", dir.display()));
        if report["ok"] != true || output["execution"] != "EXECUTION_NOT_VERIFIED" || output["failedChecks"] != json!([])
            || output["inventorySha256"] != inventory_sha || output["planSha256"] != self.plan.sha256
            || !matches!(output["verdict"].as_str(), Some("OFFLINE_INCOMPLETE" | "OFFLINE_TRACE_VERIFIED"))
        {
            return Err(wrong());
        }
        let completed = output["matches"].as_array().ok_or_else(wrong)?;
        let missing = output["missing"].as_array().ok_or_else(wrong)?;
        let context = self.context(key, attempt)?;
        let logical = context.manifest();
        let identity = |row: &Value| row["armId"] == logical.key.arm_id && row["matchIndex"] == logical.match_index().to_string();
        let observed = completed.iter().chain(missing).map(|row| {
            let index = string(row, "matchIndex")?.parse::<u32>().map_err(|_| wrong())?;
            Ok(format!("{}-{index:06}", string(row, "armId")?))
        }).collect::<Result<BTreeSet<_>>>()?;
        if observed != self.keys.keys().cloned().collect() || completed.len() + missing.len() != observed.len() {
            return Err(wrong());
        }
        let replayed = if candidate.void_reason.is_some() {
            if !completed.is_empty() {
                return Err(wrong());
            }
            let row = missing.iter().find(|row| identity(row)).ok_or_else(wrong)?;
            let expected_reason = if attempt == 3 { "RETRIES_EXHAUSTED" } else { "RETRIES_PENDING" };
            if row["reason"] != expected_reason {
                return Err(wrong());
            }
            row
        } else {
            let [row] = completed.as_slice() else { return Err(wrong()) };
            if !identity(row) || row["matchEvidenceId"] != logical.evidence_id || row["acceptedAttempt"] != attempt.to_string() {
                return Err(wrong());
            }
            let seats = row["seatRows"].as_array().filter(|rows| rows.len() == 6).ok_or_else(wrong)?;
            if outcome.rows.iter().zip(seats).any(|(producer, verifier)| SEAT_FIELDS.iter()
                .any(|field| producer[*field] != verifier[*field]))
            {
                return Err(wrong());
            }
            row
        };
        let statuses: Vec<_> = outcome.attempts.iter().map(|record| json!({
            "attempt": record.attempt.to_string(), "voidReason": record.void_reason,
            "disposition": if record.disposition == Disposition::Completed { "COMPLETED" } else { "VOIDED" },
        })).collect();
        if replayed["attempts"] != json!(statuses) {
            return Err(wrong());
        }
        storage::write_once(&dir.join("proof.json"), &canon(&json!({"requestRawSha256": raw_sha(&request),
            "responseRawSha256": raw_sha(&response), "verifierSha256": self.verifier.sha,
            "planSha256": self.plan.sha256, "inventorySha256": inventory_sha, "key": key, "attempt": attempt}))?)?;
        Ok(())
    }

}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key].as_str().filter(|text| !text.is_empty())
        .ok_or_else(|| error("COORDINATOR_BINDING", format!("missing or invalid {key}")))
}

fn flatten(context: &OfflineExecutionContext<'_>, files: Bytes) -> Result<Bytes> {
    let folder = context.folder();
    files.into_iter().map(|(path, bytes)| {
        let name = path.strip_prefix(&folder).and_then(|rest| rest.strip_prefix('/'))
            .filter(|name| WIRE_FILES.contains(name))
            .ok_or_else(|| error("COORDINATOR_EVIDENCE", "unexpected attempt file"))?;
        Ok((name.to_string(), bytes))
    }).collect()
}

fn capture(rules: &Value, plan: &Plan, context: &OfflineExecutionContext<'_>, played: &Played) -> Result<(Value, Vec<u8>)> {
    let mismatch = || error("OBSERVATION_AGREEMENT", "pipe, sidecar, Engine commitment or lifecycle disagrees");
    let pids: BTreeSet<_> = played.seats.iter().map(|seat| seat.pid).collect();
    if pids.len() != 6 || pids.contains(&0) || played.seats.iter().enumerate().any(|(id, seat)| id != seat.seat) {
        return Err(error("NATIVE_SEAT_DISPATCH", "expected six distinct Seat process IDs"));
    }
    let turns = num(&rules["match"]["turns"])?;
    let mut active_until = [turns; 6];
    let mut engine = BTreeMap::new();
    for event in &played.events {
        match event["type"].as_str() {
            Some("OBSERVATION_ISSUED") => {
                let key = (num(&event["turn"])?, num(&event["payload"]["seat"])?);
                if engine.insert(key, &event["payload"]["observationSha256"]).is_some() {
                    return Err(mismatch());
                }
            }
            Some("BANKRUPTCY" | "RUNTIME_FAILURE") => {
                let seat = num(&event["payload"]["seat"])? as usize;
                let until = active_until.get_mut(seat).ok_or_else(mismatch)?;
                *until = (*until).min(num(&event["turn"])?);
            }
            _ => {}
        }
    }
    let mut sidecar = BTreeMap::new();
    for row in &played.observations {
        let key = (num(&row["turn"])?, num(&row["seatId"])?);
        if sidecar.insert(key, &row["observation"]).is_some() {
            return Err(mismatch());
        }
    }
    let expected: BTreeSet<_> = active_until.into_iter().enumerate()
        .flat_map(|(seat, until)| (1..=until).map(move |turn| (turn, seat as u128))).collect();
    let mut seen = BTreeSet::new();
    let mut delivered = Vec::new();
    for frame in &played.delivered {
        let wire = canonical_codec::validate_json::retail_anchored("runtime-message", &frame.bytes, "0.9")?;
        let key = (u128::from(frame.turn), frame.seat as u128);
        let digest = typed_for(true, "observation", "OBSERVATION", &wire["observation"])?;
        if wire["type"] != "OBSERVATION" || num(&wire["turn"])? != key.0 || !seen.insert(key)
            || sidecar.get(&key) != Some(&&wire["observation"]) || engine.get(&key).and_then(|v| v.as_str()) != Some(&digest)
        {
            return Err(mismatch());
        }
        serde_json::to_writer(&mut delivered, &json!({"turn":frame.turn, "seat":frame.seat,
            "frameSha256":raw_sha(&frame.bytes), "frame":std::str::from_utf8(&frame.bytes).map_err(|_| mismatch())?}))?;
        delivered.push(b'\n');
    }
    if seen != expected || seen.len() != sidecar.len() || seen.len() != engine.len() {
        return Err(mismatch());
    }
    let balances = played.terminal_balances.as_object().ok_or_else(|| error("CONSERVATION", "missing terminal balances"))?;
    let mut total = 0u128;
    for (name, value) in balances {
        let mut add = |value: &Value| -> Result<()> {
            total = total.checked_add(num(value)?).ok_or_else(|| error("CONSERVATION", "balance overflow"))?;
            Ok(())
        };
        match name.as_str() {
            "agents" | "npcWallets" => {
                for row in value.as_array().ok_or_else(|| error("CONSERVATION", "expected balance rows"))? {
                    add(if name == "agents" { row } else { &row["walletMgc"] })?;
                }
            }
            _ => add(value)?,
        }
    }
    if total != 229_000_000 || num(&played.terminal_balances["GENESIS_PART"])? != 10_800_000 {
        return Err(error("CONSERVATION", "unexpected frozen P20 supply or genesis PART sink"));
    }
    let seats: Vec<_> = context.manifest().seats.iter().zip(&played.seats).map(|(assignment, seat)| json!({
        "seat": seat.seat, "pid": seat.pid, "policy": assignment.policy_id,
        "selector": plan.policy(&assignment.policy_id).expect("manifest policy").selector,
        "imageSha256": assignment.executable_sha256, "exitCode": seat.exit_code, "killed": seat.killed,
        "finalStatus": seat.final_status, "acceptedFrames": seat.accepted_frames,
        "spawnMs": seat.spawn_elapsed.map(|elapsed| elapsed.as_secs_f64() * 1000.0),
    })).collect();
    let faults: Vec<_> = played.seats.iter().filter_map(|seat| seat.failure_evidence.as_ref()
        .map(|failure| json!({"seat":seat.seat, "turn":failure.turn, "code":failure.code}))).collect();
    let summary = json!({"seats":seats, "faults":faults, "observationCount":seen.len(),
        "pipeRawSha256":raw_sha(&delivered), "terminalBalanceSumMgc":total.to_string(),
        "genesisPartSinkMgc":played.terminal_balances["GENESIS_PART"]});
    Ok((summary, delivered))
}

pub fn worker_gate(expected_spec_sha: &str, path: &Path) -> Result<Native> {
    let mut token = [0; 2];
    std::io::stdin().read_exact(&mut token)?;
    if &token != b"go" || raw_sha(&fs::read(path)?) != expected_spec_sha {
        return Err(error("WORKER_JOB_SETUP", "missing job admission token or changed binding"));
    }
    let native = Native::load(path)?;
    if native.spec_file.sha != expected_spec_sha {
        return Err(error("COORDINATOR_BINDING", "binding changed after opening the worker"));
    }
    if native.qualification_plan() {
        return Ok(native);
    }
    let file = std::env::var_os("AGENTCAPITAL_FORMAL_APPROVAL").ok_or_else(unauthorized)?;
    let root = std::env::var_os("AGENTCAPITAL_FORMAL_ROOT").ok_or_else(unauthorized)?;
    native.authorize_formal(Path::new(&root), Path::new(&file))
}
