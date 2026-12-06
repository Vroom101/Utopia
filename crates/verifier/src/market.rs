//! Independent verifier for contract-backed Match evidence: `utopia-contract-match/v1`, profile TRUSTED_LOCAL_RPC.
//!
//! Three results, reported separately:
//! - A, native replay: the verifier's own retail replay of the single Match and the expected operation list.
//! - C, chain evidence: the verifier's own capture over loopback RPC, checked for window, membership and events.
//! - B, reconciliation: A against C and the captured state; evaluated only when A passes and C's facts are usable.
//!
//! The chain node is trusted (no block-hash, root or re-execution verification, no finality). Agent execution is
//! never verified: `execution` is always `EXECUTION_NOT_VERIFIED`.

mod abi;
mod anchor;
mod bundle;
mod capture;
mod chain;
mod expect;
mod governed;
mod governed_eip712;
mod identity;
mod journal;
mod model;
#[cfg(test)]
mod negatives;
mod reconcile;
mod rpc;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

use crate::{EvidenceFiles, codec};
use identity::{Address, Word, hex_address, hex_word, parse_address, parse_word};

pub(crate) use bundle::is_contract_bundle;
pub use governed::{GOVERNANCE_EVIDENCE_FORMAT, GOVERNANCE_REPORT_FORMAT, account_result_hash,
    check_engine_authorization, classify_account_outcome, verify_engine_authorization_vectors, verify_governance_directory,
    verify_captured_governance_directory, verify_captured_governance_evidence,
    verify_governance_evidence};

pub const REPORT_FORMAT: &str = "utopia-contract-verification-report/v1";
pub const EXPECTATION_FORMAT: &str = "utopia-contract-expectation/v1";
pub const CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER: &str = "CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER";
const MAX_EXPECTATION_BYTES: u64 = 64 << 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub code: &'static str,
    pub locator: String,
}

impl Failure {
    pub(crate) fn new(code: &'static str, locator: impl Into<String>) -> Self {
        Self { code, locator: locator.into() }
    }
}

/// The external trust anchor, supplied by the caller and never read from the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Expectation {
    pub chain_id: u64,
    pub genesis_hash: Word,
    pub authority: Address,
    pub logical_match_id: Word,
    /// Zero-based authority attempt (the binding's `attempt`; manifest attempt minus one).
    pub attempt: u32,
    pub attempt_id: Word,
    pub binding_digest: Word,
    pub ruleset_sha256: Word,
    /// Retail typed MATCH_MANIFEST digest (the digest the trace header binds).
    pub match_manifest_sha256: Word,
    /// Lowercase hex without prefix: raw SHA-256 of `bundle.json` or the producer's core digest.
    pub bundle_sha256: String,
}

const EXPECTATION_KEYS: [&str; 13] = ["format", "mode", "profile", "chainId", "genesisHash", "authority", "logicalMatchId",
    "attempt", "attemptId", "bindingDigest", "rulesetSha256", "matchManifestSha256", "bundleSha256"];

fn integer(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => codec::parse_unsigned::<u64>(text).ok(),
        _ => None,
    }
}

fn sha256_word(value: &Value) -> Option<Word> {
    let text = value.as_str()?;
    let hex = text.strip_prefix("0x").unwrap_or(text);
    if hex.len() != 64 || hex.bytes().any(|byte| !(byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))) {
        return None;
    }
    hex::decode(hex).ok()?.try_into().ok()
}

