//! Lane 3A: offline calibration scheduler, per-Seat dispatch, attempts and evidence export, driven through the real
//! native-agent processes for the bounded cases. No matrix is executed: 432 / 1,080 are enumerated only.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use canonical_codec::offline::{self, MatchKey, PathKind, Plan, classify_path, parse_manifest};
use canonical_codec::{canonicalize_json, sha256_raw};
use match_runner::offline::{
    AttemptResult, CONFIG_QUERY_ARG, Dispatch, LogicalOutcome, OfflineExecutionContext, enumerate, execute_logical_match, export_bundle,
    native_runner, run_plan,
};
use serde_json::{Value, json};

use common::*;

const VECTORS: &str = include_str!("../../../fixtures/offline-calibration/vectors.json");

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn canon(value: &Value) -> Vec<u8> {
    canonicalize_json(&serde_json::to_vec(value).unwrap()).unwrap()
}

fn plan_from_vector(edit: impl FnOnce(&mut Value)) -> Plan {
    let mut document = vectors()["plan"].clone();
    edit(&mut document);
    Plan::parse(&canon(&document)).unwrap()
}

// ---- Synthetic enumeration: no execution, no real held-out seed --------------------------------------------------

fn enumeration_digest(keys: &[MatchKey]) -> String {
    let text: String = keys.iter()
        .map(|key| format!("{}|{}|{}|{}|{}|{}\n", key.arm_id, key.stage, key.scenario_index, key.tier, key.rotation, key.match_index()))
        .collect();
    hex::encode(sha256_raw(text.as_bytes()))
}

fn expected(name: &str) -> (u64, String) {
    let row = vectors()["enumerations"].as_array().unwrap().iter().find(|row| row["name"] == name).unwrap().clone();
    (row["count"].as_u64().unwrap(), row["sha256"].as_str().unwrap().to_owned())
}

#[test]
fn stage_two_enumerates_432_matches_per_arm_and_matches_the_independent_key_digest() {
    let plan = plan_from_vector(|doc| {
        doc["purpose"] = json!("FORMAL_DEVELOPMENT");
        doc["matchSelection"] = Value::Null;
        doc["scenarioCount"] = json!("24");
        doc["arms"] = json!([{"armId": "main", "lineupId": "six_roles", "treatment": "CANONICAL_STREAM_19"}]);
    });
    let keys = enumerate(&plan);
    assert_eq!(keys.len(), 24 * 3 * 6);
    assert_eq!(plan.coverage(), offline::Coverage::FullMatrix);
    for tier in 0..3 {
        assert_eq!(keys.iter().filter(|key| key.tier == tier).count(), 144, "Tier {tier}");
    }
    for rotation in 0..6 {
        assert_eq!(keys.iter().filter(|key| key.rotation == rotation).count(), 72, "rotation {rotation}");
    }
    assert!(keys.iter().enumerate().all(|(position, key)| key.match_index() as usize == position));
    let (count, digest) = expected("stage2-24x3x6-one-arm");
    assert_eq!((keys.len() as u64, enumeration_digest(&keys)), (count, digest));
}

#[test]
fn stage_three_synthetic_enumeration_is_1080_keys_and_derives_no_seed() {
    let plan = plan_from_vector(|doc| {
        doc["stage"] = json!("3");
        doc["suiteId"] = json!("ENUMERATION_ONLY_STAGE3_V1");
        doc["matchSelection"] = Value::Null;
        doc["scenarioCount"] = json!("60");
        doc["arms"] = json!([{"armId": "main", "lineupId": "six_roles", "treatment": "CANONICAL_STREAM_19"}]);
    });
    assert_eq!(plan.purpose, "CORRECTNESS_FIXTURE");
    assert_eq!(plan.coverage(), offline::Coverage::PartialFixture, "a stage 3 fixture is never calibration coverage");
    let keys = enumerate(&plan);
    assert_eq!(keys.len(), 60 * 3 * 6);
    for tier in 0..3 {
        assert_eq!(keys.iter().filter(|key| key.tier == tier).count(), 360);
    }
    let (count, digest) = expected("stage3-60x3x6-one-arm");
    assert_eq!((keys.len() as u64, enumeration_digest(&keys)), (count, digest));
    let rules: Value = serde_json::from_str(match_runner::RETAIL_RULESET).unwrap();
    let refusal = OfflineExecutionContext::derive(&plan, &rules, &keys[0], 1).err().expect("stage 3 must not execute");
    assert_eq!(refusal.code, "OFFLINE_ENUMERATION_ONLY", "stage 3 is enumerated and never executed");
}

