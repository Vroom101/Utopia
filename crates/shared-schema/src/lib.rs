//! Shared schema validation: Ruleset semantics and calibration reports. The `shared-schema` binary is a thin
//! CLI over this library, and the verifier reuses `calibration::validate` as the single authority that derives
//! a calibration status from gates and evidence.

pub mod calibration;
mod ruleset;
mod wire;

use serde_json::{Value, json};

pub type Result<T> = std::result::Result<T, Error>;

pub struct Error {
    pub code: &'static str,
    pub reason: String,
}

pub fn error(code: &'static str, reason: impl Into<String>) -> Error {
    Error { code, reason: reason.into() }
}

pub fn unsigned(value: &Value, field: &str) -> Result<u128> {
    value.as_str()
        .filter(|text| {
            !text.is_empty()
                && (text.len() == 1 || !text.starts_with('0'))
                && text.bytes().all(|byte| byte.is_ascii_digit())
        })
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| error("SCHEMA", format!("{field} must be an unsigned decimal string within u128")))
}

pub fn execute(request: Value) -> Result<Value> {
    if request["schemaVersion"] != "0.8" {
        return Err(error("SCHEMA", "schemaVersion must be 0.8"));
    }
    execute_operation(&request, false)
}

/// Execute a semantic request anchored to the 0.9 economy.
pub fn execute_retail(request: Value) -> Result<Value> {
    wire::require_version(&request, "0.9")?;
    execute_operation(&request, true)
}

fn execute_operation(request: &Value, retail: bool) -> Result<Value> {
    let input = &request["input"];
    if retail && request["op"] == "validateRetailObservation" {
        let expected = &input["expectedObservation"];
        let observation = &input["observation"];
        for payload in [expected, observation] {
            wire::require_version(payload, "0.9")?;
        }
        if expected != observation {
            return Err(error("OBSERVATION_MISMATCH", "retail Observation differs from the authoritative projection"));
        }
        return Ok(json!({ "matched": true }));
    }
    let ruleset = &input["ruleset"];
    if retail {
        wire::require_version(ruleset, "0.9")?;
    }
    match request["op"].as_str() {
        Some("validateRulesetSemantics") => {
            let digest = ruleset::validate(ruleset, retail)?;
            Ok(json!({ "rulesetSha256": digest }))
        }
        Some("validateRetailScenario") if retail => {
            let digest = ruleset::validate(ruleset, retail)?;
            ruleset::validate_scenario(input, &digest)?;
            Ok(json!({ "rulesetSha256": digest }))
        }
        Some("validateCalibrationReport" | "authorizeRankedSeason") => {
            let digest = ruleset::validate(ruleset, retail)?;
            let validate_report = if retail { calibration::validate_retail } else { calibration::validate };
            let status = validate_report(&input["report"], ruleset, &digest)?;
            if request["op"] == "validateCalibrationReport" {
                return Ok(json!({ "overallResult": status }));
            }
            if input["committedRulesetSha256"] != digest {
                return Err(error("RULESET_BINDING", "committedRulesetSha256 must equal the computed Ruleset digest"));
            }
            if status != calibration::PASSED {
                return Err(error("RANKED_NOT_AUTHORIZED", format!("computed calibration status is {status}")));
            }
            Ok(json!({ "authorized": true, "overallResult": status }))
        }
        _ => Err(error("UNKNOWN_OPERATION", "op must name a supported semantic validation operation")),
    }
}

pub fn respond(text: &str) -> Value {
    respond_with(text, execute)
}

/// Parse and execute a semantic request anchored to the 0.9 economy.
pub fn respond_retail(text: &str) -> Value {
    respond_with(text, execute_retail)
}

fn respond_with(text: &str, execute: impl FnOnce(Value) -> Result<Value>) -> Value {
    match wire::parse(text).and_then(execute) {
        Ok(output) => json!({ "ok": true, "output": output }),
        Err(Error { code, reason }) => json!({ "ok": false, "error": { "code": code, "reason": reason } }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicate_nested_members() {
        let response = respond(r#"{"schemaVersion":"0.8","input":{"ruleset":{"match":{},"match":{}}}}"#);
        assert_eq!(response["error"]["code"], "SCHEMA");
        assert!(response["error"]["reason"].as_str().unwrap().contains("duplicate JSON key"));
    }

    #[test]
    fn rejects_native_json_numbers() {
        let response = respond(r#"{"schemaVersion":"0.8","input":{"ruleset":{"amount":1}}}"#);
        assert_eq!(response["error"]["code"], "SCHEMA");
        assert!(response["error"]["reason"].as_str().unwrap().contains("integer as a decimal string"));
    }

    #[test]
    fn rejects_multiple_requests() {
        let response = respond(r#"{"schemaVersion":"0.8"} {}"#);
        assert_eq!(response["error"]["code"], "SCHEMA");
        assert!(response["error"]["reason"].as_str().unwrap().contains("trailing characters"));
    }
}
