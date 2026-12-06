//! Public routes of the contract-backed verifier: legacy refusal, fail-closed reports and the CLI flags.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use verifier::EvidenceFiles;

const REQUIRED: [&str; 13] = [
    "match/match-manifest.json", "match/ruleset.json", "match/trace.jsonl", "match/agent-inputs.json",
    "match/observations.json", "match/byte-counters.json", "deployment/manifest.json", "deployment/authorization.json",
    "schedule.json", "settlement/operations.json", "settlement/turns.json", "settlement/completion.json",
    "settlement/journal.jsonl",
];

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(canonical_codec::sha256_raw(bytes))
}

/// A structurally valid, anchored bundle whose evidence files are placeholders (A cannot pass on them).
fn placeholder_bundle() -> (EvidenceFiles, String) {
    let mut files = EvidenceFiles::new();
    for path in REQUIRED {
        files.insert(path.to_owned(), b"{\"operations\":[]}".to_vec());
    }
    let rows: Vec<Value> = files.iter().map(|(path, bytes)| json!({"path": path, "sha256": sha256_hex(bytes),
        "bytes": bytes.len().to_string()})).collect();
    let index = serde_json::to_vec(&json!({"format": "utopia-contract-match/v1", "mode": "CONTRACT_BACKED_LOCAL",
        "profile": "TRUSTED_LOCAL_RPC", "chainId": "31337", "files": rows,
        "labels": {"execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED", "ranked": "RANKED_NOT_AUTHORIZED"}}))
        .unwrap();
    let anchor = sha256_hex(&index);
    files.insert("bundle.json".to_owned(), index);
    (files, anchor)
}

fn expectation(bundle_sha256: &str) -> Value {
    let word = format!("0x{}", "11".repeat(32));
    json!({"format": "utopia-contract-expectation/v1", "mode": "CONTRACT_BACKED_LOCAL", "profile": "TRUSTED_LOCAL_RPC",
        "chainId": "31337", "genesisHash": word, "authority": format!("0x{}", "22".repeat(20)), "logicalMatchId": word,
        "attempt": "0", "attemptId": word, "bindingDigest": word, "rulesetSha256": "33".repeat(32),
        "matchManifestSha256": "44".repeat(32), "bundleSha256": bundle_sha256})
}

