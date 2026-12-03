//! End-to-end local registry, runner and independent verifier. Missing Foundry tools fail the test.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::*;
use serde_json::json;

fn codec() -> PathBuf {
    agent_binary::current("canonical-codec", "AGENTCAPITAL_BIN_CODEC")
}

fn node(script: &str) -> Command {
    let mut command = Command::new("node");
    command.current_dir(workspace_root()).arg(script).env("AGENTCAPITAL_BIN_CODEC", codec());
    command
}

fn success(output: Output) {
    assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr));
}

fn reject(out: &Path, source: &Path, code: &str) {
    let result = run_into(out, &["--chain-evidence", source.to_str().unwrap()]);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success() && error.starts_with(&format!("{code}:")), "{error}");
    assert!(!out.join("bundle").exists(), "an invalid chain file must produce no bundle");
}

#[test]
fn runner_reads_chain_evidence_before_running_agents() {
    let dir = scratch("malformed-chain");
    let chain = dir.join("chain-evidence.json");
    std::fs::write(&chain, b"{}").unwrap();
    reject(&dir, &chain, "SCHEMA");
}

#[test]
fn real_anvil_chain_binds_runner_inputs_seed_and_qualification_output() {
    let dir = scratch("anvil");
    let from_contract_test = dir.join("contract-test-chain.json");
    let contract_test = node("contracts/anvil-tests/season-chain-evidence.mjs")
        .env_remove("AGENTCAPITAL_SEASON_INPUTS")
        .env_remove("AGENTCAPITAL_CHAIN_EVIDENCE_OUT")
        .arg("--out").arg(&from_contract_test).output().expect("run the contract chain-evidence test");
    std::fs::write(dir.join("contract-test.tap"), &contract_test.stdout).unwrap();
    success(contract_test);
    assert_eq!(json(&from_contract_test)["lifecycleState"], "QUALIFICATION_COMMITTED");
    // The existing contract test defaults to unrelated Ruleset and Artifact digests.
    reject(&dir.join("wrong-config"), &from_contract_test, "CHAIN_CONFIG_MISMATCH");

    success(node("tests/match-runner/anvil-run.mjs").arg(RUNNER).arg(&bins().agent)
        .arg(&dir).output().expect("run the two Qualification phases on one live Anvil registry"));
    let run = dir.join("committed");
    let original = json(&dir.join("committed-chain.json"));
    assert_eq!(json(&run.join("chain-evidence.json")), original);
    assert_eq!(json(&run.join("bundle/season-manifest.json")), original["season"]);
    for key in ["roster", "registrations", "submissions", "frozenBlock", "seedFinalizedBlock",
        "qualificationStartedBlock", "qualificationStartedAt"] {
        assert_eq!(json(&run.join("bundle/chain/receipts.json"))[key], original[key], "{key}");
    }
    let master_seed = original["season"]["masterSeed"].as_str().unwrap().parse().unwrap();
    let scenario_seed = hex::encode(canonical_codec::derive_scenario_seed(master_seed, 0, 0));
    let summary = json(&run.join("run-summary.json"));
    let matches = summary["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 3);
    for game in matches {
        assert_eq!(game["scenarioSeed"], scenario_seed);
        assert_eq!(game["seats"].as_array().unwrap().len(), 6);
    }
    let report = verify(&run);
    assert_eq!(report["output"]["transitions"], "TRACE_VERIFIED", "{report}");
    assert_eq!(report["output"]["commitment"], "COMMITMENT_VERIFIED", "{report}");
    assert_eq!(report["output"]["evidence"], "COMPLETE", "{report}");
    assert_eq!(report["output"]["mode"], "EXHIBITION");
    assert_eq!(report["output"]["failedChecks"], json!([]));
    std::fs::write(run.join("verification-report.json"), serde_json::to_vec_pretty(&report).unwrap()).unwrap();

    for (field, code) in [("targetBlockHash", "CHAIN_SEED_MISMATCH"), ("rosterKeccak256", "CHAIN_ROSTER_MISMATCH")] {
        let mut tampered = original.clone();
        let value = tampered["season"][field].as_str().unwrap();
        let first = if value.starts_with('0') { "1" } else { "0" };
        tampered["season"][field] = json!(format!("{first}{}", &value[1..]));
        let path = dir.join(format!("tampered-{field}.json"));
        std::fs::write(&path, serde_json::to_vec(&tampered).unwrap()).unwrap();
        reject(&dir.join(format!("rejected-{field}")), &path, code);
    }
    let mut tampered = original;
    tampered["qualificationCommitment"]["evidenceManifestSha256"] = json!("a".repeat(64));
    let path = dir.join("tampered-qualification.json");
    std::fs::write(&path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    reject(&dir.join("rejected-qualification"), &path, "CHAIN_QUALIFICATION_MISMATCH");
}

const P20: &str = "fixtures/golden/retail/ruleset-0.9.p20.json";
const P20_TYPED: &str = "be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb";

#[test]
fn bounded_exhibition_executes_and_retrieves_independently_verified_qualification() {
    let dir = std::env::var_os("W6_EXHIBITION_OUT").map(PathBuf::from).unwrap_or_else(|| scratch("exhibition-coordinator"));
    std::fs::create_dir_all(&dir).unwrap();
    let verifier = agent_binary::current("verifier", "AGENTCAPITAL_BIN_VERIFIER");
    success(node("tests/match-runner/anvil-run-retail.mjs")
        .arg(RUNNER).arg(&bins().agent).arg(&dir).arg(workspace_root().join(P20)).arg(verifier)
        .output().expect("coordinate one Qualification on disposable Anvil"));
    assert_eq!(json(&dir.join("verification-report.json"))["output"]["failedChecks"], json!([]));
    assert_eq!(json(&dir.join("run-summary.json"))["scope"], "QUALIFICATION_ONLY");
}

fn retail_chain_run(out: &Path, source: &Path, economy: &[&str]) -> Output {
    let mut args = vec!["--chain-evidence", source.to_str().unwrap()];
    args.extend_from_slice(economy);
    run_into(out, &args)
}

#[test]
fn real_anvil_retail_chain_binds_p20_season_seed_roster_priority_and_qualification_output() {
    let dir = scratch("anvil-retail");
    let ruleset = workspace_root().join(P20);
    success(node("tests/match-runner/anvil-run-retail.mjs").arg(RUNNER).arg(&bins().agent)
        .arg(&dir).arg(&ruleset).output().expect("run the retail Season on one live Anvil registry"));
    let run = dir.join("committed");
    let original = json(&dir.join("committed-chain.json"));
    // Frozen chain evidence keeps its Revision 4 encoding; only the bundle's Season manifest carries 0.9.
    assert_eq!(original["schemaVersion"], "0.8");
    assert_eq!(original["season"]["schemaVersion"], "0.8");
    assert_eq!(original["season"]["rulesetSha256"], P20_TYPED);
    assert_eq!(original["season"]["chainId"], "31337");
    assert_eq!(json(&run.join("chain-evidence.json")), original);
    let season = json(&run.join("bundle/season-manifest.json"));
    assert_eq!(season["schemaVersion"], "0.9");
    assert_eq!(season["config"]["schemaVersion"], "0.9");
    for key in ["masterSeed", "targetBlockHash", "seasonCommitmentKeccak256", "rosterKeccak256", "rulesetSha256"] {
        assert_eq!(season[key], original["season"][key], "{key}");
    }
    assert_eq!(json(&run.join("bundle/chain/receipts.json"))["season"], original["season"]);
    let master_seed = original["season"]["masterSeed"].as_str().unwrap().parse().unwrap();
    let scenario_seed = canonical_codec::derive_scenario_seed(master_seed, 0, 0);
    let priority = {
        let rules = std::fs::read(workspace_root().join(P20)).unwrap();
        let genesis = |seed| match_runner::RetailScenario::new(seed, &rules).unwrap().priority_base().unwrap();
        genesis(scenario_seed)
    };
    let summary = json(&run.join("run-summary.json"));
    assert_eq!(summary["economyVersion"], "0.9");
    let matches = summary["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 3);
    for game in matches {
        assert_eq!(game["scenarioSeed"], hex::encode(scenario_seed));
        assert_eq!(game["seats"].as_array().unwrap().len(), 6);
    }
    for index in 0..3 {
        let manifest = json(&match_dir(&run, index).join("match-manifest.json"));
        assert_eq!(manifest["schemaVersion"], "0.9");
        assert_eq!(manifest["rulesetSha256"], P20_TYPED);
        assert_eq!(manifest["priorityBaseSeat"], priority.to_string());
    }
    let report = verify(&run);
    assert_eq!(report["output"]["schemaVersion"], "0.9", "{report}");
    assert_eq!(report["output"]["transitions"], "TRACE_VERIFIED", "{report}");
    assert_eq!(report["output"]["commitment"], "COMMITMENT_VERIFIED", "{report}");
    assert_eq!(report["output"]["evidence"], "COMPLETE", "{report}");
    assert_eq!(report["output"]["ruleset"], "NOT_CALIBRATED");
    assert_eq!(report["output"]["execution"], "EXECUTION_NOT_VERIFIED");
    assert_eq!(report["output"]["failedChecks"], json!([]));

    // Facts the real chain committed cannot be re-attributed to another economy or tampered with.
    let reject = |label: &str, source: &Path, economy: &[&str], code: &str| {
        let out = dir.join(format!("rejected-{label}"));
        let result = retail_chain_run(&out, source, economy);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success() && error.starts_with(&format!("{code}:")), "{label}: {error}");
        assert!(!out.join("bundle").exists(), "{label}: a rejected chain must produce no bundle");
    };
    let retail = ["--economy", "0.9", "--ruleset", ruleset.to_str().unwrap()];
    // The 0.8 anchor never accepts the P20 chain: its Ruleset digest differs from the legacy one.
    reject("legacy-anchor", &dir.join("committed-chain.json"), &[], "CHAIN_CONFIG_MISMATCH");
    for (field, code) in [("targetBlockHash", "CHAIN_SEED_MISMATCH"), ("rosterKeccak256", "CHAIN_ROSTER_MISMATCH"),
        ("rulesetSha256", "CHAIN_SEASON_MISMATCH")] {
        let mut tampered = original.clone();
        let value = tampered["season"][field].as_str().unwrap();
        let first = if value.starts_with('0') { "1" } else { "0" };
        tampered["season"][field] = json!(format!("{first}{}", &value[1..]));
        let path = dir.join(format!("tampered-{field}.json"));
        std::fs::write(&path, serde_json::to_vec(&tampered).unwrap()).unwrap();
        reject(field, &path, &retail, code);
    }
    let mut tampered = original.clone();
    tampered["qualificationCommitment"]["evidenceManifestSha256"] = json!("a".repeat(64));
    let path = dir.join("tampered-qualification.json");
    std::fs::write(&path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    reject("qualification", &path, &retail, "CHAIN_QUALIFICATION_MISMATCH");
    // A retail-tagged Season cannot be smuggled into chain evidence: the frozen format stays Revision 4.
    let mut retagged = original;
    retagged["season"]["schemaVersion"] = json!("0.9");
    let path = dir.join("retagged-season.json");
    std::fs::write(&path, serde_json::to_vec(&retagged).unwrap()).unwrap();
    reject("retagged-season", &path, &retail, "SCHEMA");
}