impl Expectation {
    pub(crate) fn parse(value: &Value) -> Result<Self, Failure> {
        let object = value.as_object().ok_or_else(|| Failure::new("EXPECTATION_SCHEMA", "expectation"))?;
        if value["format"] != EXPECTATION_FORMAT || value["mode"] != bundle::MODE || value["profile"] != bundle::PROFILE {
            return Err(Failure::new("UNSUPPORTED_PROFILE", "expectation"));
        }
        if object.len() != EXPECTATION_KEYS.len() || !EXPECTATION_KEYS.iter().all(|key| object.contains_key(*key)) {
            return Err(Failure::new("EXPECTATION_SCHEMA", "expectation"));
        }
        let field = |key: &str| Failure::new("EXPECTATION_SCHEMA", format!("expectation/{key}"));
        let word = |key: &str| value[key].as_str().map(str::to_ascii_lowercase).as_deref().and_then(parse_word).ok_or_else(|| field(key));
        Ok(Self {
            chain_id: integer(&value["chainId"]).ok_or_else(|| field("chainId"))?,
            genesis_hash: word("genesisHash")?,
            authority: value["authority"].as_str().map(str::to_ascii_lowercase).as_deref().and_then(parse_address)
                .ok_or_else(|| field("authority"))?,
            logical_match_id: word("logicalMatchId")?,
            attempt: integer(&value["attempt"]).and_then(|attempt| u32::try_from(attempt).ok()).ok_or_else(|| field("attempt"))?,
            attempt_id: word("attemptId")?,
            binding_digest: word("bindingDigest")?,
            ruleset_sha256: sha256_word(&value["rulesetSha256"]).ok_or_else(|| field("rulesetSha256"))?,
            match_manifest_sha256: sha256_word(&value["matchManifestSha256"]).ok_or_else(|| field("matchManifestSha256"))?,
            bundle_sha256: sha256_word(&value["bundleSha256"]).map(hex::encode).ok_or_else(|| field("bundleSha256"))?,
        })
    }
}

fn trusted_facts() -> Value {
    json!([
        "Chain data obtained from a trusted local RPC; no block-hash, root or re-execution verification",
        "No chain finality: the local node and whoever controls it can rewrite the chain",
        "The expectation (chain id, genesis hash, authority, attempt, binding digest, Ruleset, Match manifest and bundle digests) is an external trust anchor supplied by the caller",
        "Agent execution provenance is not verified (EXECUTION_NOT_VERIFIED)",
        "Runtime code of the admitted contracts is checked present and unchanged across the window and reported by Keccak-256; it is not compared with an approved build (no runtime-code allowlist is anchored)",
        "Settlements that share a block are rejected: eth_call at block granularity cannot show intra-block state",
        "Journal consistency is producer-recorded, hash-chained ordering anchored by the AttemptCompleted digest; a chain cannot show when observations were delivered",
        "Runtime timeouts and crashes, infrastructure failure classification and attribution of Actions to Artifacts",
        "Best-effort isolation and absence of secure compute metering or execution replay",
        "Evidence availability and organizer approval and publication authority",
        "Chain finality, target block hash integrity and proposer influence",
        "Shared specification errors may affect both implementations",
        "Offline replay cannot detect substitution of a recorded Agent action followed by consistent transitions and commitments."
    ])
}

struct Results {
    a: &'static str,
    b: &'static str,
    c: &'static str,
    journal: &'static str,
    failures: Vec<Failure>,
    anchors: Value,
    counts: Value,
}

/// Checks of the on-chain (block, transaction index) order that B and C evaluate on the trusted node's answers.
const CHAIN_ORDER_CODES: [&str; 7] = ["SHOCK_AFTER_SWAP", "ORDINAL_GAP", "OPERATION_ORDER_MISMATCH",
    "SETTLEMENT_AFTER_COMPLETION", "AUTHORITY_EFFECT_AFTER_COMPLETION", "SHARED_BLOCK_STATE_UNAVAILABLE",
    "DEADLINE_EXCEEDED"];

/// U3 brief cases this profile does not claim in full, with the boundary that holds instead (never a silent pass).
fn not_claimed() -> Value {
    json!([
        {"case": "6", "status": "NOT_CLAIMED", "boundary": "Runtime code of every admitted contract is checked present \
at admission and unchanged to the end of the window (RUNTIME_CODE_MISSING / RUNTIME_CODE_CHANGED) and reported in \
anchors.runtimeCodeKeccak. No approved-build allowlist is anchored, so a recompiled hook with changed constants or \
unapproved immutable values that was deployed and admitted as such is not detected."},
        {"case": "19", "status": "NOT_CLAIMED", "boundary": "Settlements that share a block fail closed \
(SHARED_BLOCK_STATE_UNAVAILABLE) and shifted order is detected by the shared ordinal and the replay order \
(OPERATION_ORDER_MISMATCH / ORDINAL_GAP). Intra-block state is not reconstructed (eth_call at block granularity, \
no EVM re-execution), so a Match whose settlements share a block cannot be verified at this profile."}
    ])
}