#[test]
fn two_arms_enumerate_disjoint_logical_matches_with_equal_indices() {
    let plan = plan_from_vector(|doc| {
        doc["purpose"] = json!("FORMAL_DEVELOPMENT");
        doc["matchSelection"] = Value::Null;
        doc["scenarioCount"] = json!("24");
    });
    let keys = enumerate(&plan);
    assert_eq!(keys.len(), 864);
    let (count, digest) = expected("stage2-24x3x6-two-arms");
    assert_eq!((keys.len() as u64, enumeration_digest(&keys)), (count, digest));
    let main: Vec<_> = keys.iter().filter(|key| key.arm_id == "main").map(MatchKey::match_index).collect();
    let paired: Vec<_> = keys.iter().filter(|key| key.arm_id == "paired").map(MatchKey::match_index).collect();
    assert_eq!(main, paired);
}

#[test]
fn explicit_selection_restricts_the_enumeration_to_the_declared_logical_matches() {
    let plan = plan_from_vector(|_| {});
    let indices: Vec<_> = enumerate(&plan).iter().map(|key| (key.arm_id.clone(), key.match_index())).collect();
    let expected: Vec<_> = ["main", "paired"].iter().flat_map(|arm| [0u32, 5, 17].map(|index| (arm.to_string(), index))).collect();
    assert_eq!(indices, expected);
}

// ---- Per-Seat dispatch -------------------------------------------------------------------------------------------

