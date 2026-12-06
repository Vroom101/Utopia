//! Offline publication of caller-supplied independent verifier artifacts. The trusted release path
//! supplies their provenance. The report binds the completed capture and the signed acknowledgement.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use canonical_codec as codec;
use market_settlement::chain::abi::AttemptAdmitted;
use market_settlement::core::{DeploymentIdentity, Word};
use market_settlement::manifest::{address, deployment, word};
use serde_json::{json, Value};

use crate::{anchor_wire as wire, bundle, canon, fixture, sha256_hex, Error, Result};

const PROFILE: &str = "TRUSTED_LOCAL_RPC";
const MODE: &str = "CONTRACT_BACKED_LOCAL";
const REPORT_FORMAT: &str = "utopia-contract-verification-report/v1";
const VERIFIED: &str = "CONTRACT_BACKED_VERIFIED";
const INDEX: &str = "bundle.json";
const REPLAY: &str = "replay/replay-viewer-input.json";
const REFERENCE: &str = "replay/contract-evidence-ref.json";
const PUBLICATION: &str = "publication-manifest.json";
const CALIBRATION: &str = match_runner::CALIBRATION_REPORT_PATH;

fn require(condition: bool, code: &'static str, reason: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::new(code, reason))
    }
}

fn hex_word(bytes: &[u8]) -> String {
    format!("0x{}", hex::encode(bytes))
}

fn labels() -> Value {
    json!({"execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED", "ranked": "RANKED_NOT_AUTHORIZED"})
}

fn row(path: &str, bytes: &[u8]) -> Value {
    json!({"path": path, "sha256": sha256_hex(bytes), "bytes": bytes.len().to_string()})
}

// Read only portable bundle paths. Reject links and Windows reparse points at every component.
fn read_bundle_file(root: &Path, path: &str) -> Result<Vec<u8>> {
    let err = |reason: &str| Error::new("ALTERED_BUNDLE", format!("{path}: {reason}"));
    let mut target = root.to_owned();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if part.starts_with('.') || part.ends_with('.') || part.is_empty()
            || !part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
        {
            return Err(err("unsafe indexed path"));
        }
        target.push(part);
        let metadata = fs::symlink_metadata(&target).map_err(|error| err(&error.to_string()))?;
        #[cfg(windows)]
        let is_reparse = std::os::windows::fs::MetadataExt::file_attributes(&metadata) & 0x400 != 0;
        #[cfg(not(windows))]
        let is_reparse = false;
        if is_reparse || if parts.peek().is_some() { !metadata.is_dir() } else { !metadata.is_file() } {
            return Err(err("expected ordinary files and directories"));
        }
    }
    fs::read(target).map_err(|error| err(&error.to_string()))
}

fn read_indexed(root: &Path, index: &Value, index_bytes: Vec<u8>) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::from([(INDEX.to_owned(), index_bytes)]);
    let rows = index["files"].as_array().ok_or_else(|| Error::new("ALTERED_BUNDLE", "missing bundle file index"))?;
    for entry in rows {
        let path = entry["path"].as_str().ok_or_else(|| Error::new("ALTERED_BUNDLE", "invalid indexed path"))?;
        require(!files.contains_key(path), "ALTERED_BUNDLE", path)?;
        let bytes = read_bundle_file(root, path)?;
        require(*entry == row(path, &bytes), "ALTERED_BUNDLE", path)?;
        files.insert(path.to_owned(), bytes);
    }
    Ok(files)
}

fn external_artifact(root: &Path, path: &Path, missing_code: &'static str) -> Result<Vec<u8>> {
    let resolved = path.canonicalize().map_err(|error| Error::new(missing_code, format!("{}: {error}", path.display())))?;
    require(!resolved.starts_with(root), "PRODUCER_ARTIFACT", "supply the verifier artifacts and expectation separately from the producer bundle")?;
    Ok(fs::read(resolved)?)
}

