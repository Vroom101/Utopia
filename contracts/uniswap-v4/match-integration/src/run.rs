//! The lifecycle of `agentcapital-match` (U4 brief "Match phases"; economic phase ordering unchanged):
//!
//! 1. Build and validate the retail 0.9 Match manifest (optionally equal to an issued manifest file); derive
//!    identities and the 60-slot shock schedule.
//! 2. `admit`: connect to an already-running fresh loopback Anvil (chain 31337), deploy and admit through
//!    `DeployU2Attempt.s.sol`, finalize the manifest, verify the Engine start and the admission on chain, write
//!    `<out>/admission/` and exit with no Turn played. The orchestrator then issues the trust anchor (stage 2) and an
//!    anchor ack.
//! 3. `play`: verify the signed acknowledgement and executable commitments, re-read the untouched
//!    admission from RPC, then
//!    `Orchestrator::create` (UniswapV4Local, RequireChain, firstTurn 1) and `match_runner::play_with` with the
//!    settlement driver: per Turn the START shock is settled and reconciled through the START gate before any
//!    Observation is built, then `run_turn` settles the real plan. Any settlement error aborts; no native fallback.
//! 4. `Orchestrator::finish` (G3), then `authority.complete(attemptId, journalDigest)` from the local owner with
//!    `cast send`, reconciled against the receipt, the `AttemptCompleted` log and `attempt()`.
//! 5. Operation claims from the journal and `AnvilPort::operation_evidence`; independent `eth_getLogs` readback of
//!    every shock. The node is LEFT RUNNING for the independent capture; the runner never starts or stops it.
//! 6. Native control through `match_runner::play`, parity comparison, bundle, replay export.
//!
//! `run` uses the same authorization gate and can exercise START recovery against an authorized admission.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use agent_capital_identity as identity;
use agent_runtime::process::AgentCommand;
use market_settlement::canon::hex32;
use market_settlement::core::{addr_hex, OpBody};
use market_settlement::orchestrator::{Config, MarketMode, Orchestrator, ProvenancePolicy};
use match_runner::{MatchSetup, Played};
use serde_json::{json, Value};

use crate::anchor_wire::{self as wire, AckError};
use crate::bundle::Bundle;
use crate::config::{Mode, RunConfig};
use crate::deploy::{self, Deployment};
use crate::driver::{observer, Armed, Marks, RecoveryCase, RecoveryPlan, SettlementDriver, TurnRecord};
use crate::node::{run_recorded, Node, ProcLog};
use crate::{canon, fixture, parity, sha256_hex, Error, Result};

const POLICY_ENV: &str = "AGENTCAPITAL_CAL_POLICY";

struct SeatIdentity {
    policy: String,
    configuration: Value,
    configuration_sha256: String,
}

fn seat_commands(cfg: &RunConfig) -> Vec<AgentCommand> {
    cfg.seat_policies.iter().map(|policy| {
        let mut command = AgentCommand::new(&cfg.agent_executable);
        if cfg!(windows) {
            command = command.inherit_env("SystemRoot");
        }
        command.env(POLICY_ENV, policy)
    }).collect()
}

/// Each Seat's policy configuration, as the executable reports it for its selector.
fn seat_identities(cfg: &RunConfig, log: &ProcLog) -> Result<Vec<SeatIdentity>> {
    cfg.seat_policies.iter().map(|policy| {
        let mut command = Command::new(&cfg.agent_executable);
        command.arg("--offline-calibration-config").env_clear().env(POLICY_ENV, policy);
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        let output = run_recorded(log, &format!("native-policy --offline-calibration-config ({policy})"), command)?;
        if !output.status.success() {
            return Err(Error::new("SEAT_POLICY", format!("{policy}: {}", String::from_utf8_lossy(&output.stderr))));
        }
        let configuration: Value = serde_json::from_slice(&output.stdout)?;
        if configuration["policyId"] != policy.as_str() {
            return Err(Error::new("SEAT_POLICY", format!("{policy}: executable reports another policy")));
        }
        Ok(SeatIdentity { policy: policy.clone(), configuration_sha256: sha256_hex(&canon(&configuration)?), configuration })
    }).collect()
}

fn seats_json(seats: &[SeatIdentity], played: &Played, exe_sha: &str) -> Value {
    json!({"executableSha256": exe_sha, "dispatch": "NATIVE_EXECUTABLE_ENV_SELECT_V1", "selectorEnv": POLICY_ENV,
        "seats": played.seats.iter().map(|seat| {
            let id = &seats[seat.seat];
            json!({"seat": seat.seat.to_string(), "policy": id.policy, "executableSha256": exe_sha,
                "configurationSha256": id.configuration_sha256, "configuration": id.configuration,
                "pid": seat.pid.to_string(), "acceptedFrames": seat.accepted_frames.to_string(),
                "exitCode": seat.exit_code.map(|code| code.to_string()), "killedByHost": seat.killed,
                "runtimeStatus": seat.final_status,
                "finalStatus": played.final_state["seats"][seat.seat]["status"],
                "failure": seat.failure_evidence.as_ref().map(|failure| failure.code)})
        }).collect::<Vec<_>>()})
}

fn record_seat_pids(log: &ProcLog, label: &str, played: &Played) {
    for seat in &played.seats {
        log.record(&format!("AGENT {label} seat={} pid={} exit={:?} killed={}", seat.seat, seat.pid, seat.exit_code, seat.killed));
    }
}

fn us(duration: std::time::Duration) -> String {
    duration.as_micros().to_string()
}

fn stats(values: &mut [u128]) -> Value {
    if values.is_empty() {
        return json!({"count": "0"});
    }
    values.sort_unstable();
    let pick = |q: f64| values[((values.len() as f64 - 1.0) * q).round() as usize];
    json!({"count": values.len().to_string(), "total": values.iter().sum::<u128>().to_string(),
        "median": pick(0.5).to_string(), "p95": pick(0.95).to_string(), "max": values[values.len() - 1].to_string(),
        "min": values[0].to_string()})
}

fn evidence_files(manifest: &Value, played: &Played) -> Result<match_runner::Files> {
    let files = match_runner::match_files("match", manifest, played, true)?;
    // Profile §3 names: observation and byte-counter sidecars as observations.json / byte-counters.json.
    Ok(files.into_iter().map(|(path, bytes)| {
        let path = match path.as_str() {
            "match/observation-sidecar.json" => "match/observations.json".to_owned(),
            "match/byte-counter-sidecar.json" => "match/byte-counters.json".to_owned(),
            _ => path,
        };
        (path, bytes)
    }).collect())
}

/// Everything derived from the configuration before any chain contact.
struct Prepared {
    manifest: Value,
    exe_sha: String,
    ids: fixture::Identities,
    entries: Vec<(u32, bool, u64)>,
    schedule: market_settlement::shocks::ShockSchedule,
    probe: Value,
}

