use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn step(state: &Value, rules: &Value, sequence: &Value, intent: Option<Value>) -> Value {
    let turn = (state["turn"].as_str().unwrap().parse::<u16>().unwrap() + 1).to_string();
    let mut messages = Vec::new();
    if let Some(intent) = intent {
        messages.push(json!({
            "schemaVersion": "0.8", "turn": turn, "id": "1", "type": "INTENT", "intent": intent,
        }));
    }
    messages.push(json!({"schemaVersion": "0.8", "turn": turn, "id": "2", "type": "WAIT"}));
    let sizes: Vec<_> = messages.iter().map(|message| message.to_string().len().to_string()).collect();
    let inputs: Vec<_> = messages.into_iter().map(|message| json!({"seatId": "0", "message": message})).collect();
    let request = json!({
        "schemaVersion": "0.8", "op": "step", "input": {
            "prevState": state, "ruleset": rules, "lastEventSequence": sequence,
            "scenarioContext": {
                "tierId": "0", "priorityBaseSeat": "0", "regime": "LOW",
                "demandQty": "3", "demandCapMgc": "70000", "rawShock": null, "forecastSignal": null,
            },
            "agentInputs": inputs, "agentInputPayloadBytes": sizes, "runtimeFailureObservations": [],
        }
    });
    let mut cli = Command::new(env!("CARGO_BIN_EXE_economy-engine"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    cli.stdin.take().unwrap().write_all(request.to_string().as_bytes()).unwrap();
    let output = cli.wait_with_output().unwrap();
    assert!(output.status.success());
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    response["output"].clone()
}

fn follow(output: &Value, rules: &Value, intent: Option<Value>) -> Value {
    let sequence = &output["events"].as_array().unwrap().last().unwrap()["sequence"];
    step(&output["state"], rules, sequence, intent)
}

#[test]
fn manufacturer_and_trader_transform_inventory_before_npc_sale() {
    let fixture: Value = serde_json::from_str(include_str!("../../../fixtures/engine/cases.json")).unwrap();
    let rules = &fixture["ruleset"];
    let mut initial = fixture["cases"]["replay-successor"]["prevState"].clone();
    for seat in initial["seats"].as_array_mut().unwrap().iter_mut().skip(1) {
        seat["status"] = json!("INACTIVE");
    }
    initial["seats"][0]["activeFacilities"]["Manufacturer"] = json!("1");
    initial["seats"][0]["activeFacilities"]["Trader"] = json!("1");
    initial["seats"][0]["inventory"]["RAW"] = json!("6");

    let turn2 = step(&initial, rules, &json!("16"), Some(json!({
        "type": "produce", "role": "Manufacturer", "qty": "3",
    })));
    let seat = &turn2["state"]["seats"][0];
    assert_eq!(seat["inventory"], json!({"RAW": "0", "PART": "0", "GOODS": "0"}));
    assert_eq!(seat["jobs"][0], json!({
        "id": "1", "owner": "0", "role": "Manufacturer", "quantity": "3",
        "inputsConsumed": {"RAW": "6", "PART": "0"}, "gcSpentMgc": "36000",
        "startTurn": "2", "completionTurn": "4",
    }));
    assert_eq!(seat["cashMgc"], "9953000");
    let turn3 = follow(&turn2, rules, None);
    assert_eq!(turn3["state"]["seats"][0]["inventory"]["PART"], "0");

    let turn4 = follow(&turn3, rules, Some(json!({"type": "produce", "role": "Trader", "qty": "1"})));
    let seat = &turn4["state"]["seats"][0];
    assert_eq!(seat["inventory"], json!({"RAW": "0", "PART": "1", "GOODS": "0"}));
    assert_eq!(seat["jobs"][0], json!({
        "id": "2", "owner": "0", "role": "Trader", "quantity": "1",
        "inputsConsumed": {"RAW": "0", "PART": "2"}, "gcSpentMgc": "15000",
        "startTurn": "4", "completionTurn": "6",
    }));
    assert_eq!(seat["cashMgc"], "9916600");
    let turn5 = follow(&turn4, rules, None);
    assert_eq!(turn5["state"]["seats"][0]["inventory"]["GOODS"], "0");

    let turn6 = follow(&turn5, rules, Some(json!({"type": "offer_goods", "qty": "1", "askMgc": "70000"})));
    assert_eq!(turn6["state"]["seats"][0]["cashMgc"], "9964800");
    assert_eq!(turn6["state"]["seats"][0]["inventory"], json!({"RAW": "0", "PART": "1", "GOODS": "0"}));
    assert_eq!(turn6["state"]["sinks"]["RECIPE"], "51000");
    assert_eq!(turn6["state"]["npcTreasuryMgc"], "74930000");
    assert_eq!(turn6["state"]["nextJobId"], "3");
}
