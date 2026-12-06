mod evidence;
#[path = "market/acknowledgement.rs"]
mod anchor_wire;
#[path = "market/trust.rs"]
mod contract_anchor;
mod lifecycle;
mod market;
mod offline;
mod replay;
mod retail_scenario;
mod schedule;
mod trace;

// Derives a calibration status from gates and evidence; the report's `overallResult` is only a claim.
use shared_schema::calibration;

use std::collections::BTreeMap;

use canonical_codec as codec;
use serde_json::{Value, json};

pub type EvidenceFiles = BTreeMap<String, Vec<u8>>;
type Result<T> = std::result::Result<T, &'static str>;

pub use offline::{verify_offline, verify_offline_directory};
pub use market::{CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER, capture_contract_chain, issue_expectation_stage1,
    issue_expectation_stage2, read_contract_bundle, seal_expectation};
pub use market::{GOVERNANCE_EVIDENCE_FORMAT, GOVERNANCE_REPORT_FORMAT, account_result_hash, check_engine_authorization,
    classify_account_outcome, verify_captured_governance_directory, verify_captured_governance_evidence,
    verify_engine_authorization_vectors, verify_governance_directory, verify_governance_evidence};
pub use contract_anchor::{issue_ack, issue_signed_stage1, project_authorized_viewer_directory, project_viewer_directory,
    seal_signed_expectation, verify_ack, verify_authorized_contract_directory, verify_authorized_contract_match,
    verify_contract_directory, verify_contract_match};

/// Whether evidence files hold a `utopia-contract-match/v1` bundle, which only the contract verifier accepts.
pub fn is_contract_bundle(bundle: &EvidenceFiles) -> bool {
    market::is_contract_bundle(bundle)
}

pub fn dispatch(request: &[u8]) -> Value {
    let result: Result<Value> = (|| {
        let request = codec::parse_json(request).map_err(|error| error.code)?;
        if request["op"] == "verifyContractBackedMatch" {
            return contract_request(&request);
        }
        check(matches!(request["schemaVersion"].as_str(), Some("0.8" | "0.9"))
            && matches!(request["op"].as_str(), Some("verifyEvidence" | "verifyOfflineCalibration")), "INVALID_REQUEST")?;
        let input = &request["input"];
        let files = input["bundle"].as_object().ok_or("INVALID_REQUEST")?;
        let bundle = files.iter().map(|(path, bytes)| {
            check(relative_path(path), "INVALID_PATH")?;
            let bytes = bytes.as_str().and_then(decode_base64).ok_or("INVALID_BASE64")?;
            Ok((path.clone(), bytes))
        }).collect::<Result<EvidenceFiles>>()?;
        check(!market::is_contract_bundle(&bundle), market::CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER)?;
        if request["op"] == "verifyOfflineCalibration" {
            // A separate evidence class: only the 0.9 economy, and only against an out-of-band plan anchor.
            check(request["schemaVersion"] == "0.9", "INVALID_REQUEST")?;
            let anchor = input["planSha256"].as_str().ok_or("INVALID_REQUEST")?;
            let inventory_anchor = match &input["inventorySha256"] {
                Value::Null => None,
                other => Some(other.as_str().ok_or("INVALID_REQUEST")?),
            };
            return Ok(verify_offline(&bundle, anchor, inventory_anchor));
        }
        Ok(verify_versioned(&bundle, &input["chain"], request["schemaVersion"] == "0.9"))
    })();
    match result {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(code) => json!({"ok": false, "error": {"code": code, "reason": "Invalid verifier request"}}),
    }
}

/// `verifyContractBackedMatch` (schema 0.9): `{bundle: {path: base64}, capture: base64, expectation: {...}}`.
fn contract_request(request: &Value) -> Result<Value> {
    check(request["schemaVersion"] == "0.9", "INVALID_REQUEST")?;
    let input = &request["input"];
    let files = input["bundle"].as_object().ok_or("INVALID_REQUEST")?;
    let bundle = files.iter().map(|(path, bytes)| {
        check(relative_path(path), "INVALID_PATH")?;
        let bytes = bytes.as_str().and_then(decode_base64).ok_or("INVALID_BASE64")?;
        Ok((path.clone(), bytes))
    }).collect::<Result<EvidenceFiles>>()?;
    let capture = input["capture"].as_str().and_then(decode_base64).ok_or("INVALID_BASE64")?;
    Ok(verify_authorized_contract_match(&bundle, &capture, &input["expectation"], input["stage1Sha256"].as_str()))
}

pub fn verify_evidence(bundle: &EvidenceFiles, chain: &Value) -> Value {
    verify_versioned(bundle, chain, false)
}

