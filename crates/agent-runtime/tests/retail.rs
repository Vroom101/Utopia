use agent_runtime::replay_transcript_retail;
use serde_json::{Value, json};

fn transcript(frames: &[String], history: Value) -> Value {
    let mut init: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/init-p20-byte-bound.json"
    )).unwrap();
    for key in ["type", "id", "turn", "schemaVersion"] {
        init.as_object_mut().unwrap().remove(key);
    }
    let host: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/observation-p20-byte-bound.json"
    )).unwrap();
    json!({
        "schemaVersion": "0.9", "rulesetVersion": "0.9", "config": init,
        "initialize": true, "shutdown": true, "turn": "60", "snapshot": host["observation"],
        "history": history, "mockForecastResult": null,
        "agent": frames.iter().map(|frame| json!({"frame":frame})).collect::<Vec<_>>(),
    })
}

fn frame(kind: &str, id: &str) -> Value {
    json!({"schemaVersion":"0.9","type":kind,"id":id,"turn":"60"})
}

#[test]
fn retail_transport_accepted_error_reaches_engine_in_order() {
    let mut intent = frame("INTENT", "1");
    intent["intent"] = json!({"type":"configure_sales","outlet":{"channel":"ONLINE"},
        "askMgc":"119000","stockTargetQty":"12"});
    let mut error = frame("ERROR", "2");
    error["message"] = json!("agent error");
    let frames = [intent.to_string(), error.to_string(), frame("WAIT", "3").to_string()];
    let replay = replay_transcript_retail(transcript(&frames, json!({})), 8000).unwrap();
    assert_eq!(replay.accepted_frames, frames);
    assert_eq!(replay.output["violationsAdded"], "1");
    assert_eq!(replay.output["termination"], "WAIT");
    assert_eq!(replay.byte_counters.turn_messages, 3);
    assert_eq!(replay.byte_counters.turn_bytes, frames.iter().map(String::len).sum::<usize>() as u128);
    assert!(replay.output["hostFrames"].as_array().unwrap().iter()
        .all(|frame| frame["schemaVersion"] == "0.9"));
    assert_eq!(replay.output["hostFrames"][1].to_string().len(), 4678);
}

#[test]
fn retail_frame_limits_precede_schema_and_keep_exact_bytes() {
    let mut width = frame("WAIT", "3").to_string();
    width.push_str(&" ".repeat(4678 - width.len()));
    let replay = replay_transcript_retail(transcript(&[width.clone()], json!({})), 8000).unwrap();
    assert_eq!(replay.accepted_frames, [width.clone()]);
    assert_eq!(replay.byte_counters.turn_bytes, 4678);

    let oversize = format!("{width} ");
    for (history, code, limit) in [
        (json!({"agentMessages":"8","turnBytes":"16384","matchBytes":"1048576"}), "MESSAGE_LIMIT", "AGENT_MESSAGES"),
        (json!({"turnBytes":"16384","matchBytes":"1048576"}), "BYTE_LIMIT", "TURN_BYTES"),
        (json!({"matchBytes":"1048576"}), "BYTE_LIMIT", "MATCH_BYTES"),
        (json!({}), "MALFORMED", "MESSAGE_BYTES"),
    ] {
        let replay = replay_transcript_retail(transcript(&[oversize.clone()], history), 8000).unwrap();
        assert_eq!(replay.output["failure"], code);
        assert_eq!(replay.output["exceededLimit"], limit);
        assert!(replay.accepted_frames.is_empty());
    }

    let legacy = width.replace("0.9", "0.8");
    let replay = replay_transcript_retail(transcript(&[legacy], json!({})), 8000).unwrap();
    assert_eq!(replay.output["failure"], "MALFORMED");
    assert!(replay.output["exceededLimit"].is_null());
    assert!(replay.accepted_frames.is_empty());
    assert_eq!(replay.byte_counters.turn_bytes, 0);
}

#[test]
fn retail_oversize_observation_is_a_producer_contract_failure() {
    let mut input = transcript(&[], json!({}));
    input["snapshot"]["cashMgc"] = json!("1000000000");
    let error = replay_transcript_retail(input, 8000).err().expect("oversize producer payload");
    assert_eq!(error.code, "PRODUCER_CONTRACT");
}