fn verifier_output(bytes: &[u8]) -> Result<Value> {
    let mut value = codec::parse_json(bytes)?;
    if let Some(ok) = value.get("ok") {
        require(*ok == true, "VERIFIER_ERROR", "the independent verifier command returned an error")?;
        return Ok(value["output"].take());
    }
    Ok(value)
}

fn check_report(report: &Value) -> Result<()> {
    require(report["format"] == REPORT_FORMAT, "NOT_INDEPENDENT_REPORT", "expected the independent contract verification report")?;
    require(report["profile"] == PROFILE, "UNSUPPORTED_PROFILE", "contract verification report")?;
    let expected_labels = labels();
    for key in ["execution", "calibration", "ranked"] {
        require(report[key] == expected_labels[key], "REPORT_LABELS", key)?;
    }
    let verified = report["overall"] == VERIFIED
        && report["failedChecks"].as_array().is_some_and(Vec::is_empty)
        && ["A_nativeReplay", "B_contractReconciliation", "C_chainEvidence"].iter().all(|key| report["results"][*key] == "PASS");
    require(verified, "REPORT_NOT_VERIFIED", "expected CONTRACT_BACKED_VERIFIED, all three results PASS, and no failed checks")
}

fn equal_anchor(expected: &Value, report: &Value, field: &str, actual: impl Into<Value>, code: &'static str) -> Result<()> {
    let actual = actual.into();
    require(expected[field] == actual && report[field] == actual, code, field)
}

fn check_identities(
    files: &BTreeMap<String, Vec<u8>>,
    document: &impl Fn(&str) -> Result<Value>,
    expected: &Value,
    anchors: &Value,
    chain_id: u64,
) -> Result<DeploymentIdentity> {
    let bytes = files.get("match/match-manifest.json").ok_or_else(|| Error::new("ALTERED_BUNDLE", "missing Match manifest"))?;
    let manifest = codec::validate_json::retail_anchored("match-manifest", bytes, "0.9")?;
    let ids = fixture::identities(&manifest, chain_id)?;
    equal_anchor(expected, anchors, "logicalMatchId", hex_word(&ids.logical_match_id), "WRONG_MATCH")?;
    equal_anchor(expected, anchors, "attempt", ids.attempt.to_string(), "WRONG_ATTEMPT")?;
    equal_anchor(expected, anchors, "attemptId", hex_word(&ids.attempt_id), "WRONG_ATTEMPT")?;
    let dep = document("deployment/manifest.json")?;
    let id = deployment(&dep).map_err(|error| Error::new("WRONG_DEPLOYMENT", error))?;
    require(id.logical_match_id == ids.logical_match_id, "WRONG_MATCH", "deployment binding")?;
    require(id.attempt_id == ids.attempt_id && id.attempt == ids.attempt && dep["attemptId"] == hex_word(&ids.attempt_id),
        "WRONG_ATTEMPT", "deployment binding")?;
    require(id.chain_id == chain_id, "WRONG_CHAIN", "deployment binding")?;
    equal_anchor(expected, anchors, "authority", hex_word(&id.authority), "WRONG_DEPLOYMENT")?;
    let binding_digest = hex_word(&id.deployment_record_digest());
    equal_anchor(expected, anchors, "bindingDigest", binding_digest.as_str(), "WRONG_DEPLOYMENT")?;
    require(dep["bindingDigest"] == binding_digest && id.match_domain == ids.match_domain
        && id.scenario_id == ids.scenario_id, "WRONG_DEPLOYMENT", "deployment binding digest, scenario or Match domain")?;
    let rules = files.get("match/ruleset.json").ok_or_else(|| Error::new("ALTERED_BUNDLE", "missing Ruleset"))?;
    let ruleset_hash = codec::sha256_json::retail("RULESET", "ruleset", rules, "0.9")?;
    require(ruleset_hash == ids.ruleset_sha256 && ruleset_hash == id.ruleset_sha256, "WRONG_RULESET", "Match manifest or deployment binding")?;
    equal_anchor(expected, anchors, "rulesetSha256", hex::encode(ruleset_hash), "WRONG_RULESET")?;
    let manifest_hash = codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest", bytes, "0.9")?;
    equal_anchor(expected, anchors, "matchManifestSha256", hex::encode(manifest_hash), "WRONG_MANIFEST")?;
    Ok(id)
}

