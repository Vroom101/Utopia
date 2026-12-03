use agent_runtime::replay_transcript;
use serde_json::{Value, json};

fn transcript() -> Value {
    let mut config: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/runtime-message--init.json"
    ))
    .unwrap();
    for header in ["schemaVersion", "type", "turn", "id"] {
        config.as_object_mut().unwrap().remove(header);
    }
    let observation: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/runtime-message--observation.json"
    ))
    .unwrap();
    json!({
        "schemaVersion": "0.8", "rulesetVersion": "0.8", "config": config,
        "initialize": false, "shutdown": false, "turn": "1",
        "snapshot": observation["observation"], "history": {}, "mockForecastResult": null,
        "agent": [{"frame": include_str!("../../../tests/schema/fixtures/valid/runtime-message--wait.json")}],
    })
}

#[test]
fn delivered_observation_matches_the_frozen_digest() {
    let input = transcript();
    let snapshot = input["snapshot"].clone();
    let replay = replay_transcript(input, 8_000).unwrap();
    assert_eq!(replay.output["hostFrames"][0]["observation"], snapshot);

    let vectors: Value = serde_json::from_str(include_str!("../../../fixtures/golden/domains.json")).unwrap();
    let observation = vectors["sha256Json"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector["name"] == "OBSERVATION")
        .unwrap();
    assert_eq!(hex::encode(replay.observation_sha256.unwrap()), observation["digestHex"]);
}

#[test]
fn internal_wait_state_cannot_be_delivered() {
    let mut input = transcript();
    input["snapshot"]["waitReceived"] = json!(false);
    let Err(error) = replay_transcript(input, 8_000) else {
        panic!("internal wait state was accepted");
    };
    assert_eq!(error.code, "SCHEMA");
}
