//! Bounded P20 DEVELOPMENT cases. The scheduled companion uses the public verifier,
//! which independently checks every event, every RECORD digest and TRACE_END balances.

mod common;
#[path = "common/differential_agent.rs"]
mod scripted_agent;

use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use canonical_codec as codec;
use match_runner::{RETAIL_RULESET, RetailScenario, RunDefinition, RunOutcome};
use serde_json::{Value, json};

const DEVELOPMENT_SEEDS: &str = include_str!("../../../fixtures/golden/retail/frame-measurements.json");
const VERSION: &str = "0.9";
const WALLET_ASK: u64 = 100_000;
const SUPPLY: u64 = 229_000_000;
const SINK: u64 = 10_800_000;
const QUAL_EVIDENCE: &str = "stages/qualification-evidence-manifest.json";

fn number(value: &Value) -> u64 {
    value.as_str().unwrap().parse().unwrap()
}

fn digest(domain: &str, schema: &str, value: &Value) -> [u8; 32] {
    codec::sha256_json::retail(domain, schema, value.to_string().as_bytes(), VERSION).unwrap()
}

fn linked_trace(manifest: &Value, events: &[Value], end: &Value) -> Vec<u8> {
    let hash = digest("MATCH_MANIFEST", "match-manifest", manifest);
    let header = json!({"schemaVersion": VERSION, "type": "TRACE_HEADER", "matchManifestSha256": hex::encode(hash)});
    let mut previous = codec::sha256_event_genesis(&hash);
    let mut trace = Vec::new();
    let mut write = |record: &Value| {
        let bytes = serde_json::to_vec(record).unwrap();
        codec::validate_json::retail_anchored("match-trace", &bytes, VERSION).unwrap();
        trace.extend(bytes);
        trace.push(b'\n');
    };
    write(&header);
    for event in events {
        previous = codec::sha256_event::retail(&previous, event.to_string().as_bytes(), VERSION).unwrap();
        write(&json!({"schemaVersion": VERSION, "type": "EVENT", "event": event, "eventSha256": hex::encode(previous)}));
    }
    write(end);
    trace
}

fn trace_records(bytes: &[u8]) -> (Vec<Value>, Value) {
    let mut records: Vec<Value> = std::str::from_utf8(bytes).unwrap().lines()
        .map(|line| serde_json::from_str(line).unwrap()).collect();
    let end = records.pop().unwrap();
    assert_eq!(records.remove(0)["type"], "TRACE_HEADER");
    assert_eq!(end["type"], "TRACE_END");
    let events = records.into_iter().map(|record| record["event"].clone()).collect();
    (events, end)
}

fn terminal_balances(state: &Value) -> Value {
    let mut balances = state["sinks"].clone();
    balances["agents"] = json!(state["seats"].as_array().unwrap().iter().map(|s| &s["cashMgc"]).collect::<Vec<_>>());
    balances["rawPoolMgc"] = state["pools"]["RAW"]["reserveMgc"].clone();
    balances["partPoolMgc"] = state["pools"]["PART"]["reserveMgc"].clone();
    balances["npcWallets"] = json!(state["customers"].as_array().unwrap().iter().map(|c| {
        json!({"customerId": c["customerId"], "walletMgc": c["walletMgc"]})
    }).collect::<Vec<_>>());
    balances
}

fn assert_conserved(balances: &Value) {
    assert_eq!(number(&balances["GENESIS_PART"]), SINK);
    let supply = balances.as_object().unwrap().iter().map(|(key, value)| match key.as_str() {
        "agents" => value.as_array().unwrap().iter().map(number).sum(),
        "npcWallets" => value.as_array().unwrap().iter().map(|wallet| number(&wallet["walletMgc"])).sum(),
        _ => number(value),
    }).sum::<u64>();
    assert_eq!(supply, SUPPLY);
}

