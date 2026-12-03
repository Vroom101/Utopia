//! Exercises the live runner with native processes and the independent verifier binary.

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;

use serde_json::{Value, json};

use crate::{RunDefinition, run, verification_request, write_run};

thread_local! {
    pub(super) static ALTER_FIRST: Cell<bool> = const { Cell::new(false) };
    pub(super) static CAPTURES: RefCell<Vec<(usize, usize, Receiver<Vec<u8>>)>> = const { RefCell::new(Vec::new()) };
}

/// The shared test resolver: Cargo builds the executable in this test's profile and Target directory, and the
/// native Agent is checked against the retail 0.9 protocol before any test uses it.
#[path = "../tests/common/agent_binary.rs"]
mod agent_binary;

fn binary(name: &str, override_var: &str) -> PathBuf {
    agent_binary::current(name, override_var)
}

fn definition() -> RunDefinition {
    RunDefinition::committed(binary("native-agent", "AGENTCAPITAL_BIN_NATIVE_AGENT")).unwrap()
}

#[test]
fn reconstructed_observation_mismatch_aborts_before_delivery() {
    ALTER_FIRST.set(true);
    let result = run(&definition());
    let error = result.err().expect("a different reconstruction must abort the Match");
    assert_eq!(error.code, "OBSERVATION_MISMATCH");
    assert!(error.reason.starts_with("Turn 1 Seat 0:"), "{error}");
    CAPTURES.with_borrow(|captures| {
        assert_eq!(captures.len(), 6, "every Seat had a live process");
        assert!(captures.iter().all(|(_, _, frames)| frames.try_recv().is_err()), "no Seat received the divergent Turn");
    });
}

