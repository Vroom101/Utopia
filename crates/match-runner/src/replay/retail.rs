//! Replay export against an explicitly authenticated retail evidence manifest.

use std::{collections::BTreeMap, path::Path};

use canonical_codec as codec;
use serde_json::{Value, json};

use crate::{RetailScenario, evidence::Files, read_bundle};
use crate::util::{Result, RunnerError, dec, num, raw_sha};
use super::financial_updates;

const VERSION: &str = "0.9";

/// Export the first completed retail attempt from a bundle verified by the caller.
/// The evidence digest must be supplied by the caller's authenticated commitment.
pub fn to_replay_retail(
    run_dir: &Path, stage: u8, match_index: usize, evidence_manifest: &Value,
    evidence_sha256: &str, report: &Value,
) -> Result<Value> {
    validate("verification-report", report.to_string().as_bytes())?;
    if report["evidence"] != "COMPLETE" || report["commitment"] != "COMMITMENT_VERIFIED"
        || report["transitions"] != "TRACE_VERIFIED" || report["failedChecks"] != json!([])
        || report["ruleset"] != "NOT_CALIBRATED" || report["mode"] != "EXHIBITION"
    {
        return Err(RunnerError::new("VERIFICATION_FAILED", "retail export requires complete independent Exhibition evidence"));
    }
    if digest("EVIDENCE_MANIFEST", "evidence-manifest", evidence_manifest)? != evidence_sha256 {
        return Err(RunnerError::new("WRONG_COMMITMENT", "evidence manifest differs from the export anchor"));
    }
    let files = read_bundle(run_dir)?;
    let entries = file_index(evidence_manifest)?;
    let archived = |path: &str| bound_file(&files, &entries, path);
    let season = validate("season-manifest", archived("season-manifest.json")?)?;
    let rules = archived("ruleset.json")?;
    let runtime = validate("runtime-configuration", archived("runtime-configuration.json")?)?;
    let calibration = validate("calibration-report", archived("calibration-report.json")?)?;
    if calibration["rulesetSha256"] != season["rulesetSha256"]
        || calibration["runtimeConfiguration"] != runtime
        || digest("CALIBRATION_REPORT", "calibration-report", &calibration)? != season["calibrationReportSha256"]
    {
        return Err(RunnerError::new("WRONG_COMMITMENT", "calibration bindings differ from the Season anchor"));
    }

    let (path, schema) = match stage {
        0 => ("stages/qualification-matrix.json", "schedule-manifest"),
        1 => ("stages/final-matrix.json", "final-matrix"),
        _ => return Err(RunnerError::new("SCHEMA", "stage must be Qualification or Final")),
    };
    let schedule = codec::validate_json(schema, archived(path)?)?;
    let mut matches = schedule["matches"].as_array().expect("validated schedule").iter()
        .filter(|row| row["matchIndex"] == dec(match_index));
    let planned = matches.next().filter(|row| row["stage"] == dec(stage))
        .ok_or_else(|| RunnerError::new("MISSING_MATCH", "Match is outside the authenticated schedule"))?;
    if matches.next().is_some() || schedule["seasonId"] != season["seasonId"] {
        return Err(RunnerError::new("WRONG_SCHEDULE", "duplicate Match or different Season"));
    }

    let master_seed = seed(&season["masterSeed"])?;
    let index = u32::try_from(match_index).map_err(|_| RunnerError::new("SCHEMA", "invalid Match index"))?;
    let scenario_index = u32::try_from(num(&planned["scenarioIndex"])?)
        .map_err(|_| RunnerError::new("SCHEMA", "invalid Scenario index"))?;
    let scenario_seed = codec::derive_scenario_seed(master_seed, stage, scenario_index);
    let tier = num(&planned["tierId"])? as u8;
    if planned["scenarioSeed"] != hex::encode(scenario_seed)
        || planned["matchSeed"] != hex::encode(codec::derive_match_seed(scenario_seed, tier, index))
    {
        return Err(RunnerError::new("SCENARIO_BINDING_MISMATCH", "schedule seed differs from the Season derivation"));
    }
    let scenario = RetailScenario::new(scenario_seed, rules)?;
    if scenario.genesis()["rulesetSha256"] != season["rulesetSha256"]
        || validate("ruleset", rules)?["runtime"] != runtime
    {
        return Err(RunnerError::new("WRONG_COMMITMENT", "Ruleset or Runtime differs from the Season anchor"));
    }
    if planned["priorityBaseSeat"] != scenario.genesis()["priorityBaseSeat"] {
        return Err(RunnerError::new("PRIORITY_BASE_MISMATCH", "schedule priority differs from Stream 19"));
    }

    let initial = scenario.initial_state(tier)?;
    let mut expected = planned.clone();
    expected["seasonId"] = season["seasonId"].clone();
    expected["rulesetSha256"] = season["rulesetSha256"].clone();
    expected["runtimeConfigurationSha256"] = json!(digest("RUNTIME_CONFIGURATION", "runtime-configuration", &runtime)?);
    expected["genesisStateSha256"] = json!(digest("STATE", "game-state", &initial)?);
    let selected = selected_attempt(&files, evidence_manifest, &expected, &initial)?;
    let updates = financial_updates(&initial, &selected.events, &selected.terminal)?;
    let replay = json!({
        "schemaVersion": VERSION, "matchManifest": selected.manifest, "initialState": initial,
        "events": selected.events, "seatOwnership": selected.manifest["seats"], "financialUpdates": updates,
        "calibrationReportSha256": season["calibrationReportSha256"], "verification": report,
    });
    validate("replay-viewer-input", replay.to_string().as_bytes())
}