fn check_capture(capture: &Value, anchors: &Value, dep: &Value, completion: &Value, id: &DeploymentIdentity) -> Result<()> {
    let blocks = capture["blocks"].as_array().ok_or_else(|| Error::new("CAPTURE_MISMATCH", "missing capture blocks"))?;
    let genesis = blocks.first().ok_or_else(|| Error::new("CAPTURE_MISMATCH", "empty capture blocks"))?;
    require(genesis["number"] == "0" && genesis["hash"] == capture["genesisHash"], "WRONG_GENESIS", "capture block zero")?;
    let authority = hex_word(&id.authority);
    let event = |name: &str, tx: &Value, block: &Value, topic: &str| -> Result<&Value> {
        let mismatch = || Error::new("CAPTURE_MISMATCH", name);
        let tx = tx.as_str().ok_or_else(mismatch)?;
        let receipt = &capture["receipts"][tx];
        require(receipt["status"] == "1" && receipt["blockNumber"] == *block, "CAPTURE_MISMATCH", name)?;
        require(blocks.iter().any(|row| row["number"] == *block && row["txs"].as_array().is_some_and(|txs|
            txs.iter().any(|entry| entry["hash"] == tx && entry["to"] == authority))), "CAPTURE_MISMATCH", name)?;
        let mut logs = receipt["logs"].as_array().ok_or_else(mismatch)?.iter()
            .filter(|log| log["address"] == authority && log["topics"][0] == topic);
        let log = logs.next().ok_or_else(mismatch)?;
        require(logs.next().is_none(), "CAPTURE_MISMATCH", name)?;
        Ok(log)
    };

    require(anchors["admissionTx"] == dep["admissionTransaction"], "WRONG_DEPLOYMENT", "admission transaction")?;
    let admission_topic = hex_word(&agent_capital_identity::keccak256(AttemptAdmitted::SIGNATURE.as_bytes()));
    let log = event("AttemptAdmitted", &anchors["admissionTx"], &anchors["admissionBlock"], &admission_topic)?;
    let topics = log["topics"].as_array().into_iter().flatten().map(|topic| word(topic, "admission topic"))
        .collect::<std::result::Result<Vec<Word>, _>>().map_err(|reason| Error::new("CAPTURE_MISMATCH", reason))?;
    let data = log["data"].as_str().and_then(|data| data.strip_prefix("0x")).and_then(|data| hex::decode(data).ok())
        .ok_or_else(|| Error::new("CAPTURE_MISMATCH", "invalid admission data"))?;
    let admitted = AttemptAdmitted::decode(&topics, &data).map_err(|error| Error::new("CAPTURE_MISMATCH", format!("AttemptAdmitted: {error:?}")))?;
    require(admitted.binding.logical_match_id == id.logical_match_id, "WRONG_MATCH", "captured admission")?;
    require(admitted.binding.attempt_id == id.attempt_id && admitted.binding.attempt == id.attempt, "WRONG_ATTEMPT", "captured admission")?;
    require(admitted.binding.chain_id == id.chain_id, "WRONG_CHAIN", "captured admission")?;
    require(admitted.binding.ruleset_sha256 == id.ruleset_sha256, "WRONG_RULESET", "captured admission")?;
    require(admitted.digest == id.deployment_record_digest() && &admitted.binding == id.binding()
        && address(&log["address"], "admission authority").ok() == Some(id.authority), "WRONG_DEPLOYMENT", "captured admission")?;

    require(completion["completeTxHash"] == anchors["completionTx"] && completion["blockNumber"] == anchors["completionBlock"]
        && completion["journalDigest"] == anchors["journalDigest"], "CAPTURE_MISMATCH", "completion anchors")?;
    let complete_topic = hex_word(&agent_capital_identity::keccak256(b"AttemptCompleted(bytes32,bytes32)"));
    let log = event("AttemptCompleted", &anchors["completionTx"], &anchors["completionBlock"], &complete_topic)?;
    require(log["topics"] == json!([complete_topic, hex_word(&id.attempt_id)]) && log["data"] == anchors["journalDigest"]
        && blocks.iter().any(|row| row["number"] == anchors["completionBlock"]
            && row["hash"] == completion["attemptCompletedLog"]["blockHash"]), "CAPTURE_MISMATCH", "captured completion")
}

