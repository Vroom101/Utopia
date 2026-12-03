//! OFFLINE calibration execution (lane 3A): the Stage 2/3 logical-Match scheduler, per-Seat native dispatch, the
//! validated execution context, attempts with infrastructure retries, and evidence export.
//!
//! Contract: `ETHWorld_Wave3/reports/OFFLINE_CALIBRATION_CONTRACT_offline-cal-2.md`. The production Engine, retail Runtime and
//! Match loop (`play::play_offline`) are reused unchanged; only the manifest differs. Nothing here produces or
//! accepts a tournament `match-manifest`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use agent_runtime::process::AgentCommand;
use canonical_codec::offline::{
    self, AttemptRecord, Derived, Disposition, Manifest, MatchKey, Plan, build_inventory, build_ledger,
};
use canonical_codec::sha256_raw;
use economy_engine::instrumentation::{MatchRow, SeatResult};
use serde_json::{Value, json};

use crate::evidence::{self, Files};
use crate::play::{self, MatchSetup, Played};
use crate::util::{Result, RunnerError, canon, dec, typed_for};

/// The environment variable that selects a policy inside a shared executable (`NATIVE_EXECUTABLE_ENV_SELECT_V1`).
pub const POLICY_SELECTOR_ENV: &str = "AGENTCAPITAL_CAL_POLICY";
pub const CONFIG_QUERY_ARG: &str = "--offline-calibration-config";

fn contract(error: canonical_codec::CodecError) -> RunnerError {
    RunnerError::new(error.code, error.reason)
}

/// The logical Matches of a plan, arm by arm, in `matchIndex` order, restricted to the plan's explicit selection.
/// This is the producer's own enumeration; the verifier has an independent one.
pub fn enumerate(plan: &Plan) -> Vec<MatchKey> {
    let mut keys = Vec::new();
    for arm in &plan.arms {
        for scenario in 0..plan.scenario_count {
            for tier in 0..3u8 {
                for rotation in 0..6u8 {
                    let key = MatchKey { arm_id: arm.id.clone(), stage: plan.stage, scenario_index: scenario, tier, rotation };
                    if plan.selection.as_ref().is_none_or(|rows| rows.contains(&key.match_index())) {
                        keys.push(key);
                    }
                }
            }
        }
    }
    keys
}

/// Per-Seat native process dispatch: policy id to a private, hash-verified launch copy of its executable.
///
/// The bytes hashed are the bytes launched: `new` reads each executable once, checks the raw SHA-256 against the
/// plan identity, writes those same bytes to a private directory and launches only that copy. `commands` re-hashes
/// the copy immediately before building the command. Windows also holds a read handle that denies write and
/// delete sharing. Unix uses a private directory and read/execute permissions on each staged file.
pub struct Dispatch {
    paths: BTreeMap<String, PathBuf>,
    locked_files: BTreeMap<String, File>,
    bound_configurations: BTreeSet<String>,
    private_dir: PathBuf,
}

impl Dispatch {
    /// Every policy of the plan must have an executable whose raw SHA-256 equals the plan identity
    /// `executableSha256`. A mismatch is refused before any process starts.
    pub fn new(plan: &Plan, executables: BTreeMap<String, PathBuf>) -> Result<Self> {
        Self::new_in(plan, executables, &std::env::temp_dir())
    }