fn temp_exe(label: &str, bytes: &[u8]) -> PathBuf {
    let path = scratch(label).join("agent.exe");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn dispatch_plan(executable: &str) -> Plan {
    plan_from_vector(|doc| {
        for policy in doc["policies"].as_array_mut().unwrap() {
            policy["executableSha256"] = json!(executable);
        }
    })
}

#[test]
fn dispatch_refuses_an_executable_that_does_not_match_the_plan_identity() {
    let exe = temp_exe("dispatch-mismatch", b"not the policy the plan names");
    let plan = dispatch_plan(&hex::encode(sha256_raw(b"a different executable")));
    let executables: BTreeMap<_, _> = plan.policies.iter().map(|policy| (policy.id.clone(), exe.clone())).collect();
    let error = Dispatch::new(&plan, executables).err().expect("mismatch must be refused");
    assert_eq!(error.code, "OFFLINE_EXECUTABLE_MISMATCH");
    let missing = Dispatch::new(&plan, BTreeMap::new()).err().expect("missing executable must be refused");
    assert_eq!(missing.code, "OFFLINE_EXECUTABLE_MISSING");
}

#[test]
fn a_hash_matched_non_executable_cannot_be_reported_as_infrastructure_retries() {
    let bytes = b"invalid executable image";
    let plan = p20_plan(&[0], &hex::encode(sha256_raw(bytes)), false, &["main"]);
    let exe = temp_exe("invalid-config-probe", bytes);
    let paths = plan.policies.iter().map(|policy| (policy.id.clone(), exe.clone())).collect();
    let error = run_plan(&plan.canonical_bytes(), &canon(&real_ruleset()), paths).err().unwrap();
    assert_eq!(error.code, "OFFLINE_CONFIG_PROBE");
}

#[test]
fn an_execution_context_rejects_a_runtime_changed_after_derivation() {
    let bytes = b"invalid executable image";
    let plan = p20_plan(&[0], &hex::encode(sha256_raw(bytes)), false, &["main"]);
    let rules = real_ruleset();
    let key = enumerate(&plan).remove(0);
    let context = OfflineExecutionContext::derive(&plan, &rules, &key, 1).unwrap();
    let exe = temp_exe("runtime-change", bytes);
    let paths = plan.policies.iter().map(|policy| (policy.id.clone(), exe.clone())).collect();
    let dispatch = Dispatch::new(&plan, paths).unwrap();
    let mut changed = rules.clone();
    changed["runtime"]["memoryBytes"] = json!("268435457");
    let error = context.play(&changed, &dispatch, false).err().unwrap();
    assert_eq!(error.code, "OFFLINE_PLAN_MISMATCH");
}

#[test]
fn each_seat_gets_its_own_policy_selector_and_never_its_role_or_identity() {
    let bytes = b"one shared executable";
    let exe = temp_exe("dispatch-selector", bytes);
    let plan = dispatch_plan(&hex::encode(sha256_raw(bytes)));
    let executables: BTreeMap<_, _> = plan.policies.iter().map(|policy| (policy.id.clone(), exe.clone())).collect();
    let dispatch = Dispatch::new(&plan, executables).unwrap();
    let key = MatchKey { arm_id: "main".into(), stage: 2, scenario_index: 0, tier: 0, rotation: 0 };
    let manifest = canon(&offline::build_manifest(&plan, &key, 1, &offline::Derived { priority_base: 1, genesis_sha256: "c".repeat(64) }).unwrap());
    let manifest = parse_manifest(&plan, &manifest).unwrap();
    let commands = dispatch.commands(&plan, &manifest).unwrap();
    assert_eq!(commands.len(), 6);
    for (seat, command) in commands.iter().enumerate() {
        let text = format!("{command:?}");
        let policy = plan.policy(&manifest.seats[seat].policy_id).unwrap();
        assert!(text.contains(&format!("AGENTCAPITAL_CAL_POLICY\", \"{}", policy.selector.as_ref().unwrap())), "{text}");
        for secret in [policy.role.as_str(), policy.identity_sha256.as_str(), "calibrationRole", "lineupSlot"] {
            assert!(!text.contains(secret), "Seat {seat} command leaks {secret}: {text}");
        }
    }
    let selectors: std::collections::BTreeSet<_> = commands.iter().map(|command| format!("{command:?}")).collect();
    assert_eq!(selectors.len(), 6, "six distinct policies get six distinct selectors");
}

// ---- Attempts without processes ----------------------------------------------------------------------------------

fn real_ruleset() -> Value {
    serde_json::from_str(match_runner::RETAIL_RULESET).unwrap()
}

/// A plan whose Ruleset and Runtime digests are the real P20 ones, so contexts can be derived. The lineup is six
/// identical replicas of `current_native`, or (with `faulty_slot`) five replicas and one `faulty_native` Seat.
fn p20_plan(selection: &[u32], exe_sha: &str, faulty_slot: bool, arms: &[&str]) -> Plan {
    let rules = real_ruleset();
    let ruleset = hex::encode(canonical_codec::sha256_json::retail("RULESET", "ruleset", &serde_json::to_vec(&rules).unwrap(), "0.9").unwrap());
    let runtime = hex::encode(canonical_codec::sha256_json::retail("RUNTIME_CONFIGURATION", "runtime-configuration",
        &serde_json::to_vec(&rules["runtime"]).unwrap(), "0.9").unwrap());
    let policy = |id: &str| json!({
        "schemaRevision": "offline-cal-2", "policyId": id, "calibrationRole": "ONLINE_RETAILER",
        "configVersion": "none-1", "configurationSha256": hex::encode(sha256_raw(b"native-agent default configuration: none")),
        "executableSha256": exe_sha, "dispatchMechanism": "NATIVE_EXECUTABLE_V1", "selectorValue": null,
        "provenance": {"sourceAvailability": "NOT_SUPPLIED", "sourceArtifactSha256": null,
            "cargoLockSha256": hex::encode(sha256_raw(include_bytes!("../../../Cargo.lock"))),
            "compilerVersion": "rustc 1.100.0", "compilationTarget": "host", "buildProfile": "debug",
            "buildInputsSha256": hex::encode(sha256_raw(include_bytes!("../../native-agent/src/retail.rs")))},
    });
    let mut policies = vec![policy("current_native")];
    let mut slots = vec!["current_native"; 6];
    if faulty_slot {
        policies.push(policy("faulty_native"));
        slots[5] = "faulty_native";
    }
    let document = json!({
        "schemaRevision": "offline-cal-2", "purpose": "CORRECTNESS_FIXTURE", "stage": "2", "suiteId": "CAL_DEV_STAGE2_V1",
        "epoch": "777001", "rulesetSha256": ruleset, "runtimeConfigurationSha256": runtime, "scenarioCount": "1",
        "matchSelection": selection.iter().map(u32::to_string).collect::<Vec<_>>(),
        "policies": policies, "lineups": [{"lineupId": "replicas", "slots": slots}],
        "arms": arms.iter().map(|arm| json!({"armId": arm, "lineupId": "replicas", "treatment": "CANONICAL_STREAM_19"})).collect::<Vec<_>>(),
    });
    Plan::parse(&canon(&document)).unwrap()
}

#[test]
fn three_infrastructure_voids_exhaust_the_retries_and_leave_the_match_unavailable() {
    let plan = p20_plan(&[0], &"a".repeat(64), false, &["main"]);
    let rules = real_ruleset();
    let key = enumerate(&plan).remove(0);
    let mut seen = Vec::new();
    let outcome = execute_logical_match(&plan, &rules, &key, &mut |context: &OfflineExecutionContext<'_>| {
        seen.push((context.manifest().attempt, context.manifest().scenario_seed.clone(), context.manifest().match_seed.clone(),
            context.manifest().genesis_sha256.clone()));
        Ok(AttemptResult::Infrastructure("HOST_CRASH"))
    }).unwrap();
    assert_eq!(outcome.accepted, None);
    assert_eq!(outcome.attempts.len(), 3, "attempt 1 plus at most two retries");
    assert_eq!(seen.iter().map(|row| row.0).collect::<Vec<_>>(), [1, 2, 3]);
    assert!(seen.iter().all(|row| row.1 == seen[0].1 && row.2 == seen[0].2 && row.3 == seen[0].3), "identical inputs on every attempt");
    assert!(outcome.rows.is_empty(), "a void carries no scores");
    assert!(outcome.a5_row.is_none(), "a void contributes no A5 input");
    assert!(outcome.files.keys().all(|path| classify_path(path).is_ok()));
    assert_eq!(outcome.files.len(), 6, "three voided attempts, a manifest and a trace each");
    let bundle = export_bundle(&plan, &canon(&rules), &[outcome]).unwrap();
    assert!(bundle.contains_key(offline::PLAN_PATH) && bundle.contains_key(offline::INVENTORY_PATH));
    let error = export_bundle(&plan, &canon(&rules), &[]).err().expect("missing coverage");
    assert_eq!(error.code, "OFFLINE_COVERAGE_MISMATCH");
}

