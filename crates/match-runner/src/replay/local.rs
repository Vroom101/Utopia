//! Replay export of one local contract-backed Match bundle (`utopia-contract-match/v1`).
//!
//! The local fixture has no Season bundle, so the Season-anchored [`super::retail::to_replay_retail`] does not apply.
//! This export authenticates every file it reads against the bundle's own `bundle.json` (raw SHA-256 and length),
//! re-derives the initial state from the bound manifest and Ruleset, checks the hash-chained trace, and then builds
//! the frozen retail replay-viewer input with the shared [`super::financial_updates`]. The verification report and
//! the calibration report digest are supplied by the caller; this module never claims a verification result.

use std::collections::BTreeMap;
use std::path::Path;

use canonical_codec as codec;
use serde_json::{Value, json};

use crate::RetailScenario;
use crate::util::{Result, RunnerError, dec, num, raw_sha};
use super::financial_updates;

const VERSION: &str = "0.9";
const FORMAT: &str = "utopia-contract-match/v1";
/// Bundle path of the calibration report the replay's `calibrationReportSha256` names.
pub const CALIBRATION_REPORT_PATH: &str = "replay/calibration-report.json";

/// Replay-viewer input for the completed Match in a local contract-backed bundle rooted at `bundle_dir`.
///
/// `report` must be a frozen retail verification report chosen by the caller (the producer passes an explicitly
/// unverified report; a verified projection can only come from the independent verifier). The bundle must list
/// `replay/calibration-report.json`, whose typed digest must equal `calibration_report_sha256`.
pub fn to_replay_local(bundle_dir: &Path, report: &Value, calibration_report_sha256: &str) -> Result<Value> {
    validate("verification-report", report.to_string().as_bytes())?;
    let index = bundle_index(bundle_dir)?;
    let bound = |path: &str| bound_file(bundle_dir, &index, path);

    let calibration = validate("calibration-report", &bound(CALIBRATION_REPORT_PATH)?)?;
    if digest("CALIBRATION_REPORT", "calibration-report", &calibration)? != calibration_report_sha256 {
        return Err(RunnerError::new("WRONG_COMMITMENT", "calibration report differs from the supplied digest"));
    }
    let manifest = validate("match-manifest", &bound("match/match-manifest.json")?)?;
    let rules = bound("match/ruleset.json")?;
    let ruleset = validate("ruleset", &rules)?;
    if calibration["rulesetSha256"] != manifest["rulesetSha256"] || calibration["runtimeConfiguration"] != ruleset["runtime"] {
        return Err(RunnerError::new("WRONG_COMMITMENT", "calibration report binds another Ruleset or Runtime"));
    }
    let seed: codec::B256 = manifest["scenarioSeed"].as_str().and_then(|text| text.parse().ok())
        .ok_or_else(|| RunnerError::new("SCHEMA", "invalid scenarioSeed"))?;
    let scenario = RetailScenario::new(seed, &rules)?;
    if scenario.genesis()["rulesetSha256"] != manifest["rulesetSha256"]
        || digest("RUNTIME_CONFIGURATION", "runtime-configuration", &ruleset["runtime"])? != manifest["runtimeConfigurationSha256"]
    {
        return Err(RunnerError::new("WRONG_COMMITMENT", "Match Ruleset or Runtime configuration differs from the bundle"));
    }
    if scenario.genesis()["priorityBaseSeat"] != manifest["priorityBaseSeat"] {
        return Err(RunnerError::new("PRIORITY_BASE_MISMATCH", "Match priority differs from Stream 19"));
    }
    let match_seed = codec::derive_match_seed(seed, num(&manifest["tierId"])? as u8,
        u32::try_from(num(&manifest["matchIndex"])?).map_err(|_| RunnerError::new("SCHEMA", "invalid Match index"))?);
    if manifest["matchSeed"] != hex::encode(match_seed) {
        return Err(RunnerError::new("SCENARIO_BINDING_MISMATCH", "matchSeed differs from the derivation"));
    }
    let initial = scenario.initial_state(num(&manifest["tierId"])? as u8)?;
    if digest("STATE", "game-state", &initial)? != manifest["genesisStateSha256"] {
        return Err(RunnerError::new("WRONG_GENESIS", "the manifest does not commit to the rebuilt genesis state"));
    }
    let last_turn = ruleset["match"]["turns"].clone();
    let (events, terminal) = completed_trace(&bound("match/trace.jsonl")?, &manifest, &initial, &last_turn)?;
    let updates = financial_updates(&initial, &events, &terminal)?;
    let replay = json!({
        "schemaVersion": VERSION, "matchManifest": manifest, "initialState": initial,
        "events": events, "seatOwnership": manifest["seats"], "financialUpdates": updates,
        "calibrationReportSha256": calibration_report_sha256, "verification": report,
    });
    validate("replay-viewer-input", replay.to_string().as_bytes())
}