fn assert_behaviour(tier: u8, seed: &str, events: &[Value], end: &Value) {
    let of_kind = |kind| events.iter().filter(move |event| event["type"] == kind);
    let count = |kind| of_kind(kind).count();
    let context = format!("Tier {tier}, seed {seed}");
    assert_eq!(end["status"], "COMPLETED", "{context}");
    assert_conserved(&end["terminalBalances"]);
    assert_eq!(count("TURN_STATE_DIGEST"), 60, "{context}");
    let sales = count("NPC_PURCHASED");
    let reservations = count("OUTLET_STOCK_RESERVED");
    let releases = count("OUTLET_RESERVATION_RELEASED");
    let observations = count("OBSERVATION_ISSUED");
    println!("{context}: {} events, {sales} purchases, {reservations} reservations, {releases} releases, {observations} observations", events.len());
    assert!(of_kind("LEDGER_TRANSFER").all(|event| {
        event["payload"]["from"]["kind"] != "GENESIS_PART" && event["payload"]["to"]["kind"] != "GENESIS_PART"
    }));
    for turn in events.split_inclusive(|event| event["type"] == "TURN_STATE_DIGEST") {
        let units = |kind, key| turn.iter().filter(|event| event["type"] == kind)
            .map(|event| number(&event["payload"][key])).sum::<u64>();
        assert_eq!(units("OUTLET_STOCK_RESERVED", "qty"),
            units("NPC_PURCHASED", "qty") + units("OUTLET_RESERVATION_RELEASED", "qty"), "{context}");
    }
    match tier {
        0 => {
            assert!(of_kind("RETAIL_STORE_BUILT").any(|event| event["turn"] == "1" && event["payload"]["activationTurn"] == "2"));
            assert!(of_kind("RETAIL_STORE_ACTIVATED").any(|event| event["turn"] == "2" && event["payload"]["siteId"] == "0"));
            assert!(sales > 0 && of_kind("NPC_PURCHASED").all(|event| {
                event["payload"]["outlet"]["channel"] == "STORE" && event["payload"]["fulfilment"].is_null()
            }), "{context}");
            assert!(events.windows(2).any(|pair| pair[0]["type"] == "LEDGER_TRANSFER"
                && pair[0]["payload"]["reason"] == "ACTION_FEE" && pair[0]["payload"]["amountMgc"] == "1000"
                && pair[0]["payload"]["from"]["seat"] == "0" && pair[1]["type"] == "ACTION_REJECTED"
                && pair[1]["turn"] == "2" && pair[1]["payload"] == json!({"seat":"0","intentIndex":"0","code":"LIMIT_REACHED"})));
            assert_eq!(count("RETAIL_STORE_BUILT"), 1);
            assert_eq!(observations, 360);
        }
        1 => {
            assert!(sales > 0 && releases > 0, "{context}");
            assert!(of_kind("NPC_PURCHASED").all(|event| {
                event["payload"]["outlet"]["channel"] == "ONLINE" && event["payload"]["fulfilment"]["feeMgc"] == "4000"
            }), "{context}");
        }
        2 => {
            let failure = of_kind("RUNTIME_FAILURE").next().expect("scripted Runtime failure");
            let bankruptcy = of_kind("BANKRUPTCY").next().expect("scripted bankruptcy");
            println!("{context}: Runtime failure {failure}, bankruptcy {bankruptcy}");
            assert_eq!(count("RUNTIME_FAILURE"), 1);
            assert_eq!(failure["turn"], "4");
            assert_eq!(failure["payload"], json!({"seat":"1","reason":"PROTOCOL_VIOLATION"}));
            assert_eq!(count("BANKRUPTCY"), 1);
            assert_eq!(bankruptcy["payload"]["seat"], "0");
            assert_eq!(count("PROTOCOL_VIOLATION"), 3);
            for (seat, lifecycle) in [("0", bankruptcy), ("1", failure)] {
                let active_turns = number(&lifecycle["turn"]) as usize;
                let turns: Vec<_> = of_kind("OBSERVATION_ISSUED").filter(|event| event["payload"]["seat"] == seat)
                    .map(|event| number(&event["turn"]) as usize).collect();
                assert_eq!(turns, (1..=active_turns).collect::<Vec<_>>(), "{context}, Seat {seat}");
            }
        }
        _ => unreachable!(),
    }
}