#[test]
fn an_unknown_void_reason_is_refused() {
    let plan = p20_plan(&[0], &"a".repeat(64), false, &["main"]);
    let rules = real_ruleset();
    let key = enumerate(&plan).remove(0);
    let context = OfflineExecutionContext::derive(&plan, &rules, &key, 1).unwrap();
    assert_eq!(context.voided_files("AGENT_WAS_BAD").err().unwrap().code, "OFFLINE_VOID_REASON");
}

// ---- Real native processes ---------------------------------------------------------------------------------------

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let word = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for shift in [18, 12, 6, 0] {
            out.push(ALPHABET[(word >> shift & 63) as usize] as char);
        }
        for _ in 0..3 - chunk.len() {
            out.pop();
        }
        out.push_str(&"=".repeat(3 - chunk.len()));
    }
    out
}

fn verify_offline_request(files: &BTreeMap<String, Vec<u8>>, anchor: &str) -> Value {
    let bundle: serde_json::Map<String, Value> =
        files.iter().map(|(path, bytes)| (path.clone(), Value::String(base64(bytes)))).collect();
    let body = json!({"schemaVersion": "0.9", "op": "verifyOfflineCalibration", "input": {"bundle": bundle, "planSha256": anchor}});
    verify_request(serde_json::to_vec(&body).unwrap())
}

fn config(exe: &Path, selector: Option<&str>) -> Vec<u8> {
    let mut query = Command::new(exe);
    query.arg(CONFIG_QUERY_ARG).stdin(Stdio::null()).env_remove("AGENTCAPITAL_CAL_POLICY");
    if let Some(selector) = selector {
        query.env("AGENTCAPITAL_CAL_POLICY", selector);
    }
    let result = query.output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    result.stdout
}

fn real_plan(exe: &Path, selection: &[u32], slots: [&str; 6], arms: &[&str], fixed: bool) -> Plan {
    let base = p20_plan(selection, &agent_binary::sha256_file(exe).unwrap(), false, arms);
    let mut document = base.document.clone();
    let published: Option<Value> = if fixed {
        None
    } else {
        std::env::var_os("W1_NATIVE_POLICY_DOCUMENTS").map(|path| {
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
        })
    };
    let mut policies = Vec::new();
    for id in slots.into_iter().collect::<std::collections::BTreeSet<_>>() {
        let reported = config(exe, (!fixed).then_some(id));
        if let Some(published) = &published {
            let policy = published.as_array().unwrap().iter().find(|policy| policy["policyId"] == id).unwrap();
            assert_eq!(policy["executableSha256"], document["policies"][0]["executableSha256"]);
            assert_eq!(policy["configurationSha256"], hex::encode(sha256_raw(&reported)));
            policies.push(policy.clone());
            continue;
        }
        let cfg = canonical_codec::parse_json(&reported).unwrap();
        let mut policy = document["policies"][0].clone();
        policy["policyId"] = json!(id);
        policy["calibrationRole"] = cfg["calibrationRole"].clone();
        policy["configVersion"] = cfg["configVersion"].clone();
        policy["configurationSha256"] = json!(hex::encode(sha256_raw(&reported)));
        if !fixed {
            policy["dispatchMechanism"] = json!("NATIVE_EXECUTABLE_ENV_SELECT_V1");
            policy["selectorValue"] = json!(id);
        }
        policies.push(policy);
    }
    document["lineups"][0]["slots"] = json!(slots);
    document["policies"] = json!(policies);
    Plan::parse(&canon(&document)).unwrap()
}

fn native_policy() -> PathBuf {
    agent_binary::current("native-policy", "AGENTCAPITAL_BIN_NATIVE_POLICY")
}

