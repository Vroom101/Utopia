//! Deployment and admission of one attempt through the unchanged `script/DeployU2Attempt.s.sol`, followed by the
//! U2 manifest finalization (the logic of `script/Deploy-U2Attempt.ps1`, ported here because that wrapper is fixed
//! to port 8545): every broadcast transaction must have a successful receipt, deployment transaction hashes are
//! mapped by role, the admission transaction is located, and `authority.attempt(attemptId)` read back from the node
//! must equal the Rust V2 binding digest and wiring (the checks of `examples/verify_deployment.rs`).
//!
//! Before broadcasting, the Engine start is verified with the qualified `EngineStart::verify` against a candidate
//! identity whose RAW token address and schedule root are predicted exactly as `tests/anvil_live.rs` predicts them.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use agent_capital_identity::{self as identity, keccak256, word_address};
use market_settlement::canon::{hex32, parse_hex20};
use market_settlement::chain::abi::AttemptView;
use market_settlement::chain::anvil::{AnvilPort, AttemptAuthorization};
use market_settlement::core::{Address, DeploymentIdentity, Pool};
use market_settlement::engine_start::EngineStart;
use market_settlement::manifest::{address, deployment, word};
use market_settlement::shocks::ShockSchedule;
use serde_json::{json, Value};

use crate::config::RunConfig;
use crate::fixture::Identities;
use crate::node::{executable, run_recorded, Node, ProcLog};
use crate::{Error, Result};

const FACTORY: &str = "0x4e59b44847b379578588920ca78fbf26c0b4956c";
const SCRIPT: &str = "script/DeployU2Attempt.s.sol:DeployU2Attempt";
const TEMPLATE: &str = "script/u2-attempt.local.json";

pub struct Deployment {
    /// `deployment/input.json`: exactly the file given to the deploy script.
    pub input: Value,
    /// `deployment/manifest.json`: the U2 manifest with deployment and admission transaction hashes.
    pub manifest: Value,
    /// forge's `run-latest.json` of this deployment.
    pub broadcast: Value,
    pub identity: DeploymentIdentity,
    pub authorization: AttemptAuthorization,
    pub schedule: ShockSchedule,
    pub engine_start: EngineStart,
    pub port: AnvilPort,
    pub timings: Value,
    pub predicted_raw: Address,
    /// Where this run's forge broadcast log and script cache live (per run, never shared).
    pub forge_state: Value,
}

fn err(code: &'static str) -> impl Fn(String) -> Error {
    move |reason| Error::new(code, reason)
}

fn hex_quantity(value: &Value) -> Result<u64> {
    let text = value.as_str().and_then(|text| text.strip_prefix("0x")).ok_or_else(|| Error::new("SCHEMA", "expected hex quantity"))?;
    u64::from_str_radix(text, 16).map_err(|e| Error::new("SCHEMA", e.to_string()))
}

/// The AuthRef pointer the deploy script records: `keccak256(abi.encode("U2 local attempt", attemptId))`.
pub fn authorization_ref(attempt_id: &[u8; 32]) -> [u8; 32] {
    let mut words = identity::encode(&[identity::word_u64(64), *attempt_id, identity::word_u64(16)]);
    let mut title = [0; 32];
    title[..16].copy_from_slice(b"U2 local attempt");
    words.extend(title);
    keccak256(&words)
}

/// Per-run forge state (U2 N1 harness hazard; build-lock rules: never share `broadcast/` or `cache/`). The broadcast
/// log and the script resume cache of this deployment live under the run folder (`FOUNDRY_BROADCAST`,
/// `FOUNDRY_CACHE_PATH`); the shared `broadcast/` and `cache/` folders of the project are never read, moved or
/// written. The compiler cache index is copied in so that the unchanged artifacts in `out/` are reused (forge
/// reports whether it compiled; see `forgeCompiled`).
fn isolated_forge_state(project: &Path, run_dir: &Path, rel: &str) -> Result<Value> {
    let cache = run_dir.join("forge-cache");
    fs::create_dir_all(&cache)?;
    fs::copy(project.join("cache/solidity-files-cache.json"), cache.join("solidity-files-cache.json"))
        .map_err(|e| Error::new("BUILD_ARTIFACT", format!("compiler cache index: {e} (run forge build first)")))?;
    Ok(json!({"broadcast": format!("{rel}/broadcast"), "cachePath": format!("{rel}/forge-cache"),
        "sharedStateTouched": false}))
}