pub(crate) struct SelectedAttempt {
    pub manifest: Value,
    pub events: Vec<Value>,
    pub terminal: Value,
}

pub(crate) fn selected_attempt(
    files: &Files, evidence_manifest: &Value, expected: &Value, initial: &Value,
) -> Result<SelectedAttempt> {
    let entries = file_index(evidence_manifest)?;
    let prefix = format!("matches/{}-{}/", num(&expected["stage"])?, num(&expected["matchIndex"])?);
    let mut attempts = 0;
    for path in entries.keys().copied().chain(files.keys().map(String::as_str)) {
        if let Some(suffix) = path.strip_prefix(&prefix) {
            let Some((directory, _)) = suffix.split_once('/') else {
                return Err(retry_error("malformed attempt path"));
            };
            let attempt = match directory {
                "attempt-1" => 1, "attempt-2" => 2, "attempt-3" => 3,
                _ => return Err(retry_error("attempt is outside 1–3")),
            };
            attempts = attempts.max(attempt);
            bound_file(files, &entries, path)?;
        }
    }
    let mut selected = None;
    for attempt in 1..=attempts {
        if selected.is_some() {
            return Err(retry_error("attempt recorded after the first completed attempt"));
        }
        let directory = format!("{prefix}attempt-{attempt}");
        let manifest = validate("match-manifest", bound_file(files, &entries, &format!("{directory}/match-manifest.json"))?)?;
        if manifest["attempt"] != dec(attempt) || expected.as_object().expect("planned Match fields").iter()
            .any(|(key, value)| key != "attempt" && manifest.get(key) != Some(value))
        {
            return Err(RunnerError::new("WRONG_MATCH_MANIFEST", "attempt differs from the scheduled Match"));
        }
        let trace = bound_file(files, &entries, &format!("{directory}/trace.jsonl"))?;
        if let Some((events, terminal)) = completed_trace(trace, &manifest, initial)? {
            selected = Some(SelectedAttempt { manifest, events, terminal });
        }
    }
    selected.ok_or_else(|| RunnerError::new("MISSING_MATCH", "no completed Match attempt"))
}