fn engine_case(tier: u8, seed: &str, output: &Path) -> (Vec<Value>, Value) {
    let rules: Value = serde_json::from_str(RETAIL_RULESET).unwrap();
    let mut scenario = RetailScenario::new(seed.parse().unwrap(), RETAIL_RULESET.as_bytes()).unwrap();
    let mut state = scenario.initial_state(tier).unwrap();
    let mut manifest: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/retail/valid/match-manifest--retail.json")).unwrap();
    manifest["scenarioSeed"] = json!(seed);
    manifest["tierId"] = json!(tier.to_string());
    let match_index = number(&manifest["matchIndex"]) as u32;
    let match_seed = codec::derive_match_seed(seed.parse().unwrap(), tier, match_index);
    manifest["matchSeed"] = json!(hex::encode(match_seed));
    for (seat, entry) in manifest["seats"].as_array_mut().unwrap().iter_mut().enumerate() {
        entry["agentSeed"] = json!(hex::encode(codec::derive_agent_seed(match_seed, seat as u8)));
    }
    manifest["priorityBaseSeat"] = scenario.genesis()["priorityBaseSeat"].clone();
    manifest["genesisStateSha256"] = json!(hex::encode(digest("STATE", "game-state", &state)));
    let homes: Vec<_> = state["customers"].as_array().unwrap().iter().map(|customer| {
        json!({"customerId":customer["customerId"],"homeId":customer["homeId"]})
    }).collect();
    let mut events = vec![
        json!({"schemaVersion": VERSION,"type":"MATCH_START","turn":"1","sequence":"1",
            "payload":{"genesisStateSha256":manifest["genesisStateSha256"]}}),
        json!({"schemaVersion": VERSION,"type":"TOWN_GENERATED","turn":"1","sequence":"2",
            "payload":{"town":state["town"],"customerHomes":homes}}),
    ];
    let mut wallet_block = None;
    let mut stock_exhaustion = None;
    for turn in 1..=60 {
        let mut context = scenario.draw(turn).unwrap();
        context["tierId"] = state["tierId"].clone();
        context["priorityBaseSeat"] = state["priorityBaseSeat"].clone();
        let mut inputs = Vec::new();
        let mut sizes = Vec::new();
        for (seat, agent) in state["seats"].as_array().unwrap().iter().enumerate() {
            if agent["status"] == "ACTIVE" {
                for raw in scripted_agent::frames(tier, seat, turn) {
                    inputs.push(json!({"seatId": seat.to_string(), "message": agent_runtime::retail_agent_message(raw.as_bytes()).unwrap()}));
                    sizes.push(raw.len().to_string());
                }
            }
        }
        let step = economy_engine::step(&json!({
            "ruleset": rules, "prevState": state, "scenarioContext": context,
            "lastEventSequence": events.last().unwrap()["sequence"],
            "agentInputs": inputs, "agentInputPayloadBytes": sizes, "runtimeFailureObservations": []
        })).unwrap_or_else(|e| panic!("Tier {tier} {seed} Turn {turn}: {e:?}"));
        state = step["state"].clone();
        let turn_events = step["events"].as_array().unwrap();
        assert_eq!(state["outletReservations"], json!([]));
        assert_conserved(&terminal_balances(&state));
        if tier == 0 && turn_events.iter().any(|event| event["type"] == "NPC_PURCHASED") {
            let site = &state["town"]["retailSites"][0];
            let another_eligible_buyer = state["customers"].as_array().unwrap().iter().any(|customer| {
                let home = &state["town"]["homes"][number(&customer["homeId"]) as usize];
                let distance = number(&home["x"]).abs_diff(number(&site["x"])) + number(&home["y"]).abs_diff(number(&site["y"]));
                customer["turnDemand"]["remainingQty"] != "0" && distance <= 7
                    && number(&customer["walletMgc"]) >= 20_000
            });
            if another_eligible_buyer && state["seats"][0]["outlets"][0]["stockQty"] == "0" {
                stock_exhaustion.get_or_insert(turn);
            }
        }
        if tier == 1 && turn_events.iter().any(|event| event["type"] == "OUTLET_RESERVATION_RELEASED") {
            let preference = number(&rules["npc"]["retail"]["preferenceWeight"]);
            let inconvenience = number(&rules["npc"]["retail"]["onlineInconvenience"]);
            for customer in state["customers"].as_array().unwrap() {
                let wtp = number(&customer["turnDemand"]["wtpMgc"]);
                let utility = wtp.saturating_sub(WALLET_ASK) * number(&customer["priceSensitivity"])
                    + if customer["channelPreference"] == "ONLINE" { preference } else { 0 };
                if customer["turnDemand"]["remainingQty"] != "0" && wtp >= WALLET_ASK
                    && utility > inconvenience * number(&customer["convenienceSensitivity"])
                    && number(&customer["walletMgc"]) < WALLET_ASK
                {
                    wallet_block.get_or_insert((turn, number(&customer["customerId"]), number(&customer["walletMgc"])));
                }
            }
        }
        events.extend(turn_events.iter().cloned());
    }
    let end = json!({"schemaVersion": VERSION, "type":"TRACE_END","status":"COMPLETED","terminalBalances":terminal_balances(&state)});
    std::fs::write(output.join("trace.jsonl"), linked_trace(&manifest, &events, &end)).unwrap();
    std::fs::write(output.join("match-manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(output.join("final-state.json"), state.to_string()).unwrap();
    assert_behaviour(tier, seed, &events, &end);
    if tier == 0 {
        println!("First stockout with unfilled eligible demand: Turn {}", stock_exhaustion.expect("physical stockout"));
    }
    if tier == 1 {
        let (turn, customer, wallet) = wallet_block.expect("stocked online listing and unfilled wallet-blocked demand");
        println!("First wallet-only block: Turn {turn}, customer {customer}, balance {wallet} mGC");
    }
    println!("Engine evidence: {}", output.display());
    (events, end)
}

fn fixed_engine_case(tier: u8, seed_label: &str) {
    let output = common::scratch(&format!("differential-fixed-tier-{tier}"));
    let measurements: Value = serde_json::from_str(DEVELOPMENT_SEEDS).unwrap();
    let seed = measurements["developmentScenarioSeeds"][seed_label].as_str().unwrap();
    engine_case(tier, seed, &output);
}

#[test]
fn d01_fixed_physical_store_and_fee_only_rejection() {
    fixed_engine_case(0, "dev-seed-1");
}

#[test]
fn d02_fixed_online_fulfilment_and_wallet_exhaustion() {
    fixed_engine_case(1, "dev-seed-2");
}

#[test]
fn d03_fixed_runtime_failure_inactivity_and_bankruptcy() {
    fixed_engine_case(2, "dev-seed-3");
}

fn scheduled() -> &'static RunOutcome {
    static SCHEDULED: OnceLock<RunOutcome> = OnceLock::new();
    SCHEDULED.get_or_init(|| {
        let dir = common::scratch("differential-development-script");
        let executable = dir.join(format!("development-test-agent{}", std::env::consts::EXE_SUFFIX));
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let build = Command::new(rustc).arg("--edition=2024").arg("-O")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/common/differential_agent.rs"))
            .arg("-o").arg(&executable).output().unwrap();
        assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
        let definition = RunDefinition::retail(executable).unwrap();
        assert_eq!(definition.scenario, 0);
        match_runner::run(&definition).unwrap()
    })
}

fn verify_at(label: &str, outcome: &RunOutcome) -> Value {
    let directory = common::scratch(label);
    match_runner::write_run(&directory, outcome).unwrap();
    let response = common::verify_request(serde_json::to_vec(&match_runner::verification_request(&directory).unwrap()).unwrap());
    std::fs::write(directory.join("verification-report.json"), serde_json::to_vec_pretty(&response).unwrap()).unwrap();
    println!("{label} {}: {}", directory.display(), json!({
        "transitions": response["output"]["transitions"],
        "failedChecks": response["output"]["failedChecks"],
    }));
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["output"]["schemaVersion"], VERSION);
    assert_eq!(response["output"]["evidence"], "COMPLETE", "{response}");
    assert_eq!(response["output"]["execution"], "EXECUTION_NOT_VERIFIED");
    assert_eq!(response["output"]["commitment"], "COMMITMENT_VERIFIED", "{response}");
    response["output"].clone()
}