fn ordering(results: &Results) -> Value {
    let chain_status = if results.failures.iter().any(|f| CHAIN_ORDER_CODES.contains(&f.code)) { "FAIL" }
        else if results.b == "NOT_EVALUATED" { "NOT_EVALUATED" } else { "PASS" };
    json!({
        "onChain": {"status": chain_status, "source": "TRUSTED_LOCAL_RPC",
            "covers": "Block and transaction-index order of admission, settlements, operator rotations and completion; \
dense shared ordinals; each Turn's shock mined before that Turn's swaps; no settlement or authority effect after \
AttemptCompleted"},
        "observationTiming": {"status": results.journal, "source": "PRODUCER_RECORDED_JOURNAL", "chainProven": false,
            "covers": "START_SEALED and the Turn's shock CONFIRMED_SUCCESS recorded before FRAMES_SEALED in the \
hash-chained journal anchored by the AttemptCompleted digest; when observations were delivered to Agents is not \
shown by the chain"},
    })
}

fn report(results: Results) -> Value {
    let verified = [results.a, results.b, results.c] == ["PASS"; 3] && results.failures.is_empty();
    json!({
        "ordering": ordering(&results), "notClaimed": not_claimed(),
        "format": REPORT_FORMAT, "profile": bundle::PROFILE,
        "results": {"A_nativeReplay": results.a, "B_contractReconciliation": results.b, "C_chainEvidence": results.c},
        "overall": if verified { "CONTRACT_BACKED_VERIFIED" } else { "REJECTED" },
        "execution": "EXECUTION_NOT_VERIFIED", "calibration": "UNCALIBRATED", "ranked": "RANKED_NOT_AUTHORIZED",
        "failedChecks": results.failures.iter().map(|f| json!({"code": f.code, "locator": f.locator})).collect::<Vec<_>>(),
        "anchors": results.anchors, "counts": results.counts,
        "journalConsistency": {"status": results.journal, "label": reconcile::JOURNAL_LABEL},
        "trustedFacts": trusted_facts(),
    })
}

fn status(failures: &[Failure]) -> &'static str {
    if failures.is_empty() { "PASS" } else { "FAIL" }
}

fn rejected_early(a: &'static str, failure: Failure) -> Value {
    report(Results { a, b: "NOT_EVALUATED", c: "NOT_EVALUATED", journal: "NOT_EVALUATED", failures: vec![failure],
        anchors: json!({}), counts: json!({}) })
}

fn parse_capture(bytes: &[u8]) -> Result<model::Capture, Failure> {
    if bytes.is_empty() {
        return Err(Failure::new("INCOMPLETE_CHAIN_WINDOW", "chain-capture"));
    }
    if bytes.len() > model::MAX_CAPTURE_BYTES {
        return Err(Failure::new("CAPTURE_SIZE_LIMIT", "chain-capture"));
    }
    let value = codec::parse_json(bytes).map_err(|error| Failure::new(error.code, "chain-capture"))?;
    if value["format"] != model::CAPTURE_FORMAT || value["profile"] != bundle::PROFILE {
        return Err(Failure::new("UNSUPPORTED_PROFILE", "chain-capture"));
    }
    model::Capture::from_json(&value).map_err(|locator| Failure::new("CAPTURE_SCHEMA", locator))
}

fn json_file(files: &std::collections::BTreeMap<String, Vec<u8>>, path: &str) -> Result<Value, Failure> {
    files.get(path).ok_or_else(|| Failure::new("MISSING_EVIDENCE_FILE", path))
        .and_then(|bytes| codec::parse_json(bytes).map_err(|error| Failure::new(error.code, path)))
}

/// Verify one contract-backed Match: the bundle files, the verifier's own chain capture and the external expectation.
pub fn verify_contract_match(bundle: &EvidenceFiles, capture: &[u8], expectation: &Value) -> Value {
    verify_with(bundle, capture, expectation, &expect::replay_match)
}

/// Result A's entry point; tests substitute a memoized `expect::replay_match` for unchanged replay inputs.
pub(crate) type ReplayFn<'a> = &'a dyn Fn(&std::collections::BTreeMap<String, Vec<u8>>, &Expectation)
    -> Result<expect::Replayed, Failure>;