fn executables(plan: &Plan, exe: &Path) -> BTreeMap<String, PathBuf> {
    plan.policies.iter().map(|policy| (policy.id.clone(), exe.to_path_buf())).collect()
}

static REAL_RUN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn archive_if_requested(files: &BTreeMap<String, Vec<u8>>, name: &str, anchor: &str, rows: &[Value]) {
    let Some(root) = std::env::var_os("W1_ARCHIVE_OFFLINE_FIXTURES") else { return };
    let root = PathBuf::from(root).join(name);
    std::fs::create_dir(&root).unwrap();
    match_runner::offline::write_bundle(&root.join("bundle"), files).unwrap();
    std::fs::write(root.join("plan-anchor.txt"), format!("{anchor}\n")).unwrap();
    std::fs::write(root.join("producer-seat-rows.json"), serde_json::to_vec_pretty(&rows).unwrap()).unwrap();
}

fn classify_all(files: &BTreeMap<String, Vec<u8>>) {
    assert!(files.keys().all(|path| classify_path(path).is_ok()), "no file outside the offline namespace");
    assert!(files.keys().all(|path| !path.starts_with("matches/") && !path.contains("/match-manifest.json")));
}

#[test]
fn six_real_native_replicas_in_two_paired_arms_are_replayed_by_the_independent_verifier() {
    let _serial = REAL_RUN.lock().unwrap_or_else(|poison| poison.into_inner());
    let exe = native_policy();
    let plan = real_plan(&exe, &[0], ["mixed_retailer"; 6], &["main", "paired"], false);
    let ruleset = canon(&real_ruleset());
    let (files, outcomes) = run_plan(&plan.canonical_bytes(), &ruleset, executables(&plan, &exe)).unwrap();
    assert_eq!(outcomes.len(), 2);
    for outcome in &outcomes {
        assert_eq!((outcome.accepted, outcome.attempts.len()), (Some(1), 1));
        let distinct: std::collections::BTreeSet<_> = outcome.pids.iter().collect();
        assert_eq!(distinct.len(), 6, "six genuine, distinct native processes");
        assert!(!outcome.pids.contains(&std::process::id()));
    }
    classify_all(&files);
    // Paired arms: identical exogenous inputs, so identical engine outcomes; distinct evidence identities and paths.
    let profits = |outcome: &LogicalOutcome| outcome.rows.iter().map(|row| row["profitMgc"].clone()).collect::<Vec<_>>();
    assert_eq!(profits(&outcomes[0]), profits(&outcomes[1]), "paired arms share seeds and therefore outcomes");
    assert_ne!(outcomes[0].arm_root, outcomes[1].arm_root);
    assert_ne!(outcomes[0].rows[0]["matchEvidenceId"], outcomes[1].rows[0]["matchEvidenceId"]);
    let manifest_path = files.keys().find(|path| matches!(classify_path(path), Ok(PathKind::MatchFile { name, .. }) if name == "offline-match-manifest.json")).unwrap();
    let manifest = parse_manifest(&plan, &files[manifest_path]).unwrap();
    assert_eq!(manifest.seats.len(), 6);
    let distinct_slots: std::collections::BTreeSet<_> = manifest.seats.iter().map(|seat| seat.lineup_slot).collect();
    let identities: std::collections::BTreeSet<_> = manifest.seats.iter().map(|seat| &seat.policy_identity_sha256).collect();
    assert_eq!((distinct_slots.len(), identities.len()), (6, 1), "six Seat/slot identities, one policy identity");
    let trace = String::from_utf8(files[&manifest_path.replace("offline-match-manifest.json", "trace.jsonl")].clone()).unwrap();
    assert!(trace.contains("\"MATCH_END\"") && trace.lines().next().unwrap().contains(&manifest.sha256));
    assert_eq!(trace.matches("TURN_STATE_DIGEST").count(), 60);
    // Independent replay by the separate verifier executable.
    let verdict = verify_offline_request(&files, &plan.sha256);
    assert_eq!(verdict["ok"], true, "{verdict}");
    let output = &verdict["output"];
    assert_eq!(output["verdict"], "OFFLINE_TRACE_VERIFIED", "{output}");
    assert_eq!(output["coverage"], "PARTIAL_FIXTURE");
    assert_eq!(output["execution"], "EXECUTION_NOT_VERIFIED");
    assert_eq!(output["rankedAuthorization"], "NONE");
    assert_eq!(output["evidenceClass"], "OFFLINE_CALIBRATION_NOT_TOURNAMENT");
    for (position, outcome) in outcomes.iter().enumerate() {
        let verified = &output["matches"][position]["seatRows"];
        for (seat, producer) in outcome.rows.iter().enumerate() {
            assert_eq!(verified[seat]["profitMgc"], producer["profitMgc"], "Seat {seat} profit: producer vs independent replay");
            assert_eq!(verified[seat]["finalMarkMgc"], producer["finalMarkMgc"], "Seat {seat} mark");
            assert_eq!(verified[seat]["attemptsUsed"], producer["attemptsUsed"], "Seat {seat} attempts");
        }
    }
    let rows: Vec<Value> = outcomes.iter().flat_map(|outcome| outcome.rows.clone()).collect();
    archive_if_requested(&files, "small-case", &plan.sha256, &rows);
}

