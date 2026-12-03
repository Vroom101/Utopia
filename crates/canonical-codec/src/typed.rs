use serde_json::Value;

use crate::{Result, canonical, error, schema::validate_json, sha256_domain};

pub fn sha256_json(domain: &str, schema: &str, input: &[u8]) -> Result<[u8; 32]> {
    hash_json(domain, schema, || validate_json(schema, input))
}

/// Retail operations exported alongside the legacy typed hash function.
pub mod sha256_json {
    use super::*;

    /// Hash a 0.9 document after checking its schema and the caller's version anchor.
    pub fn retail(domain: &str, schema: &str, input: &[u8], expected_version: &str) -> Result<[u8; 32]> {
        hash_json(domain, schema, || validate_json::retail_anchored(schema, input, expected_version))
    }
}

fn hash_json(domain: &str, schema: &str, validate: impl FnOnce() -> Result<Value>) -> Result<[u8; 32]> {
    let expected = match schema {
        "ruleset" => "RULESET",
        "runtime-configuration" => "RUNTIME_CONFIGURATION",
        "baseline-set" => "BASELINE_SET",
        "calibration-seed-set" => "CALIBRATION_SEED_SET",
        "calibration-report" => "CALIBRATION_REPORT",
        "season-manifest" => "SEASON_MANIFEST",
        "schedule-policy" => "SCHEDULE_POLICY",
        "schedule-manifest" | "final-matrix" => "SCHEDULE_MANIFEST",
        "match-manifest" => "MATCH_MANIFEST",
        "game-state" => "STATE",
        "observation" => "OBSERVATION",
        "stage-result" => "STAGE_RESULT",
        "evidence-manifest" => "EVIDENCE_MANIFEST",
        "result-manifest" => "RESULT_MANIFEST",
        _ => return Err(error("SCHEMA", format!("unsupported typed hash schema {schema}"))),
    };
    if domain != expected {
        return Err(error("DOMAIN", format!("{schema} requires the {expected} domain")));
    }
    let canonical = canonical::encode(&validate()?);
    Ok(sha256_domain(&format!("AGENTCAPITAL_{expected}_V1"), &[&canonical]))
}

pub fn sha256_event_genesis(match_manifest_sha256: &[u8; 32]) -> [u8; 32] {
    sha256_domain("AGENTCAPITAL_EVENT_GENESIS_V1", &[match_manifest_sha256])
}

pub fn sha256_event(previous_hash: &[u8; 32], input: &[u8]) -> Result<[u8; 32]> {
    Ok(hash_event(previous_hash, &validate_json("event", input)?))
}

/// Retail operations exported alongside the legacy event link function.
pub mod sha256_event {
    use super::*;

    /// Hash an event link after validating the 0.9 event at the caller's version anchor.
    pub fn retail(previous_hash: &[u8; 32], input: &[u8], expected_version: &str) -> Result<[u8; 32]> {
        let event = validate_json::retail_anchored("event", input, expected_version)?;
        Ok(hash_event(previous_hash, &event))
    }
}

fn hash_event(previous_hash: &[u8; 32], event: &Value) -> [u8; 32] {
    let canonical = canonical::encode(event);
    sha256_domain("AGENTCAPITAL_EVENT_V1", &[previous_hash, &canonical])
}