#[test]
fn scheduled_development_agents_agree_with_public_independent_replay() {
    let outcome = scheduled();
    let report = verify_at("differential-scheduled", outcome);
    let master = outcome.chain["season"]["masterSeed"].as_str().unwrap().parse().unwrap();
    let committed_seed = hex::encode(codec::derive_scenario_seed(master, 0, 0));
    for (index, game) in outcome.summary["matches"].as_array().unwrap().iter().enumerate() {
        let tier = number(&game["tierId"]) as u8;
        let seed = game["scenarioSeed"].as_str().unwrap();
        assert_eq!(seed, committed_seed);
        let (events, end) = trace_records(&outcome.files[&format!("matches/0-{index}/attempt-1/trace.jsonl")]);
        if tier == 2 {
            // The summary reports the Engine's terminal Seat status, not only the Runtime's view of the process.
            let statuses: Vec<_> = game["seats"].as_array().unwrap().iter().map(|seat| seat["finalStatus"].as_str().unwrap()).collect();
            assert_eq!(&statuses[..2], ["BANKRUPT", "INACTIVE"], "Tier 2 terminal Seat status");
        }
        let output = common::scratch(&format!("differential-scheduled-engine-tier-{tier}"));
        let (engine_events, engine_end) = engine_case(tier, seed, &output);
        for (actual, expected) in events.iter().zip(&engine_events) {
            assert_eq!(actual, expected, "Tier {tier}, first differing event {}", expected["sequence"]);
        }
        assert_eq!(events.len(), engine_events.len(), "Tier {tier}, event coverage");
        assert_eq!(end, engine_end, "Tier {tier}, terminal balances");
    }
    assert_eq!(report["transitions"], "TRACE_VERIFIED", "{report}");
    assert_eq!(report["failedChecks"], json!([]), "{report}");
}

