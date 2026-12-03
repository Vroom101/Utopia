use crate::play::Played;
use crate::RetailScenario;
use crate::util::{dec, num};
use serde_json::{Value, json};

// In-process execution double. All Seats deterministically stop responding on Turn 1.
// The Engine still runs to its normal terminal state, with no Agent or runtime subprocess.
pub(super) fn play(rules: &Value, manifest: &Value) -> crate::Result<Played> {
    let tier = num(&manifest["tierId"])? as u8;
    let seed = manifest["scenarioSeed"].as_str().unwrap().parse().unwrap();
    let mut scenario = RetailScenario::new(seed, rules.to_string().as_bytes())?;
    let mut state = scenario.initial_state(tier)?;
    let genesis_sha256 = manifest["genesisStateSha256"].as_str().unwrap().to_owned();
    let homes = state["customers"].as_array().unwrap().iter().map(|customer| {
        json!({"customerId":customer["customerId"],"homeId":customer["homeId"]})
    }).collect::<Vec<_>>();
    let mut events = vec![
        json!({"schemaVersion":"0.9","turn":"1","sequence":"1","type":"MATCH_START",
            "payload":{"genesisStateSha256":genesis_sha256}}),
        json!({"schemaVersion":"0.9","turn":"1","sequence":"2","type":"TOWN_GENERATED",
            "payload":{"town":state["town"],"customerHomes":homes}}),
    ];
    let turns = num(&rules["match"]["turns"])? as u16;
    let budget = num(&rules["attemptBudgets"][["Constrained", "Standard", "Expanded"][tier as usize]])?;
    let failures = (0..6).map(|seat| json!({"beforeInput":"0","seatId":dec(seat),"reason":"TIMEOUT"}))
        .collect::<Vec<_>>();
    let mut observations = Vec::new();
    for turn in 1..=turns {
        let mut context = scenario.draw(turn)?;
        context["tierId"] = manifest["tierId"].clone();
        context["priorityBaseSeat"] = manifest["priorityBaseSeat"].clone();
        let failures = if turn == 1 { failures.as_slice() } else { &[] };
        let step = economy_engine::step(&json!({
            "ruleset":rules,"prevState":state,"scenarioContext":context,
            "lastEventSequence":events.last().unwrap()["sequence"],
            "agentInputs":[],"agentInputPayloadBytes":[],"runtimeFailureObservations":failures,
        }))?;
        let emitted = step["events"].as_array().unwrap();
        if turn == 1 {
            observations = crate::state::retail_observations(&state, rules, turn, budget, emitted)?
                .into_iter().map(|(seat, observation)| json!({"turn":dec(turn),"seatId":dec(seat),"observation":observation}))
                .collect();
            assert_eq!(observations.len(), 6);
        }
        events.extend(emitted.iter().cloned());
        state = step["state"].clone();
    }
    assert_eq!(events.last().unwrap()["type"], "MATCH_END");
    let final_marks = events.last().unwrap()["payload"]["finalMarks"].as_array().unwrap().clone();
    let terminal_balances = json!({
        "FACILITY":state["sinks"]["FACILITY"],"FEE":state["sinks"]["FEE"],
        "RECIPE":state["sinks"]["RECIPE"],"SEIZURE":state["sinks"]["SEIZURE"],
        "GENESIS_PART":state["sinks"]["GENESIS_PART"],
        "agents":state["seats"].as_array().unwrap().iter().map(|seat| &seat["cashMgc"]).collect::<Vec<_>>(),
        "rawPoolMgc":state["pools"]["RAW"]["reserveMgc"],"partPoolMgc":state["pools"]["PART"]["reserveMgc"],
        "npcWallets":state["customers"].as_array().unwrap().iter().map(|customer|
            json!({"customerId":customer["customerId"],"walletMgc":customer["walletMgc"]})).collect::<Vec<_>>(),
    });
    Ok(Played {
        genesis_sha256, events, inputs: Vec::new(), observations, frames: Vec::new(),
        terminal_balances, final_marks, final_state: state, seats: Vec::new(),
        gaps: Vec::new(), delivered: Vec::new(),
    })
}