fn codes(report: &Value) -> Vec<String> {
    report["failedChecks"].as_array().unwrap().iter().map(|row| row["code"].as_str().unwrap().to_owned()).collect()
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn encoded(files: &EvidenceFiles) -> Value {
    Value::Object(files.iter().map(|(path, bytes)| (path.clone(), json!(base64(bytes)))).collect())
}

fn assert_never_verified(report: &Value) {
    assert_eq!(report["format"], "utopia-contract-verification-report/v1");
    assert_eq!(report["overall"], "REJECTED");
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    assert_eq!(report["calibration"], "UNCALIBRATED");
    assert_eq!(report["ranked"], "RANKED_NOT_AUTHORIZED");
    let facts = report["trustedFacts"].as_array().unwrap();
    assert!(facts.iter().any(|fact| fact.as_str().unwrap().starts_with("Chain data obtained from a trusted local RPC")));
}

#[test]
fn legacy_routes_refuse_contract_bundles() {
    let (files, _) = placeholder_bundle();
    for op in ["verifyEvidence", "verifyOfflineCalibration"] {
        let request = json!({"schemaVersion": "0.9", "op": op, "input": {"bundle": encoded(&files), "chain": {},
            "planSha256": "00".repeat(32)}});
        let response = verifier::dispatch(request.to_string().as_bytes());
        assert_eq!(response["ok"], false, "{op}");
        assert_eq!(response["error"]["code"], "CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER", "{op}");
    }
    let report = verifier::verify_evidence(&files, &json!({}));
    assert_eq!(report["transitions"], "VERIFICATION_FAILED");
    assert_eq!(report["failedChecks"], json!(["CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER"]));
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    // A legacy bundle is not affected by the guard.
    let mut legacy = EvidenceFiles::new();
    legacy.insert("season-manifest.json".to_owned(), b"{}".to_vec());
    assert!(!verifier::is_contract_bundle(&legacy));
    assert_ne!(verifier::verify_evidence(&legacy, &json!({}))["failedChecks"],
        json!(["CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER"]));
}

#[test]
fn contract_route_fails_closed_on_profile_index_and_capture() {
    let (files, anchor) = placeholder_bundle();
    // Unknown profile in the expectation.
    let mut wrong = expectation(&anchor);
    wrong["profile"] = json!("FULL_NODE");
    let report = verifier::verify_contract_match(&files, b"", &wrong);
    assert_never_verified(&report);
    assert_eq!(codes(&report), ["UNSUPPORTED_PROFILE"]);
    // Unknown expectation key.
    let mut extra = expectation(&anchor);
    extra["note"] = json!("x");
    assert_eq!(codes(&verifier::verify_contract_match(&files, b"", &extra)), ["EXPECTATION_SCHEMA"]);
    // Stripped bundle.json on the contract route.
    let mut stripped = files.clone();
    stripped.remove("bundle.json");
    let report = verifier::verify_contract_match(&stripped, b"", &expectation(&anchor));
    assert_never_verified(&report);
    assert_eq!(codes(&report), ["MISSING_BUNDLE_INDEX"]);
    // Bundle not anchored by the expectation.
    let report = verifier::verify_contract_match(&files, b"", &expectation(&"55".repeat(32)));
    assert_eq!(codes(&report), ["BUNDLE_ANCHOR_MISMATCH"]);
    // Anchored bundle, missing capture: C fails with INCOMPLETE_CHAIN_WINDOW, A fails on the placeholders, B is
    // not evaluated.
    let report = verifier::verify_contract_match(&files, b"", &expectation(&anchor));
    assert_never_verified(&report);
    assert_eq!(report["results"]["B_contractReconciliation"], "NOT_EVALUATED");
    assert_eq!(report["results"]["A_nativeReplay"], "FAIL");
    assert_eq!(report["results"]["C_chainEvidence"], "FAIL");
    assert!(codes(&report).contains(&"INCOMPLETE_CHAIN_WINDOW".to_owned()));
    // A capture of another format is an unsupported profile, not evidence.
    let capture = json!({"format": "utopia-chain-capture/v2", "profile": "TRUSTED_LOCAL_RPC"}).to_string();
    let report = verifier::verify_contract_match(&files, capture.as_bytes(), &expectation(&anchor));
    assert!(codes(&report).contains(&"UNSUPPORTED_PROFILE".to_owned()));
    // Duplicate keys in the capture are rejected.
    let duplicate = br#"{"format":"utopia-chain-capture/v1","format":"utopia-chain-capture/v1"}"#;
    let report = verifier::verify_contract_match(&files, duplicate, &expectation(&anchor));
    assert!(codes(&report).contains(&"DUPLICATE_KEY".to_owned()));
}

#[test]
fn stdin_dispatch_has_the_contract_op_in_schema_0_9_only() {
    let (files, anchor) = placeholder_bundle();
    let request = |version: &str| json!({"schemaVersion": version, "op": "verifyContractBackedMatch",
        "input": {"bundle": encoded(&files), "capture": "", "expectation": expectation(&anchor)}}).to_string();
    let response = verifier::dispatch(request("0.9").as_bytes());
    assert_eq!(response["ok"], true);
    assert_never_verified(&response["output"]);
    let response = verifier::dispatch(request("0.8").as_bytes());
    assert_eq!(response["error"]["code"], "INVALID_REQUEST");
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("market-routes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_bundle(dir: &Path, files: &EvidenceFiles) {
    for (path, bytes) in files {
        let target = dir.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, bytes).unwrap();
    }
}

fn cli(args: &[&Path]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_verifier")).args(args).output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn cli_flags_capture_verify_and_legacy_refusal() {
    let dir = scratch("cli");
    let (files, anchor) = placeholder_bundle();
    let bundle = dir.join("contract-match-v1");
    write_bundle(&bundle, &files);
    let expectation_path = dir.join("expectation.json");
    std::fs::write(&expectation_path, expectation(&anchor).to_string()).unwrap();
    // Legacy directory route refuses the contract bundle.
    let response = cli(&[Path::new("--verify-offline-directory"), &bundle, Path::new(&"00".repeat(32)),
        Path::new(&"00".repeat(32))]);
    assert_eq!(response["error"]["code"], "CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER");
    // Verify with a missing capture file: a report, never verified.
    let response = cli(&[Path::new("--verify-contract-match"), &bundle, &dir.join("absent.json"), &expectation_path]);
    assert_eq!(response["ok"], true);
    assert_never_verified(&response["output"]);
    // Stripped bundle.json on the directory route.
    std::fs::remove_file(bundle.join("bundle.json")).unwrap();
    let response = cli(&[Path::new("--verify-contract-match"), &bundle, &dir.join("absent.json"), &expectation_path]);
    assert_eq!(codes(&response["output"]), ["MISSING_BUNDLE_INDEX"]);
    write_bundle(&bundle, &files);
    // Capture against a loopback port with no node: an error, and no output file is written.
    let out = dir.join("chain-capture.v1.json");
    let response = cli(&[Path::new("--capture-contract-chain"), Path::new("1"), &bundle, &expectation_path, &out]);
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "CAPTURE_FAILED");
    assert!(!out.exists());
    let response = cli(&[Path::new("--capture-contract-chain"), Path::new("not-a-port"), &bundle, &expectation_path, &out]);
    assert_eq!(response["error"]["code"], "INVALID_REQUEST");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--project-viewer-report` verifies the real smoke1 bundle against its live-chain capture itself and projects the
/// result into the frozen retail verification report. smoke1 is non-qualifying (legacy START order).
#[test]
fn cli_projects_the_real_smoke1_report_into_the_frozen_viewer_format() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/market/smoke1");
    let response = cli(&[Path::new("--project-viewer-report"), &root.join("contract-match-v1"),
        &root.join("chain-capture.v1.json"), &root.join("expectation.json")]);
    assert_eq!(response["ok"], true, "{response}");
    let report = &response["output"];
    assert_eq!(report["schemaVersion"], "0.9");
    assert_eq!(report["transitions"], "VERIFICATION_FAILED");
    assert_eq!(report["failedChecks"], json!(["START_GATE_VIOLATION"]));
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    assert_eq!(report["ruleset"], "NOT_CALIBRATED");
    assert_eq!(report["mode"], "EXHIBITION");
    assert!(report["trustedFacts"][0].as_str().unwrap().contains("A_nativeReplay PASS, B_contractReconciliation FAIL, \
C_chainEvidence PASS, overall REJECTED"));
}