fn check_projection(report: &Value, viewer: &Value) -> Result<()> {
    let anchors = &report["anchors"];
    let mut facts = vec![
        json!(format!("Projection of {REPORT_FORMAT} (profile {PROFILE}): A_nativeReplay PASS, B_contractReconciliation PASS, C_chainEvidence PASS, overall {VERIFIED}")),
        json!(format!("Contract anchors: attemptId {}, bindingDigest {}, bundleSha256 {} (BUNDLE_INDEX_SHA256)",
            anchors["attemptId"].as_str().unwrap_or_default(), anchors["bindingDigest"].as_str().unwrap_or_default(),
            anchors["bundleSha256"].as_str().unwrap_or_default())),
        json!("Calibration UNCALIBRATED and ranking RANKED_NOT_AUTHORIZED: Exhibition only"),
    ];
    facts.extend(report["trustedFacts"].as_array().ok_or_else(|| Error::new("VIEWER_REPORT_MISMATCH", "report is missing trusted facts"))?.iter().cloned());
    // Compare the v1 projection's binding and status, then use the supplied projection verbatim as a JSON value.
    require(*viewer == json!({
        "schemaVersion": "0.9", "ruleset": "NOT_CALIBRATED", "mode": "EXHIBITION", "evidence": "COMPLETE",
        "commitment": "COMMITMENT_VERIFIED", "transitions": "TRACE_VERIFIED", "execution": "EXECUTION_NOT_VERIFIED",
        "validity": "NOT_INVALIDATED", "failedChecks": [], "trustedFacts": facts,
    }), "VIEWER_REPORT_MISMATCH", "projection does not match the independent report")
}