/// `path -> (sha256, bytes)` from `bundle.json`, which must declare the contract-match format.
fn bundle_index(bundle_dir: &Path) -> Result<BTreeMap<String, (String, u64)>> {
    let bundle = codec::parse_json(&std::fs::read(bundle_dir.join("bundle.json"))?)?;
    if bundle["format"] != FORMAT {
        return Err(RunnerError::new("UNSUPPORTED_PROFILE", "bundle.json is not a utopia-contract-match/v1 bundle"));
    }
    let mut index = BTreeMap::new();
    for row in bundle["files"].as_array().ok_or_else(|| RunnerError::new("SCHEMA", "bundle.json lists no files"))? {
        let path = row["path"].as_str().ok_or_else(|| RunnerError::new("SCHEMA", "bundle file path"))?;
        let sha = row["sha256"].as_str().ok_or_else(|| RunnerError::new("SCHEMA", "bundle file digest"))?;
        let bytes: u64 = row["bytes"].as_str().and_then(|text| text.parse().ok())
            .ok_or_else(|| RunnerError::new("SCHEMA", "bundle file length"))?;
        if path.split('/').any(|part| part.is_empty() || part == "." || part == "..") || path.contains('\\') {
            return Err(RunnerError::new("SCHEMA", format!("unsafe bundle path {path}")));
        }
        if index.insert(path.to_owned(), (sha.to_owned(), bytes)).is_some() {
            return Err(RunnerError::new("SCHEMA", format!("duplicate bundle path {path}")));
        }
    }
    Ok(index)
}

fn bound_file(root: &Path, index: &BTreeMap<String, (String, u64)>, path: &str) -> Result<Vec<u8>> {
    let (sha, length) = index.get(path).ok_or_else(|| RunnerError::new("MISSING_EVIDENCE_FILE", path.to_owned()))?;
    let bytes = std::fs::read(root.join(path))?;
    if raw_sha(&bytes) != *sha || bytes.len() as u64 != *length {
        return Err(RunnerError::new("WRONG_COMMITMENT", format!("raw digest or length differs for {path}")));
    }
    Ok(bytes)
}

/// The events and terminal balances of a COMPLETED trace bound to `manifest`, with its genesis and terminal events.
fn completed_trace(bytes: &[u8], manifest: &Value, initial: &Value, last_turn: &Value) -> Result<(Vec<Value>, Value)> {
    let source = std::str::from_utf8(bytes).map_err(|_| trace_error("trace contains invalid UTF-8"))?;
    let mut lines = source.lines().map(str::as_bytes);
    let header = validate("match-trace", lines.next().ok_or_else(|| trace_error("missing trace header"))?)?;
    let manifest_hash = codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest", manifest.to_string().as_bytes(), VERSION)?;
    if header["type"] != "TRACE_HEADER" || header["matchManifestSha256"] != hex::encode(manifest_hash) {
        return Err(trace_error("trace header differs from its Match manifest"));
    }
    let mut previous = codec::sha256_event_genesis(&manifest_hash);
    let mut events: Vec<Value> = Vec::new();
    while let Some(line) = lines.next() {
        let row = validate("match-trace", line)?;
        if row["type"] == "TRACE_END" {
            if lines.next().is_some() {
                return Err(trace_error("records follow the trace end"));
            }
            if row["status"] != "COMPLETED" {
                return Err(RunnerError::new("MISSING_MATCH", "the bundle's Match did not complete"));
            }
            let homes: Vec<_> = initial["customers"].as_array().expect("resolved customers").iter()
                .map(|customer| json!({"customerId":customer["customerId"],"homeId":customer["homeId"]})).collect();
            if !events.first().is_some_and(|event| event["type"] == "MATCH_START" && event["turn"] == "1"
                && event["payload"]["genesisStateSha256"] == manifest["genesisStateSha256"])
                || !events.get(1).is_some_and(|event| event["type"] == "TOWN_GENERATED" && event["turn"] == "1"
                    && event["payload"] == json!({"town":initial["town"],"customerHomes":homes}))
                || !events.last().is_some_and(|event| event["type"] == "MATCH_END" && event["turn"] == *last_turn)
                || events.iter().filter(|event| event["type"] == "MATCH_END").count() != 1
            {
                return Err(trace_error("completed Match lacks its bound genesis or a single terminal event"));
            }
            return Ok((events, row["terminalBalances"].clone()));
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

fn digest(domain: &str, schema: &str, value: &Value) -> Result<String> {
    Ok(hex::encode(codec::sha256_json::retail(domain, schema, value.to_string().as_bytes(), VERSION)?))
}

fn validate(schema: &str, bytes: &[u8]) -> Result<Value> {
    Ok(codec::validate_json::retail_anchored(schema, bytes, VERSION)?)
}

fn trace_error(reason: &str) -> RunnerError {
    RunnerError::new("EVENT_ORDER", reason)
}