/// The Match manifest the runner plays: derived from the configuration; when the configuration names an issued
/// manifest (`matchManifest`), that file must validate against the frozen schema and equal the derived manifest.
pub fn match_manifest(cfg: &RunConfig) -> Result<(Value, String)> {
    let exe_bytes = fs::read(&cfg.agent_executable)
        .map_err(|e| Error::new("CONFIG", format!("Agent executable {}: {e}", cfg.agent_executable.display())))?;
    let exe_sha = sha256_hex(&exe_bytes);
    let manifest = fixture::manifest(cfg, &exe_sha)?;
    if let Some(path) = &cfg.match_manifest {
        let bytes = fs::read(path).map_err(|e| Error::new("CONFIG", format!("issued Match manifest {}: {e}", path.display())))?;
        let issued = canonical_codec::validate_json::retail_anchored("match-manifest", &bytes, "0.9")?;
        if issued != manifest {
            return Err(Error::new("MANIFEST_MISMATCH", format!(
                "issued Match manifest {} differs from the manifest derived from the configuration", path.display())));
        }
    }
    Ok((manifest, exe_sha))
}

fn prepare(cfg: &RunConfig) -> Result<Prepared> {
    let (manifest, exe_sha) = match_manifest(cfg)?;
    let ids = fixture::identities(&manifest, cfg.chain_id)?;
    let entries = fixture::shock_entries(&cfg.ruleset, cfg.scenario_seed)?;
    let schedule = fixture::schedule(turns_of(cfg) as u32, &entries)?;
    let probe = fixture::turn_one_probe(&cfg.ruleset, &manifest)?;
    Ok(Prepared { manifest, exe_sha, ids, entries, schedule, probe })
}

fn run_id() -> String {
    format!("{}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
        std::process::id())
}

fn refuse_existing(out: &Path) -> Result<()> {
    for name in [crate::bundle::ROOT, "settlement", ADMISSION] {
        if out.join(name).exists() {
            return Err(Error::new("BUNDLE_EXISTS", format!("{} already exists", out.join(name).display())));
        }
    }
    Ok(())
}

/// Folder of `<out>` holding the admission record that `play` consumes.
pub const ADMISSION: &str = "admission";
pub const ADMISSION_FORMAT: &str = "utopia-u4-admission/v1";
const ADMISSION_FILES: [&str; 4] = ["deploy-input.json", "deploy-manifest.json", "broadcast-run-latest.json", "match-manifest.json"];

/// Deploy and admit, then write `<out>/admission/`: the exact deploy input, the finalized U2 manifest, forge's
/// broadcast log, the Match manifest and `deployment-manifest.json` (authority, binding, attemptId, admission
/// transaction and block, genesis reserves, operators, file digests).
fn admit_on(cfg: &RunConfig, out: &Path, log: &ProcLog, p: &Prepared, node: &Node) -> Result<(Deployment, Value)> {
    let logs = out.join("logs");
    fs::create_dir_all(&logs)?;
    let run_id = run_id();
    let run_dir = deploy::contracts_script_dir(cfg).join(&run_id);
    let dep = deploy::deploy(cfg, node, log, &p.ids, &p.entries, &p.schedule, &p.probe, &run_dir, &logs)?;
    let dir = out.join(ADMISSION);
    fs::create_dir_all(&dir)?;
    let files: [(&str, Vec<u8>); 4] = [
        ("deploy-input.json", fs::read(run_dir.join("deploy-input.json"))?),
        ("deploy-manifest.json", serde_json::to_vec_pretty(&dep.manifest)?),
        ("broadcast-run-latest.json", serde_json::to_vec_pretty(&dep.broadcast)?),
        ("match-manifest.json", canon(&p.manifest)?),
    ];
    let mut digests = serde_json::Map::new();
    for (name, bytes) in &files {
        fs::write(dir.join(name), bytes)?;
        digests.insert((*name).to_owned(), json!(sha256_hex(bytes)));
    }
    let id = &dep.identity;
    let admission_tx = dep.manifest["admissionTransaction"].as_str().unwrap_or("").to_ascii_lowercase();
    let admission_block = dep.broadcast["receipts"].as_array().into_iter().flatten()
        .find(|r| r["transactionHash"].as_str().map(str::to_ascii_lowercase) == Some(admission_tx.clone()))
        .map(|r| deploy::quantity(&r["blockNumber"])).transpose()?
        .ok_or_else(|| Error::new("DEPLOY", "admission receipt is missing from the broadcast log"))?;
    let genesis = id.genesis();
    let chain_view = node.cast(&["block", "0", "--field", "hash"])?;
    let record = json!({
        "format": ADMISSION_FORMAT, "chainId": id.chain_id.to_string(), "rpcPort": node.port.to_string(),
        "chainViewId": chain_view.to_ascii_lowercase(),
        "authority": addr_hex(&id.authority), "attemptId": hex32(&id.attempt_id), "bindingDigest": hex32(&id.deployment_record_digest()),
        "logicalMatchId": hex32(&id.logical_match_id), "attempt": id.attempt.to_string(), "firstTurn": id.first_turn.to_string(),
        "scenarioId": hex32(&id.scenario_id), "rulesetSha256": hex32(&id.ruleset_sha256), "matchDomain": hex32(&id.match_domain),
        "shockScheduleRoot": hex32(&id.shock_schedule_root),
        "admissionTransaction": admission_tx, "admissionBlock": admission_block.to_string(),
        "genesisReserves": {"RAW": genesis[0].to_json(), "PART": genesis[1].to_json()},
        "operators": {"owner": dep.manifest["owner"].as_str().unwrap_or("").to_ascii_lowercase(),
            "controllerDeployer": dep.manifest["controllerDeployer"].as_str().unwrap_or("").to_ascii_lowercase(),
            "swapOperator": addr_hex(&id.swap_operator), "shockOperator": addr_hex(&id.shock_operator)},
        "seatAccounts": id.seat_accounts().iter().map(addr_hex).collect::<Vec<_>>(),
        "contracts": {"poolManager": addr_hex(&id.pool_manager), "controller": addr_hex(&id.controller), "vault": addr_hex(&id.vault),
            "router": addr_hex(&id.router), "hook": addr_hex(&id.hook), "raw": addr_hex(&id.raw)},
        "deploymentTransactions": dep.manifest["deploymentTransactions"],
        "matchManifestSha256": sha256_hex(&canon(&p.manifest)?), "agentExecutableSha256": p.exe_sha,
        "rulesetFileSha256": sha256_hex(&cfg.ruleset_bytes),
        "forgeRunDir": run_dir.display().to_string(), "forgeState": dep.forge_state, "deploymentTimings": dep.timings,
        "files": digests, "turnsPlayed": "0",
        "note": "admission only: no Turn was played; `play` requires an anchor ack naming this attemptId and authority",
    });
    fs::write(dir.join("deployment-manifest.json"), serde_json::to_vec_pretty(&record)?)?;
    Ok((dep, record))
}