#[test]
fn an_injected_infrastructure_void_is_retained_and_the_native_retry_replays_from_genesis() {
    let _serial = REAL_RUN.lock().unwrap_or_else(|poison| poison.into_inner());
    let exe = native_policy();
    let plan = real_plan(&exe, &[0], ["idle"; 6], &["main"], false);
    let rules = real_ruleset();
    let mut dispatch = Dispatch::new(&plan, executables(&plan, &exe)).unwrap();
    dispatch.bind_configurations(&plan).unwrap();
    let mut native = native_runner(&rules, &dispatch, false);
    let key = enumerate(&plan).remove(0);
    let mut calls = 0;
    let outcome = execute_logical_match(&plan, &rules, &key, &mut |context: &OfflineExecutionContext<'_>| {
        calls += 1;
        if context.manifest().attempt == 1 { Ok(AttemptResult::Infrastructure("HOST_CRASH")) } else { native(context) }
    }).unwrap();
    assert_eq!((calls, outcome.accepted), (2, Some(2)));
    let rows = outcome.rows.clone();
    let files = export_bundle(&plan, &canon(&rules), &[outcome]).unwrap();
    classify_all(&files);
    let verdict = verify_offline_request(&files, &plan.sha256);
    assert_eq!(verdict["output"]["verdict"], "OFFLINE_TRACE_VERIFIED", "{verdict}");
    let attempts = &verdict["output"]["matches"][0]["attempts"];
    assert_eq!(attempts[0]["disposition"], "VOIDED");
    assert_eq!(attempts[0]["voidReason"], "HOST_CRASH");
    assert_eq!(attempts[1]["disposition"], "COMPLETED");
    assert_eq!(verdict["output"]["matches"][0]["acceptedAttempt"], "2");
    assert_eq!(verdict["output"]["attemptHistory"], "TRUSTED_PUBLISHER_CLAIM");
    archive_if_requested(&files, "retry-case", &plan.sha256, &rows);
}

#[test]
fn a_misbehaving_agent_is_an_outcome_of_a_completed_attempt_never_a_void() {
    let _serial = REAL_RUN.lock().unwrap_or_else(|poison| poison.into_inner());
    let path = scratch("offline-lifecycle-agent").join(format!("lifecycle-agent{}", std::env::consts::EXE_SUFFIX));
    let build = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("--edition=2024").arg("-O")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/common/offline_fixture_agent.rs"))
        .arg("-o").arg(&path).output().unwrap();
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
    let plan = real_plan(&path, &[12], ["lifecycle_fixture"; 6], &["main"], true);
    let rules = real_ruleset();
    let (files, mut outcomes) = run_plan(&plan.canonical_bytes(), &canon(&rules), executables(&plan, &path)).unwrap();
    let outcome = outcomes.remove(0);
    assert_eq!((outcome.accepted, outcome.attempts.len()), (Some(1), 1), "Agent inactivity never causes a retry");
    assert!(outcome.attempts.iter().all(|record| record.void_reason.is_none()));
    assert_eq!(outcome.rows[0]["status"], "BANKRUPT", "{:?}", outcome.rows[0]);
    assert_eq!(outcome.rows[1]["status"], "INACTIVE", "{:?}", outcome.rows[1]);
    let trace = outcome.files.iter().find(|(path, _)| path.ends_with("/trace.jsonl")).unwrap().1;
    assert!(String::from_utf8_lossy(trace).contains("\"RUNTIME_FAILURE\""));
    let verdict = verify_offline_request(&files, &plan.sha256);
    assert_eq!(verdict["output"]["verdict"], "OFFLINE_TRACE_VERIFIED", "{verdict}");
    assert_eq!(verdict["output"]["matches"][0]["attempts"].as_array().unwrap().len(), 1);
}