/// The predicted RAW token address (the controller's third CREATE; the controller is CREATE2 through the deterministic
/// factory with salt = attemptId), and the shock-schedule root over the leaves bound to that address. Exactly as
/// `tests/anvil_live.rs` predicts them.
pub fn predict(cfg: &RunConfig, ids: &Identities, entries: &[(u32, bool, u64)]) -> Result<(Address, [u8; 32])> {
    let project = &cfg.contracts_dir;
    let template: Value = serde_json::from_slice(&fs::read(project.join(TEMPLATE))?)?;
    let deployer = address(&template["controllerDeployer"], "controllerDeployer").map_err(err("SCHEMA"))?;
    let artifact_path = project.join("out/DeployU2Attempt.s.sol/U2AttemptController.json");
    let artifact: Value = serde_json::from_slice(&fs::read(&artifact_path)
        .map_err(|e| Error::new("BUILD_ARTIFACT", format!("{}: {e} (run forge build first)", artifact_path.display())))?)?;
    let mut init = hex::decode(artifact["bytecode"]["object"].as_str().unwrap_or("").trim_start_matches("0x"))
        .map_err(|e| Error::new("BUILD_ARTIFACT", e.to_string()))?;
    init.extend(word_address(&deployer));
    let factory = parse_hex20(FACTORY).expect("factory address");
    let controller = keccak256(&[&[0xff][..], &factory, &ids.attempt_id, &keccak256(&init)].concat());
    let predicted_raw: Address = keccak256(&[&[0xd6, 0x94][..], &controller[12..], &[3]].concat())[12..].try_into().expect("20 bytes");
    let ty = market_settlement::core::typehashes();
    let leaves: Vec<_> = entries.iter().map(|&(turn, inject, magnitude)| identity::shock_leaf(&ty, ids.chain_id,
        &ids.match_domain, &ids.scenario_id, turn, &predicted_raw, inject, magnitude)).collect();
    let root = if leaves.is_empty() { keccak256(b"U2 empty shock schedule") } else { identity::merkle_root(&leaves) };
    Ok((predicted_raw, root))
}

fn genesis_amount(probe: &Value, pool: &str, field: &str) -> Result<u64> {
    probe["prevState"]["pools"][pool][field].as_str().and_then(|text| text.parse().ok())
        .ok_or_else(|| Error::new("SCHEMA", format!("genesis {pool}.{field}")))
}

fn genesis_supply(probe: &Value) -> Result<u64> {
    probe["prevState"]["expectedSupplyMgc"].as_str().and_then(|text| text.parse().ok())
        .ok_or_else(|| Error::new("SCHEMA", "genesis expectedSupplyMgc"))
}

