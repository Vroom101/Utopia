mod common;

use std::fs;

use match_runner::{RETAIL_RULESET, four_way_agreement};
use serde_json::{Value, json};

fn incomplete_capture(events: &[Value], label: &str) -> Value {
    let run = common::scratch(label);
    let attempt = run.join("bundle/matches/0-0/attempt-1");
    fs::create_dir_all(&attempt).unwrap();
    fs::write(run.join("bundle/ruleset.json"), RETAIL_RULESET).unwrap();
    fs::write(run.join("delivered-observations.jsonl"), []).unwrap();
    fs::write(attempt.join("observation-sidecar.json"), r#"{"schemaVersion":"0.9","observations":[]}"#).unwrap();
    let trace = events.iter().map(|event| json!({"type": "EVENT", "event": event}).to_string())
        .collect::<Vec<_>>().join("\n");
    fs::write(attempt.join("trace.jsonl"), trace).unwrap();
    four_way_agreement(&run, None).unwrap()
}

#[test]
fn retail_failure_during_collection_does_not_excuse_missing_same_turn_delivery() {
    // No surviving Observation rows can establish the issuance boundary. COLLECTION
    // still follows OBSERVE, so a failure on Turn 1 exempts this Seat from Turn 2 onward.
    let table = incomplete_capture(&[
        json!({"type": "RUNTIME_FAILURE", "turn": "1", "sequence": "9",
            "payload": {"seat": "0", "reason": "TIMEOUT"}}),
    ], "retail-capture-failure-on-missing-turn");
    let violations = table["violations"].as_array().unwrap();
    assert!(violations.iter().any(|row| row["kind"] == "MISSING_EXPECTED_OBSERVATION"
        && row["turn"] == 1 && row["seat"] == 0), "{violations:?}");
    assert!(!violations.iter().any(|row| row["kind"] == "MISSING_EXPECTED_OBSERVATION"
        && row["turn"] == 2 && row["seat"] == 0), "later inactivity excuses absence");
}

#[test]
fn retail_observation_coverage_uses_ruleset_turns_when_the_trace_has_a_missing_tail() {
    let table = incomplete_capture(&[
        json!({"type": "TURN_STATE_DIGEST", "turn": "1", "sequence": "9",
            "payload": {"stateSha256": "0".repeat(64)}}),
    ], "retail-capture-missing-tail");
    let violations = table["violations"].as_array().unwrap();
    assert!(violations.iter().any(|row| row["kind"] == "MISSING_EXPECTED_OBSERVATION"
        && row["turn"] == 60 && row["seat"] == 5), "{violations:?}");
    assert_eq!(table["matches"][0]["turns"], 60);
    assert_eq!(table["totals"]["expected"], 360);
}