pub(crate) fn verify_with(bundle: &EvidenceFiles, capture: &[u8], expectation: &Value, replay: ReplayFn) -> Value {
    let expectation = match Expectation::parse(expectation) {
        Ok(expectation) => expectation,
        Err(failure) => return rejected_early("NOT_EVALUATED", failure),
    };
    let parsed = match bundle::parse(bundle, &expectation.bundle_sha256) {
        Ok(parsed) => parsed,
        Err((code, locator)) => return rejected_early("FAIL", Failure::new(code, locator)),
    };
    // A: native replay.
    let replayed = replay(&parsed.files, &expectation);
    let a_failures: Vec<Failure> = replayed.as_ref().err().cloned().into_iter().collect();
    // C: chain evidence from the verifier's own capture.
    let mut c_failures = Vec::new();
    if parsed.chain_id != expectation.chain_id {
        c_failures.push(Failure::new("CHAIN_ID_MISMATCH", "bundle.json/chainId"));
    }
    let claims = json_file(&parsed.files, "settlement/operations.json").and_then(|operations|
        json_file(&parsed.files, "settlement/completion.json").and_then(|completion| chain::claims(&operations, &completion)));
    let capture = parse_capture(capture);
    let facts = match (&capture, &claims) {
        (Ok(capture), Ok(claims)) => {
            let outcome = chain::verify(Some(capture), &expectation, claims);
            c_failures.extend(outcome.failures);
            outcome.facts
        }
        (capture, claims) => {
            c_failures.extend(capture.as_ref().err().cloned());
            c_failures.extend(claims.as_ref().err().cloned());
            None
        }
    };
    // B: only after A passes and with usable chain facts.
    let (b, journal, b_failures) = match (&replayed, &facts, &capture) {
        (Ok(replayed), Some(facts), Ok(capture)) if c_failures.is_empty() => {
            let outcome = reconcile::reconcile(&reconcile::Inputs { files: &parsed.files, expectation: &expectation,
                replayed, facts, capture });
            (status(&outcome.failures), outcome.journal, outcome.failures)
        }
        _ => ("NOT_EVALUATED", "NOT_EVALUATED", Vec::new()),
    };
    let mut anchors = json!({
        "chainId": expectation.chain_id.to_string(), "genesisHash": hex_word(&expectation.genesis_hash),
        "authority": hex_address(&expectation.authority), "logicalMatchId": hex_word(&expectation.logical_match_id),
        "attempt": expectation.attempt.to_string(), "attemptId": hex_word(&expectation.attempt_id),
        "bindingDigest": hex_word(&expectation.binding_digest), "rulesetSha256": hex::encode(expectation.ruleset_sha256),
        "matchManifestSha256": hex::encode(expectation.match_manifest_sha256), "bundleSha256": expectation.bundle_sha256,
        "bundleAnchor": parsed.anchor.name(), "bundleIndexSha256": parsed.index_sha256,
        "bundleCoreSha256": parsed.core_sha256,
    });
    if let Some(facts) = &facts {
        let b = &facts.binding;
        for (key, value) in [("scenarioId", hex_word(&b.scenario_id)), ("matchDomain", hex_word(&b.match_domain)),
            ("shockScheduleRoot", hex_word(&b.shock_schedule_root)), ("admissionTx", hex_word(&facts.admission_tx)),
            ("admissionBlock", facts.admission_block.to_string()), ("completionTx", hex_word(&facts.completion_tx)),
            ("completionBlock", facts.completion_block.to_string()), ("journalDigest", hex_word(&facts.journal_digest))] {
            anchors[key] = json!(value);
        }
        if let Ok(capture) = &capture {
            // Reported, not judged: no approved runtime-code allowlist exists in the expectation (see trustedFacts).
            anchors["runtimeCodeKeccak"] = capture.code.iter().map(|(address, hashes)|
                (hex_address(address), json!(hex_word(&hashes.admission)))).collect::<serde_json::Map<_, _>>().into();
        }
    }
    let mut counts = json!({});
    if let Ok(replayed) = &replayed {
        let shocks: Vec<_> = replayed.ops.iter().filter_map(|op| match op { expect::ExpectedOp::Shock(s) => Some(s), _ => None }).collect();
        counts = json!({"turns": replayed.turns.to_string(), "swaps": (replayed.ops.len() - shocks.len()).to_string(),
            "shocks": shocks.len().to_string(),
            "zeroRealizedShocks": shocks.iter().filter(|shock| shock.realized == 0).count().to_string(),
            "rejectedIntents": replayed.rejections.len().to_string(),
            "actionFeesMgc": replayed.action_fees_mgc.to_string()});
    }
    if let Some(facts) = &facts {
        counts["txsInWindow"] = json!(facts.txs_in_window.to_string());
        counts["blocks"] = json!(facts.blocks.to_string());
        counts["settlementTxs"] = json!(facts.ops.len().to_string());
        counts["revertedTouchingTxs"] = json!(facts.reverted.len().to_string());
    }
    let (a, c) = (status(&a_failures), status(&c_failures));
    report(Results { a, b, c, journal, failures: [a_failures, b_failures, c_failures].concat(), anchors, counts })
}