/// `agentcapital-match admit`: deploy and admit only; writes `<out>/admission/` and exits with no Turn played. The
/// node keeps running (its owner stops it by PID).
pub fn admit(cfg: &RunConfig, out: &Path) -> Result<Value> {
    if cfg.mode != Mode::UniswapV4Local {
        return Err(Error::new("UNSUPPORTED_MODE", "admit needs mode uniswap-v4-local"));
    }
    if cfg.recovery_test {
        return Err(Error::new("CONFIG", "admit never runs a recovery test"));
    }
    let log = ProcLog(cfg.proc_log.clone());
    fs::create_dir_all(out)?;
    refuse_existing(out)?;
    let prepared = prepare(cfg)?;
    let node = Node::connect(&cfg.foundry_bin, cfg.rpc_port, &log, true)?;
    let (_, record) = admit_on(cfg, out, &log, &prepared, &node)?;
    Ok(json!({"phase": "admitted", "deploymentManifest": out.join(ADMISSION).join("deployment-manifest.json").display().to_string(),
        "attemptId": record["attemptId"], "authority": record["authority"], "bindingDigest": record["bindingDigest"],
        "admissionTransaction": record["admissionTransaction"], "admissionBlock": record["admissionBlock"],
        "rpcPort": record["rpcPort"], "turnsPlayed": 0}))
}

/// Authorization files and the independently recorded SHA-256 of the orchestrator's stage 1.
pub struct AnchorInput<'a> {
    pub stage1: &'a Path,
    pub stage2: &'a Path,
    pub ack: &'a Path,
    pub stage1_sha256: &'a str,
}