fn verify_versioned(bundle: &EvidenceFiles, chain: &Value, retail_requested: bool) -> Value {
    let retail = retail_requested || ["season-manifest.json", "ruleset.json"].into_iter().any(|path| {
        bundle.get(path).and_then(|bytes| codec::parse_json(bytes).ok())
            .is_some_and(|document| document["schemaVersion"] == "0.9")
    });
    let mut evidence = evidence::Verification::new(bundle, retail);
    let result = evidence.verify(chain);
    let commitment = match result {
        Err("WRONG_COMMITMENT" | "WRONG_EVENT_HASH" | "EVIDENCE_FILE_HASH") => "COMMITMENT_FAILED",
        _ if evidence.anchored => "COMMITMENT_VERIFIED",
        _ => "COMMITMENT_UNVERIFIED",
    };
    let incomplete = !evidence.complete || matches!(result, Err("MISSING_MATCH" | "MISSING_TURN" |
        "MISSING_REQUIRED_PHASE" | "MISSING_EVIDENCE_FILE" | "MISSING_BUILD_PROVENANCE" |
        "MISSING_TRACE_HEADER" | "MISSING_TRACE_END"));
    let mut report = json!({
        "schemaVersion": if retail { "0.9" } else { "0.8" },
        "mode": if chain["season"]["mode"] == "0" { "RANKED" } else { "EXHIBITION" },
        "ruleset": evidence.calibration,
        "evidence": if incomplete { "INCOMPLETE" } else { "COMPLETE" },
        "commitment": commitment,
        "transitions": if result.is_ok() { "TRACE_VERIFIED" } else { "VERIFICATION_FAILED" },
        "execution": "EXECUTION_NOT_VERIFIED",
        "validity": if evidence.invalidated {
            "INVALIDATED_ON_CHAIN"
        } else { "NOT_INVALIDATED" },
        "failedChecks": result.err().into_iter().collect::<Vec<_>>(),
        "externalReferences": evidence.references,
        "trustedFacts": [
            "Runtime timeouts and crashes, infrastructure failure classification and attribution of Actions to Artifacts",
            "Best-effort isolation and absence of secure compute metering or execution replay",
            "Evidence availability and organizer approval and publication authority",
            "Chain finality, target block hash integrity and proposer influence",
            "Shared specification errors may affect both implementations"
        ]
    });
    if market::is_contract_bundle(bundle) {
        report["transitions"] = json!("VERIFICATION_FAILED");
        report["failedChecks"] = json!([market::CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER]);
    }
    if retail {
        report["trustedFacts"].as_array_mut().expect("constructed report").push(
            json!("Offline replay cannot detect substitution of a recorded Agent action followed by consistent transitions and commitments."));
    }
    report
}

fn check(condition: bool, code: &'static str) -> Result<()> {
    if condition { Ok(()) } else { Err(code) }
}

fn rows(value: &Value) -> Result<&[Value]> {
    value.as_array().map(Vec::as_slice).ok_or("SCHEMA")
}

fn string(value: &Value) -> Result<&str> {
    value.as_str().ok_or("SCHEMA")
}

fn number<T: std::str::FromStr>(value: &Value) -> Result<T> {
    codec::parse_unsigned(string(value)?).map_err(|error| error.code)
}

fn n(value: &Value) -> Result<u128> {
    number(value)
}

fn decimal(value: impl ToString) -> Value {
    Value::String(value.to_string())
}

fn digest(value: &Value, domain: &str, schema: &str) -> Result<[u8; 32]> {
    codec::sha256_json(domain, schema, &serde_json::to_vec(value).map_err(|_| "SCHEMA")?)
        .map_err(|error| error.code)
}

fn retail_digest(value: &Value, domain: &str, schema: &str) -> Result<[u8; 32]> {
    codec::sha256_json::retail(domain, schema, &serde_json::to_vec(value).map_err(|_| "SCHEMA")?, "0.9")
        .map_err(|error| error.code)
}

fn retail_document(schema: &str, bytes: &[u8]) -> Result<Value> {
    codec::validate_json::retail_anchored(schema, bytes, "0.9").map_err(|error| error.code)
}

fn relative_path(path: &str) -> bool {
    !path.contains(['\\', ':', '\0']) &&
        path.split('/').all(|segment| !matches!(segment, "" | "." | ".."))
}

fn decode_base64(encoded: &str) -> Option<Vec<u8>> {
    let mut groups = encoded.as_bytes().chunks_exact(4);
    if !groups.remainder().is_empty() {
        return None;
    }
    let mut output = Vec::with_capacity(encoded.len() / 4 * 3);
    while let Some(group) = groups.next() {
        fn digit(byte: u8) -> Option<u8> {
            Some(match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            })
        }
        let a = digit(group[0])?;
        let b = digit(group[1])?;
        output.push(a << 2 | b >> 4);
        if group[2..] == *b"==" && b & 15 == 0 && groups.len() == 0 { break; }
        let c = digit(group[2])?;
        output.push(b << 4 | c >> 2);
        if group[3] == b'=' && c & 3 == 0 && groups.len() == 0 { break; }
        output.push(c << 6 | digit(group[3])?);
    }
    Some(output)
}

fn file<'a>(bundle: &'a EvidenceFiles, path: &str) -> Result<&'a [u8]> {
    bundle.get(path).map(Vec::as_slice).ok_or("MISSING_EVIDENCE_FILE")
}

fn document(bundle: &EvidenceFiles, path: &str, schema: &str) -> Result<Value> {
    codec::validate_json(schema, file(bundle, path)?).map_err(|error| error.code)
}

fn parsed<T: std::str::FromStr>(value: &Value) -> Result<T> {
    string(value)?.parse().map_err(|_| "SCHEMA")
}
#[cfg(test)]
#[path = "../../../tests/verifier/retail_scenario.rs"]
mod retail_scenario_tests;