fn copy_completed_attempt(outcome: &mut RunOutcome, index: usize, attempt: usize) -> Value {
    let first = format!("matches/0-{index}/attempt-1");
    let next = format!("matches/0-{index}/attempt-{attempt}");
    let manifest_file = "match-manifest.json";
    let first_manifest: Value = serde_json::from_slice(&outcome.files[&format!("{first}/{manifest_file}")]).unwrap();
    let mut manifest = first_manifest.clone();
    manifest["attempt"] = json!(attempt.to_string());
    let (events, end) = trace_records(&outcome.files[&format!("{first}/trace.jsonl")]);
    outcome.files.insert(format!("{next}/trace.jsonl"), linked_trace(&manifest, &events, &end));
    outcome.files.insert(format!("{next}/{manifest_file}"), serde_json::to_vec(&manifest).unwrap());
    for file in ["agent-inputs.json", "byte-counter-sidecar.json", "observation-sidecar.json"] {
        outcome.files.insert(format!("{next}/{file}"), outcome.files[&format!("{first}/{file}")].clone());
    }
    first_manifest
}

fn rebind_evidence(outcome: &mut RunOutcome) {
    let mut evidence: Value = serde_json::from_slice(&outcome.files[QUAL_EVIDENCE]).unwrap();
    evidence["files"] = json!(outcome.files.iter().filter(|(path, _)| path.as_str() != QUAL_EVIDENCE)
        .map(|(path, bytes)| json!({"path": path, "sha256": hex::encode(codec::sha256_raw(bytes))})).collect::<Vec<_>>());
    outcome.chain["qualificationCommitment"]["evidenceManifestSha256"] =
        json!(hex::encode(digest("EVIDENCE_MANIFEST", "evidence-manifest", &evidence)));
    outcome.files.insert(QUAL_EVIDENCE.into(), serde_json::to_vec(&evidence).unwrap());
}

#[test]
fn d04_public_verifier_selects_first_completed_retry() {
    let original = scheduled();
    let mut retry = RunOutcome {
        files: original.files.clone(), chain: original.chain.clone(),
        summary: original.summary.clone(), delivered: Vec::new(),
    };
    let index = 2;
    let first_manifest = copy_completed_attempt(&mut retry, index, 2);
    println!("D04 committed Scenario seed: {}", first_manifest["scenarioSeed"]);
    copy_completed_attempt(&mut retry, index, 3);
    retry.files.insert(format!("matches/0-{index}/attempt-1/trace.jsonl"), linked_trace(
        &first_manifest, &[], &json!({"schemaVersion": VERSION, "type":"TRACE_END","status":"VOIDED","reason":"HOST_CRASH"})));
    for file in ["agent-inputs.json", "byte-counter-sidecar.json", "observation-sidecar.json"] {
        retry.files.remove(&format!("matches/0-{index}/attempt-1/{file}")).unwrap();
    }
    let mut later = Vec::new();
    for file in ["match-manifest.json", "trace.jsonl", "agent-inputs.json", "byte-counter-sidecar.json", "observation-sidecar.json"] {
        let path = format!("matches/0-{index}/attempt-3/{file}");
        let bytes = retry.files.remove(&path).unwrap();
        later.push((path, bytes));
    }
    rebind_evidence(&mut retry);
    let accepted = verify_at("differential-first-valid", &retry);
    assert_eq!(accepted["transitions"], "TRACE_VERIFIED", "{accepted}");
    assert_eq!(accepted["failedChecks"], json!([]), "{accepted}");
    retry.files.extend(later);
    rebind_evidence(&mut retry);
    let rejected = verify_at("differential-later-completion", &retry);
    assert_eq!(rejected["transitions"], "VERIFICATION_FAILED", "{rejected}");
    assert_eq!(rejected["failedChecks"], json!(["UNACCOUNTED_INFRASTRUCTURE_RETRY"]), "{rejected}");
}
