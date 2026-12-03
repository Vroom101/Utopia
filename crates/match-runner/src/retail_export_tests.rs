use canonical_codec as codec;
use serde_json::{Value, json};

use crate::evidence::Files;
use crate::util::{canon, raw_sha};

#[test]
fn retail_export_selects_first_valid_attempt_with_voided_predecessor() {
    let mut fixture: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/retail/valid/replay-viewer-input--retail.json"
    )).unwrap();
    let balances: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/retail/valid/match-trace--end.json"
    )).unwrap();
    let mut balances = balances["terminalBalances"].clone();
    balances["agents"][0] = json!("9999000");
    balances["FEE"] = json!("1000");
    let marks: Vec<_> = (0..6).map(|seat| json!({
        "seat":seat.to_string(),"cashMgc":balances["agents"][seat],
        "salvageMgc":"0","finalMarkMgc":balances["agents"][seat],"profitMgc":if seat == 0 {"-1000"} else {"0"},
    })).collect();
    let events = fixture["events"].as_array_mut().unwrap();
    events.push(json!({"schemaVersion":"0.9","sequence":"3","turn":"1","type":"LEDGER_TRANSFER",
        "payload":{"from":{"kind":"AGENT","seat":"0"},"to":{"kind":"FEE"},
            "amountMgc":"1000","reason":"ACTION_FEE"}}));
    events.push(json!({"schemaVersion":"0.9","sequence":"4","turn":"60","type":"MATCH_END",
        "payload":{"finalMarks":marks}}));
    let events = events.clone();
    let manifest = fixture["matchManifest"].clone();
    let mut files = Files::new();
    put_attempt(&mut files, &manifest, 1, &[], json!({"status":"VOIDED","reason":"HOST_CRASH"}));
    put_attempt(&mut files, &manifest, 2, &events, json!({"status":"COMPLETED","terminalBalances":balances}));
    let expected = file_manifest(&files);
    let replay = crate::replay::retail::selected_attempt(&files, &expected, &manifest, &fixture["initialState"]).unwrap();
    assert_eq!(replay.manifest["attempt"], "2");
    assert_eq!(replay.events, events);
    assert_eq!(crate::replay::financial_updates(&fixture["initialState"], &replay.events, &replay.terminal).unwrap(),
        json!([{"sequence":"3","seat":"0","cashMgc":"9999000","attemptsUsed":"0"}]).as_array().unwrap().clone());

    files.get_mut("matches/0-7/attempt-2/trace.jsonl").unwrap().push(b' ');
    assert!(crate::replay::retail::selected_attempt(&files, &expected, &manifest, &fixture["initialState"]).is_err());
    put_attempt(&mut files, &manifest, 2, &events, json!({"status":"COMPLETED","terminalBalances":balances}));
    put_attempt(&mut files, &manifest, 3, &events, json!({"status":"COMPLETED","terminalBalances":balances}));
    let error = crate::replay::retail::selected_attempt(&files, &file_manifest(&files), &manifest, &fixture["initialState"])
        .err().expect("a post-completion retry must be rejected");
    assert_eq!(error.code, "UNACCOUNTED_INFRASTRUCTURE_RETRY");
}

fn file_manifest(files: &Files) -> Value {
    json!({"schemaVersion":"0.9","files":files.iter().map(|(path, bytes)| {
        json!({"path":path,"sha256":raw_sha(bytes)})
    }).collect::<Vec<_>>()})
}

fn put_attempt(files: &mut Files, manifest: &Value, attempt: usize, events: &[Value], mut end: Value) {
    let dir = format!("matches/0-7/attempt-{attempt}");
    let mut manifest = manifest.clone();
    manifest["attempt"] = json!(attempt.to_string());
    let manifest_bytes = canon(&manifest).unwrap();
    let digest = codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest", &manifest_bytes, "0.9").unwrap();
    let mut previous = codec::sha256_event_genesis(&digest);
    let mut records = vec![json!({"schemaVersion":"0.9","type":"TRACE_HEADER",
        "matchManifestSha256":hex::encode(digest)})];
    for event in events {
        previous = codec::sha256_event::retail(&previous, event.to_string().as_bytes(), "0.9").unwrap();
        records.push(json!({"schemaVersion":"0.9","type":"EVENT","event":event,"eventSha256":hex::encode(previous)}));
    }
    end["schemaVersion"] = json!("0.9");
    end["type"] = json!("TRACE_END");
    records.push(end);
    let trace = records.iter().map(|record| {
        let mut line = canon(record).unwrap();
        line.push(b'\n');
        line
    }).flatten().collect();
    files.insert(format!("{dir}/match-manifest.json"), manifest_bytes);
    files.insert(format!("{dir}/trace.jsonl"), trace);
}


#[test]
fn retail_evidence_writes_versioned_void_attempt() {
    let manifest: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/retail/valid/match-manifest--retail.json"
    )).unwrap();
    let files = crate::evidence::retail_voided_attempt(&manifest, "HOST_RESOURCE_EXHAUSTION").unwrap();
    let trace = &files["matches/0-7/attempt-1/trace.jsonl"];
    let records: Vec<_> = std::str::from_utf8(trace).unwrap().lines().map(|line| {
        codec::validate_json::retail_anchored("match-trace", line.as_bytes(), "0.9").unwrap()
    }).collect();
    let digest = codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest", manifest.to_string().as_bytes(), "0.9").unwrap();
    assert_eq!(records, [
        json!({"schemaVersion":"0.9","type":"TRACE_HEADER","matchManifestSha256":hex::encode(digest)}),
        json!({"schemaVersion":"0.9","type":"TRACE_END","status":"VOIDED","reason":"HOST_RESOURCE_EXHAUSTION"}),
    ]);
    assert!(crate::evidence::retail_voided_attempt(&manifest, "MALFORMED").is_err());
}