fn check_destination(out: &Path, bundle: &Path) -> Result<()> {
    let name = out.file_name().ok_or_else(|| Error::new("PUBLICATION_OUTPUT", "expected a new publication directory"))?;
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).canonicalize()?;
    require(!parent.join(name).starts_with(bundle), "PUBLICATION_OUTPUT", "publication directory is inside the sealed bundle")?;
    match fs::symlink_metadata(out) {
        Ok(_) => Err(Error::new("PUBLICATION_EXISTS", out.display().to_string())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn write_new(root: &Path, path: &str, bytes: &[u8]) -> Result<()> {
    let target = root.join(path);
    fs::create_dir_all(target.parent().expect("publication file parent"))?;
    OpenOptions::new().write(true).create_new(true).open(target)?.write_all(bytes)?;
    Ok(())
}

pub fn export(bundle_dir: &Path, report_path: &Path, viewer_path: &Path, capture_path: &Path, expectation_path: &Path,
    stage1_sha256: &str, out: &Path)
    -> Result<Value>
{
    let root = bundle_dir.canonicalize()?;
    check_destination(out, &root)?;
    let report_bytes = external_artifact(&root, report_path, "MISSING_REPORT")?;
    let report = verifier_output(&report_bytes)?;
    let index_bytes = read_bundle_file(&root, INDEX)?;
    let index_sha = sha256_hex(&index_bytes);
    let index = codec::parse_json(&index_bytes)?;
    require(index["format"] == bundle::FORMAT && index["mode"] == MODE && index["profile"] == PROFILE
        && index["labels"] == labels(), "UNSUPPORTED_PROFILE", INDEX)?;
    let files = read_indexed(&root, &index, index_bytes)?;
    let document = |path: &str| -> Result<Value> {
        let bytes = files.get(path).ok_or_else(|| Error::new("ALTERED_BUNDLE", format!("missing {path}")))?;
        Ok(codec::parse_json(bytes)?)
    };
    let ack = files.get(wire::ACK).ok_or_else(|| Error::new("NON_QUALIFYING_BUNDLE", "missing signed anchor acknowledgement"))?;
    wire::status(&wire::parse(ack, wire::ACK)?)?;
    check_report(&report)?;
    let expectation_bytes = external_artifact(&root, expectation_path, "MISSING_EXPECTATION")?;
    let expected = codec::parse_json(&expectation_bytes)?;
    require(expected["format"] == "utopia-contract-expectation/v1" && expected["mode"] == MODE && expected["profile"] == PROFILE,
        "UNSUPPORTED_PROFILE", "expectation")?;
    let anchors = &report["anchors"];
    equal_anchor(&expected, anchors, "bundleSha256", index_sha.as_str(), "ALTERED_BUNDLE")?;
    require(anchors["bundleIndexSha256"] == index_sha && anchors["bundleAnchor"] == "BUNDLE_INDEX_SHA256",
        "ALTERED_BUNDLE", "report must bind the exact bundle index")?;
    let core_rows: Vec<_> = files.iter().filter(|(path, _)| path.as_str() != INDEX && !path.starts_with("replay/"))
        .map(|(path, bytes)| row(path, bytes)).collect();
    let core_sha = sha256_hex(&canon(&json!({"files": core_rows}))?);
    require(anchors["bundleCoreSha256"] == core_sha, "ALTERED_BUNDLE", "report bundle core digest")?;

    let capture_bytes = external_artifact(&root, capture_path, "MISSING_CAPTURE")?;
    let capture_sha = sha256_hex(&capture_bytes);
    require(report["captureSha256"] == capture_sha, "CAPTURE_DIGEST_MISMATCH", "verification report capture SHA-256")?;
    let capture = codec::parse_json(&capture_bytes)?;
    require(capture["format"] == "utopia-chain-capture/v1" && capture["profile"] == PROFILE, "UNSUPPORTED_PROFILE", "capture")?;
    let chain_id = index["chainId"].as_str().and_then(|value| codec::parse_unsigned::<u64>(value).ok())
        .ok_or_else(|| Error::new("WRONG_CHAIN", "bundle chain id"))?;
    equal_anchor(&expected, anchors, "chainId", chain_id.to_string(), "WRONG_CHAIN")?;
    require(capture["chainId"] == index["chainId"], "WRONG_CHAIN", "capture chain id")?;
    require(word(&capture["genesisHash"], "genesisHash").is_ok() && capture["genesisHash"] == expected["genesisHash"]
        && capture["genesisHash"] == anchors["genesisHash"], "WRONG_GENESIS", "capture, expectation and report genesis hashes")?;
    let id = check_identities(&files, &document, &expected, anchors, chain_id)?;
    check_capture(&capture, anchors, &document("deployment/manifest.json")?, &document("settlement/completion.json")?, &id)?;
    let indexed = |path: &str| files.get(path).ok_or_else(|| Error::new("NON_QUALIFYING_BUNDLE", path));
    let signed = wire::verify(indexed(wire::STAGE1)?, indexed(wire::STAGE2)?, ack, stage1_sha256)?;
    wire::compare(&signed, &expected, &["chainId", "genesisHash", "authority", "logicalMatchId", "attempt", "attemptId",
        "bindingDigest", "rulesetSha256", "matchManifestSha256"], "ANCHOR_EXPECTATION_MISMATCH")?;
    let auth = &report["anchor"];
    require(auth["ackVerified"] == true && auth["status"] == "VERIFIED" && auth["signer"] == signed["ackSigner"]
        && auth["stage1Sha256"] == stage1_sha256 && auth["stage2Sha256"] == signed["stage2Sha256"]
        && auth["ackSha256"] == sha256_hex(ack) && auth["bindingsChecked"] == signed,
        "REPORT_ANCHOR_MISMATCH", "report acknowledgement bindings")?;
    require(signed["admissionBlock"] == anchors["admissionBlock"] && signed["admissionTransaction"] == anchors["admissionTx"]
        && capture["blocks"].as_array().is_some_and(|blocks| blocks.iter().any(|block|
            block["number"] == signed["admissionBlock"] && block["hash"] == signed["admissionBlockHash"])),
        "ANCHOR_CAPTURE_MISMATCH", "signed admission block and transaction")?;

    let viewer_bytes = external_artifact(&root, viewer_path, "MISSING_VIEWER_REPORT")?;
    let viewer = verifier_output(&viewer_bytes)?;
    check_projection(&report, &viewer)?;
    let mut reference = document(REFERENCE)?;
    require(reference["format"] == "utopia-contract-evidence-ref/v1" && reference["bundleSha256"] == core_sha
        && reference["attemptId"] == anchors["attemptId"] && reference["bindingDigest"] == anchors["bindingDigest"],
        "ALTERED_BUNDLE", "replay evidence reference")?;
    require(document(CALIBRATION)?["overallResult"] == "NOT_CALIBRATED"
        && reference["calibrationReport"]["path"] == CALIBRATION, "CALIBRATION_REPORT_MISMATCH", "expected the indexed NOT_CALIBRATED report")?;
    let calibration_sha = reference["calibrationReport"]["typedSha256"].as_str()
        .ok_or_else(|| Error::new("CALIBRATION_REPORT_MISMATCH", "missing calibration digest"))?;
    let replay = match_runner::to_replay_local(&root, &viewer, calibration_sha)?;

    reference["replayVerification"] = json!("Independent verifier projection");
    reference["verificationReportPath"] = json!("report.json");
    reference["verificationStatus"] = json!(VERIFIED);
    reference["calibrationReport"]["path"] = json!(format!("{}/{CALIBRATION}", bundle::ROOT));
    let publication = BTreeMap::from([
        (REPLAY, canon(&replay)?),
        (REFERENCE, canon(&reference)?),
        ("report.json", report_bytes),
        ("viewer-report.json", viewer_bytes),
        ("chain-capture.v1.json", capture_bytes),
        ("expectation.json", expectation_bytes),
    ]);
    let mut rows: Vec<_> = publication.iter().map(|(path, bytes)| row(path, bytes)).collect();
    rows.extend(files.iter().map(|(path, bytes)| row(&format!("{}/{path}", bundle::ROOT), bytes)));
    rows.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    let manifest = canon(&json!({
        "format": "utopia-contract-publication/v1", "profile": PROFILE, "labels": labels(),
        "bundleIndexSha256": index_sha, "bundleCoreSha256": core_sha, "captureSha256": capture_sha,
        "verificationStatus": VERIFIED,
        "bundle": bundle::ROOT, "replayViewerInput": REPLAY, "contractEvidenceRef": REFERENCE,
        "verificationReportPath": "report.json", "files": rows,
    }))?;

    fs::create_dir(out).map_err(|error| Error::new("PUBLICATION_OUTPUT", format!("{}: {error}", out.display())))?;
    for (path, bytes) in &files {
        write_new(out, &format!("{}/{path}", bundle::ROOT), bytes)?;
    }
    for (path, bytes) in &publication {
        write_new(out, path, bytes)?;
    }
    for (path, bytes) in &files {
        require(sha256_hex(&read_bundle_file(&root, path)?) == sha256_hex(bytes), "ALTERED_BUNDLE", path)?;
    }
    // The manifest is written last and its digest is returned separately.
    write_new(out, PUBLICATION, &manifest)?;
    Ok(json!({"publication": out.display().to_string(), "manifest": PUBLICATION,
        "manifestSha256": sha256_hex(&manifest), "files": rows.len()}))
}