/// Read a contract bundle directory: `bundle.json` and exactly the files it lists.
pub fn read_contract_bundle(root: &Path) -> Result<EvidenceFiles, (&'static str, String)> {
    bundle::read_directory(root)
}

fn read_expectation(path: &Path) -> Result<Value, String> {
    let metadata = std::fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if metadata.len() > MAX_EXPECTATION_BYTES {
        return Err("expectation exceeds the size limit".into());
    }
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    codec::parse_json(&bytes).map_err(|error| error.code.to_owned())
}

/// `--capture-contract-chain <rpcPort> <bundleDir> <expectation.json> <outFile>`. The bundle is authenticated against
/// the expectation first; nothing the verifier reads from the chain is chosen by the bundle. The output file must
/// not exist.
pub fn capture_contract_chain(port: u16, bundle_dir: &Path, expectation: &Path, out: &Path) -> Value {
    let result = (|| -> Result<Value, (&'static str, String)> {
        let expectation = read_expectation(expectation).map_err(|reason| ("EXPECTATION_SCHEMA", reason))?;
        let expectation = Expectation::parse(&expectation).map_err(|f| (f.code, f.locator))?;
        let files = bundle::read_directory(bundle_dir)?;
        bundle::parse(&files, &expectation.bundle_sha256)?;
        let capture = capture::capture(port, &expectation).map_err(|reason| ("CAPTURE_FAILED", reason))?;
        let bytes = serde_json::to_vec(&capture.to_json()).map_err(|error| ("CAPTURE_FAILED", error.to_string()))?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(out)
            .map_err(|error| ("CAPTURE_OUTPUT", format!("{}: {error}", out.display())))?;
        file.write_all(&bytes).and_then(|()| file.sync_all())
            .map_err(|error| ("CAPTURE_OUTPUT", format!("{}: {error}", out.display())))?;
        Ok(json!({"format": model::CAPTURE_FORMAT, "path": out.display().to_string(),
            "sha256": bundle::sha256_hex(&bytes), "bytes": bytes.len().to_string(), "fromBlock": capture.from.to_string(),
            "toBlock": capture.to.to_string(), "statePoints": capture.state.len().to_string(),
            "rpcCalls": capture.rpc_calls.to_string()}))
    })();
    match result {
        Ok(output) => json!({"ok": true, "output": output}),
        Err((code, reason)) => json!({"ok": false, "error": {"code": code, "reason": reason}}),
    }
}

/// `--verify-contract-match <bundleDir> <chainCapture> <expectation.json>`.
pub fn verify_contract_directory(bundle_dir: &Path, capture: &Path, expectation: &Path) -> Value {
    let expectation = match read_expectation(expectation) {
        Ok(expectation) => expectation,
        Err(reason) => return json!({"ok": false, "error": {"code": "EXPECTATION_SCHEMA", "reason": reason}}),
    };
    let files = match bundle::read_directory(bundle_dir) {
        Ok(files) => files,
        Err((code, locator)) => return json!({"ok": true, "output": rejected_early("FAIL", Failure::new(code, locator))}),
    };
    let capture = match std::fs::metadata(capture) {
        Ok(metadata) if metadata.len() as usize <= model::MAX_CAPTURE_BYTES => std::fs::read(capture).unwrap_or_default(),
        Ok(_) => return json!({"ok": true, "output": rejected_early("NOT_EVALUATED",
            Failure::new("CAPTURE_SIZE_LIMIT", "chain-capture"))}),
        Err(_) => Vec::new(),
    };
    json!({"ok": true, "output": verify_contract_match(&files, &capture, &expectation)})
}