    pub(crate) fn new_in(plan: &Plan, executables: BTreeMap<String, PathBuf>, parent: &Path) -> Result<Self> {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let private_dir = parent.join(format!("agentcapital-offline-{}-{}", std::process::id(),
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&private_dir)?;
        let mut dispatch = Self {
            paths: BTreeMap::new(), locked_files: BTreeMap::new(), bound_configurations: BTreeSet::new(),
            private_dir,
        };
        for policy in &plan.policies {
            let path = executables.get(&policy.id)
                .ok_or_else(|| RunnerError::new("OFFLINE_EXECUTABLE_MISSING", format!("no executable for policy {}", policy.id)))?;
            let bytes = fs::read(path)?;
            let actual = hex::encode(sha256_raw(&bytes));
            if actual != policy.executable_sha256 {
                return Err(RunnerError::new("OFFLINE_EXECUTABLE_MISMATCH", format!(
                    "policy {}: {} hashes to {actual}, the plan identity says {}", policy.id, path.display(), policy.executable_sha256)));
            }
            let launch = dispatch.private_dir.join(format!("{actual}{}", std::env::consts::EXE_SUFFIX));
            if !dispatch.locked_files.contains_key(&actual) {
                {
                    let mut copy = File::options().write(true).create_new(true).open(&launch)?;
                    copy.write_all(&bytes)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        copy.set_permissions(fs::Permissions::from_mode(0o500))?;
                    }
                }
                let mut lock = File::options();
                lock.read(true);
                #[cfg(windows)]
                {
                    use std::os::windows::fs::OpenOptionsExt;
                    // FILE_SHARE_READ only. Keep the file locked until all attempts finish.
                    lock.share_mode(1);
                }
                dispatch.locked_files.insert(actual, lock.open(&launch)?);
            }
            dispatch.paths.insert(policy.id.clone(), launch);
        }
        Ok(dispatch)
    }

    /// Ask each staged executable for the baked configuration used by the same live selector.
    pub fn bind_configurations(&mut self, plan: &Plan) -> Result<()> {
        self.bound_configurations.clear();
        for policy in &plan.policies {
            let path = self.verified_path(policy)?;
            let bytes = probe_configuration(path, policy.selector.as_deref(), &self.private_dir)?;
            let configuration = canonical_codec::parse_json(&bytes).map_err(|error|
                RunnerError::new("OFFLINE_CONFIGURATION_MISMATCH", error.reason))?;
            if hex::encode(sha256_raw(&bytes)) != policy.configuration_sha256
                || configuration["configVersion"] != policy.document["configVersion"]
                || configuration["calibrationRole"] != policy.role
                || configuration.get("selectorValue") != policy.document.get("selectorValue")
            {
                return Err(RunnerError::new("OFFLINE_CONFIGURATION_MISMATCH",
                    format!("policy {} reported a different configuration digest, version, role or selector", policy.id)));
            }
        }
        self.bound_configurations.extend(plan.policies.iter().map(|policy| policy.identity_sha256.clone()));
        Ok(())
    }

    fn verified_path(&self, policy: &offline::Policy) -> Result<&Path> {
        let path = self.paths.get(&policy.id)
            .ok_or_else(|| RunnerError::new("OFFLINE_EXECUTABLE_MISSING", format!("no executable for policy {}", policy.id)))?;
        let actual = hex::encode(sha256_raw(&fs::read(path)?));
        if actual != policy.executable_sha256 {
            return Err(RunnerError::new("OFFLINE_EXECUTABLE_MISMATCH",
                format!("policy {}: the launch copy changed after verification", policy.id)));
        }
        Ok(path)
    }

    /// The six commands of one Match, in Seat order. The child receives only the policy selector (when the
    /// dispatch mechanism needs one) and, on Windows, `SystemRoot`: never the role, policy id or any identity.
    pub fn commands(&self, plan: &Plan, manifest: &Manifest) -> Result<Vec<AgentCommand>> {
        manifest.seats.iter().map(|seat| {
            let policy = plan.policy(&seat.policy_id)
                .ok_or_else(|| RunnerError::new("OFFLINE_SEAT_ASSIGNMENT_MISMATCH", "Seat names a policy outside the plan"))?;
            if seat.executable_sha256 != policy.executable_sha256 || seat.policy_identity_sha256 != policy.identity_sha256 {
                return Err(RunnerError::new("OFFLINE_POLICY_IDENTITY_MISMATCH", "Seat identity differs from the plan policy"));
            }
            let mut command = AgentCommand::new(self.verified_path(policy)?);
            if cfg!(windows) {
                command = command.inherit_env("SystemRoot");
            }
            if let Some(selector) = &policy.selector {
                command = command.env(POLICY_SELECTOR_ENV, selector);
            }
            Ok(command)
        }).collect()
    }
}

