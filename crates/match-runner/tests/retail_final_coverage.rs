//! Reconstruct the externally recorded DEVELOPMENT coverage run through the public Engine API.

use std::{fs, path::Path};

use match_runner::RetailScenario;
use serde_json::{Value, json};

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn m_gc(value: &Value) -> u64 {
    value.as_str().unwrap().parse().unwrap()
}

fn balances(state: &Value) -> Value {
    let mut result = state["sinks"].clone();
    result["agents"] = json!(state["seats"].as_array().unwrap().iter()
        .map(|seat| &seat["cashMgc"]).collect::<Vec<_>>());
    result["npcWallets"] = json!(state["customers"].as_array().unwrap().iter()
        .map(|customer| json!({"customerId":customer["customerId"], "walletMgc":customer["walletMgc"]}))
        .collect::<Vec<_>>());
    result["rawPoolMgc"] = state["pools"]["RAW"]["reserveMgc"].clone();
    result["partPoolMgc"] = state["pools"]["PART"]["reserveMgc"].clone();
    result
}

fn check_match(bundle: &Path, ruleset: &[u8], tier: u8) -> Value {
    let path = bundle.join(format!("matches/0-{tier}/attempt-1"));
    let manifest = read_json(&path.join("match-manifest.json"));
    let inputs = read_json(&path.join("agent-inputs.json"));
    let counters = read_json(&path.join("byte-counter-sidecar.json"));
    let trace = fs::read_to_string(path.join("trace.jsonl")).unwrap();
    let rows: Vec<Value> = trace.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let rules: Value = serde_json::from_slice(ruleset).unwrap();
    let mut scenario = RetailScenario::new(manifest["scenarioSeed"].as_str().unwrap().parse().unwrap(), ruleset).unwrap();
    let mut state = scenario.initial_state(tier).unwrap();

    let recorded_inputs = inputs["inputs"].as_array().unwrap();
    let frames = counters["frames"].as_array().unwrap();
    assert_eq!(recorded_inputs.len(), frames.len());
    let mut input_index = 0;
    let mut event_index = 3; // Header, MATCH_START and TOWN_GENERATED.
    let mut bankruptcy = None;
    for turn in 1..=60 {
        let turn_id = turn.to_string();
        let mut sizes = Vec::new();
        let first = input_index;
        for frame in frames[first..].iter().take_while(|frame| frame["turn"] == turn_id) {
            assert!(frame["failure"].is_null());
            let raw = hex::decode(frame["rawPayloadHex"].as_str().unwrap()).unwrap();
            let message = agent_runtime::retail_agent_message(&raw).unwrap();
            assert_eq!(recorded_inputs[input_index], json!({"seatId":frame["seatId"],"message":message}));
            sizes.push(raw.len().to_string());
            input_index += 1;
        }
        let mut context = scenario.draw(turn).unwrap();
        context["tierId"] = manifest["tierId"].clone();
        context["priorityBaseSeat"] = manifest["priorityBaseSeat"].clone();
        let result = economy_engine::step(&json!({
            "ruleset": rules, "prevState": state, "scenarioContext": context,
            "lastEventSequence": rows[event_index - 1]["event"]["sequence"],
            "agentInputs": recorded_inputs[first..input_index], "agentInputPayloadBytes": sizes,
            // The only failure in this case is derived from the three recorded, accepted wrong-Turn frames.
            "runtimeFailureObservations": [],
        })).unwrap_or_else(|error| panic!("Tier {tier} Turn {turn}: {error:?}"));

        let previous = &state["seats"][2];
        let next = &result["state"]["seats"][2];
        if previous["status"] == "ACTIVE" && next["status"] == "BANKRUPT" {
            let outlets = previous["outlets"].as_array().unwrap();
            assert_eq!(outlets.len(), 2);
            assert_eq!(outlets[0]["outlet"]["channel"], "STORE");
            assert_eq!(outlets[1]["outlet"]["channel"], "ONLINE");
            assert_eq!(previous["activeFacilities"]["Producer"], "1");
            assert!(m_gc(&previous["inventory"]["RAW"]) > 0);
            bankruptcy = Some(json!({"turn": turn, "previousRecordSeat": previous, "bankruptcyRecordSeat": next}));
        }
        if next["status"] == "BANKRUPT" {
            assert_eq!(next["outlets"], json!([]));
            assert_eq!(next["inventory"], json!({"RAW":"0","PART":"0","GOODS":"0"}));
            assert_eq!(next["activeFacilities"], json!({"Producer":"0","Manufacturer":"0","Trader":"0"}));
            assert_eq!(next["pendingFacilities"], next["activeFacilities"]);
            assert_eq!(next["warehouseGoodsQty"], "0");
            assert_eq!(next["cashMgc"], "0");
        }

        for event in result["events"].as_array().unwrap() {
            assert_eq!(*event, rows[event_index]["event"], "Tier {tier}, Turn {turn}, event {event_index}");
            event_index += 1;
        }
        state = result["state"].clone();
        assert_eq!(state["sinks"]["GENESIS_PART"], "10800000");
        assert_eq!(state["outletReservations"], json!([]));
    }
    assert_eq!(input_index, recorded_inputs.len());
    assert_eq!(event_index, rows.len() - 1);
    assert_eq!(balances(&state), rows[event_index]["terminalBalances"]);
    assert_eq!(state["seats"][3]["status"], "INACTIVE");
    json!({"tier": tier, "matchedEvents": event_index - 3, "matchedRecordStates": 60,
        "bankruptcy": bankruptcy.expect("expected state transition to BANKRUPT"),
        "terminalBankruptSeat": state["seats"][2]})
}