#[allow(clippy::too_many_arguments)]
pub fn deploy(cfg: &RunConfig, node: &Node, log: &ProcLog, ids: &Identities, entries: &[(u32, bool, u64)],
    schedule: &ShockSchedule, probe: &Value, run_dir: &Path, logs: &Path) -> Result<Deployment>
{
    let project = &cfg.contracts_dir;
    let started = Instant::now();
    let template: Value = serde_json::from_slice(&fs::read(project.join(TEMPLATE))?)?;
    let amount = |pool: &str, field: &str| genesis_amount(probe, pool, field);
    let gc_supply = genesis_supply(probe)?;
    let (predicted_raw, root) = predict(cfg, ids, entries)?;

    let mut input = template.clone();
    for (key, value) in [
        ("chainId", json!(ids.chain_id)), ("seasonId", json!(hex32(&ids.season_word))), ("stage", json!(ids.stage)),
        ("matchIndex", json!(ids.match_index)), ("scenarioId", json!(hex32(&ids.scenario_id))),
        ("rulesetSha256", json!(hex32(&ids.ruleset_sha256))), ("firstTurn", json!(1)), ("scenarioTurns", json!(schedule.turns())),
        ("authorizedFirstTurn", json!(1)), ("authorizedLastTurn", json!(schedule.turns())),
        ("shockScheduleRoot", json!(hex32(&root))),
        ("shockTurns", json!(entries.iter().map(|e| e.0).collect::<Vec<_>>())),
        ("shockInject", json!(entries.iter().map(|e| e.1).collect::<Vec<_>>())),
        ("shockMagnitudePercent", json!(entries.iter().map(|e| e.2).collect::<Vec<_>>())),
        ("seatCount", json!(crate::config::SEATS)),
        ("rawQty", json!(amount("RAW", "reserveQty")?)), ("rawMgc", json!(amount("RAW", "reserveMgc")?)),
        ("partQty", json!(amount("PART", "reserveQty")?)), ("partMgc", json!(amount("PART", "reserveMgc")?)),
        ("gcSupply", json!(gc_supply)),
    ] {
        input[key] = value;
    }
    if input.get("authority").is_some() {
        return Err(Error::new("CONFIG", "the U4 deployment always creates a fresh DeploymentAuthority"));
    }

    // Engine anchor before any broadcast: the candidate binding has every field that enters the schedule
    // commitment and the genesis check. The full binding is verified again after admission.
    let (mut candidate, seats) = market_settlement::fixtures::test_binding(crate::config::SEATS);
    candidate.first_turn = 1;
    candidate.scenario_id = ids.scenario_id;
    candidate.ruleset_sha256 = ids.ruleset_sha256;
    candidate.attempt_id = ids.attempt_id;
    candidate.match_domain = ids.match_domain;
    candidate.raw = predicted_raw;
    candidate.shock_schedule_root = root;
    candidate.raw_genesis_qty = amount("RAW", "reserveQty")?.into();
    candidate.raw_genesis_mgc = amount("RAW", "reserveMgc")?.into();
    candidate.part_genesis_qty = amount("PART", "reserveQty")?.into();
    candidate.part_genesis_mgc = amount("PART", "reserveMgc")?.into();
    candidate.gc_supply = gc_supply.into();
    let candidate = DeploymentIdentity::new(candidate, seats).map_err(|e| Error::new("BINDING", e.to_string()))?;
    let turns = schedule.turns();
    EngineStart::verify(&candidate, schedule, 1..=turns, &[], probe).map_err(err("ENGINE_START"))?;
    let preflight = started.elapsed();

    // Broadcast through the unchanged deploy script. Inputs and outputs live under script/u4/ (forge fs permissions).
    let rel = run_dir.strip_prefix(project).map_err(|_| Error::new("CONFIG", "run folder must be under contracts/uniswap-v4/script/u4"))?;
    let rel = rel.to_string_lossy().replace('\\', "/");
    fs::create_dir_all(run_dir)?;
    let mut forge_state = isolated_forge_state(project, run_dir, &rel)?;
    let input_rel = format!("{rel}/deploy-input.json");
    let preview_rel = format!("{rel}/deploy-output.preview.json");
    fs::write(project.join(&input_rel), serde_json::to_vec_pretty(&input)?)?;
    let forge_started = Instant::now();
    let mut command = Command::new(executable(&cfg.foundry_bin, "forge"));
    command.current_dir(project).env("FOUNDRY_BROADCAST", forge_state["broadcast"].as_str().expect("path"))
        .env("FOUNDRY_CACHE_PATH", forge_state["cachePath"].as_str().expect("path")).args(["script", SCRIPT, "--sig", "run(string,string)", &input_rel, &preview_rel,
        "--rpc-url", &node.rpc_url(), "--broadcast", "--unlocked", "--sender",
        input["owner"].as_str().expect("template owner"), "--slow", "--offline", "--use"]).arg(&cfg.solc);
    let output = run_recorded(log, "forge script DeployU2Attempt", command)?;
    fs::write(logs.join("forge-deploy.log"), format!("status={}\n--- stdout\n{}\n--- stderr\n{}", output.status,
        String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))?;
    if !output.status.success() {
        return Err(Error::new("DEPLOY", format!("forge script exited {}; see {}", output.status, logs.join("forge-deploy.log").display())));
    }
    let forge_elapsed = forge_started.elapsed();
    forge_state["forgeCompiled"] = json!(!String::from_utf8_lossy(&output.stdout).contains("No files changed, compilation skipped"));

    // Manifest finalization (Deploy-U2Attempt.ps1 logic).
    let finalize_started = Instant::now();
    let mut manifest: Value = serde_json::from_slice(&fs::read(project.join(&preview_rel))?)?;
    let broadcast: Value = serde_json::from_slice(&fs::read(run_dir.join("broadcast/DeployU2Attempt.s.sol/31337/run-latest.json"))?)?;
    let lower = |value: &Value| value.as_str().unwrap_or("").to_ascii_lowercase();
    let successful: Vec<String> = broadcast["receipts"].as_array().into_iter().flatten()
        .filter(|receipt| receipt["status"] == "0x1").map(|receipt| lower(&receipt["transactionHash"])).collect();
    let mut created = std::collections::BTreeMap::new();
    let mut admission = None;
    for tx in broadcast["transactions"].as_array().into_iter().flatten() {
        let hash = lower(&tx["hash"]);
        if !successful.contains(&hash) {
            return Err(Error::new("DEPLOY", format!("unconfirmed broadcast transaction {hash}")));
        }
        if matches!(tx["transactionType"].as_str(), Some("CREATE" | "CREATE2")) && tx["contractAddress"].is_string() {
            created.insert(lower(&tx["contractAddress"]), hash.clone());
        }
        for extra in tx["additionalContracts"].as_array().into_iter().flatten() {
            if extra["address"].is_string() {
                created.insert(lower(&extra["address"]), hash.clone());
            }
        }
        if lower(&tx["contractAddress"]) == lower(&manifest["binding"]["authority"])
            && tx["function"].as_str().is_some_and(|f| f.starts_with("admit("))
        {
            admission = Some(hash.clone());
        }
    }
    let admission = admission.ok_or_else(|| Error::new("DEPLOY", "admission transaction is missing from broadcast evidence"))?;
    let mut deployment_hashes = serde_json::Map::new();
    for role in ["authority", "poolManager", "controller", "vault", "gc", "raw", "part", "router", "hook"] {
        let at = lower(&manifest["binding"][role]);
        let hash = created.get(&at).ok_or_else(|| Error::new("DEPLOY", format!("missing deployment transaction for {role} at {at}")))?;
        deployment_hashes.insert(role.into(), json!(hash));
    }
    manifest["deploymentTransactions"] = Value::Object(deployment_hashes);
    manifest["admissionTransaction"] = json!(admission);
    fs::write(run_dir.join("deploy-output.manifest.json"), serde_json::to_vec_pretty(&manifest)?)?;
    fs::remove_file(project.join(&preview_rel))?;
    let timings = json!({
        "engineStartPreflightMs": preflight.as_millis().to_string(),
        "forgeDeployAndAdmitMs": forge_elapsed.as_millis().to_string(),
        "manifestFinalizationMs": finalize_started.elapsed().as_millis().to_string(),
    });
    attach(cfg, node, ids, entries, schedule, probe, input, manifest, broadcast, timings, forge_state)
}