/// The verifier's response for a written run, through its public stdin/stdout entry point. Anything but a
/// clean verdict stops the test: a failing candidate is never skipped.
fn verify_run(out: &Path) -> Value {
    let request = serde_json::to_vec(&verification_request(out).unwrap()).unwrap();
    let mut child = Command::new(binary("verifier", "AGENTCAPITAL_BIN_VERIFIER"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(&request).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    std::fs::write(out.join("verification-report.json"), &output.stdout).unwrap();
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["output"]["failedChecks"], json!([]), "{response}");
    assert_eq!(response["output"]["transitions"], "TRACE_VERIFIED", "{response}");
    response
}

fn scratch_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("w1").join(format!("{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn match_events(outcome: &crate::RunOutcome, index: usize) -> Vec<Value> {
    let trace = &outcome.files[&format!("matches/0-{index}/attempt-1/trace.jsonl")];
    std::str::from_utf8(trace).unwrap().lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter_map(|row| (row["type"] == "EVENT").then(|| row["event"].clone()))
        .collect()
}

/// Check every candidate against the recorded Seat lifecycle. The clean native run
/// must also satisfy the original no-runtime-failures assertion in every Tier.
fn assert_run_agrees(out: &Path, outcome: &crate::RunOutcome, label: &str) -> usize {
    write_run(out, outcome).unwrap();
    let response = verify_run(out);
    for index in 0..3 {
        let events = match_events(outcome, index);
        assert!(!events.iter().any(|event| event["type"] == "RUNTIME_FAILURE"),
            "{label}: Match {index}: unexpected RUNTIME_FAILURE: {}", outcome.summary["matches"][index]);
        assert_eq!(outcome.summary["matches"][index]["evidenceGaps"], json!([]), "{label}: Match {index}");
    }
    let table = crate::four_way_agreement(out, Some(&response)).unwrap();
    assert_eq!(table["agreement"], "AGREE", "{label}: {}", table["violations"]);
    let matches = table["matches"].as_array().unwrap();
    assert_eq!(matches.len(), 3, "{label}");
    for game in matches {
        let delivered = game["deliveredFrames"].as_u64().unwrap();
        let justified = game["justifiedAbsences"].as_u64().unwrap();
        assert_eq!(delivered + justified, 360, "{label}: {game}");
        if justified > 0 {
            eprintln!("{label} Match {}: {delivered} Observations, {justified} lifecycle absences",
                game["match"]);
        }
    }
    let delivered = table["totals"]["delivered"].as_u64().unwrap() as usize;
    let justified = table["totals"]["justifiedAbsences"].as_u64().unwrap() as usize;
    assert_eq!(delivered + justified, 1080, "{label}: every missing Observation needs a recorded lifecycle event");
    delivered
}

#[test]
#[should_panic(expected = "unexpected RUNTIME_FAILURE")]
fn scenario_search_rejects_a_verified_candidate_with_a_runtime_failure() {
    let mut definition = definition();
    definition.capture_delivered = true;
    definition.faults.insert(0, "crash".into());
    let outcome = run(&definition).unwrap();
    let out = scratch_dir("legacy-search-runtime-failure");
    assert_run_agrees(&out, &outcome, "injected crash");
}

#[test]
fn every_written_observation_agrees_with_the_sidecar_engine_and_independent_verifier() {
    // The committed Season seed depends on the native sources and lock digests, so a fixed Scenario index is not
    // stable across rebuilds. Search Scenario indices, but verify and compare EVERY candidate completely: a runtime
    // error, a verifier failure, a commitment or sidecar disagreement stops the test instead of being skipped. Only
    // recorded inactivity or bankruptcy may reduce a candidate's population. The first candidate in which all three
    // Matches issue 360 Observations also passes the original strict full-delivery assertions below.
    // `legacy_fixed_scenario_seed_keeps_full_360_observation_population` pins a Scenario seed for reproducibility.
    let mut selected = None;
    for scenario in 0..8 {
        let mut definition = definition();
        definition.scenario = scenario;
        definition.capture_delivered = true;
        let outcome = run(&definition).unwrap_or_else(|error| panic!("Scenario {scenario}: {error}"));
        let out = scratch_dir(&format!("observation-agreement-{scenario}"));
        let delivered = assert_run_agrees(&out, &outcome, &format!("Scenario {scenario}"));
        if delivered == 1080 {
            selected = Some((outcome, out));
            break;
        }
    }
    let (outcome, out) = selected.expect("some committed Scenario in 0..8 keeps every Seat active for all Turns in all Tiers");
    assert_eq!(outcome.delivered.len(), 1080, "capture six live Seat pipes per Match");
    let mut delivered = std::collections::BTreeMap::new();
    for (index, frame) in &outcome.delivered {
        let message = canonical_codec::validate_json("runtime-message", &frame.bytes).unwrap();
        assert_eq!(message["type"], "OBSERVATION");
        assert_eq!(message["turn"], frame.turn.to_string());
        assert!(frame.turn <= 60, "Match {index} Seat {} sent too many Observations", frame.seat);
        assert!(delivered.insert((*index, usize::from(frame.turn), frame.seat), message["observation"].clone()).is_none());
    }
    for index in 0..3 {
        let folder = format!("matches/0-{index}/attempt-1");
        let sidecar: Value = serde_json::from_slice(&outcome.files[&format!("{folder}/observation-sidecar.json")]).unwrap();
        let events = match_events(&outcome, index);
        let commitments: Vec<_> = events.iter().filter(|event| event["type"] == "OBSERVATION_ISSUED").collect();
        let rows = sidecar["observations"].as_array().unwrap();
        assert_eq!(rows.len(), 360, "Match {index} must issue to all six Seats on every Turn");
        assert_eq!(commitments.len(), rows.len());
        for (row, event) in rows.iter().zip(commitments) {
            let turn = row["turn"].as_str().unwrap().parse().unwrap();
            let seat = row["seatId"].as_str().unwrap().parse().unwrap();
            let observation = delivered.remove(&(index, turn, seat)).expect("unique delivered payload");
            assert_eq!(observation, row["observation"], "Match {index} Turn {turn} Seat {seat}");
            let hash = crate::util::typed("observation", "OBSERVATION", &observation).unwrap();
            assert_eq!(event["turn"], row["turn"]);
            assert_eq!(event["payload"], json!({"seat": row["seatId"], "observationSha256": hash}));
        }
    }
    assert!(delivered.is_empty());
    assert!(out.join("verification-report.json").is_file());
}

const FIXED_LEGACY_SEED: &str = "3eec4d297bb6a773df554591eb9da088701d5bf1bda26cb42ed0c8593d8f3c01";

fn legacy_manifest(rules: &Value, seed: &str, tier: u8, index: usize) -> Value {
    let mut manifest: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/match-manifest--six-seats.json")).unwrap();
    manifest["scenarioSeed"] = json!(seed);
    manifest["tierId"] = json!(tier.to_string());
    manifest["matchIndex"] = json!(index.to_string());
    manifest["priorityBaseSeat"] = json!("0");
    manifest["rulesetSha256"] = json!(crate::util::typed("ruleset", "RULESET", rules).unwrap());
    manifest["runtimeConfigurationSha256"] = json!(crate::util::typed(
        "runtime-configuration", "RUNTIME_CONFIGURATION", &rules["runtime"]).unwrap());
    let genesis = crate::state::genesis(rules, tier, 0).unwrap();
    manifest["genesisStateSha256"] = json!(crate::util::typed("game-state", "STATE", &genesis).unwrap());
    for (seat, row) in manifest["seats"].as_array_mut().unwrap().iter_mut().enumerate() {
        row["agentSeed"] = json!(format!("{:064x}", seat + 1));
    }
    manifest
}

fn commands() -> Vec<agent_runtime::process::AgentCommand> {
    let agent = binary("native-agent", "AGENTCAPITAL_BIN_NATIVE_AGENT");
    (0..6).map(|_| crate::agent_command(&agent, None)).collect()
}

/// Matches played at fixed Scenario seeds, written as a run directory the comparator can read.
fn write_match_run(out: &Path, rules: &Value, retail: bool, matches: &[(Value, crate::play::Played)]) {
    let _ = std::fs::remove_dir_all(out);
    std::fs::create_dir_all(out.join("bundle")).unwrap();
    std::fs::write(out.join("bundle/ruleset.json"), serde_json::to_vec(rules).unwrap()).unwrap();
    let mut delivered = Vec::new();
    for (index, (manifest, played)) in matches.iter().enumerate() {
        let folder = crate::evidence::match_folder(0, index);
        for (path, bytes) in crate::evidence::match_files(&folder, manifest, played, retail).unwrap() {
            let target = out.join("bundle").join(path);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::write(target, bytes).unwrap();
        }
        delivered.extend(played.delivered.iter().cloned().map(|frame| (index, frame)));
    }
    std::fs::write(out.join("delivered-observations.jsonl"), crate::delivered_lines(&delivered).unwrap()).unwrap();
}

fn play_fixed(rules: &Value, manifest: &Value) -> crate::play::Played {
    crate::play::play(crate::play::MatchSetup { rules, manifest, commands: commands(), capture_delivered: true }).unwrap()
}

fn assert_no_lifecycle_event(played: &crate::play::Played, label: &str) {
    assert!(!played.events.iter().any(|event| matches!(event["type"].as_str(), Some("RUNTIME_FAILURE" | "BANKRUPTCY"))),
        "{label}: a recorded lifecycle event reduces the Observation population");
}

#[test]
fn legacy_fixed_scenario_seed_keeps_full_360_observation_population() {
    // A fixed Scenario seed, independent of the Season derivation (which is unchanged): the population must be the
    // full 6 Seats x 60 Turns in every Tier, delivered, committed and recorded identically. The seed is a
    // development regression fixture, not a calibration or tournament schedule.
    let rules: Value = serde_json::from_str(crate::COMMITTED_RULESET).unwrap();
    let matches: Vec<_> = (0..3).map(|tier| {
        let manifest = legacy_manifest(&rules, FIXED_LEGACY_SEED, tier, usize::from(tier));
        let played = play_fixed(&rules, &manifest);
        (manifest, played)
    }).collect();
    for (index, (_, played)) in matches.iter().enumerate() {
        assert_eq!(played.delivered.len(), 360, "Tier {index}: {:?}", played.seats);
        assert!(played.seats.iter().all(|seat| seat.failure_evidence.is_none() && seat.final_status == "ACTIVE"), "Tier {index}");
        assert_no_lifecycle_event(played, &format!("Tier {index}"));
    }
    let out = scratch_dir("legacy-fixed-seed");
    write_match_run(&out, &rules, false, &matches);
    let table = crate::four_way_agreement(&out, None).unwrap();
    assert_eq!(table["agreement"], "AGREE_THREE_WAY", "{}", table["violations"]);
    assert_eq!(table["totals"]["expected"], 1080);
    assert_eq!(table["totals"]["delivered"], 1080);
    assert_eq!(table["totals"]["justifiedAbsences"], 0);
}

fn retail_fixed_match(rules: &Value, seed_label: &str, tier: u8) -> (Value, crate::play::Played) {
    let measurements: Value = serde_json::from_str(include_str!("../../../fixtures/golden/retail/frame-measurements.json")).unwrap();
    let mut manifest: Value = serde_json::from_str(include_str!("../../../tests/schema/fixtures/retail/valid/match-manifest--retail.json")).unwrap();
    let seed = measurements["developmentScenarioSeeds"][seed_label].as_str().unwrap();
    manifest["scenarioSeed"] = json!(seed);
    manifest["tierId"] = json!(tier.to_string());
    manifest["priorityBaseSeat"] = crate::RetailScenario::new(seed.parse().unwrap(), crate::RETAIL_RULESET.as_bytes())
        .unwrap().genesis()["priorityBaseSeat"].clone();
    manifest["genesisStateSha256"] = json!(crate::play::retail_genesis_sha(rules, seed, tier).unwrap());
    let played = play_fixed(rules, &manifest);
    (manifest, played)
}

#[test]
fn retail_fixed_seed_no_bankruptcy_case_has_full_360_observation_coverage() {
    // Reproducible full-population case: the frozen B0 development Scenario seeds, all three Tiers, native
    // Agents under P20. No Seat may go inactive or bankrupt, so exactly 6 x 60 = 360 Observations per Match.
    let rules: Value = serde_json::from_str(crate::RETAIL_RULESET).unwrap();
    let mut matches = Vec::new();
    for (seed_label, tier) in [("dev-seed-1", 0u8), ("dev-seed-1", 1), ("dev-seed-1", 2), ("dev-seed-2", 1), ("dev-seed-3", 1)] {
        let (manifest, played) = retail_fixed_match(&rules, seed_label, tier);
        assert_eq!(played.delivered.len(), 360, "{seed_label} Tier {tier}: {:?}", played.seats);
        assert_no_lifecycle_event(&played, &format!("{seed_label} Tier {tier}"));
        matches.push((manifest, played));
    }
    let out = scratch_dir("retail-fixed-seed");
    write_match_run(&out, &rules, true, &matches);
    let table = crate::four_way_agreement(&out, None).unwrap();
    assert_eq!(table["agreement"], "AGREE_THREE_WAY", "{}", table["violations"]);
    assert_eq!(table["totals"]["expected"], 5 * 360);
    assert_eq!(table["totals"]["delivered"], 5 * 360);
    assert_eq!(table["totals"]["justifiedAbsences"], 0);
    assert!(table["maxDeliveredFrameBytes"].as_u64().unwrap() <= 4678);
}

#[test]
fn retail_live_observation_agreement_with_engine_sidecar_and_verifier() {
    let mut definition = RunDefinition::retail(binary("native-agent", "AGENTCAPITAL_BIN_NATIVE_AGENT")).unwrap();
    definition.capture_delivered = true;
    let outcome = run(&definition).unwrap();
    let out = scratch_dir("retail-four-way");
    write_run(&out, &outcome).unwrap();
    let response = verify_run(&out);
    assert_eq!(response["output"]["schemaVersion"], "0.9");
    let table = crate::four_way_agreement(&out, Some(&response)).unwrap();
    std::fs::write(out.join("observation-agreement.json"), serde_json::to_vec_pretty(&table).unwrap()).unwrap();
    assert_eq!(table["agreement"], "AGREE", "{}", table["violations"]);
    assert_eq!(table["violations"], json!([]));
    assert_eq!(table["matches"].as_array().unwrap().len(), 3);
    for game in table["matches"].as_array().unwrap() {
        // Complete coverage: every Seat/Turn that should have an Observation has one in all four sources, and any
        // absence is justified by a recorded lifecycle event.
        let expected = game["expectedObservations"].as_u64().unwrap();
        assert_eq!(game["deliveredFrames"], game["engineCommitments"]);
        assert_eq!(game["deliveredFrames"], game["sidecarRows"]);
        assert_eq!(game["fullyAgreeing"].as_u64().unwrap(), expected);
        assert_eq!(expected + game["justifiedAbsences"].as_u64().unwrap(), 360);
        assert_eq!(game["deliveredFrames"].as_u64().unwrap(), expected);
    }
    assert!(table["maxDeliveredFrameBytes"].as_u64().unwrap() <= 4678);
    assert_eq!(table["verifier"]["execution"], "EXECUTION_NOT_VERIFIED");
}

fn violation_kinds(table: &Value) -> std::collections::BTreeSet<String> {
    table["violations"].as_array().unwrap().iter().map(|row| row["kind"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn agreement_comparator_reports_missing_altered_and_unjustified_observations() {
    // Controls on a real fixed-seed Match: each mutation is applied to a COPY of captured evidence and must be named.
    let rules: Value = serde_json::from_str(crate::RETAIL_RULESET).unwrap();
    let played = retail_fixed_match(&rules, "dev-seed-1", 1);
    let out = scratch_dir("agreement-controls");
    write_match_run(&out, &rules, true, &[played]);
    let clean = crate::four_way_agreement(&out, None).unwrap();
    assert_eq!(clean["agreement"], "AGREE_THREE_WAY");

    // 1. A delivered frame is missing.
    let delivered_path = out.join("delivered-observations.jsonl");
    let original = std::fs::read_to_string(&delivered_path).unwrap();
    let lines: Vec<&str> = original.lines().collect();
    std::fs::write(&delivered_path, lines[1..].join("\n") + "\n").unwrap();
    assert!(violation_kinds(&crate::four_way_agreement(&out, None).unwrap()).contains("MISSING_EXPECTED_OBSERVATION"));
    // 2. A delivered frame differs from the sidecar and the Engine commitment.
    let mut row: Value = serde_json::from_str(lines[0]).unwrap();
    let mut frame: Value = serde_json::from_str(row["frame"].as_str().unwrap()).unwrap();
    frame["observation"]["cashMgc"] = json!("1");
    let text = serde_json::to_string(&frame).unwrap();
    row["frameSha256"] = json!(crate::util::raw_sha(text.as_bytes()));
    row["frame"] = json!(text);
    let mut altered = vec![row.to_string()];
    altered.extend(lines[1..].iter().map(|line| (*line).to_owned()));
    std::fs::write(&delivered_path, altered.join("\n") + "\n").unwrap();
    let found = violation_kinds(&crate::four_way_agreement(&out, None).unwrap());
    assert!(found.contains("DELIVERED_DIFFERS_FROM_SIDECAR") && found.contains("DELIVERED_DIFFERS_FROM_ENGINE_COMMITMENT"), "{found:?}");
    std::fs::write(&delivered_path, &original).unwrap();
    // 3. A rejecting verifier verdict is a violation, never skipped.
    let rejected = json!({"ok": true, "output": {"transitions": "VERIFICATION_FAILED", "failedChecks": ["OBSERVATION_MISMATCH"]}});
    assert!(violation_kinds(&crate::four_way_agreement(&out, Some(&rejected)).unwrap()).contains("VERIFIER_REJECTED"));
    // 4. A recorded bankruptcy justifies the absence of LATER Observations only: frames still present after it
    // are reported as delivered to a Seat the lifecycle says was out.
    let trace_path = out.join("bundle/matches/0-0/attempt-1/trace.jsonl");
    let trace = std::fs::read_to_string(&trace_path).unwrap();
    let mut doctored = Vec::new();
    for line in trace.lines() {
        doctored.push(line.to_owned());
        let record: Value = serde_json::from_str(line).unwrap();
        if record["type"] == "EVENT" && record["event"]["type"] == "OBSERVATION_ISSUED"
            && record["event"]["turn"] == "40" && record["event"]["payload"]["seat"] == "3" {
            let mut event = record["event"].clone();
            let next: u64 = event["sequence"].as_str().unwrap().parse::<u64>().unwrap() + 1;
            event["type"] = json!("BANKRUPTCY");
            event["sequence"] = json!(next.to_string());
            event["payload"] = json!({"seat": "3", "seizedMgc": "0"});
            doctored.push(json!({"schemaVersion": "0.9", "type": "EVENT", "event": event}).to_string());
        }
    }
    std::fs::write(&trace_path, doctored.join("\n") + "\n").unwrap();
    assert!(violation_kinds(&crate::four_way_agreement(&out, None).unwrap()).contains("OBSERVATION_AFTER_RECORDED_INACTIVITY"));
}

#[test]
fn retail_match_captures_observations_and_forwards_accepted_error() {
    let manifest: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/retail/valid/match-manifest--retail.json"
    )).unwrap();
    let rules: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/ruleset-0.9.p20.json"
    )).unwrap();
    let agent = binary("native-agent", "AGENTCAPITAL_BIN_NATIVE_AGENT");
    let commands = (0..6).map(|seat| {
        let command = agent_runtime::process::AgentCommand::new(&agent);
        if seat == 0 { command.env("AGENTCAPITAL_TEST_FAULT", "retail-error-once") } else { command }
    }).collect();
    let played = crate::play::play(crate::play::MatchSetup {
        rules: &rules, manifest: &manifest, commands, capture_delivered: false,
    }).unwrap();

    assert_eq!(played.events[0]["type"], "MATCH_START");
    assert_eq!(played.events[1]["type"], "TOWN_GENERATED");
    assert_eq!(played.events.last().unwrap()["type"], "MATCH_END");
    assert_eq!(played.final_state["turn"], "60");
    assert_eq!(played.terminal_balances["npcWallets"].as_array().unwrap().len(), 96);
    assert!(played.seats.iter().all(|seat| seat.failure_evidence.is_none()), "{:?}", played.seats);
    let captured = CAPTURES.with_borrow_mut(std::mem::take);
    let mut delivered = std::collections::BTreeMap::new();
    for (_, seat, frames) in captured {
        for bytes in frames.try_iter() {
            let frame = canonical_codec::validate_json::retail_anchored("runtime-message", &bytes, "0.9").unwrap();
            let turn = frame["turn"].as_str().unwrap().parse::<u16>().unwrap();
            assert!(delivered.insert((turn, seat), frame["observation"].clone()).is_none());
        }
    }
    assert_eq!(delivered.len(), 360);
    let issues: Vec<_> = played.events.iter().filter(|event| event["type"] == "OBSERVATION_ISSUED").collect();
    assert_eq!(issues.len(), delivered.len());
    for (row, event) in played.observations.iter().zip(issues) {
        let turn = row["turn"].as_str().unwrap().parse::<u16>().unwrap();
        let seat = row["seatId"].as_str().unwrap().parse::<usize>().unwrap();
        let observation = &delivered[&(turn, seat)];
        assert_eq!(observation, &row["observation"]);
        let digest = canonical_codec::sha256_json::retail(
            "OBSERVATION", "observation", observation.to_string().as_bytes(), "0.9",
        ).unwrap();
        assert_eq!(event["turn"], row["turn"]);
        assert_eq!(event["payload"]["seat"], row["seatId"]);
        assert_eq!(event["payload"]["observationSha256"], hex::encode(digest));
    }
    assert_eq!(played.inputs[0]["message"]["type"], "ERROR");
    assert_eq!(played.inputs[1]["message"]["type"], "INTENT");
    let position = |kind: &str| played.events.iter().position(|event| {
        event["type"] == kind && event["turn"] == "1" && event["payload"]["seat"] == "0"
    }).unwrap();
    assert!(position("PROTOCOL_VIOLATION") < position("INTENT_COLLECTED"));
    assert!(position("INTENT_COLLECTED") < position("WAIT_RECEIVED"));
    assert!(played.events.iter().any(|event| event["type"] == "NPC_PURCHASED"));
}