#[test]
#[ignore = "requires the preserved public Anvil run under LANE_B1_COVERAGE_RUN"]
fn retail_coverage_reconstructs_bankruptcy_from_production_frames() {
    let run = std::env::var_os("LANE_B1_COVERAGE_RUN").expect("set LANE_B1_COVERAGE_RUN");
    let run = Path::new(&run);
    let bundle = run.join("bundle");
    let ruleset = fs::read(bundle.join("ruleset.json")).unwrap();
    let results: Vec<_> = (0..3).map(|tier| check_match(&bundle, &ruleset, tier)).collect();
    let output = std::env::var_os("LANE_B1_COVERAGE_STATES").expect("set LANE_B1_COVERAGE_STATES");
    fs::write(output, serde_json::to_vec_pretty(&results).unwrap()).unwrap();
}

#[test]
#[ignore = "requires the preserved public Anvil run under LANE_B1_COVERAGE_RUN"]
fn retail_coverage_exports_authenticated_viewer_replays() {
    let run = std::env::var_os("LANE_B1_COVERAGE_RUN").expect("set LANE_B1_COVERAGE_RUN");
    let run = Path::new(&run);
    let chain = read_json(&run.join("chain-evidence.json"));
    let manifest = read_json(&run.join("bundle/stages/qualification-evidence-manifest.json"));
    let response = read_json(&run.join("verifier_output.json"));
    assert_eq!(response["ok"], true);
    let report = &response["output"];
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    let anchor = chain["qualificationCommitment"]["evidenceManifestSha256"]
        .as_str().unwrap();
    for index in 0..3 {
        let replay = match_runner::to_replay_retail(run, 0, index, &manifest, anchor, report).unwrap();
        assert_eq!(replay["verification"], *report);
        let attempt = run.join(format!("bundle/matches/0-{index}/attempt-1"));
        let trace = fs::read_to_string(attempt.join("trace.jsonl")).unwrap();
        let events: Vec<Value> = trace.lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|row| row["type"] == "EVENT")
            .map(|mut row| row["event"].take())
            .collect();
        assert_eq!(replay["events"], json!(events));
        fs::write(run.join(format!("replay-{index}.json")), serde_json::to_vec(&replay).unwrap()).unwrap();
    }
}