/// Verify an admitted deployment on the live node and connect the qualified port: `authority.attempt(attemptId)` must
/// be ADMITTED (status 1) with the Rust V2 binding digest and wiring of `manifest` (the checks of
/// `examples/verify_deployment.rs`); the manifest must carry the identities derived from the Match manifest, the
/// predicted RAW token and schedule root; the Engine start is verified; and `AnvilPort::connect` re-checks the
/// `AttemptAdmitted` log, its receipt, the Seat registry and the genesis reserves at the admission block. Used right
/// after `deploy` and again by `play` before Turn 1.
#[allow(clippy::too_many_arguments)]
pub fn attach(cfg: &RunConfig, node: &Node, ids: &Identities, entries: &[(u32, bool, u64)], schedule: &ShockSchedule,
    probe: &Value, input: Value, manifest: Value, broadcast: Value, mut timings: Value, forge_state: Value) -> Result<Deployment>
{
    let started = Instant::now();
    let (predicted_raw, root) = predict(cfg, ids, entries)?;
    let attempt_id_hex = manifest["attemptId"].as_str().unwrap_or("").to_owned();
    let raw_view = node.cast(&["call", manifest["binding"]["authority"].as_str().unwrap_or(""), "attempt(bytes32)",
        &attempt_id_hex, "--from", manifest["owner"].as_str().unwrap_or("")])?;
    let id = deployment(&manifest).map_err(err("BINDING"))?;
    let view = AttemptView::decode(&hex::decode(raw_view.trim_start_matches("0x")).map_err(|e| Error::new("SCHEMA", e.to_string()))?)
        .map_err(|e| Error::new("SCHEMA", format!("{e:?}")))?;
    if view.status != 1 {
        return Err(Error::new("ATTEMPT_NOT_ADMITTED", format!("authority.attempt(attemptId).status is {}, not ADMITTED (1)", view.status)));
    }
    if view.chain_id != id.chain_id || view.first_turn != id.first_turn || view.attempt != id.attempt
        || view.logical_match_id != id.logical_match_id || view.raw_pool_id != id.pool(Pool::Raw).pool_id
        || word(&manifest["rawPool"]["poolId"], "RAW pool id").map_err(err("SCHEMA"))? != view.raw_pool_id
        || word(&manifest["partPool"]["poolId"], "PART pool id").map_err(err("SCHEMA"))? != id.pool(Pool::Part).pool_id
        || (view.router, view.hook, view.vault, view.controller, view.pool_manager, view.swap_operator, view.shock_operator)
            != (id.router, id.hook, id.vault, id.controller, id.pool_manager, id.swap_operator, id.shock_operator)
        || view.binding_digest != id.deployment_record_digest()
        || view.binding_digest != word(&manifest["bindingDigest"], "manifest digest").map_err(err("SCHEMA"))?
        || id.attempt_id != word(&manifest["attemptId"], "manifest attemptId").map_err(err("SCHEMA"))?
    {
        return Err(Error::new("BINDING_MISMATCH", "on-chain attempt differs from the manifest or Rust V2 binding digest"));
    }
    // Independent expectations: the manifest must carry the identities derived from the Match manifest.
    if id.attempt_id != ids.attempt_id || id.logical_match_id != ids.logical_match_id || id.scenario_id != ids.scenario_id
        || id.ruleset_sha256 != ids.ruleset_sha256 || id.match_domain != ids.match_domain || id.attempt != ids.attempt
        || id.raw != predicted_raw || id.shock_schedule_root != root || id.chain_id != ids.chain_id
    {
        return Err(Error::new("BINDING_MISMATCH", "deployed binding differs from the Match manifest identities"));
    }
    let authorization = AttemptAuthorization {
        authority: id.authority, season_id: ids.season_word, stage: ids.stage, match_index: ids.match_index,
        attempt: ids.attempt, scenario_id: ids.scenario_id, ruleset_sha256: ids.ruleset_sha256, first_turn: 1,
        authorization_ref: authorization_ref(&ids.attempt_id),
    };
    let turns = schedule.turns();
    let engine_start = EngineStart::verify(&id, schedule, 1..=turns, &[], probe).map_err(err("ENGINE_START"))?;
    let connect_started = Instant::now();
    let port = AnvilPort::connect(node.port, executable(&cfg.foundry_bin, "cast"), id.clone(), schedule.clone(), &authorization)
        .map_err(|e| Error::new("ADMISSION", e.to_string()))?;
    timings["bindingReadbackMs"] = json!((connect_started - started).as_millis().to_string());
    timings["admissionReconciliationMs"] = json!(connect_started.elapsed().as_millis().to_string());
    Ok(Deployment { input, manifest, broadcast, identity: id, authorization, schedule: schedule.clone(), engine_start, port,
        timings, predicted_raw, forge_state })
}

/// `deployment/authorization.json`.
pub fn authorization_json(auth: &AttemptAuthorization, manifest_attempt: &Value) -> Value {
    json!({
        "authority": market_settlement::core::addr_hex(&auth.authority), "seasonId": hex32(&auth.season_id),
        "stage": auth.stage.to_string(), "matchIndex": auth.match_index.to_string(), "attempt": auth.attempt.to_string(),
        "manifestAttempt": manifest_attempt, "attemptMapping": "authority attempt = manifest attempt - 1",
        "scenarioId": hex32(&auth.scenario_id), "rulesetSha256": hex32(&auth.ruleset_sha256),
        "firstTurn": auth.first_turn.to_string(), "authorizationRef": hex32(&auth.authorization_ref),
        "authorizationRefDefinition": "keccak256(abi.encode(\"U2 local attempt\", attemptId)) (DeployU2Attempt.s.sol)",
    })
}

pub fn gas_of(receipt: &Value) -> Result<u64> {
    hex_quantity(&receipt["gasUsed"])
}

pub fn quantity(value: &Value) -> Result<u64> {
    hex_quantity(value)
}

pub fn contracts_script_dir(cfg: &RunConfig) -> PathBuf {
    cfg.contracts_dir.join("script/u4/runs")
}
