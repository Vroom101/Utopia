//! Orchestrator issuance and the authorization gate on the public verifier routes.

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::anchor_wire::{self as wire, AckError};
use crate::{EvidenceFiles, codec, market};

/// Implemented next to the admission decoder so the commands and chain checks share the same RPC evidence.
pub(crate) struct AnchorCommands;

struct AnchorFiles {
    one: Vec<u8>,
    two: Vec<u8>,
    ack: Vec<u8>,
}

fn write_new(path: &Path, value: &Value) -> Result<Value, AckError> {
    use std::io::Write;
    let bytes = wire::canonical(value)?;
    let io = |e: std::io::Error| wire::error("ANCHOR_OUTPUT", format!("{}: {e}", path.display()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(io)?;
    file.write_all(&bytes).and_then(|()| file.sync_all()).map_err(io)?;
    Ok(json!({"format": value["format"], "path": path, "sha256": wire::sha(&bytes)}))
}

fn envelope(result: Result<Value, AckError>) -> Value {
    match result {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(AckError(code, reason)) => json!({"ok": false, "error": {"code": code, "reason": reason}}),
    }
}

fn verifier_digest() -> Result<String, AckError> {
    let path = std::env::current_exe().map_err(|e| wire::error("ANCHOR_EXECUTABLE", e.to_string()))?;
    wire::file_sha(&path)
}

pub fn issue_signed_stage1(manifest: &Path, ruleset: &Path, chain: u64, signer: &str, out: &Path) -> Value {
    envelope((|| {
        let read = |path: &Path| {
            use std::io::Read;
            let limit = 1 << 20;
            let mut bytes = Vec::new();
            std::fs::File::open(path).and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
                .map_err(|e| wire::error("ANCHOR_INPUT", format!("{}: {e}", path.display())))?;
            if bytes.len() as u64 > limit {
                return Err(wire::error("ANCHOR_INPUT", format!("{} exceeds the size limit", path.display())));
            }
            Ok(bytes)
        };
        let one = AnchorCommands::stage1(&read(manifest)?, &read(ruleset)?, chain, signer)?;
        write_new(out, &one)
    })())
}

/// The private key is read by cast from an encrypted keystore. Only its path and password-file path cross argv.
#[allow(clippy::too_many_arguments)]
pub fn issue_ack(one: &Path, two: &Path, pin: &str, port: u16, match_exe: &Path, policy: &Path,
    keystore: &Path, password_file: &Path, out: &Path) -> Value {
    envelope((|| {
        let one_bytes = wire::read(one, "ANCHOR_STAGE1_MISSING")?;
        let two_bytes = wire::read(two, "ANCHOR_STAGE2_MISSING")?;
        let one = wire::stage1(&one_bytes, pin)?;
        let two = wire::parse(&two_bytes, wire::STAGE2)?;
        let mut ack = wire::payload(&one, pin, &two_bytes, &json!({
            "agentcapitalMatchSha256": wire::file_sha(match_exe)?,
            "nativePolicySha256": wire::file_sha(policy)?, "verifierSha256": verifier_digest()?,
        }))?;
        AnchorCommands::confirm_stage2(&one, pin, &two, port)?;
        let output = Command::new(wire::cast_path()?).args(["wallet", "sign", &wire::message(&ack)?, "--keystore"])
            .arg(keystore).arg("--password-file").arg(password_file).stdin(Stdio::null()).output()
            .map_err(|e| wire::error("ANCHOR_CAST", e.to_string()))?;
        if !output.status.success() {
            return Err(wire::error("ANCHOR_SIGNING", "cast could not sign using the orchestrator's keystore"));
        }
        ack["signature"] = json!(String::from_utf8_lossy(&output.stdout).trim().to_ascii_lowercase());
        wire::verify(&one_bytes, &two_bytes, &wire::canonical(&ack)?, pin)?;
        AnchorCommands::confirm_stage2(&one, pin, &two, port)?;
        write_new(out, &ack)
    })())
}

fn load(one: &Path, two: &Path, ack: &Path) -> Result<AnchorFiles, AckError> {
    let ack = wire::read(ack, "ANCHOR_ACK_MISSING")?;
    wire::status(&wire::parse(&ack, wire::ACK)?)?;
    Ok(AnchorFiles { one: wire::read(one, "ANCHOR_STAGE1_MISSING")?, two: wire::read(two, "ANCHOR_STAGE2_MISSING")?, ack })
}

pub fn verify_ack(one: &Path, two: &Path, ack: &Path, pin: &str) -> Value {
    envelope((|| {
        let files = load(one, two, ack)?;
        let signed = wire::verify(&files.one, &files.two, &files.ack, pin)?;
        Ok(json!({"ackVerified": true, "signer": signed["ackSigner"], "bindingsChecked": signed,
            "ackSha256": wire::sha(&files.ack)}))
    })())
}

pub fn seal_signed_expectation(one: &Path, two: &Path, ack: &Path, pin: &str, port: u16, bundle: &Path, out: &Path) -> Value {
    envelope((|| {
        let anchor = load(one, two, ack)?;
        wire::verify(&anchor.one, &anchor.two, &anchor.ack, pin)?;
        let files = market::read_contract_bundle(bundle).map_err(|(code, locator)| wire::error(code, locator))?;
        for (path, bytes) in [(wire::STAGE1, &anchor.one), (wire::STAGE2, &anchor.two), (wire::ACK, &anchor.ack)] {
            if files.get(path) != Some(bytes) {
                return Err(wire::error("ANCHOR_BUNDLE_MISMATCH", path));
            }
        }
        let one = wire::stage1(&anchor.one, pin)?;
        let two = wire::parse(&anchor.two, wire::STAGE2)?;
        write_new(out, &AnchorCommands::seal(&one, pin, &two, port, &files)?)
    })())
}

fn check_anchor(files: &EvidenceFiles, capture: &[u8], expectation: &Value, report: &Value, pin: Option<&str>)
    -> Result<Value, AckError>
{
    let index = codec::parse_json(&files["bundle.json"]).map_err(|e| wire::error(e.code, "bundle.json"))?;
    let listed = index["files"].as_array().expect("authenticated index");
    let get = |path: &str, code| listed.iter().any(|row| row["path"] == path).then(|| files.get(path)).flatten()
        .ok_or_else(|| wire::error(code, path));
    let ack = get(wire::ACK, "ANCHOR_ACK_MISSING")?;
    wire::status(&wire::parse(ack, wire::ACK)?)?;
    let one = get(wire::STAGE1, "ANCHOR_STAGE1_MISSING")?;
    let two = get(wire::STAGE2, "ANCHOR_STAGE2_MISSING")?;
    let pin = pin.ok_or_else(|| wire::error("ANCHOR_STAGE1_PIN_REQUIRED", "supply the orchestrator's recorded stage1Sha256"))?;
    let signed = wire::verify(one, two, ack, pin)?;
    wire::compare(&signed, expectation, &["chainId", "genesisHash", "authority", "logicalMatchId", "attempt",
        "attemptId", "bindingDigest", "matchManifestSha256", "rulesetSha256"], "ANCHOR_EXPECTATION_MISMATCH")?;
    let verifier = verifier_digest()?;
    if signed["executables"]["verifierSha256"] != verifier {
        return Err(wire::error("ANCHOR_EXECUTABLE_MISMATCH", "verifier"));
    }
    let manifest = codec::parse_json(get("match/match-manifest.json", "ANCHOR_BUNDLE_MISMATCH")?)
        .map_err(|e| wire::error(e.code, "match/match-manifest.json"))?;
    let seed = signed["scenarioSeedCommitment"].as_str().and_then(|s| s.strip_prefix("0x"));
    if manifest["scenarioSeed"].as_str() != seed || seed.is_none()
        || manifest["seats"].as_array().is_none_or(|seats| seats.is_empty() || seats.iter().any(|seat|
            seat["artifactSha256"] != signed["executables"]["nativePolicySha256"])) {
        return Err(wire::error("ANCHOR_BUNDLE_MISMATCH", "Match scenario seed or Seat artifact"));
    }
    let deployment = codec::parse_json(get("deployment/manifest.json", "ANCHOR_BUNDLE_MISMATCH")?)
        .map_err(|e| wire::error(e.code, "deployment/manifest.json"))?;
    wire::compare(&signed, &deployment, &["attemptId", "bindingDigest", "admissionTransaction"], "ANCHOR_BUNDLE_MISMATCH")?;
    AnchorCommands::check_capture(capture, &signed, report)?;
    Ok(json!({"ackVerified": true, "status": "VERIFIED", "signer": signed["ackSigner"],
        "stage1Sha256": pin, "stage2Sha256": signed["stage2Sha256"], "ackSha256": wire::sha(ack), "bindingsChecked": signed}))
}

pub fn verify_authorized_contract_match(bundle: &EvidenceFiles, capture: &[u8], expectation: &Value, pin: Option<&str>) -> Value {
    let mut report = market::verify_contract_match(bundle, capture, expectation);
    report["captureSha256"] = capture_digest(capture);
    report["anchor"] = json!({"ackVerified": false, "status": "NOT_EVALUATED", "signer": null, "bindingsChecked": {}});
    if report["anchors"]["bundleIndexSha256"].is_null() {
        return report;
    }
    let outcome = if report["anchors"]["bundleAnchor"] != "BUNDLE_INDEX_SHA256" {
        Err(wire::error("ANCHOR_BUNDLE_MISMATCH", "authorization requires the exact bundle index"))
    } else {
        check_anchor(bundle, capture, expectation, &report, pin)
    };
    match outcome {
        Ok(anchor) => report["anchor"] = anchor,
        Err(AckError(code, locator)) => {
            report["overall"] = json!("REJECTED");
            report["anchor"]["status"] = json!(code);
            let failures = report["failedChecks"].as_array_mut().expect("verifier report");
            if pin.is_some() || code != "ANCHOR_ACK_MISSING" || failures.is_empty() {
                failures.push(json!({"code": code, "locator": locator}));
            }
        }
    }
    report["trustedFacts"].as_array_mut().expect("verifier report").extend([
        json!("The orchestrator controls the signing key and supplies the independently recorded stage-1 digest, the expectation and the verifier's own trusted RPC capture."),
        json!("The report's capture SHA-256 commits the exact bytes checked. Wall-clock issuance ordering rests on the orchestrator."),
    ]);
    report
}

fn capture_digest(bytes: &[u8]) -> Value {
    if bytes.is_empty() || bytes.len() > AnchorCommands::MAX_CAPTURE_BYTES {
        Value::Null
    } else {
        json!(wire::sha(bytes))
    }
}

pub fn verify_contract_match(bundle: &EvidenceFiles, capture: &[u8], expectation: &Value) -> Value {
    verify_authorized_contract_match(bundle, capture, expectation, None)
}

pub fn verify_authorized_contract_directory(bundle: &Path, capture: &Path, expectation: &Path, pin: Option<&str>) -> Value {
    let read = |path: &Path, limit: u64| {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
        Ok::<_, std::io::Error>(bytes)
    };
    let Ok(expected) = read(expectation, wire::MAX_BYTES) else {
        return json!({"ok": false, "error": {"code": "EXPECTATION_SCHEMA", "reason": expectation}});
    };
    let Ok(expected) = wire::parse(&expected, "expectation") else {
        return json!({"ok": false, "error": {"code": "EXPECTATION_SCHEMA", "reason": expectation}});
    };
    // The same buffer goes to capture parsing and to the report digest.
    let bytes = read(capture, AnchorCommands::MAX_CAPTURE_BYTES as u64).unwrap_or_default();
    let report = match market::read_contract_bundle(bundle) {
        Ok(files) => verify_authorized_contract_match(&files, &bytes, &expected, pin),
        Err((code, locator)) => {
            let mut report = AnchorCommands::bundle_error(code, locator);
            report["captureSha256"] = capture_digest(&bytes);
            report["anchor"] = json!({"ackVerified": false, "status": "NOT_EVALUATED", "signer": null,
                "bindingsChecked": {}});
            report
        }
    };
    json!({"ok": true, "output": report})
}

pub fn verify_contract_directory(bundle: &Path, capture: &Path, expectation: &Path) -> Value {
    verify_authorized_contract_directory(bundle, capture, expectation, None)
}

pub fn project_authorized_viewer_directory(bundle: &Path, capture: &Path, expectation: &Path, pin: Option<&str>) -> Value {
    let result = verify_authorized_contract_directory(bundle, capture, expectation, pin);
    if result["ok"] != true {
        return result;
    }
    match market::project_report(&result["output"]) {
        Ok(output) => json!({"ok": true, "output": output}),
        Err(code) => json!({"ok": false, "error": {"code": code, "reason": "Report projection failed"}}),
    }
}

pub fn project_viewer_directory(bundle: &Path, capture: &Path, expectation: &Path) -> Value {
    project_authorized_viewer_directory(bundle, capture, expectation, None)
}