fn completed_trace(bytes: &[u8], manifest: &Value, initial: &Value) -> Result<Option<(Vec<Value>, Value)>> {
    let source = std::str::from_utf8(bytes).map_err(|_| trace_error("trace contains invalid UTF-8"))?;
    let mut lines = source.lines().map(str::as_bytes);
    let header = validate("match-trace", lines.next().ok_or_else(|| trace_error("missing trace header"))?)?;
    let manifest_hash = codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest", manifest.to_string().as_bytes(), VERSION)?;
    if header["type"] != "TRACE_HEADER" || header["matchManifestSha256"] != hex::encode(manifest_hash) {
        return Err(trace_error("trace header differs from its Match manifest"));
    }
    let mut previous = codec::sha256_event_genesis(&manifest_hash);
    let mut events = Vec::new();
    while let Some(line) = lines.next() {
        let row = validate("match-trace", line)?;
        if row["type"] == "TRACE_END" {
            if lines.next().is_some() {
                return Err(trace_error("records follow the trace end"));
            }
            if row["status"] == "VOIDED" {
                if events.iter().any(|event: &Value| event["type"] == "MATCH_END") {
                    return Err(retry_error("voided attempt contains MATCH_END"));
                }
                return Ok(None);
            }

            let customer_homes: Vec<_> = initial["customers"].as_array().expect("resolved customers").iter()
                .map(|customer| json!({"customerId":customer["customerId"],"homeId":customer["homeId"]})).collect();
            if !events.first().is_some_and(|event| event["type"] == "MATCH_START" && event["turn"] == "1"
                && event["payload"]["genesisStateSha256"] == manifest["genesisStateSha256"])
                || !events.get(1).is_some_and(|event| event["type"] == "TOWN_GENERATED" && event["turn"] == "1"
                    && event["payload"] == json!({"town":initial["town"],"customerHomes":customer_homes}))
                || !events.last().is_some_and(|event| event["type"] == "MATCH_END" && event["turn"] == "60")
            {
                return Err(trace_error("completed attempt lacks its bound genesis or terminal event"));
            }
            return Ok(Some((events, row["terminalBalances"].clone())));
        }
        let event = &row["event"];
        if row["type"] != "EVENT" || event["sequence"] != dec(events.len() + 1) {
            return Err(trace_error("trace event sequence is not contiguous"));
        }
        previous = codec::sha256_event::retail(&previous, event.to_string().as_bytes(), VERSION)?;
        if row["eventSha256"] != hex::encode(previous) {
            return Err(RunnerError::new("WRONG_EVENT_HASH", "trace event link differs"));
        }
        events.push(event.clone());
    }
    Err(trace_error("missing trace end"))
}

fn file_index(manifest: &Value) -> Result<BTreeMap<&str, &str>> {
    validate("evidence-manifest", manifest.to_string().as_bytes())?;
    let mut entries = BTreeMap::new();
    for row in manifest["files"].as_array().expect("validated evidence entries") {
        let path = row["path"].as_str().expect("validated path");
        let digest = row["sha256"].as_str().expect("validated file digest");
        if entries.insert(path, digest).is_some() {
            return Err(RunnerError::new("SCHEMA", format!("duplicate evidence path {path}")));
        }
    }
    Ok(entries)
}

fn bound_file<'a>(files: &'a Files, entries: &BTreeMap<&str, &str>, path: &str) -> Result<&'a [u8]> {
    let (Some(bytes), Some(expected)) = (files.get(path), entries.get(path)) else {
        return Err(RunnerError::new("MISSING_EVIDENCE_FILE", path));
    };
    if raw_sha(bytes) != *expected {
        return Err(RunnerError::new("WRONG_COMMITMENT", format!("raw digest differs for {path}")));
    }
    Ok(bytes)
}

fn seed(value: &Value) -> Result<codec::B256> {
    value.as_str().and_then(|text| text.parse().ok())
        .ok_or_else(|| RunnerError::new("SCHEMA", "invalid seed digest"))
}

fn digest(domain: &str, schema: &str, value: &Value) -> Result<String> {
    Ok(hex::encode(codec::sha256_json::retail(domain, schema, value.to_string().as_bytes(), VERSION)?))
}

fn validate(schema: &str, bytes: &[u8]) -> Result<Value> {
    Ok(codec::validate_json::retail_anchored(schema, bytes, VERSION)?)
}

fn trace_error(reason: &str) -> RunnerError {
    RunnerError::new("EVENT_ORDER", reason)
}

fn retry_error(reason: &str) -> RunnerError {
    RunnerError::new("UNACCOUNTED_INFRASTRUCTURE_RETRY", reason)
}