struct Anchor {
    documents: [(&'static str, Vec<u8>); 3],
    signed: Value,
}

impl From<AckError> for Error {
    fn from(AckError(code, reason): AckError) -> Self {
        Self::new(code, reason)
    }
}

impl Anchor {
    fn read(input: &AnchorInput<'_>) -> Result<Self> {
        let ack = wire::read(input.ack, "ANCHOR_ACK_MISSING")?;
        let one = wire::read(input.stage1, "ANCHOR_STAGE1_MISSING")?;
        let two = wire::read(input.stage2, "ANCHOR_STAGE2_MISSING")?;
        let signed = wire::verify(&one, &two, &ack, input.stage1_sha256)?;
        Ok(Self { documents: [(wire::STAGE1, one), (wire::STAGE2, two), (wire::ACK, ack)], signed })
    }

    fn check_executable(&self, field: &str, path: &Path) -> Result<()> {
        if self.signed["executables"][field] != wire::file_sha(path)? {
            return Err(Error::new("ANCHOR_EXECUTABLE_MISMATCH", field));
        }
        Ok(())
    }

    fn check_match(&self, cfg: &RunConfig, p: &Prepared) -> Result<()> {
        let manifest_digest = canonical_codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest",
            &canon(&p.manifest)?, "0.9")?;
        let ids = &p.ids;
        let actual = json!({
            "chainId": cfg.chain_id.to_string(), "matchManifestSha256": hex::encode(manifest_digest),
            "rulesetSha256": hex::encode(ids.ruleset_sha256), "scenarioId": hex32(&ids.scenario_id),
            "scenarioSeedCommitment": hex32(&cfg.scenario_seed), "matchDomain": hex32(&ids.match_domain),
            "logicalMatchId": hex32(&ids.logical_match_id), "attempt": ids.attempt.to_string(),
            "attemptId": hex32(&ids.attempt_id), "firstTurn": "1",
        });
        wire::compare(&self.signed, &actual, &["chainId", "matchManifestSha256", "rulesetSha256", "scenarioId",
            "scenarioSeedCommitment", "matchDomain", "logicalMatchId", "attempt", "attemptId", "firstTurn"],
            "ANCHOR_MATCH_MISMATCH")?;
        if self.signed["executables"]["nativePolicySha256"] != p.exe_sha {
            return Err(Error::new("ANCHOR_EXECUTABLE_MISMATCH", "nativePolicySha256"));
        }
        Ok(())
    }

    fn check_live(&self, node: &Node, dep: &Deployment) -> Result<()> {
        use market_settlement::port::SettlementPort;
        let id = &dep.identity;
        let evidence = dep.port.identity_evidence().ok_or_else(|| Error::new("ANCHOR_CHAIN_MISMATCH", "admission evidence"))?;
        let event = &evidence["admissionLog"];
        let actual = json!({
            "genesisHash": evidence["chainViewId"], "authority": addr_hex(&id.authority),
            "bindingDigest": hex32(&id.deployment_record_digest()), "admissionTransaction": event["transactionHash"],
            "admissionBlock": deploy::quantity(&event["blockNumber"])?.to_string(), "admissionBlockHash": event["blockHash"],
            "operators": {"swapOperator": addr_hex(&id.swap_operator), "shockOperator": addr_hex(&id.shock_operator)},
        });
        wire::compare(&self.signed, &actual, &wire::CHAIN_FIELDS, "ANCHOR_CHAIN_MISMATCH")?;
        let ordinal = dep.port.last_ordinal().map_err(|e| Error::new("ANCHOR_CHAIN_MISMATCH", e.to_string()))?;
        if ordinal != 0 {
            return Err(Error::new("ATTEMPT_ALREADY_SETTLING", format!("the custodian ordinal is {ordinal}")));
        }
        self.check_head(node)
    }

    fn check_head(&self, node: &Node) -> Result<()> {
        let head = node.cast(&["block-number"])?;
        if self.signed["admissionBlock"].as_str() != Some(head.as_str()) {
            return Err(Error::new("ANCHOR_HEAD_MISMATCH", format!("head {head} must equal the signed admission block")));
        }
        Ok(())
    }
}

/// Read `<out>/admission/deployment-manifest.json` and check the digests of the files it names.
pub fn read_admission(out: &Path) -> Result<Value> {
    let dir = out.join(ADMISSION);
    let path = dir.join("deployment-manifest.json");
    let record: Value = canonical_codec::parse_json(&fs::read(&path)
        .map_err(|e| Error::new("ADMISSION_MISSING", format!("{}: {e} (run admit first)", path.display())))?)?;
    if record["format"] != ADMISSION_FORMAT {
        return Err(Error::new("ADMISSION_RECORD", format!("{} is not {ADMISSION_FORMAT}", path.display())));
    }
    for name in ADMISSION_FILES {
        let bytes = fs::read(dir.join(name)).map_err(|e| Error::new("ADMISSION_RECORD", format!("{name}: {e}")))?;
        if record["files"][name] != sha256_hex(&bytes) {
            return Err(Error::new("ADMISSION_RECORD", format!("{name} differs from the admission record digest")));
        }
    }
    Ok(record)
}

/// Play the authorized attempt without recovery injection.
pub fn play(cfg: &RunConfig, out: &Path, input: &AnchorInput<'_>) -> Result<Value> {
    if cfg.recovery_test {
        return Err(Error::new("CONFIG", "play never runs a recovery test"));
    }
    play_authorized(cfg, out, input)
}

/// Use the same authorization barrier for the optional START recovery exercise.
pub fn run(cfg: &RunConfig, out: &Path, input: &AnchorInput<'_>) -> Result<Value> {
    play_authorized(cfg, out, input)
}

fn play_authorized(cfg: &RunConfig, out: &Path, input: &AnchorInput<'_>) -> Result<Value> {
    let total_started = Instant::now();
    if cfg.mode != Mode::UniswapV4Local {
        return Err(Error::new("UNSUPPORTED_MODE", "economic execution requires an authorized contract-backed attempt"));
    }
    let anchor = Anchor::read(input)?;
    anchor.check_executable("agentcapitalMatchSha256", &std::env::current_exe()?)?;
    anchor.check_executable("nativePolicySha256", &cfg.agent_executable)?;
    let admission = read_admission(out)?;
    let prepared = prepare(cfg)?;
    anchor.check_match(cfg, &prepared)?;

    for name in [crate::bundle::ROOT, "settlement"] {
        if out.join(name).exists() {
            return Err(Error::new("BUNDLE_EXISTS", format!("{} already exists", out.join(name).display())));
        }
    }
    let dir = out.join(ADMISSION);
    if fs::read(dir.join("match-manifest.json"))? != canon(&prepared.manifest)? {
        return Err(Error::new("ADMISSION_MISMATCH", "the configuration derives another Match manifest than the admitted one"));
    }
    if admission["rpcPort"] != cfg.rpc_port.to_string() {
        return Err(Error::new("ADMISSION_MISMATCH", format!("admitted on port {}, play configured for {}", admission["rpcPort"], cfg.rpc_port)));
    }
    wire::compare(&anchor.signed, &admission, &["authority", "attemptId", "bindingDigest", "admissionTransaction",
        "admissionBlock"], "ANCHOR_ADMISSION_MISMATCH")?;
    if admission["chainViewId"] != anchor.signed["genesisHash"] {
        return Err(Error::new("ANCHOR_GENESIS_MISMATCH", "admission record genesis differs from the signed genesis"));
    }

    let trusted_cast = wire::cast_path()?.canonicalize()?;
    if crate::node::executable(&cfg.foundry_bin, "cast").canonicalize().ok().as_ref() != Some(&trusted_cast) {
        return Err(Error::new("ANCHOR_CAST", "the configured Foundry cast differs from the trusted cast"));
    }
    let log = ProcLog(cfg.proc_log.clone());
    let node_started = Instant::now();
    let node = Node::connect(&cfg.foundry_bin, cfg.rpc_port, &log, false)?;
    let chain_view = node.cast(&["block", "0", "--field", "hash"])?.to_ascii_lowercase();
    if anchor.signed["genesisHash"] != chain_view {
        return Err(Error::new("ANCHOR_GENESIS_MISMATCH", "RPC genesis differs from the signed genesis"));
    }
    anchor.check_head(&node)?;
    let node_us = us(node_started.elapsed());
    let read = |name: &str| -> Result<Value> { Ok(canonical_codec::parse_json(&fs::read(dir.join(name))?)?) };
    let dep = deploy::attach(cfg, &node, &prepared.ids, &prepared.entries, &prepared.schedule, &prepared.probe,
        read("deploy-input.json")?, read("deploy-manifest.json")?, read("broadcast-run-latest.json")?,
        admission["deploymentTimings"].clone(), admission["forgeState"].clone())?;
    anchor.check_live(&node, &dep)?;
    let seats = seat_identities(cfg, &log)?;
    settle_and_export(cfg, out, &log, &prepared, &seats, &node, &dep, &anchor, total_started, &node_us)
}

struct OperationRow {
    ordinal: u64,
    claim: Value,
    gas: u64,
    class: String,
}

/// The recovery plan of `run --recovery-test yes`: cases a, b and c on the first three scheduled START-shock Turns.
fn recovery_plan(entries: &[(u32, bool, u64)]) -> Result<RecoveryPlan> {
    if entries.len() < RecoveryCase::ALL.len() {
        return Err(Error::new("CONFIG", "the recovery test needs three scheduled START-shock Turns"));
    }
    Ok(RecoveryPlan { cases: entries.iter().zip(RecoveryCase::ALL).map(|(e, case)| (e.0 as u16, case)).collect(), evidence: Vec::new() })
}

/// Independent chain readback of one shock operation over raw JSON-RPC (`cast rpc eth_getLogs`, `cast call`): every
/// `ShockApplied` log whose logicalKey topic is the operation, with its transaction's receipt status, and the hook's
/// `consumed(opId)` flag.
fn shock_readback(node: &Node, hook: &str, op: &str) -> Result<Value> {
    let topic = hex32(&identity::keccak256(market_settlement::chain::abi::ShockApplied::SIGNATURE.as_bytes()));
    let filter = json!({"address": hook, "fromBlock": "0x0", "toBlock": "latest", "topics": [topic, Value::Null, op]});
    let logs: Value = serde_json::from_str(&node.cast(&["rpc", "eth_getLogs", &filter.to_string()])?)?;
    let mut rows = Vec::new();
    for log in logs.as_array().into_iter().flatten() {
        let tx = log["transactionHash"].as_str().unwrap_or("");
        let receipt: Value = serde_json::from_str(&node.cast(&["rpc", "eth_getTransactionReceipt", &json!(tx).to_string()])?)?;
        rows.push(json!({"txHash": tx, "blockNumber": log["blockNumber"], "receiptStatus": receipt["status"]}));
    }
    let consumed = node.cast(&["call", hook, "consumed(bytes32)(uint256)", op])?;
    let successful = rows.iter().filter(|row| row["receiptStatus"] == "0x1").count();
    Ok(json!({"opId": op, "shockAppliedLogs": rows.len().to_string(), "successfulShockTransactions": successful.to_string(),
        "logs": rows, "hookConsumed": consumed, "source": "cast rpc eth_getLogs / eth_getTransactionReceipt, cast call consumed(bytes32)"}))
}

#[allow(clippy::too_many_arguments)]
fn settle_and_export(cfg: &RunConfig, out: &Path, log: &ProcLog, p: &Prepared, seats: &[SeatIdentity], node: &Node,
    dep: &Deployment, anchor: &Anchor, total_started: Instant, node_us: &str) -> Result<Value>
{
    let manifest = &p.manifest;
    let (exe_sha, ids, entries) = (p.exe_sha.as_str(), &p.ids, p.entries.as_slice());
    let mut bundle = Bundle::create(out)?;
    let logs = out.join("logs");
    fs::create_dir_all(&logs)?;
    let settlement_root = out.join("settlement");
    if settlement_root.exists() {
        return Err(Error::new("BUNDLE_EXISTS", format!("{} already exists", settlement_root.display())));
    }
    let id = &dep.identity;
    let recovery = if cfg.recovery_test { Some(recovery_plan(entries)?) } else { None };
    let qualifying = crate::driver::START_GATED && recovery.is_none();

    // 3. Orchestrator over the qualified port, then the normal Match loop with the settlement driver.
    let make_config = {
        let (identity, schedule, root, start) = (id.clone(), dep.schedule.clone(), settlement_root.clone(), dep.engine_start.clone());
        move || Config {
            mode: MarketMode::UniswapV4Local, policy: ProvenancePolicy::RequireChain, first_turn: 1,
            identity: identity.clone(), schedule: schedule.clone(), root: root.clone(), engine_start: Some(start.clone()),
        }
    };
    let mut orchestrator = Orchestrator::create(make_config(), dep.port.clone())
        .map_err(|e| Error::new("SETTLEMENT_SETUP", format!("{e:?}")))?;
    crate::driver::enable_start_gate(&mut orchestrator);
    let marks: Marks = Default::default();
    let armed: Armed = Default::default();
    orchestrator.set_checkpoint(observer(marks.clone(), armed.clone()));
    let play_started = Instant::now();
    let mut driver = SettlementDriver::new(orchestrator, Box::new(make_config), dep.port.clone(), marks, armed, recovery);
    let played = match_runner::play_with(MatchSetup { rules: &cfg.ruleset, manifest, commands: seat_commands(cfg),
        capture_delivered: false }, &mut driver);
    let records = std::mem::take(&mut driver.turns);
    let starts = std::mem::take(&mut driver.starts);
    let calls = std::mem::take(&mut driver.calls);
    let recovery = driver.recovery.take();
    let resumes = driver.resumes;
    let retries = std::mem::take(&mut driver.retries);
    let known_ops = std::mem::take(&mut driver.known_ops);
    let driver_error = driver.error.take();
    let mut orchestrator = driver.into_orchestrator();
    let start_gate = crate::driver::START_GATE;
    let match_us = us(play_started.elapsed());
    let played = match played {
        Ok(played) => played,
        Err(error) => {
            let failure = json!({"code": error.code, "reason": error.reason,
                "settlementError": driver_error, "startGate": start_gate,
                "committedTurns": records.len().to_string(), "outcomeUnknownRetries": retries,
                "recovery": recovery.as_ref().map(|plan| plan.evidence.clone())});
            fs::write(out.join("failure.json"), serde_json::to_vec_pretty(&failure)?)?;
            return Err(Error::new("MATCH_ABORTED", failure.to_string()));
        }
    };
    record_seat_pids(log, "contract-backed", &played);
    if records.len() != turns_of(cfg) {
        return Err(Error::new("MATCH_INCOMPLETE", format!("{} committed Turns", records.len())));
    }

    // 4. G3 and completion.
    let completion_started = Instant::now();
    let finish = orchestrator.finish().map_err(|e| Error::new("FINISH_REFUSED", format!("{e:?}")))?;
    let journal = orchestrator.journal().expect("UniswapV4Local owns a journal");
    if journal.is_quarantined() || journal.is_fenced() || !journal.is_closed() {
        return Err(Error::new("COMPLETION_REFUSED", "journal is quarantined, fenced or not closed"));
    }
    let head = journal.records().last().expect("ATTEMPT_CLOSED");
    if head.kind.name() != "ATTEMPT_CLOSED" {
        return Err(Error::new("COMPLETION_REFUSED", "journal head is not ATTEMPT_CLOSED"));
    }
    let journal_digest = head.record_hash.clone();
    let owner = dep.manifest["owner"].as_str().unwrap_or("").to_owned();
    let authority = addr_hex(&id.authority);
    let attempt_hex = hex32(&id.attempt_id);
    let before_ordinal = market_settlement::port::SettlementPort::last_ordinal(&dep.port)
        .map_err(|e| Error::new("CHAIN", e.to_string()))?;
    let receipt: Value = serde_json::from_str(&node.cast(&["send", &authority, "complete(bytes32,bytes32)", &attempt_hex,
        &journal_digest, "--from", &owner, "--unlocked", "--json"])?)?;
    let completed_log = receipt["logs"].as_array().into_iter().flatten().find(|row|
        row["address"].as_str().map(str::to_ascii_lowercase) == Some(authority.clone())
            && row["topics"][0] == hex32(&identity::keccak256(b"AttemptCompleted(bytes32,bytes32)"))
            && row["topics"][1] == attempt_hex.as_str());
    let view = market_settlement::chain::abi::AttemptView::decode(&hex::decode(node.cast(&["call", &authority,
        "attempt(bytes32)", &attempt_hex])?.trim_start_matches("0x")).map_err(|e| Error::new("SCHEMA", e.to_string()))?)
        .map_err(|e| Error::new("SCHEMA", format!("{e:?}")))?;
    let after_ordinal = market_settlement::port::SettlementPort::last_ordinal(&dep.port)
        .map_err(|e| Error::new("CHAIN", e.to_string()))?;
    if receipt["status"] != "0x1" || completed_log.map(|row| row["data"].clone()) != Some(json!(journal_digest))
        || view.status != 3 || hex32(&view.journal_digest) != journal_digest || after_ordinal != before_ordinal
    {
        return Err(Error::new("COMPLETION_MISMATCH", format!("completion receipt, AttemptCompleted log or attempt() differ: {receipt}")));
    }
    let completion_us = us(completion_started.elapsed());
    let complete_gas = deploy::gas_of(&receipt)?;

    // 5. Operation claims (journal + AnvilPort::operation_evidence) while the node is live.
    let export_started = Instant::now();
    let mut operations = Vec::new();
    for record in &records {
        for op_id in &record.committed.op_ids {
            let op = orchestrator.prepared_op(op_id).or_else(|| known_ops.get(&op_id.hex()).cloned())
                .ok_or_else(|| Error::new("EVIDENCE", "committed operation not prepared"))?;
            let evidence = dep.port.operation_evidence(op_id).map_err(|e| Error::new("EVIDENCE", e.to_string()))?;
            let view = journal.op_view(op_id).ok_or_else(|| Error::new("EVIDENCE", "operation not journaled"))?;
            // The operation must be exactly the one the journal's PREPARED record carries.
            if view.op != op.to_json() {
                return Err(Error::new("EVIDENCE", format!("operation {} differs from its journaled PREPARED body", op_id.hex())));
            }
            operations.push(operation_row(&op, &evidence, view.last_submitted.as_ref())?);
        }
    }
    operations.sort_by_key(|row| row.ordinal);
    if operations.iter().enumerate().any(|(i, row)| row.ordinal != i as u64 + 1) || operations.len() as u64 != after_ordinal {
        return Err(Error::new("EVIDENCE", "operation ordinals are not dense from 1 to the custodian's lastOrdinal"));
    }
    let sealed_dir = journal.evidence_dir();
    let journal_jsonl = journal.export_jsonl();
    let head_block = node.cast(&["block-number"])?;
    // Independent readback of every shock operation: exactly one successful ShockApplied per scheduled slot.
    let hook = addr_hex(&id.hook);
    let mut shock_readbacks = Vec::new();
    for row in operations.iter().filter(|row| row.claim["kind"] == "SHOCK") {
        shock_readbacks.push(shock_readback(node, &hook, row.claim["logicalKey"].as_str().unwrap_or(""))?);
    }
    let shocks_exactly_once = shock_readbacks.len() == entries.len()
        && shock_readbacks.iter().all(|r| r["shockAppliedLogs"] == "1" && r["successfulShockTransactions"] == "1");

    // 6. Native control (no driver) and parity.
    let native_started = Instant::now();
    let native = match_runner::play(MatchSetup { rules: &cfg.ruleset, manifest, commands: seat_commands(cfg), capture_delivered: false })?;
    record_seat_pids(log, "native-control", &native);
    let native_us = us(native_started.elapsed());
    let contract_files = evidence_files(manifest, &played)?;
    let native_files = evidence_files(manifest, &native)?;
    let comparison = parity::compare(&cfg.ruleset, manifest, &played, &native, &records, &sealed_dir, &contract_files, &native_files)?;

    // Recovery evidence (live-EVM recovery cases of this run, if any).
    let recovery_doc = recovery.as_ref().map(|plan| {
        let rows: Vec<Value> = plan.evidence.iter().map(|row| {
            let turn: u32 = row["turn"].as_str().and_then(|t| t.parse().ok()).unwrap_or(0);
            let mut row = row.clone();
            let readback = shock_readbacks.iter().find(|r| Some(r["opId"].as_str()) == Some(row["shockOp"].as_str())).cloned();
            row["chainReadbackAfterCompletion"] = readback.unwrap_or(Value::Null);
            row["swapsSettledAfterThisTurn"] = json!(operations.iter().filter(|o| o.claim["kind"] == "SWAP"
                && o.claim["turn"].as_str().and_then(|t| t.parse::<u32>().ok()).is_some_and(|t| t > turn)).count().to_string());
            row
        }).collect();
        let all_once = rows.iter().all(|row| row["chainReadbackAfterCompletion"]["successfulShockTransactions"] == "1"
            && row["chainReadbackAfterCompletion"]["shockAppliedLogs"] == "1" && row["ordinalAdvancedExactlyOnce"] == true
            && row["recoveredReservesEqualEnginePostStart"] == true && row["afterCommit"]["chainEqualsEngineAtCommit"] == true);
        json!({"format": "utopia-u4-start-recovery/v1",
            "label": "LIVE_EVM_RECOVERY: one Match, one Anvil node and chain, one process; the settlement host loss is simulated by dropping the orchestrator and resuming it from the on-disk journal (Agents and node stay alive). NOT an Anvil restart, machine failure or reorg recovery. Fixture (state-machine) START recovery tests are separate (market-settlement tests/start_gate.rs, TEST DOUBLE).",
            "qualifying": false, "orchestratorResumes": resumes.to_string(), "cases": rows,
            "allCasesExactlyOnceAndReconciled": all_once,
            "matchCompleted": true, "parityVerdict": comparison["verdict"], "callOrder": calls})
    });
    if let Some(doc) = &recovery_doc {
        fs::write(out.join("recovery-evidence.json"), serde_json::to_vec_pretty(doc)?)?;
    }

    // 7. Bundle.
    for (path, bytes) in &contract_files {
        bundle.put(path, bytes.clone())?;
    }
    bundle.put("match/ruleset.json", cfg.ruleset_bytes.clone())?;
    bundle.put_json("match/seats.json", &seats_json(seats, &played, exe_sha))?;
    bundle.put("deployment/input.json", fs::read(out.join(ADMISSION).join("deploy-input.json"))?)?;
    bundle.put_json("deployment/manifest.json", &dep.manifest)?;
    bundle.put_json("deployment/authorization.json", &deploy::authorization_json(&dep.authorization, &manifest["attempt"]))?;
    bundle.put_json("schedule.json", &schedule_json(dep, entries)?)?;
    bundle.put("settlement/journal.jsonl", journal_jsonl.into_bytes())?;
    bundle.put_json("settlement/operations.json", &json!({"claims": "PRODUCER_CLAIMS_NOT_VERIFIED",
        "operations": operations.iter().map(|row| row.claim.clone()).collect::<Vec<_>>()}))?;
    let anchor_json = json!({"anchored": true, "stage1Sha256": anchor.signed["stage1Sha256"],
        "stage2Sha256": anchor.signed["stage2Sha256"], "anchorAckSha256": sha256_hex(&anchor.documents[2].1),
        "attemptId": anchor.signed["attemptId"], "authority": anchor.signed["authority"]});
    bundle.put_json("settlement/turns.json", &json!({"startGate": start_gate, "qualifying": qualifying, "anchored": true,
        "anchor": anchor_json, "recoveryTest": recovery.is_some(), "startGateCalls": starts,
        "outcomeUnknownRetries": {"policy": "SettleError::OutcomeUnknown from settle_start or run_turn: retry the SAME request, backoff 250 ms doubling to 4 s, budget 30 s per call; no Observation is built meanwhile; exhaustion stops the Match (no fallback)",
            "retries": retries.clone()},
        "turns": records.iter().map(turn_row).collect::<Vec<_>>()}))?;
    for (path, bytes) in &anchor.documents {
        bundle.put(path, bytes.clone())?;
    }
    bundle.put_json("settlement/completion.json", &json!({
        "journalDigest": journal_digest, "journalDigestDefinition": "recordHash of the journal head record (ATTEMPT_CLOSED) after Orchestrator::finish",
        "completeTxHash": receipt["transactionHash"], "blockNumber": deploy::quantity(&receipt["blockNumber"])?.to_string(),
        "status": "COMPLETED", "receiptStatus": receipt["status"], "gasUsed": complete_gas.to_string(),
        "attemptCompletedLog": completed_log, "attemptViewStatus": view.status.to_string(),
        "headBlockAfterCompletion": head_block,
        "finishReport": {"shockLogs": finish.shock_logs.to_string(), "lastTurn": finish.last_turn.to_string()}}))?;
    bundle.put_json("runtime/gas.json", &gas_json(dep, &operations, complete_gas)?)?;
    bundle.put_json("parity/native-comparison.json", &comparison)?;
    if let Some(doc) = &recovery_doc {
        bundle.put_json("runtime/recovery-evidence.json", doc)?;
    }

    // Calibration report for the replay (the synthetic NOT_CALIBRATED Exhibition report, exactly as season.rs).
    let mut definition = match_runner::RunDefinition::retail(&cfg.agent_executable)?;
    definition.ruleset = cfg.ruleset.clone();
    let season_inputs = match_runner::season_inputs(&definition)?;
    let expected = season_inputs["calibrationReportSha256"].as_str().unwrap_or("").trim_start_matches("0x").to_owned();
    let (calibration_bytes, calibration_sha) = crate::calibration::report(&cfg.ruleset, &expected)?;
    bundle.put(match_runner::CALIBRATION_REPORT_PATH, calibration_bytes)?;
    let export_core_us = us(export_started.elapsed());

    let mut timings = json!({
        "clock": "host wall clock (std::time::Instant), microseconds unless named Ms; telemetry only, not economics",
        "nodeConnectUs": node_us, "deployment": dep.timings, "matchPlayUs": match_us,
        "turns": records.iter().map(|r| r.timing.clone()).collect::<Vec<_>>(),
        "completionUs": completion_us, "exportCoreUs": export_core_us, "nativeControlMatchUs": native_us,
    });
    let collect = |field: &str| -> Value {
        let mut values: Vec<u128> = records.iter().filter_map(|r| r.timing[field].as_str().and_then(|t| t.parse().ok())).collect();
        stats(&mut values)
    };
    timings["perTurnStats"] = json!({"startGateUs": collect("startGateUs"),
        "startDryObservationAndAgentUs": collect("startDryObservationAndAgentUs"),
        "runTurnUs": collect("runTurnUs"), "sealPlanAndSettleUs": collect("sealPlanAndSettleUs"),
        "checkpointAndCommitUs": collect("checkpointAndCommitUs")});
    let per_op = |field: &str| -> Value {
        let mut values: Vec<u128> = records.iter().flat_map(|r| r.timing["operations"].as_array().cloned().unwrap_or_default())
            .filter_map(|op| op[field].as_str().and_then(|t| t.parse().ok())).collect();
        stats(&mut values)
    };
    timings["perOperationStats"] = json!({"prepareToSubmittedUs": per_op("prepareToSubmittedUs"),
        "broadcastUs": per_op("broadcastUs"), "confirmationUs": per_op("confirmationUs")});

    // Replay export: a provisional index over the files so far, then the local export bound to it.
    bundle.write_index()?;
    let replay_started = Instant::now();
    let report = unverified_report();
    let replay = match_runner::to_replay_local(&bundle.root, &report, &calibration_sha)?;
    bundle.put_json("replay/replay-viewer-input.json", &replay)?;
    timings["replayExportUs"] = json!(us(replay_started.elapsed()));
    timings["totalUntilTimingsUs"] = json!(us(total_started.elapsed()));
    bundle.put_json("runtime/timings.json", &timings)?;
    let core = bundle.core_digest()?;
    bundle.put_json("replay/contract-evidence-ref.json", &json!({
        "format": "utopia-contract-evidence-ref/v1",
        "bundleSha256": core,
        "bundleSha256Definition": "raw SHA-256 of the RFC 8785 JSON {\"files\":[{path,sha256,bytes}]} over every bundle file outside replay/, ordered by path (bundle.json itself excluded)",
        "attemptId": attempt_hex, "bindingDigest": dep.manifest["bindingDigest"],
        "admissionTransaction": dep.manifest["admissionTransaction"], "completionTransaction": receipt["transactionHash"],
        "txHashesByTurn": records.iter().map(|r| json!({"turn": r.committed.turn.to_string(),
            "txHashes": operations.iter().filter(|row| row.claim["turn"] == r.committed.turn.to_string())
                .map(|row| row.claim["txHash"].clone()).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        "replayViewerInput": "replay/replay-viewer-input.json",
        "replayVerification": "producer-time export with an explicitly NOT-verified report (CONTRACT_VERIFICATION_PENDING)",
        "calibrationReport": {"path": match_runner::CALIBRATION_REPORT_PATH, "typedSha256": calibration_sha},
        "verificationReportPath": Value::Null,
        "verificationStatus": "PENDING_INDEPENDENT_VERIFICATION",
    }))?;
    let index = bundle.write_index()?;

    let swaps = operations.iter().filter(|row| row.claim["kind"] == "SWAP").count();
    let mut by_class: BTreeMap<String, usize> = BTreeMap::new();
    for row in &operations {
        *by_class.entry(row.class.clone()).or_default() += 1;
    }
    let rejected: Vec<Value> = played.events.iter().filter(|e| e["type"] == "ACTION_REJECTED").map(|e| {
        let collected = played.events.iter().find(|c| c["type"] == "INTENT_COLLECTED" && c["turn"] == e["turn"]
            && c["payload"]["seat"] == e["payload"]["seat"] && c["payload"]["intentIndex"] == e["payload"]["intentIndex"]);
        json!({"turn": e["turn"], "seat": e["payload"]["seat"], "intentIndex": e["payload"]["intentIndex"],
            "code": e["payload"]["code"], "intent": collected.map(|c| c["payload"].clone())})
    }).collect();
    let summary = json!({
        "mode": "uniswap-v4-local", "bundle": bundle.root.display().to_string(),
        "startGate": start_gate, "anchored": true, "qualifying": qualifying, "recoveryTest": recovery.is_some(),
        "anchor": anchor_json,
        "node": {"rpcPort": cfg.rpc_port, "leftRunning": true, "note": "this run never starts or stops the node"},
        "bundleJsonSha256": sha256_hex(&canon(&index)?), "bundleCoreSha256": core,
        "attemptId": attempt_hex, "bindingDigest": dep.manifest["bindingDigest"],
        "admissionTransaction": dep.manifest["admissionTransaction"], "completionTransaction": receipt["transactionHash"],
        "journalDigest": journal_digest, "turnsCommitted": records.len(), "operations": operations.len(), "swaps": swaps,
        "operationsByClass": by_class, "shockSlots": entries.len(), "rejectedIntents": rejected,
        "shockReadback": {"exactlyOneSuccessfulShockPerScheduledSlot": shocks_exactly_once, "operations": shock_readbacks},
        "eventTypes": event_counts(&played.events),
        "deploymentTransactions": dep.broadcast["transactions"].as_array().map(Vec::len),
        "chainTransactionsSettlement": operations.len() + 1,
        "finalMarks": played.final_marks, "parityVerdict": comparison["verdict"],
        "firstDifference": comparison["firstDifference"],
        "forgeState": dep.forge_state, "predictedRaw": addr_hex(&dep.predicted_raw),
        "identities": {"logicalMatchId": hex32(&ids.logical_match_id), "attemptId": hex32(&ids.attempt_id),
            "scenarioId": hex32(&ids.scenario_id), "matchDomain": hex32(&ids.match_domain), "seasonWord": hex32(&ids.season_word)},
        "settlementRoot": settlement_root.display().to_string(), "logs": logs.display().to_string(),
        "recoveryEvidence": recovery_doc.as_ref().map(|_| out.join("recovery-evidence.json").display().to_string()),
        "outcomeUnknownRetries": retries.len(),
        "recoveryAllCasesExactlyOnce": recovery_doc.as_ref().map(|doc| doc["allCasesExactlyOnceAndReconciled"].clone()),
        "totalUs": us(total_started.elapsed()),
    });
    fs::write(out.join("run-summary.json"), serde_json::to_vec_pretty(&summary)?)?;
    Ok(summary)
}

fn event_counts(events: &[Value]) -> Value {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for event in events {
        *counts.entry(event["type"].as_str().unwrap_or("?").to_owned()).or_default() += 1;
    }
    json!(counts)
}

fn turns_of(cfg: &RunConfig) -> usize {
    cfg.ruleset["match"]["turns"].as_str().and_then(|t| t.parse().ok()).unwrap_or(0)
}

/// The frozen retail verification report the producer attaches to its replay export: explicitly NOT verified.
pub fn unverified_report() -> Value {
    json!({
        "schemaVersion": "0.9", "ruleset": "NOT_CALIBRATED", "mode": "EXHIBITION", "evidence": "INCOMPLETE",
        "commitment": "COMMITMENT_UNVERIFIED", "transitions": "VERIFICATION_FAILED", "execution": "EXECUTION_NOT_VERIFIED",
        "validity": "NOT_INVALIDATED", "failedChecks": ["CONTRACT_VERIFICATION_PENDING"],
        "trustedFacts": [
            "Producer-time export: no independent verification has been performed (CONTRACT_VERIFICATION_PENDING).",
            "execution: EXECUTION_NOT_VERIFIED", "calibration: UNCALIBRATED", "ranked: RANKED_NOT_AUTHORIZED",
        ],
    })
}

fn reserves_of(backing: &Value, pool: &str) -> Value {
    json!({"qty": backing["reserves"][pool]["reserveQty"], "mgc": backing["reserves"][pool]["reserveMgc"]})
}

fn operation_row(op: &market_settlement::core::MarketOperation, evidence: &Value, submitted: Option<&Value>) -> Result<OperationRow> {
    let receipt = &evidence["receipt"];
    let gas = deploy::gas_of(receipt)?;
    let pool = op.pool().name();
    let deadline = submitted.map(|body| body["deadlineBlock"].clone()).unwrap_or(Value::Null);
    let deadline = deadline.as_u64().map(|n| json!(n.to_string())).unwrap_or(deadline);
    let mut claim = json!({
        "turn": op.turn().to_string(), "pool": pool, "logicalKey": op.id.hex(),
        "payloadCommitment": hex32(&op.payload_commitment), "ordinal": op.ordinal.to_string(), "deadlineBlock": deadline,
        "pre": reserves_of(&evidence["pre"], pool), "post": reserves_of(&evidence["post"], pool),
        "txHash": evidence["txHash"], "blockNumber": deploy::quantity(&receipt["blockNumber"])?.to_string(),
        "txIndex": deploy::quantity(&receipt["transactionIndex"])?.to_string(), "gasUsed": gas.to_string(),
        "receiptStatus": evidence["receiptStatus"],
    });
    let class = match &op.body {
        OpBody::Swap(swap) => {
            for (key, value) in [("kind", json!("SWAP")), ("seat", json!(swap.seat.to_string())),
                ("intentIndex", json!(swap.intent_index.to_string())), ("direction", json!(swap.direction.name())),
                ("zeroForOne", json!(swap.zero_for_one)), ("amountIn", json!(swap.amount_in.to_string())),
                ("expectedOut", json!(swap.expected_out.to_string())), ("minOut", json!(swap.min_out.to_string()))] {
                claim[key] = value;
            }
            format!("swap:{}:{}", pool, swap.direction.name())
        }
        OpBody::Shock(shock) => {
            for (key, value) in [("kind", json!("SHOCK")), ("inject", json!(shock.inject)),
                ("magnitudePercent", json!(shock.magnitude_percent.to_string())),
                ("requested", json!(shock.requested.to_string())), ("realized", json!(shock.realized.to_string()))] {
                claim[key] = value;
            }
            format!("shock:{}:{}", if shock.inject { "inject" } else { "drain" },
                if shock.realized == 0 { "zero-realized" } else { "realized" })
        }
    };
    Ok(OperationRow { ordinal: op.ordinal, claim, gas, class })
}

fn turn_row(record: &TurnRecord) -> Value {
    json!({"turn": record.committed.turn.to_string(), "stateDigest": record.committed.state_digest,
        "planDigest": hex32(&record.committed.plan_digest), "applicationId": hex32(&record.committed.application_id),
        "opIds": record.committed.op_ids.iter().map(|id| id.hex()).collect::<Vec<_>>(),
        "chainReservesAtCommit": {"RAW": record.chain_reserves["RAW"], "PART": record.chain_reserves["PART"]},
        "headBlockAtCommit": record.head_block.to_string(), "lastOrdinalAtCommit": record.last_ordinal.to_string()})
}

fn schedule_json(dep: &Deployment, entries: &[(u32, bool, u64)]) -> Result<Value> {
    let id = &dep.identity;
    let ty = market_settlement::core::typehashes();
    let mut slots = Vec::new();
    for turn in 1..=dep.schedule.turns() {
        let slot = match dep.schedule.scheduled(turn) {
            Some(shock) => json!({"turn": turn.to_string(), "scheduled": true, "inject": shock.inject,
                "magnitudePercent": shock.magnitude_percent.to_string(),
                "leaf": hex32(&identity::shock_leaf(&ty, id.chain_id, &id.match_domain, &id.scenario_id, turn, &id.raw,
                    shock.inject, shock.magnitude_percent)),
                "proof": dep.schedule.proof(id, turn).map_err(|e| Error::new("SHOCK_SCHEDULE", format!("{e:?}")))?
                    .iter().map(hex32).collect::<Vec<_>>()}),
            None => json!({"turn": turn.to_string(), "scheduled": false, "inject": Value::Null,
                "magnitudePercent": Value::Null, "leaf": Value::Null, "proof": []}),
        };
        slots.push(slot);
    }
    Ok(json!({"turns": dep.schedule.turns().to_string(), "firstTurn": "1", "root": hex32(&id.shock_schedule_root),
        "scheduledCount": entries.len().to_string(), "derivation": "RetailScenario::draw(t)[\"rawShock\"], separate cursor",
        "slots": slots}))
}

fn gas_json(dep: &Deployment, operations: &[OperationRow], complete: u64) -> Result<Value> {
    let mut deploy_rows = Vec::new();
    let mut admit = None;
    let receipts: BTreeMap<String, &Value> = dep.broadcast["receipts"].as_array().into_iter().flatten()
        .map(|r| (r["transactionHash"].as_str().unwrap_or("").to_ascii_lowercase(), r)).collect();
    let admission = dep.manifest["admissionTransaction"].as_str().unwrap_or("").to_ascii_lowercase();
    let mut deploy_total = 0u64;
    for tx in dep.broadcast["transactions"].as_array().into_iter().flatten() {
        let hash = tx["hash"].as_str().unwrap_or("").to_ascii_lowercase();
        let gas = receipts.get(&hash).map(|r| deploy::gas_of(r)).transpose()?.unwrap_or(0);
        if hash == admission {
            admit = Some(json!({"txHash": hash, "gasUsed": gas.to_string()}));
        } else {
            deploy_total += gas;
            deploy_rows.push(json!({"txHash": hash, "gasUsed": gas.to_string(), "type": tx["transactionType"],
                "contractName": tx["contractName"], "function": tx["function"]}));
        }
    }
    let mut classes: BTreeMap<String, Vec<u128>> = BTreeMap::new();
    for row in operations {
        classes.entry(row.class.clone()).or_default().push(u128::from(row.gas));
    }
    Ok(json!({
        "source": "mined receipt gasUsed", "deployment": {"transactions": deploy_rows, "total": deploy_total.to_string()},
        "admit": admit,
        "operations": classes.into_iter().map(|(class, mut values)| (class, stats(&mut values))).collect::<serde_json::Map<_, _>>(),
        "complete": complete.to_string(),
        "settlementTotal": operations.iter().map(|row| row.gas).sum::<u64>().to_string(),
        "notes": "No reverted retries and no fence transaction occurred in a clean run unless listed under operations.",
    }))
}

pub fn read_config(path: &Path) -> Result<RunConfig> {
    let bytes = fs::read(path).map_err(|e| Error::new("CONFIG", format!("{}: {e}", path.display())))?;
    let value: Value = serde_json::from_slice(&bytes)?;
    let base: PathBuf = path.parent().map(Path::to_path_buf).unwrap_or_default();
    crate::config::parse(&value, &base)
}