impl Drop for Dispatch {
    fn drop(&mut self) {
        self.locked_files.clear();
        let _ = fs::remove_dir_all(&self.private_dir);
    }
}

fn probe_configuration(path: &Path, selector: Option<&str>, directory: &Path) -> Result<Vec<u8>> {
    const MAX_BYTES: u64 = 64 * 1024;
    let output = directory.join("configuration-output");
    let stdout = File::create(&output)?;
    let failure = |reason: &str| RunnerError::new("OFFLINE_CONFIG_PROBE", format!("{}: {reason}", path.display()));
    let mut command = Command::new(path);
    command.arg(CONFIG_QUERY_ARG).env_clear().stdin(Stdio::null()).stdout(stdout).stderr(Stdio::null());
    if cfg!(windows) {
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
    }
    if let Some(selector) = selector {
        command.env(POLICY_SELECTOR_ENV, selector);
    }
    let mut child = command.spawn().map_err(|error| failure(&error.to_string()))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let result = (|| {
        while Instant::now() < deadline {
            if fs::metadata(&output)?.len() > MAX_BYTES {
                return Err(failure("configuration exceeds 64 KiB"));
            }
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(failure("configuration query failed"));
                }
                let mut bytes = Vec::new();
                File::open(&output)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
                if bytes.is_empty() || bytes.len() as u64 > MAX_BYTES {
                    return Err(failure("configuration is empty or exceeds 64 KiB"));
                }
                return Ok(bytes);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(failure("configuration query timed out"))
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = fs::remove_file(output);
    result
}

/// A validated, immutable execution context for ONE attempt of one logical Match. It is constructible only through
/// `derive`, which recomputes every derived fact (seeds, Stream 19 priority base, genesis state) from the plan and the
/// real retail Scenario and re-validates the resulting manifest against the plan.
pub struct OfflineExecutionContext<'p> {
    plan: &'p Plan,
    manifest: Manifest,
    manifest_bytes: Vec<u8>,
    projection: Value,
}

impl<'p> OfflineExecutionContext<'p> {
    pub fn derive(plan: &'p Plan, rules: &Value, key: &MatchKey, attempt: u8) -> Result<Self> {
        if plan.stage != 2 {
            return Err(RunnerError::new("OFFLINE_ENUMERATION_ONLY", "stage 3 is enumerated and never executed in this revision"));
        }
        match_rules(plan, rules)?;
        let seeds = offline::derive_seeds(plan, key.scenario_index, key.tier, key.match_index()).map_err(contract)?;
        let scenario = crate::RetailScenario::new(seeds.scenario, rules.to_string().as_bytes())?;
        let derived = Derived {
            priority_base: scenario.priority_base()?,
            genesis_sha256: play::retail_genesis_sha(rules, &hex::encode(seeds.scenario), key.tier)?,
        };
        let document = offline::build_manifest(plan, key, attempt, &derived).map_err(contract)?;
        let manifest_bytes = canon(&document)?;
        let manifest = offline::parse_manifest(plan, &manifest_bytes).map_err(contract)?;
        let projection = json!({
            "matchIndex": dec(manifest.match_index()), "tierId": dec(key.tier), "priorityBaseSeat": dec(manifest.priority_base),
            "scenarioSeed": manifest.scenario_seed, "rulesetSha256": manifest.ruleset_sha256,
            "runtimeConfigurationSha256": manifest.runtime_sha256, "genesisStateSha256": manifest.genesis_sha256,
            "seats": manifest.seats.iter().map(|seat| json!({"agentSeed": seat.agent_seed})).collect::<Vec<_>>(),
        });
        Ok(Self { plan, manifest, manifest_bytes, projection })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn manifest_bytes(&self) -> &[u8] {
        &self.manifest_bytes
    }

    pub fn folder(&self) -> String {
        offline::match_dir(&self.manifest.arm_root_sha256, self.manifest.key.stage, self.manifest.match_index(), self.manifest.attempt)
    }

    /// Play the Match with the production loop and real native processes, one per Seat.
    pub fn play(&self, rules: &Value, dispatch: &Dispatch, capture_delivered: bool) -> Result<Played> {
        match_rules(self.plan, rules)?;
        if self.manifest.seats.iter().any(|seat| !dispatch.bound_configurations.contains(&seat.policy_identity_sha256)) {
            return Err(RunnerError::new("OFFLINE_CONFIGURATION_UNBOUND", "bind the executable configurations before running a Match"));
        }
        let commands = dispatch.commands(self.plan, &self.manifest)?;
        let played = play::play_offline(MatchSetup { rules, manifest: &self.projection, commands, capture_delivered })?;
        if played.genesis_sha256 != self.manifest.genesis_sha256 {
            return Err(RunnerError::new("WRONG_GENESIS", "played genesis differs from the manifest commitment"));
        }
        Ok(played)
    }

    /// Evidence files of a completed attempt.
    pub fn completed_files(&self, played: &Played) -> Result<Files> {
        evidence::offline_match_files(&self.folder(), &self.manifest_bytes, self.manifest.digest(), played)
    }

    pub fn voided_files(&self, reason: &str) -> Result<Files> {
        if !offline::VOID_REASONS.contains(&reason) {
            return Err(RunnerError::new("OFFLINE_VOID_REASON", format!("{reason} is not an infrastructure void reason")));
        }
        evidence::offline_voided_attempt(&self.folder(), &self.manifest_bytes, self.manifest.digest(), reason)
    }

    /// The six Seat rows of a completed attempt (profit and marks from the engine's own `MATCH_END`).
    pub fn seat_rows(&self, played: &Played) -> Vec<Value> {
        self.manifest.seats.iter().map(|seat| {
            let mark = &played.final_marks[usize::from(seat.seat_id)];
            let state = &played.final_state["seats"][usize::from(seat.seat_id)];
            json!({
                "matchEvidenceId": self.manifest.evidence_id, "armId": self.manifest.key.arm_id,
                "matchIndex": dec(self.manifest.match_index()), "seatId": dec(seat.seat_id), "lineupSlot": dec(seat.lineup_slot),
                "policyId": seat.policy_id, "policyIdentitySha256": seat.policy_identity_sha256, "calibrationRole": seat.role,
                "cashMgc": mark["cashMgc"], "salvageMgc": mark["salvageMgc"], "finalMarkMgc": mark["finalMarkMgc"],
                "profitMgc": mark["profitMgc"], "attemptsUsed": state["attemptsUsed"], "status": state["status"],
            })
        }).collect()
    }
}

fn match_rules(plan: &Plan, rules: &Value) -> Result<()> {
    let ruleset = typed_for(true, "ruleset", "RULESET", rules)?;
    let runtime = typed_for(true, "runtime-configuration", "RUNTIME_CONFIGURATION", &rules["runtime"])?;
    if ruleset != plan.ruleset_sha256 || runtime != plan.runtime_sha256 {
        return Err(RunnerError::new("OFFLINE_PLAN_MISMATCH", "Ruleset or Runtime Configuration differs from the plan"));
    }
    Ok(())
}

/// What one attempt produced. Agent failure, inactivity and bankruptcy are outcomes inside `Completed`; only a
/// genuine infrastructure failure is `Infrastructure`.
pub enum AttemptResult {
    Completed(Box<Played>),
    Infrastructure(&'static str),
}

pub struct LogicalOutcome {
    pub key: MatchKey,
    pub arm_root: String,
    pub files: Files,
    pub attempts: Vec<AttemptRecord>,
    pub accepted: Option<u8>,
    pub rows: Vec<Value>,
    /// Input to the existing A5 instrumentation, scoped to this outcome's arm.
    pub a5_row: Option<MatchRow>,
    /// Operating-system process ids of the accepted attempt's six Agents. Non-deterministic: never in the bundle.
    pub pids: Vec<u32>,
}

/// Run one logical Match: attempt 1, then at most two genuine-infrastructure retries from genesis with the same
/// identity, seeds and inputs, stopping at the first completed attempt.
pub fn execute_logical_match(plan: &Plan, rules: &Value, key: &MatchKey,
    runner: &mut dyn FnMut(&OfflineExecutionContext<'_>) -> Result<AttemptResult>) -> Result<LogicalOutcome> {
    let mut files = Files::new();
    let mut attempts = Vec::new();
    let mut accepted = None;
    let mut rows = Vec::new();
    let mut a5_row = None;
    let mut pids = Vec::new();
    let mut arm_root = String::new();
    for attempt in 1..=3u8 {
        let context = OfflineExecutionContext::derive(plan, rules, key, attempt)?;
        arm_root = context.manifest().arm_root_sha256.clone();
        let (attempt_files, disposition, reason, terminal) = match runner(&context)? {
            AttemptResult::Completed(played) => {
                rows = context.seat_rows(&played);
                let manifest = context.manifest();
                let seats = manifest.seats.iter().zip(&rows).map(|(seat, row)| {
                    let profit_mgc = row["profitMgc"].as_str().and_then(|profit| profit.parse().ok())
                        .ok_or_else(|| RunnerError::new("ARITHMETIC", "terminal profit exceeds the A5 integer range"))?;
                    Ok(SeatResult { seat: seat.seat_id, policy: seat.policy_identity_sha256.clone(), profit_mgc })
                }).collect::<Result<Vec<_>>>()?;
                a5_row = Some(MatchRow {
                    seed: manifest.scenario_seed.clone(), tier: ["Constrained", "Standard", "Expanded"][usize::from(key.tier)].into(),
                    rotation: key.rotation, seats,
                });
                pids = played.seats.iter().map(|seat| seat.pid).collect();
                let terminal = offline::terminal_rows(&rows.iter()
                    .map(|row| (row["profitMgc"].as_str().unwrap_or_default(), row["attemptsUsed"].as_str().unwrap_or_default()))
                    .collect::<Vec<_>>());
                (context.completed_files(&played)?, Disposition::Completed, None, Some(terminal))
            }
            AttemptResult::Infrastructure(reason) => {
                (context.voided_files(reason)?, Disposition::Voided, Some(reason.to_owned()), None)
            }
        };
        let folder = context.folder();
        let raw = |name: &str| hex::encode(sha256_raw(&attempt_files[&format!("{folder}/{name}")]));
        attempts.push(AttemptRecord {
            attempt, disposition, void_reason: reason,
            manifest_raw_sha256: raw("offline-match-manifest.json"),
            trace_raw_sha256: raw("trace.jsonl"),
            sidecars: terminal.as_ref().map(|_| [raw("agent-inputs.json"), raw("observation-sidecar.json"), raw("byte-counter-sidecar.json")]),
            terminal_rows: terminal,
        });
        files.extend(attempt_files);
        if disposition == Disposition::Completed {
            accepted = Some(attempt);
            break;
        }
    }
    Ok(LogicalOutcome { key: key.clone(), arm_root, files, attempts, accepted, rows, a5_row, pids })
}

/// The real native runner retries OS-reported resource exhaustion during process creation. Other start errors
/// propagate. Agent errors after process creation stay in the completed Match's evidence.
pub fn native_runner<'a>(rules: &'a Value, dispatch: &'a Dispatch, capture_delivered: bool)
    -> impl FnMut(&OfflineExecutionContext<'_>) -> Result<AttemptResult> + 'a {
    move |context| match context.play(rules, dispatch, capture_delivered) {
        Ok(played) => Ok(AttemptResult::Completed(Box::new(played))),
        Err(error) if error.code == "OFFLINE_HOST_RESOURCE_EXHAUSTION" =>
            Ok(AttemptResult::Infrastructure("HOST_RESOURCE_EXHAUSTION")),
        Err(error) => Err(error),
    }
}

/// Assemble the complete offline evidence bundle: plan, Ruleset, every attempt file, one ledger per arm and the
/// inventory. `outcomes` must cover exactly the plan's logical Matches.
pub fn export_bundle(plan: &Plan, ruleset_bytes: &[u8], outcomes: &[LogicalOutcome]) -> Result<Files> {
    assemble_bundle(plan, ruleset_bytes, outcomes, true)
}

/// Build a bounded replay request under the original plan anchor. The verifier reports every
/// omitted key separately and independently verifies the evidence for the keys provided.
pub(crate) fn assemble_bundle(plan: &Plan, ruleset_bytes: &[u8], outcomes: &[LogicalOutcome], complete: bool) -> Result<Files> {
    let expected: BTreeSet<MatchKey> = enumerate(plan).into_iter().collect();
    let actual: BTreeSet<MatchKey> = outcomes.iter().map(|outcome| outcome.key.clone()).collect();
    if !actual.is_subset(&expected) || (complete && expected != actual) || outcomes.len() != actual.len() {
        return Err(RunnerError::new("OFFLINE_COVERAGE_MISMATCH", "outcomes do not match the required plan keys"));
    }
    let mut files = Files::new();
    files.insert(offline::PLAN_PATH.into(), plan.canonical_bytes());
    files.insert(offline::RULESET_PATH.into(), ruleset_bytes.to_vec());
    for arm in &plan.arms {
        let mut rows: BTreeMap<u32, Vec<AttemptRecord>> = BTreeMap::new();
        for outcome in outcomes.iter().filter(|outcome| outcome.key.arm_id == arm.id) {
            files.extend(outcome.files.clone());
            rows.insert(outcome.key.match_index(), outcome.attempts.clone());
        }
        let (ledger, _) = build_ledger(&plan.sha256, &arm.id, &arm.root_sha256, plan.stage, &rows).map_err(contract)?;
        files.insert(format!("{}{}/attempt-ledger.json", offline::ARM_DIR_PREFIX, arm.root_sha256), canon(&ledger)?);
    }
    let (inventory, _) = build_inventory(&plan.sha256, &files).map_err(contract)?;
    files.insert(offline::INVENTORY_PATH.into(), canon(&inventory)?);
    Ok(files)
}

/// Run every logical Match of a plan serially with real native processes and export the bundle.
pub fn run_plan(plan_bytes: &[u8], ruleset_bytes: &[u8], executables: BTreeMap<String, PathBuf>) -> Result<(Files, Vec<LogicalOutcome>)> {
    let plan = Plan::parse(plan_bytes).map_err(contract)?;
    if plan.stage != 2 {
        return Err(RunnerError::new("OFFLINE_ENUMERATION_ONLY", "stage 3 is enumerated and never executed in this revision"));
    }
    let rules = canonical_codec::validate_json::retail_anchored("ruleset", ruleset_bytes, "0.9")?;
    match_rules(&plan, &rules)?;
    let mut dispatch = Dispatch::new(&plan, executables)?;
    dispatch.bind_configurations(&plan)?;
    let mut runner = native_runner(&rules, &dispatch, false);
    let mut outcomes = Vec::new();
    for key in enumerate(&plan) {
        outcomes.push(execute_logical_match(&plan, &rules, &key, &mut runner)?);
    }
    let files = export_bundle(&plan, ruleset_bytes, &outcomes)?;
    Ok((files, outcomes))
}

/// Write bundle files under `out`.
pub fn write_bundle(out: &Path, files: &Files) -> Result<()> {
    for path in files.keys() {
        offline::classify_path(path).map_err(contract)?;
    }
    for (path, bytes) in files {
        let target = out.join(path);
        std::fs::create_dir_all(target.parent().expect("bundle files have a parent"))?;
        std::fs::write(target, bytes)?;
    }
    Ok(())
}