fn write_new(out: &Path, value: &Value) -> Result<Value, (&'static str, String)> {
    let bytes = serde_json::to_vec(value).map_err(|error| ("ANCHOR_OUTPUT", error.to_string()))?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(out)
        .map_err(|error| ("ANCHOR_OUTPUT", format!("{}: {error}", out.display())))?;
    file.write_all(&bytes).and_then(|()| file.sync_all()).map_err(|error| ("ANCHOR_OUTPUT", error.to_string()))?;
    Ok(json!({"format": value["format"], "path": out.display().to_string(), "sha256": bundle::sha256_hex(&bytes)}))
}

fn read_small(path: &Path, limit: u64) -> Result<Vec<u8>, (&'static str, String)> {
    let metadata = std::fs::metadata(path).map_err(|error| ("ANCHOR_INPUT", format!("{}: {error}", path.display())))?;
    if metadata.len() > limit {
        return Err(("ANCHOR_INPUT", format!("{} exceeds the size limit", path.display())));
    }
    std::fs::read(path).map_err(|error| ("ANCHOR_INPUT", format!("{}: {error}", path.display())))
}

fn envelope(result: Result<Value, (&'static str, String)>) -> Value {
    match result {
        Ok(output) => json!({"ok": true, "output": output}),
        Err((code, reason)) => json!({"ok": false, "error": {"code": code, "reason": reason}}),
    }
}

/// `--issue-expectation-stage1 <match-manifest.json> <ruleset.json> <chainId> <out>` (before the run).
pub fn issue_expectation_stage1(manifest: &Path, ruleset: &Path, chain_id: u64, out: &Path) -> Value {
    envelope((|| {
        let stage = anchor::stage1(&read_small(manifest, 1 << 20)?, &read_small(ruleset, 1 << 20)?, chain_id)
            .map_err(|f| (f.code, f.locator))?;
        write_new(out, &stage)
    })())
}

/// `--issue-expectation-stage2 <stage1.json> <rpcPort> <authority> <out>` (after admission, before results).
pub fn issue_expectation_stage2(stage1: &Path, port: u16, authority: &str, out: &Path) -> Value {
    envelope((|| {
        let bytes = read_small(stage1, MAX_EXPECTATION_BYTES)?;
        let stage = codec::parse_json(&bytes).map_err(|error| (error.code, "stage1".to_owned()))?;
        let authority = anchor::parse_authority(authority).ok_or(("ANCHOR_INPUT", "authority".to_owned()))?;
        let stage = anchor::stage2_live(&stage, &bundle::sha256_hex(&bytes), port, &authority)
            .map_err(|f| (f.code, f.locator))?;
        write_new(out, &stage)
    })())
}

/// `--seal-expectation <stage2.json> <bundleDir> <out>`: adds only the SHA-256 of the received `bundle.json`.
pub fn seal_expectation(stage2: &Path, bundle_dir: &Path, out: &Path) -> Value {
    envelope((|| {
        let stage = codec::parse_json(&read_small(stage2, MAX_EXPECTATION_BYTES)?)
            .map_err(|error| (error.code, "stage2".to_owned()))?;
        let index = read_small(&bundle_dir.join(bundle::INDEX), 1 << 20)?;
        let expectation = anchor::seal(&stage, &index).map_err(|f| (f.code, f.locator))?;
        write_new(out, &expectation)
    })())
}

/// Failure codes that mean evidence was missing or not evaluated rather than wrong.
fn incomplete_code(code: &str) -> bool {
    code.starts_with("MISSING_") || code.starts_with("INCOMPLETE_") || code == "JOURNAL_INCOMPLETE"
}

/// Failure codes that mean an authenticated commitment did not hold.
fn commitment_code(code: &str) -> bool {
    matches!(code, "BUNDLE_ANCHOR_MISMATCH" | "EVIDENCE_FILE_HASH" | "MATCH_MANIFEST_MISMATCH" | "RULESET_MISMATCH"
        | "BINDING_DIGEST_MISMATCH" | "JOURNAL_DIGEST_MISMATCH" | "JOURNAL_CHAIN_INVALID" | "GENESIS_HASH_MISMATCH"
        | "WRONG_COMMITMENT" | "WRONG_EVENT_HASH")
}

/// Project a `utopia-contract-verification-report/v1` into the frozen retail verification report (schema 0.9) that
/// the replay viewer input carries. Only a report whose three results all PASS, with `overall`
/// CONTRACT_BACKED_VERIFIED and no failed check, maps to COMPLETE / COMMITMENT_VERIFIED / TRACE_VERIFIED. The
/// projection never upgrades execution, calibration or ranking: EXECUTION_NOT_VERIFIED, NOT_CALIBRATED, EXHIBITION.
pub(crate) fn project_report(report: &Value) -> Result<Value, &'static str> {
    if report["format"] != REPORT_FORMAT || report["profile"] != bundle::PROFILE
        || report["execution"] != "EXECUTION_NOT_VERIFIED" {
        return Err("UNSUPPORTED_PROFILE");
    }
    let results = ["A_nativeReplay", "B_contractReconciliation", "C_chainEvidence"].map(|key| report["results"][key].as_str());
    let failed: Vec<&str> = report["failedChecks"].as_array().ok_or("INVALID_REPORT")?.iter()
        .map(|row| row["code"].as_str().ok_or("INVALID_REPORT")).collect::<Result<_, _>>()?;
    let verified = report["overall"] == "CONTRACT_BACKED_VERIFIED" && results == [Some("PASS"); 3] && failed.is_empty();
    let mut codes: Vec<String> = Vec::new();
    for code in &failed {
        if !codes.iter().any(|seen| seen == code) {
            codes.push((*code).to_owned());
        }
    }
    if !verified && codes.is_empty() {
        codes.push("CONTRACT_VERIFICATION_REJECTED".to_owned());
    }
    let incomplete = results.contains(&Some("NOT_EVALUATED")) || failed.iter().any(|code| incomplete_code(code));
    let anchors = &report["anchors"];
    let status = |key: &str| report["results"][key].as_str().unwrap_or("NOT_EVALUATED").to_owned();
    let mut facts = vec![
        json!(format!("Projection of {REPORT_FORMAT} (profile {}): A_nativeReplay {}, B_contractReconciliation {}, \
C_chainEvidence {}, overall {}", bundle::PROFILE, status("A_nativeReplay"), status("B_contractReconciliation"),
            status("C_chainEvidence"), if verified { "CONTRACT_BACKED_VERIFIED" } else { "REJECTED" })),
        json!(format!("Contract anchors: attemptId {}, bindingDigest {}, bundleSha256 {} ({})",
            anchors["attemptId"].as_str().unwrap_or("unknown"), anchors["bindingDigest"].as_str().unwrap_or("unknown"),
            anchors["bundleSha256"].as_str().unwrap_or("unknown"), anchors["bundleAnchor"].as_str().unwrap_or("unknown"))),
        json!("Calibration UNCALIBRATED and ranking RANKED_NOT_AUTHORIZED: Exhibition only"),
    ];
    facts.extend(report["trustedFacts"].as_array().ok_or("INVALID_REPORT")?.iter().cloned());
    let projected = json!({
        "schemaVersion": "0.9", "ruleset": "NOT_CALIBRATED", "mode": "EXHIBITION",
        "evidence": if verified { "COMPLETE" } else if incomplete { "INCOMPLETE" } else { "COMPLETE" },
        "commitment": if verified { "COMMITMENT_VERIFIED" }
            else if failed.iter().any(|code| commitment_code(code)) { "COMMITMENT_FAILED" } else { "COMMITMENT_UNVERIFIED" },
        "transitions": if verified { "TRACE_VERIFIED" } else { "VERIFICATION_FAILED" },
        "execution": "EXECUTION_NOT_VERIFIED", "validity": "NOT_INVALIDATED",
        "failedChecks": codes, "trustedFacts": facts,
    });
    let bytes = serde_json::to_vec(&projected).map_err(|_| "INVALID_REPORT")?;
    crate::retail_document("verification-report", &bytes)?;
    Ok(projected)
}

/// `--project-viewer-report <bundleDir> <chainCapture> <expectation.json>`: verify, then project the result into the
/// frozen retail verification report. It takes no report from the caller, so it cannot project a forged one.
pub fn project_viewer_directory(bundle_dir: &Path, capture: &Path, expectation: &Path) -> Value {
    let verified = verify_contract_directory(bundle_dir, capture, expectation);
    if verified["ok"] != true {
        return verified;
    }
    match project_report(&verified["output"]) {
        Ok(projected) => json!({"ok": true, "output": projected}),
        Err(code) => json!({"ok": false, "error": {"code": code, "reason": "Report projection failed"}}),
    }
}