#[test]
fn two_distinct_native_policies_use_the_bound_configuration_through_the_production_match_loop() {
    let _serial = REAL_RUN.lock().unwrap_or_else(|poison| poison.into_inner());
    let exe = native_policy();
    let slots = ["idle", "buy_and_hold", "idle", "idle", "idle", "idle"];
    let plan = real_plan(&exe, &[0], slots, &["main"], false);
    let rules = canon(&real_ruleset());
    let mut wrong = plan.document.clone();
    wrong["policies"][0]["configurationSha256"] = json!("00".repeat(32));
    let invalid = run_plan(&canon(&wrong), &rules, executables(&plan, &exe)).err().unwrap();
    assert_eq!(invalid.code, "OFFLINE_CONFIGURATION_MISMATCH");

    // The source path can change after staging. Play uses the staged image.
    let source = temp_exe("native-copy", &std::fs::read(&exe).unwrap());
    let mut dispatch = Dispatch::new(&plan, executables(&plan, &source)).unwrap();
    std::fs::write(source, b"unrelated replacement").unwrap();
    dispatch.bind_configurations(&plan).unwrap();
    let rules_value = real_ruleset();
    let mut runner = native_runner(&rules_value, &dispatch, false);
    let outcome = execute_logical_match(&plan, &rules_value, &enumerate(&plan)[0], &mut runner).unwrap();
    assert_eq!(outcome.accepted, Some(1));
    assert_eq!(outcome.pids.iter().collect::<std::collections::BTreeSet<_>>().len(), 6);
    assert_eq!(outcome.rows[0]["attemptsUsed"], "0");
    assert!(outcome.rows[1]["attemptsUsed"].as_str().unwrap().parse::<u32>().unwrap() > 0);
    let a5 = outcome.a5_row.as_ref().unwrap();
    assert_eq!(a5.seats[0].policy, plan.policy("idle").unwrap().identity_sha256);
    assert_eq!(a5.seats[1].profit_mgc.to_string(), outcome.rows[1]["profitMgc"]);
    let rows = outcome.rows.clone();
    let files = export_bundle(&plan, &rules, &[outcome]).unwrap();
    let result = verify_offline_request(&files, &plan.sha256);
    assert_eq!(result["output"]["verdict"], "OFFLINE_TRACE_VERIFIED", "{result}");
    assert_eq!(result["output"]["coverageComplete"], true);
    archive_if_requested(&files, "native-two-policy", &plan.sha256, &rows);
    println!("two-policy plan {}, inventory {}, executable {}, policies {} and {}", plan.sha256,
        result["output"]["inventorySha256"], agent_binary::sha256_file(&exe).unwrap(),
        plan.policy("idle").unwrap().identity_sha256, plan.policy("buy_and_hold").unwrap().identity_sha256);
}

#[test]
fn three_predeclared_lineups_complete_and_replay_as_offline_correctness_cases() {
    let _serial = REAL_RUN.lock().unwrap_or_else(|poison| poison.into_inner());
    let handoff = std::env::var_os("W6_NATIVE_HANDOFF").map(PathBuf::from);
    let exe = handoff.as_ref().map_or_else(native_policy, |dir| {
        let expected = "f40811ff08737cabf2b6ccd9f1ff832275d99d40dbd37399916e2c5b9938038b";
        let file = dir.join(format!("native-policy-{expected}.exe"));
        assert_eq!(agent_binary::sha256_file(&file).unwrap(), expected);
        file
    });
    let lineups = json!([
        {"lineupId": "heterogeneous", "slots": ["idle", "raw_producer", "part_producer", "physical_retailer",
            "online_retailer", "mixed_channel_merchant"]},
        {"lineupId": "ordinary", "slots": ["idle", "buy_and_hold", "producer", "manufacturer", "trader", "adaptive"]},
        {"lineupId": "replicas", "slots": vec!["mixed_retailer"; 6]},
    ]);
    if let Some(dir) = &handoff {
        assert_eq!(lineups, json(&dir.join("lineups.json")));
    }
    let mut policy_documents = BTreeMap::new();
    let mut document = p20_plan(&[0], &agent_binary::sha256_file(&exe).unwrap(), false, &["main"]).document;
    for lineup in lineups.as_array().unwrap() {
        let slots: Vec<_> = lineup["slots"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
        for policy in real_plan(&exe, &[0], slots.try_into().unwrap(), &["main"], false).policies {
            policy_documents.insert(policy.id, policy.document);
        }
    }
    if let Some(dir) = &handoff {
        let published = json(&dir.join("policies.json"));
        for (id, policy) in &mut policy_documents {
            let original = published.as_array().unwrap().iter().find(|row| row["policyId"] == *id).unwrap();
            for field in ["executableSha256", "configurationSha256", "calibrationRole", "selectorValue", "configVersion"] {
                assert_eq!(policy[field], original[field], "{id} {field}");
            }
            *policy = original.clone();
        }
    }
    document["lineups"] = lineups;
    document["arms"] = json!(document["lineups"].as_array().unwrap().iter().map(|lineup| {
        json!({"armId": lineup["lineupId"], "lineupId": lineup["lineupId"], "treatment": "CANONICAL_STREAM_19"})
    }).collect::<Vec<_>>());
    document["policies"] = json!(policy_documents.into_values().collect::<Vec<_>>());
    let plan = Plan::parse(&canon(&document)).unwrap();
    let rules = real_ruleset();
    let mut dispatch = Dispatch::new(&plan, executables(&plan, &exe)).unwrap();
    dispatch.bind_configurations(&plan).unwrap();
    let capture = cfg!(feature = "delivered-capture");
    let mut native = native_runner(&rules, &dispatch, capture);
    let mut outcomes = Vec::new();
    let mut operational = Vec::new();
    for key in enumerate(&plan) {
        let mut observation_count = None;
        let mut faults = Vec::new();
        let outcome = execute_logical_match(&plan, &rules, &key, &mut |context| {
            let result = native(context)?;
            if let AttemptResult::Completed(played) = &result {
                faults = played.seats.iter().filter_map(|seat| seat.failure_evidence.as_ref()
                    .map(|failure| json!({"seat": seat.seat, "turn": failure.turn, "code": failure.code}))).collect();
                if capture {
                    let sidecar: BTreeMap<_, _> = played.observations.iter().map(|row| {
                        ((row["turn"].as_str().unwrap().parse::<u16>().unwrap(),
                            row["seatId"].as_str().unwrap().parse::<usize>().unwrap()), &row["observation"])
                    }).collect();
                    assert_eq!(sidecar.len(), played.observations.len());
                    let mut seen = std::collections::BTreeSet::new();
                    for frame in &played.delivered {
                        let delivered = canonical_codec::validate_json::retail_anchored("runtime-message", &frame.bytes, "0.9").unwrap();
                        assert_eq!(delivered["type"], "OBSERVATION");
                        assert_eq!(delivered["turn"], frame.turn.to_string());
                        let key = (frame.turn, frame.seat);
                        assert!(seen.insert(key), "duplicate delivery {key:?}");
                        assert_eq!(sidecar[&key], &delivered["observation"], "delivered Seat and Turn {key:?}");
                    }
                    assert_eq!(seen.len(), sidecar.len());
                    observation_count = Some(seen.len());
                }
            }
            Ok(result)
        }).unwrap();
        operational.push(json!({"armId": key.arm_id, "pids": outcome.pids,
            "deliveredObservationMatches": observation_count, "runtimeFaults": faults}));
        outcomes.push(outcome);
    }
    assert_eq!(outcomes.len(), 3);
    let files = export_bundle(&plan, &canon(&rules), &outcomes).unwrap();
    classify_all(&files);
    let result = verify_offline_request(&files, &plan.sha256);
    let rows = outcomes.iter().flat_map(|outcome| outcome.rows.clone()).collect::<Vec<_>>();
    archive_if_requested(&files, "three-lineup-correctness", &plan.sha256, &rows);
    if let Some(root) = std::env::var_os("W1_ARCHIVE_OFFLINE_FIXTURES") {
        let out = PathBuf::from(root).join("three-lineup-correctness");
        std::fs::write(out.join("verification-report.json"), canon(&result)).unwrap();
        std::fs::write(out.join("process-and-observation-summary.json"), canon(&json!(operational))).unwrap();
    }
    assert_eq!(result["output"]["verdict"], "OFFLINE_TRACE_VERIFIED", "{result}");
    assert_eq!(result["output"]["coverageComplete"], true);
    assert_eq!(result["output"]["coverage"], "PARTIAL_FIXTURE");
    assert_eq!(result["output"]["execution"], "EXECUTION_NOT_VERIFIED");
    for (i, outcome) in outcomes.iter().enumerate() {
        assert_eq!((outcome.accepted, outcome.attempts.len()), (Some(1), 1));
        assert_eq!(outcome.pids.iter().collect::<std::collections::BTreeSet<_>>().len(), 6);
        let report = &result["output"]["matches"][i];
        assert_eq!(report["armId"], outcome.key.arm_id);
        assert_eq!(report["matchIndex"], "0");
        let slots = plan.document["lineups"][i]["slots"].as_array().unwrap();
        for (seat, producer) in outcome.rows.iter().enumerate() {
            assert_eq!(producer["policyId"], slots[seat]);
            let verified = &report["seatRows"][seat];
            for field in ["seatId", "lineupSlot", "calibrationRole", "policyId", "policyIdentitySha256",
                "profitMgc", "finalMarkMgc", "attemptsUsed"] {
                assert_eq!(verified[field], producer[field], "{} Seat {seat} {field}", outcome.key.arm_id);
            }
        }
    }
    println!("{} {}", plan.sha256, json!(operational));
}
