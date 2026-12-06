//! `utopia-governance-evidence/v1`: offline validation of governed (Bloxchain Account → adapter → U2) settlement
//! evidence against a governance anchor. Separate from, and never consulted by, the frozen Match profile
//! (`utopia-contract-match/v1`), whose verifier and report are unchanged.
//!
//! Canonical verification consumes a caller-pinned governance anchor and a separate caller-pinned trusted capture.
//! The capture includes receipts, adapter call inputs and transaction-position signer and permission observations.
//! Legacy evidence can be inspected without a capture and is always provisional.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use alloy_primitives::{I256, U256};
use serde_json::{Value, json};

use super::bundle::sha256_hex;
use super::governed_eip712::{self as eip712, Authorization, CustodianOp, METHODS, canonical_selector,
    legacy_selector, parse_signature, recover, uint, word_i256, word_u256};
use super::identity::{Address, BindingV2, PoolKey, Word, hex_address, hex_word, keccak, logical_swap_key,
    parse_address, parse_word, seats_hash, swap_payload};
use crate::EvidenceFiles;

#[path = "governed_capture.rs"]
mod capture;
use capture::GovernedCapture;

pub const GOVERNANCE_EVIDENCE_FORMAT: &str = "utopia-governance-evidence/v1";
pub const GOVERNANCE_REPORT_FORMAT: &str = "utopia-governance-verification-report/v1";
const MAX_FILE_BYTES: u64 = 4 << 20;

pub const ANCHOR_FILE: &str = "anchor.json";
pub const SIDECAR_FILE: &str = "governed-u2-local.json";
pub const PROVISIONING_FILE: &str = "agent-provisioning.json";
pub const DENIALS_FILE: &str = "targeted-denials.json";
pub const PROBE_FILE: &str = "unassociated-account-probe.json";
pub const LEGACY_VECTORS_FILE: &str = "provisional-eip191-vectors.json";
pub const AUTHORIZATIONS_FILE: &str = "engine-authorizations.json";
const FILES: [&str; 7] = [ANCHOR_FILE, SIDECAR_FILE, PROVISIONING_FILE, DENIALS_FILE, PROBE_FILE, LEGACY_VECTORS_FILE,
    AUTHORIZATIONS_FILE];

const STATUS_COMPLETED: u64 = 5;
const STATUS_FAILED: u64 = 6;

type Failure = (String, String);
type R<T> = Result<T, Failure>;

fn fail<T>(code: &str, detail: impl Into<String>) -> R<T> {
    Err((code.to_owned(), detail.into()))
}

fn ensure(condition: bool, code: &str, detail: impl Into<String>) -> R<()> {
    if condition { Ok(()) } else { fail(code, detail) }
}

fn address(value: &Value, code: &str, what: &str) -> R<Address> {
    value.as_str().and_then(parse_address).ok_or_else(|| (code.to_owned(), format!("{what}: not an address")))
}

fn word(value: &Value, code: &str, what: &str) -> R<Word> {
    value.as_str().and_then(parse_word).ok_or_else(|| (code.to_owned(), format!("{what}: not a bytes32")))
}

fn number(value: &Value, code: &str, what: &str) -> R<u128> {
    uint(value, 128).map(|n| n.to::<u128>()).ok_or_else(|| (code.to_owned(), format!("{what}: not an unsigned integer")))
}

fn same_address(a: &Value, b: &Value) -> bool {
    matches!((a.as_str().and_then(parse_address), b.as_str().and_then(parse_address)), (Some(x), Some(y)) if x == y)
}

fn hex_bytes(value: &Value) -> Option<Vec<u8>> {
    let text = value.as_str()?.strip_prefix("0x")?;
    hex::decode(text).ok()
}

/// Official Account `resultHash`: zero for empty result bytes, otherwise keccak256 of the bytes.
pub fn account_result_hash(result: &[u8]) -> [u8; 32] {
    if result.is_empty() { [0; 32] } else { keccak(result) }
}

/// Terminal classification of one governed submission.
///
/// Only outer success with exactly one Account-emitted `COMPLETED=5` and settlement events in the same receipt is an
/// economic settlement. Outer success with Account `FAILED=6` is a FAILED_SUBMISSION: the Account nonce is spent but
/// nothing economic applies and no authorization is consumed.
pub fn classify_account_outcome(outer_success: Option<bool>, outcomes: &Value, account: &str,
    settlement_events: bool) -> &'static str {
    let Some(outer) = outer_success else { return "UNKNOWN_OUTCOME" };
    if !outer {
        let no_outcomes = outcomes.is_null() || outcomes.as_array().is_some_and(Vec::is_empty);
        return if no_outcomes && !settlement_events { "REVERTED_SUBMISSION" } else { "INCONSISTENT_OUTCOME" };
    }
    let Some(outcomes) = outcomes.as_array() else { return "UNKNOWN_OUTCOME" };
    let account = Value::String(account.to_owned());
    let mut terminal = outcomes.iter().filter(|o| same_address(&o["address"], &account)
        && matches!(o["status"].as_u64(), Some(STATUS_COMPLETED | STATUS_FAILED)));
    let Some(outcome) = terminal.next() else { return "UNKNOWN_OUTCOME" };
    if terminal.next().is_some() {
        return "UNKNOWN_OUTCOME";
    }
    match (outcome["status"].as_u64(), settlement_events) {
        (Some(STATUS_COMPLETED), true) => "ECONOMIC_SETTLEMENT",
        (Some(STATUS_FAILED), false) => "FAILED_SUBMISSION",
        _ => "INCONSISTENT_OUTCOME",
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Canonical EngineSwapAuthorizationV1

/// Recomputes every abi2 vector independently (typehashes, nested hashes, domain separator, digest) and recovers the
/// signer. Returns `{ok, vectors, typehashes, failures}`.
pub fn verify_engine_authorization_vectors(vectors: &Value) -> Value {
    let mut failures = Vec::new();
    let [pool, swap, op, auth] = eip712::encode_types();
    let typehashes = [("PoolKey", pool), ("OperationSwap", swap), ("CustodianOp", op), ("EngineSwapAuthorizationV1", auth),
        ("EIP712Domain", eip712::DOMAIN_TYPE.to_owned())];
    for (name, text) in &typehashes {
        if vectors["typehashes"][name].as_str() != Some(hex_word(&keccak(text.as_bytes())).as_str()) {
            failures.push(json!({"vector": "typehashes", "field": name}));
        }
    }
    let empty = Vec::new();
    let list = vectors["vectors"].as_array().unwrap_or(&empty);
    let mut digests = BTreeSet::new();
    for vector in list {
        let name = vector["name"].as_str().unwrap_or("?");
        let Some(parsed) = Authorization::parse(&vector["inputs"]) else {
            failures.push(json!({"vector": name, "field": "inputs"}));
            continue;
        };
        let hashes = parsed.hashes();
        let expected = &vector["expected"];
        for (field, value) in [("poolKeyHash", hashes.pool_key), ("operationSwapHash", hashes.operation_swap),
            ("custodianOpHash", hashes.custodian_op), ("authorizationStructHash", hashes.authorization),
            ("domainSeparator", hashes.domain_separator), ("digest", hashes.digest)] {
            if expected[field].as_str() != Some(hex_word(&value).as_str()) {
                failures.push(json!({"vector": name, "field": field}));
            }
        }
        digests.insert(hashes.digest);
        let recovered = expected["signature"].as_str().and_then(parse_signature)
            .map(|signature| recover(&hashes.digest, &signature));
        match recovered {
            Some(Ok(signer)) if Some(signer) == expected["recoveredSigner"].as_str().and_then(parse_address) => {}
            other => failures.push(json!({"vector": name, "field": "recoveredSigner",
                "detail": format!("{:?}", other.map(|r| r.map(|a| hex_address(&a))))})),
        }
    }
    json!({"ok": failures.is_empty() && !list.is_empty(), "vectors": list.len(), "distinctDigests": digests.len(),
        "failures": failures})
}

fn auth_code(code: &str, detail: impl Into<String>) -> R<()> {
    fail(code, detail)
}

/// Checks one canonical Engine authorization `{functionName, inputs, signature}` against an expectation:
/// `{chainId, adapter, attemptId, bindingDigest, governedAccount, seat, signer, activeEpoch, revokedEpochs?,
///   blockNumber?, gc?, raw?, part?, hook?, matchDomain?, scenarioId?, seatCustody?, logicalKey?,
///   payloadCommitment?, ordinal?, expectedAmountIn?, expectedAmountOut?, expectedPrevQty?, expectedPrevMgc?}`.
pub fn check_engine_authorization(authorization: &Value, expectation: &Value) -> Value {
    let mut digest = None;
    let mut recovered = None;
    let result = check_authorization_inner(authorization, expectation, &mut digest, &mut recovered);
    let base = json!({"scheme": "EIP712_ENGINE_SWAP_AUTHORIZATION_V1", "digest": digest.as_ref().map(hex_word),
        "recoveredSigner": recovered.as_ref().map(hex_address)});
    match result {
        Ok(()) => json!({"ok": true, "authorization": base}),
        Err((code, detail)) => json!({"ok": false, "code": code, "detail": detail, "authorization": base}),
    }
}

fn check_authorization_inner(authorization: &Value, x: &Value, digest_out: &mut Option<Word>,
    recovered_out: &mut Option<Address>) -> R<()> {
    let Some(auth) = Authorization::parse(&authorization["inputs"]) else {
        return auth_code("AUTH_SCHEMA", "inputs do not parse with the canonical widths");
    };
    let method = authorization["functionName"].as_str().unwrap_or_default();
    let Some(method_index) = METHODS.iter().position(|m| *m == method) else {
        return auth_code("AUTH_METHOD", format!("unknown typed method {method:?}"));
    };
    let op = &auth.op;
    let hashes = auth.hashes();
    *digest_out = Some(hashes.digest);
    let chain = uint(&x["chainId"], 64).ok_or(("AUTH_EXPECTATION".to_owned(), "chainId".to_owned()))?;
    ensure(auth.chain_id == chain, "AUTH_WRONG_CHAIN", "domain chainId differs from the execution chain")?;
    ensure(Some(auth.verifying_contract) == x["adapter"].as_str().and_then(parse_address), "AUTH_WRONG_ADAPTER",
        "domain verifyingContract is not the anchored adapter")?;
    ensure(Some(auth.attempt_id) == x["attemptId"].as_str().and_then(parse_word), "AUTH_WRONG_ATTEMPT",
        "attemptId differs")?;
    ensure(Some(auth.binding_digest) == x["bindingDigest"].as_str().and_then(parse_word), "AUTH_WRONG_BINDING",
        "bindingDigest differs")?;
    ensure(Some(auth.governed_account) == x["governedAccount"].as_str().and_then(parse_address),
        "AUTH_UNASSOCIATED_ACCOUNT", "governedAccount is not the Account associated with the Seat")?;
    let seat = uint(&x["seat"], 8).map(|s| s.to::<u8>());
    ensure(Some(auth.seat) == seat && op.seat == auth.seat, "AUTH_WRONG_SEAT",
        "outer seat, op.swap.seat and the associated Seat must agree")?;
    // Signer epoch: exactly the current, non-revoked epoch; epochs start at 1.
    let active = uint(&x["activeEpoch"], 64).map(|e| e.to::<u64>()).unwrap_or(0);
    let revoked: BTreeSet<u64> = x["revokedEpochs"].as_array().map(|a| a.iter()
        .filter_map(|e| uint(e, 64).map(|e| e.to::<u64>())).collect()).unwrap_or_default();
    ensure(auth.signer_epoch != 0, "AUTH_WRONG_EPOCH", "epoch 0 is never valid")?;
    ensure(!revoked.contains(&auth.signer_epoch), "AUTH_REVOKED_EPOCH", "signer epoch is revoked")?;
    ensure(auth.signer_epoch >= active, "AUTH_STALE_EPOCH", "signer epoch is older than the active epoch")?;
    ensure(auth.signer_epoch == active, "AUTH_WRONG_EPOCH", "signer epoch is not the active epoch")?;
    // Typed method binds pool and direction.
    let buy = method_index % 2 == 0;
    let raw = method_index < 2;
    if let (Some(gc), Some(resource), Some(hook)) = (x["gc"].as_str().and_then(parse_address),
        x[if raw { "raw" } else { "part" }].as_str().and_then(parse_address), x["hook"].as_str().and_then(parse_address)) {
        ensure(op.pool_id() == PoolKey::market(&gc, &resource, &hook).id(), "AUTH_WRONG_POOL",
            "PoolKey is not the typed method's market")?;
        let token_in = if op.zero_for_one { op.currency0 } else { op.currency1 };
        ensure((token_in == gc) == buy, "AUTH_WRONG_DIRECTION", "zeroForOne contradicts the typed method")?;
    }
    ensure(op.amount_specified != I256::MIN, "AUTH_REJECT_BEFORE_NEGATE", "int256 minimum cannot be negated")?;
    ensure(op.amount_specified.is_negative(), "AUTH_NOT_EXACT_INPUT", "amountSpecified must be negative")?;
    ensure((-op.amount_specified).into_raw() == op.expected_amount_in, "AUTH_AMOUNT_MISMATCH",
        "-amountSpecified differs from expectedAmountIn")?;
    if let (Some(domain), Some(scenario), Some(hook), Some(custody)) = (x["matchDomain"].as_str().and_then(parse_word),
        x["scenarioId"].as_str().and_then(parse_word), x["hook"].as_str().and_then(parse_address),
        x["seatCustody"].as_str().and_then(parse_address)) {
        let key = logical_swap_key(chain.to::<u64>(), &hook, &domain, &scenario, op.turn, op.seat, op.intent_index);
        ensure(key == op.logical_key, "AUTH_LOGICAL_KEY", "logicalKey is not the recomputed U2 key")?;
        let payload = swap_payload(&key, &op.pool_id(), op.zero_for_one, &word_i256(&op.amount_specified),
            &word_u256(&op.min_out), &custody, &custody);
        ensure(payload == op.payload_commitment, "AUTH_PAYLOAD_COMMITMENT", "payloadCommitment is not recomputed")?;
    }
    for (field, actual) in [("logicalKey", hex_word(&op.logical_key)), ("payloadCommitment", hex_word(&op.payload_commitment))] {
        if let Some(expected) = x[field].as_str() {
            ensure(expected.eq_ignore_ascii_case(&actual), "AUTH_OP_MISMATCH", format!("{field} differs"))?;
        }
    }
    for (field, actual) in [("ordinal", U256::from(op.ordinal)), ("expectedAmountIn", op.expected_amount_in),
        ("expectedAmountOut", op.expected_amount_out), ("expectedPrevQty", op.expected_prev_qty),
        ("expectedPrevMgc", op.expected_prev_mgc)] {
        if !x[field].is_null() {
            ensure(uint(&x[field], 256) == Some(actual), "AUTH_OP_MISMATCH", format!("{field} differs"))?;
        }
    }
    if !x["blockNumber"].is_null() {
        let block = eip712::uint_u64(&x["blockNumber"], 64)
            .ok_or(("AUTH_EXPECTATION".to_owned(), "invalid inclusion block".to_owned()))?;
        ensure(block <= op.deadline_block, "AUTH_EXPIRED", "inclusion block is after deadlineBlock")?;
    }
    let signature = authorization["signature"].as_str().and_then(parse_signature)
        .ok_or(("SIGNATURE_MALFORMED".to_owned(), "signature is not 65 bytes".to_owned()))?;
    let signer = recover(&hashes.digest, &signature).map_err(|code| (code.to_owned(), "signature rejected".to_owned()))?;
    *recovered_out = Some(signer);
    ensure(Some(signer) == x["signer"].as_str().and_then(parse_address), "AUTH_WRONG_SIGNER",
        "recovered signer is not the anchored Engine signer for this epoch")
}

// ---------------------------------------------------------------------------------------------------------------
// Governance evidence

struct Mapping {
    agent_id: String,
    account: Address,
    seat_index: usize,
    seat_custody: Address,
    operator: Address,
    broadcaster: Address,
}

struct Report {
    checks: Vec<Value>,
    not_evaluated: Vec<Value>,
    settlements: Vec<Value>,
    refusals: Vec<Value>,
    legacy: Value,
    authorization_class: &'static str,
}

impl Report {
    fn pass(&mut self, id: &str, detail: impl Into<String>) {
        self.checks.push(json!({"id": id, "status": "PASS", "detail": detail.into()}));
    }

    fn not_evaluated(&mut self, id: &str, reason: &str) {
        self.not_evaluated.push(json!({"id": id, "status": "NOT_EVALUATED", "reason": reason}));
    }
}

fn parse_file(files: &EvidenceFiles, name: &str, required: bool) -> R<Option<Value>> {
    match files.get(name) {
        Some(bytes) => serde_json::from_slice(bytes).map(Some)
            .map_err(|error| ("GOV_INPUT_JSON".to_owned(), format!("{name}: {error}"))),
        None if required => fail("GOV_INPUT_MISSING", format!("{name} is required")),
        None => Ok(None),
    }
}

/// `--verify-governance-evidence <directory>`: reads the fixed file names (anchor.json, governed-u2-local.json,
/// agent-provisioning.json; optional targeted-denials.json, unassociated-account-probe.json,
/// provisional-eip191-vectors.json, engine-authorizations.json).
pub fn verify_governance_directory(dir: &Path) -> Value {
    read_governance_directory(dir, None)
}

/// Verify canonical evidence using separately obtained SHA-256 pins, encoded as 64 lowercase hex digits.
pub fn verify_captured_governance_directory(
    dir: &Path, capture: &Path, anchor_sha256: &str, capture_sha256: &str,
) -> Value {
    let bytes = match std::fs::File::open(capture).and_then(|file| {
        use std::io::Read;
        let mut bytes = Vec::new();
        file.take(super::model::MAX_CAPTURE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    }) {
        Ok(bytes) if bytes.len() <= super::model::MAX_CAPTURE_BYTES => bytes,
        _ => return json!({"ok": false, "error": {"code": "GOV_CAPTURE_INPUT", "reason": "capture unreadable or too large"}}),
    };
    read_governance_directory(dir, Some((&bytes, anchor_sha256, capture_sha256)))
}

fn read_governance_directory(dir: &Path, captured: Option<(&[u8], &str, &str)>) -> Value {
    let mut files = EvidenceFiles::new();
    for name in FILES {
        let path = dir.join(name);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.len() > MAX_FILE_BYTES => return json!({"ok": false, "error": {"code": "GOV_INPUT_SIZE",
                "reason": format!("{name} exceeds the size limit")}}),
            Ok(_) => match std::fs::read(&path) {
                Ok(bytes) => { files.insert(name.to_owned(), bytes); }
                Err(error) => return json!({"ok": false, "error": {"code": "GOV_INPUT", "reason": error.to_string()}}),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return json!({"ok": false, "error": {"code": "GOV_INPUT", "reason": error.to_string()}}),
        }
    }
    let output = match captured {
        Some((bytes, anchor_pin, capture_pin)) => verify_captured_governance_evidence(&files, bytes, anchor_pin, capture_pin),
        None => verify_governance_evidence(&files),
    };
    json!({"ok": true, "output": output})
}

pub fn verify_governance_evidence(files: &EvidenceFiles) -> Value {
    governance_report(files, None)
}

/// The caller supplies the independent pins. Capture data is evaluated under the trusted RPC model.
pub fn verify_captured_governance_evidence(
    files: &EvidenceFiles, capture: &[u8], anchor_sha256: &str, capture_sha256: &str,
) -> Value {
    governance_report(files, Some((capture, anchor_sha256, capture_sha256)))
}

fn governance_report(files: &EvidenceFiles, captured: Option<(&[u8], &str, &str)>) -> Value {
    let inputs: BTreeMap<_, _> = files.iter().filter(|(name, _)| FILES.contains(&name.as_str()))
        .map(|(name, bytes)| (name.clone(), json!(sha256_hex(bytes)))).collect();
    let mut report = Report { checks: Vec::new(), not_evaluated: Vec::new(), settlements: Vec::new(),
        refusals: Vec::new(), legacy: Value::Null, authorization_class: "UNDETERMINED" };
    let result = (|| {
        let capture = captured.map(|(bytes, anchor_pin, capture_pin)| {
            ensure(files.get(ANCHOR_FILE).is_some_and(|anchor| sha256_hex(anchor) == anchor_pin),
                "GOV_ANCHOR_PIN", "the caller's SHA-256 does not match anchor.json")?;
            ensure(bytes.len() <= super::model::MAX_CAPTURE_BYTES && sha256_hex(bytes) == capture_pin,
                "GOV_CAPTURE_PIN", "capture size or SHA-256 differs from the caller's pinned capture")?;
            GovernedCapture::parse(bytes)
        }).transpose()?;
        verify_inner(files, &mut report, capture.as_ref())
    })();
    let (overall, refusal) = match &result {
        Err((code, detail)) => ("REFUSED", json!({"code": code, "detail": detail})),
        Ok(()) if report.authorization_class == "LEGACY_PROVISIONAL_EIP191" => ("LEGACY_PROVISIONAL", Value::Null),
        Ok(()) => ("GOVERNED_CANONICAL_CAPTURE_VERIFIED", Value::Null),
    };
    if result.is_err() {
        report.settlements.clear();
        report.refusals.clear();
    }
    if captured.is_none() {
        report.not_evaluated("CHAIN_CAPTURE", "no independently pinned chain capture supplied");
        report.not_evaluated("ANCHOR_APPROVAL", "no independently supplied governance anchor pin");
    }
    report.not_evaluated("CHAIN_FINALITY", "the trusted capture model does not prove block or receipt roots, finality or EVM execution");
    json!({
        "format": GOVERNANCE_REPORT_FORMAT,
        "evidenceProfile": GOVERNANCE_EVIDENCE_FORMAT,
        "overall": overall,
        "refusal": refusal,
        "authorizationClass": report.authorization_class,
        "execution": "EXECUTION_NOT_VERIFIED",
        "inputs": inputs,
        "captureSha256": captured.map(|(_, _, pin)| pin),
        "checks": report.checks,
        "settlements": report.settlements,
        "refusals": report.refusals,
        "legacyAuthorization": report.legacy,
        "notEvaluated": report.not_evaluated,
    })
}

fn verify_inner(files: &EvidenceFiles, report: &mut Report, capture: Option<&GovernedCapture>) -> R<()> {
    let anchor = parse_file(files, ANCHOR_FILE, true)?.expect("required");
    let sidecar = parse_file(files, SIDECAR_FILE, true)?.expect("required");
    let provisioning = parse_file(files, PROVISIONING_FILE, true)?.expect("required");
    let denials = parse_file(files, DENIALS_FILE, false)?;
    let probe = parse_file(files, PROBE_FILE, false)?;
    let legacy_vectors = parse_file(files, LEGACY_VECTORS_FILE, false)?;
    let authorizations = parse_file(files, AUTHORIZATIONS_FILE, false)?;

    // ---- anchor ----
    ensure(anchor["format"] == GOVERNANCE_EVIDENCE_FORMAT, "GOV_ANCHOR_FORMAT", "anchor format")?;
    let chain_id = anchor["chainId"].as_u64().ok_or(("GOV_ANCHOR_SCHEMA".to_owned(), "chainId".to_owned()))?;
    let adapter = address(&anchor["adapter"], "GOV_ANCHOR_SCHEMA", "adapter")?;
    let authority = address(&anchor["authority"], "GOV_ANCHOR_SCHEMA", "authority")?;
    let attempt_id = word(&anchor["attemptId"], "GOV_ANCHOR_SCHEMA", "attemptId")?;
    let binding_digest = word(&anchor["bindingDigest"], "GOV_ANCHOR_SCHEMA", "bindingDigest")?;
    let signer = address(&anchor["engineSigner"]["address"], "GOV_ANCHOR_SCHEMA", "engineSigner.address")?;
    let epoch = anchor["engineSigner"]["epoch"].as_u64().filter(|e| *e >= 1)
        .ok_or(("GOV_ANCHOR_SCHEMA".to_owned(), "engineSigner.epoch must be >= 1".to_owned()))?;
    let revoked: BTreeSet<u64> = anchor["engineSigner"]["revokedEpochs"].as_array()
        .ok_or(("GOV_ANCHOR_SCHEMA".to_owned(), "engineSigner.revokedEpochs".to_owned()))?
        .iter().map(|entry| entry.as_u64().filter(|e| *e > 0 && *e < epoch)
            .ok_or(("GOV_ANCHOR_SCHEMA".to_owned(), "revokedEpochs must refer to older, nonzero epochs".to_owned())))
        .collect::<R<_>>()?;
    ensure(chain_id != 0 && adapter != [0; 20] && authority != [0; 20] && signer != [0; 20]
        && attempt_id != [0; 32] && binding_digest != [0; 32], "GOV_ANCHOR_SCHEMA", "zero anchor identity")?;
    let policy = &anchor["permissionPolicy"];
    let role_hash = word(&policy["roleHash"], "GOV_ANCHOR_SCHEMA", "permissionPolicy.roleHash")?;
    let selectors: Vec<String> = policy["marketSelectors"].as_array()
        .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_ascii_lowercase)).collect()).unwrap_or_default();
    ensure(selectors.len() == 4, "GOV_ANCHOR_SCHEMA", "permissionPolicy.marketSelectors must list 4 selectors")?;
    ensure(policy["handlerSelector"] == "0xde0df793", "GOV_ANCHOR_SCHEMA",
        "handlerSelector must be the official requestAndApproveExecution 0xde0df793")?;
    let legacy_set: Vec<String> = METHODS.iter().map(|m| format!("0x{}", hex::encode(legacy_selector(m)))).collect();
    let canonical_set: Vec<String> = METHODS.iter().map(|m| format!("0x{}", hex::encode(canonical_selector(m)))).collect();
    let legacy_policy = if selectors == legacy_set {
        true
    } else if selectors == canonical_set {
        false
    } else {
        return fail("GOV_SELECTOR_UNKNOWN", "anchored selectors are neither the canonical nor the legacy typed methods");
    };
    ensure(policy["treasuryPermissions"] == "NONE", "GOV_ANCHOR_SCHEMA", "treasury grant outside market policy")?;
    let mechanism = sidecar["engineAuthorization"]["mechanism"].as_str().unwrap_or_default();
    ensure(if legacy_policy { mechanism.contains("EIP-191") } else { mechanism == "EIP712_ENGINE_SWAP_AUTHORIZATION_V1" },
        "GOV_SELECTOR_UNKNOWN",
        "the anchored selectors and the evidence signature mechanism disagree")?;
    let adapter_code_hash = if anchor["adapterCodeHash"].is_null() && legacy_policy {
        None
    } else {
        let code_hash = word(&anchor["adapterCodeHash"], "GOV_ADAPTER_CODE_HASH", "adapterCodeHash")?;
        ensure(code_hash != [0; 32] && code_hash != keccak(&[]), "GOV_ADAPTER_CODE_HASH", "empty adapter runtime code")?;
        Some(code_hash)
    };
    let mut mappings = Vec::new();
    for entry in anchor["accounts"].as_array().ok_or(("GOV_ANCHOR_SCHEMA".to_owned(), "accounts".to_owned()))? {
        mappings.push(Mapping {
            agent_id: entry["agentId"].as_str().unwrap_or_default().to_owned(),
            account: address(&entry["account"], "GOV_ANCHOR_SCHEMA", "accounts[].account")?,
            seat_index: entry["seatIndex"].as_u64().filter(|seat| u8::try_from(*seat).is_ok()).ok_or(("GOV_ANCHOR_SCHEMA".to_owned(), "seatIndex".to_owned()))? as usize,
            seat_custody: address(&entry["seatCustody"], "GOV_ANCHOR_SCHEMA", "accounts[].seatCustody")?,
            operator: address(&entry["operator"], "GOV_ANCHOR_SCHEMA", "accounts[].operator")?,
            broadcaster: address(&entry["broadcaster"], "GOV_ANCHOR_SCHEMA", "accounts[].broadcaster")?,
        });
    }
    ensure(mappings.iter().all(|m| !m.agent_id.is_empty()
        && [m.account, m.seat_custody, m.operator, m.broadcaster].iter().all(|a| *a != [0; 20])),
        "GOV_ANCHOR_SCHEMA", "empty association identity")?;
    let unique = |f: &dyn Fn(&Mapping) -> Vec<u8>| mappings.iter().map(f).collect::<BTreeSet<_>>().len() == mappings.len();
    ensure(!mappings.is_empty() && unique(&|m| m.account.to_vec()) && unique(&|m| vec![m.seat_index as u8])
        && unique(&|m| m.seat_custody.to_vec()) && unique(&|m| m.agent_id.as_bytes().to_vec()), "GOV_ANCHOR_SCHEMA",
        "Account, Seat index, Seat custody and Agent must each be unique in the anchored mapping")?;
    report.pass("ANCHOR_SCHEMA", format!("{} Account↔Seat↔Agent entries, signer epoch {epoch}", mappings.len()));
    if let Some(observed) = sidecar["deployment"].get("adapterCodeHash") {
        ensure(Some(word(observed, "GOV_ADAPTER_CODE_HASH", "deployment.adapterCodeHash")?) == adapter_code_hash,
            "GOV_ADAPTER_CODE_HASH", "sidecar adapter code hash differs from the anchor")?;
    }
    if capture.is_none() {
        report.not_evaluated("ADAPTER_CODE_HASH", "runtime bytecode requires an independent capture");
    }

    // ---- deployment ----
    ensure(sidecar["chainId"].as_u64() == Some(chain_id), "GOV_CHAIN", "sidecar chainId differs from the anchor")?;
    let deployment = &sidecar["deployment"];
    let b = &deployment["binding"];
    ensure(address(&deployment["adapter"], "GOV_ADAPTER", "deployment.adapter")? == adapter
        && address(&b["swapOperator"], "GOV_ADAPTER", "binding.swapOperator")? == adapter, "GOV_ADAPTER",
        "deployment adapter / admitted swapOperator is not the anchored adapter")?;
    ensure(address(&deployment["authority"], "GOV_AUTHORITY", "deployment.authority")? == authority
        && address(&b["authority"], "GOV_AUTHORITY", "binding.authority")? == authority, "GOV_AUTHORITY",
        "authority differs from the anchor")?;
    ensure(word(&deployment["attemptId"], "GOV_ATTEMPT_MISMATCH", "attemptId")? == attempt_id, "GOV_ATTEMPT_MISMATCH",
        "deployment attemptId differs from the anchor")?;
    let binding = parse_binding(b)?;
    ensure(binding.attempt_id == attempt_id && binding.chain_id == chain_id, "GOV_ATTEMPT_MISMATCH",
        "binding attempt/chain differ from the anchor")?;
    let recomputed = binding.digest();
    ensure(recomputed == binding_digest && word(&deployment["bindingDigest"], "GOV_BINDING_DIGEST", "bindingDigest")?
        == binding_digest, "GOV_BINDING_DIGEST", "recomputed ExecutionBindingV2 digest differs from the anchor")?;
    report.pass("BINDING_DIGEST", format!("ExecutionBindingV2 recomputed from 27 fields = {}", hex_word(&recomputed)));
    let seats: Vec<Address> = deployment["seats"].as_array().ok_or(("GOV_SEATS".to_owned(), "seats".to_owned()))?
        .iter().map(|s| address(s, "GOV_SEATS", "seat")).collect::<R<_>>()?;
    ensure(seats_hash(&seats) == binding.seats_hash, "GOV_SEATS", "seatsHash is not the hash of the admitted Seats")?;
    let pools = [binding.pool_key(true), binding.pool_key(false)];
    for (name, key) in [("rawPool", pools[0]), ("partPool", pools[1])] {
        let pool = &deployment[name];
        ensure(word(&pool["poolId"], "GOV_POOL_ID", name)? == key.id()
            && address(&pool["currency0"], "GOV_POOL_ID", name)? == key.currency0
            && address(&pool["currency1"], "GOV_POOL_ID", name)? == key.currency1
            && address(&pool["hooks"], "GOV_POOL_ID", name)? == key.hooks
            && pool["fee"].as_u64() == Some(key.fee.into()) && pool["tickSpacing"].as_i64() == Some(key.tick_spacing.into()),
            "GOV_POOL_ID", format!("{name} is not the binding's market PoolKey"))?;
    }
    report.pass("DEPLOYMENT", "adapter, authority, attempt, seatsHash and both PoolIds recomputed and anchored");

    // ---- signer and epoch ----
    let engine = &sidecar["engineAuthorization"];
    ensure(address(&engine["signer"], "GOV_WRONG_SIGNER", "engineAuthorization.signer")? == signer, "GOV_WRONG_SIGNER",
        "evidence Engine signer is not the anchored signer")?;
    let observed_epoch = engine["signerEpoch"].as_u64();
    ensure(legacy_policy || observed_epoch.is_some(), "GOV_WRONG_EPOCH", "canonical evidence requires signerEpoch")?;
    match observed_epoch {
        Some(observed) => {
            ensure(observed != 0 && !revoked.contains(&observed), "GOV_REVOKED_EPOCH", "evidence epoch is revoked or 0")?;
            ensure(observed >= epoch, "GOV_STALE_EPOCH", "evidence epoch is older than the anchored active epoch")?;
            ensure(observed == epoch, "GOV_WRONG_EPOCH", "evidence epoch is not the anchored active epoch")?;
            report.pass("SIGNER_EPOCH", format!("signer and epoch {observed} match the anchor"));
        }
        None => report.not_evaluated("SIGNER_EPOCH",
            "legacy fixture adapter has no signer epoch; only the signer address is compared"),
    }
    report.authorization_class = if legacy_policy { "LEGACY_PROVISIONAL_EIP191" } else { "CANONICAL_EIP712_V1" };
    ensure(legacy_policy || capture.is_some(), "GOV_CAPTURE_REQUIRED", "canonical evidence requires a separately pinned capture")?;
    let chain = capture.map(|capture| capture.bind(&anchor, &binding, &seats, adapter_code_hash)).transpose()?;
    if chain.is_some() {
        report.pass("ADAPTER_CODE_HASH", "captured admission and end runtime hashes match the anchor");
    }
    report.pass("SIGNER", format!("Engine signer {} matches the anchor", hex_address(&signer)));

    // ---- mapping and permission policy ----
    let agents = provisioning["agents"].as_array().ok_or(("GOV_MAPPING".to_owned(), "agents".to_owned()))?;
    let setup = sidecar["setup"].as_array().ok_or(("GOV_MAPPING".to_owned(), "setup".to_owned()))?;
    ensure(provisioning["chainId"].as_u64() == Some(chain_id) && agents.len() == mappings.len()
        && setup.len() == mappings.len(), "GOV_MAPPING", "provisioning/setup Account count differs from the anchor")?;
    for m in &mappings {
        let account = json!(hex_address(&m.account));
        let agent = agents.iter().find(|a| same_address(&a["account"], &account))
            .ok_or(("GOV_MAPPING".to_owned(), format!("{} is not provisioned", hex_address(&m.account))))?;
        let gov = &agent["u2Governance"];
        let custody = json!(hex_address(&m.seat_custody));
        let operator = json!(hex_address(&m.operator));
        ensure(agent["agentId"] == m.agent_id.as_str() && same_address(&agent["operator"], &operator)
            && same_address(&agent["broadcaster"], &json!(hex_address(&m.broadcaster)))
            && gov["seatIndex"].as_u64() == Some(m.seat_index as u64) && same_address(&gov["u2KeylessSeatCustody"], &custody)
            && seats.get(m.seat_index) == Some(&m.seat_custody)
            && word(&gov["attemptId"], "GOV_MAPPING", "attemptId")? == attempt_id
            && word(&gov["bindingDigest"], "GOV_MAPPING", "bindingDigest")? == binding_digest
            && same_address(&gov["associationReadback"]["account"], &account)
            && same_address(&gov["associationReadback"]["seatCustody"], &custody)
            && same_address(&gov["associationReadback"]["operator"], &operator)
            && gov["associationReadback"]["configured"] == true, "GOV_MAPPING",
            format!("Account↔Seat↔Agent association for {} differs from the anchor", m.agent_id))?;
        let s = setup.iter().find(|s| same_address(&s["account"], &account))
            .ok_or(("GOV_MAPPING".to_owned(), format!("{} has no sidecar setup", m.agent_id)))?;
        ensure(s["agentId"] == m.agent_id.as_str() && s["seatIndex"].as_u64() == Some(m.seat_index as u64)
            && same_address(&s["keylessU2Seat"], &custody) && same_address(&s["operator"], &operator)
            && same_address(&s["associationReadback"]["seatAccount"], &custody)
            && s["associationReadback"]["configured"] == true, "GOV_MAPPING",
            format!("sidecar setup for {} differs from the anchor", m.agent_id))?;
        let perms = &agent["marketPermissions"];
        let adapter_value = json!(hex_address(&adapter));
        let targets_ok = |v: &Value| v.as_array().is_some_and(|rows| rows.len() == 4 && rows.iter()
            .all(|row| row.as_array().is_some_and(|t| t.len() == 1 && same_address(&t[0], &adapter_value))));
        let one_operator = |v: &Value| v.as_array().is_some_and(|ops| ops.len() == 1 && same_address(&ops[0], &operator));
        let guard: Vec<String> = gov["guardTargetSelectors"].as_array()
            .map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_ascii_lowercase)).collect()).unwrap_or_default();
        ensure(word(&perms["roleHash"], "GOV_PERMISSION_POLICY", "roleHash")? == role_hash
            && same_address(&perms["adapter"], &adapter_value) && one_operator(&perms["operatorReadback"])
            && one_operator(&gov["operatorReadback"]) && targets_ok(&perms["selectorTargetsReadback"])
            && targets_ok(&gov["guardTargetReadback"]) && guard == selectors
            && agent["treasuryPermissions"].as_str().is_some_and(|t| t.starts_with("NONE")), "GOV_PERMISSION_POLICY",
            format!("permission/role policy for {} differs from the anchor", m.agent_id))?;
    }
    report.pass("MAPPING", format!("{} Accounts: provisioning, association readback and sidecar setup agree", mappings.len()));
    report.pass("PERMISSION_POLICY", "role hash, single operator, 4 selectors each targeting only the adapter, no treasury");

    // ---- settlements ----
    let results = sidecar["results"].as_array().ok_or(("GOV_SETTLEMENT".to_owned(), "results".to_owned()))?;
    let receipts = sidecar["receiptVerification"].as_array().ok_or(("GOV_SETTLEMENT".to_owned(), "receipts".to_owned()))?;
    ensure(!results.is_empty() && results.len() == receipts.len(), "GOV_SETTLEMENT",
        "results and receiptVerification must pair one-to-one")?;
    let mut auth_by_tx = BTreeMap::new();
    if let Some(authorizations) = &authorizations {
        ensure(!legacy_policy, "GOV_SELECTOR_UNKNOWN", "canonical authorizations supplied for legacy selectors")?;
        let list = authorizations["authorizations"].as_array()
            .ok_or(("GOV_AUTH_SCHEMA".to_owned(), "expected authorizations array".to_owned()))?;
        ensure(list.len() == results.len(), "GOV_AUTH_MISSING", "authorizations must pair one-to-one with settlements")?;
        for auth in list {
            let tx = word(&auth["transactionHash"], "GOV_AUTH_SCHEMA", "authorization transactionHash")?;
            ensure(auth_by_tx.insert(tx, auth).is_none(), "GOV_AUTH_DUPLICATE", "authorization transaction hash repeated")?;
        }
    }
    let mut reserves = [(binding.raw_genesis_qty, binding.raw_genesis_mgc), (binding.part_genesis_qty, binding.part_genesis_mgc)];
    let mut keys = BTreeSet::new();
    let mut hashes = BTreeSet::new();
    let mut last_position = None;
    let mut ledger_ids = BTreeSet::new();
    let mut shared_ordinal = 0u128;
    let mut shocks = chain.as_ref().map(|chain| chain.shocks.iter().peekable());
    let mut canonical_verified = 0usize;
    for (index, (row, receipt)) in results.iter().zip(receipts).enumerate() {
        let at = |what: &str| format!("results[{index}]: {what}");
        let key = word(&row["logicalKey"], "GOV_SETTLEMENT", &at("logicalKey"))?;
        ensure(keys.insert(key), "GOV_DUPLICATE_LOGICAL_KEY", at("logical key already settled"))?;
        let tx = word(&row["transactionHash"], "GOV_SETTLEMENT", &at("transactionHash"))?;
        ensure(hashes.insert(tx), "GOV_DUPLICATE_TRANSACTION", at("transaction hash repeated"))?;
        let account = address(&row["account"], "GOV_SETTLEMENT", &at("account"))?;
        let m = mappings.iter().find(|m| m.account == account)
            .ok_or(("GOV_UNASSOCIATED_ACCOUNT".to_owned(), at("Account is not in the anchored mapping")))?;
        ensure(row["seat"].as_u64() == Some(m.seat_index as u64)
            && address(&row["seatCustodyAddress"], "GOV_SETTLEMENT", &at("seatCustodyAddress"))? == m.seat_custody,
            "GOV_WRONG_SEAT", at("Seat is not the Account's anchored Seat"))?;
        ensure(address(&row["operator"], "GOV_SETTLEMENT", &at("operator"))? == m.operator
            && address(&row["broadcaster"], "GOV_SETTLEMENT", &at("broadcaster"))? == m.broadcaster,
            "GOV_WRONG_OPERATOR", at("operator/broadcaster differ from the anchor"))?;
        ensure(word(&row["attemptId"], "GOV_ATTEMPT_MISMATCH", &at("attemptId"))? == attempt_id, "GOV_ATTEMPT_MISMATCH",
            at("attemptId differs from the anchor"))?;
        ensure(word(&row["bindingDigest"], "GOV_BINDING_MISMATCH", &at("bindingDigest"))? == binding_digest,
            "GOV_BINDING_MISMATCH", at("bindingDigest differs from the anchor"))?;
        ensure(address(&row["target"], "GOV_SETTLEMENT", &at("target"))? == adapter, "GOV_ADAPTER", at("target"))?;
        let method = row["direction"].as_str().unwrap_or_default();
        let direction = METHODS.iter().position(|d| *d == method)
            .ok_or(("GOV_SETTLEMENT".to_owned(), at("unknown direction")))?;
        ensure(row["accountSelector"].as_str().map(str::to_ascii_lowercase).as_deref() == Some(selectors[direction].as_str()),
            "GOV_SELECTOR", at("Account call selector is not the anchored typed method"))?;
        let ordinal = number(&row["ordinal"], "GOV_SETTLEMENT", &at("ordinal"))?;
        let block = eip712::uint_u64(&row["blockNumber"], 64)
            .ok_or(("GOV_SETTLEMENT".to_owned(), at("invalid blockNumber")))?;
        let block_hash = word(&row["blockHash"], "GOV_SETTLEMENT", &at("blockHash"))?;
        let position = match &chain {
            Some(chain) => chain.position(&tx, block, &block_hash)?,
            None => (block, 0),
        };
        ensure(last_position.is_none_or(|previous| position > previous), "GOV_ORDER", at("settlements out of chain order"))?;
        last_position = Some(position);
        if let Some(shocks) = &mut shocks {
            while shocks.peek().is_some_and(|shock| shock.position < position) {
                let shock = shocks.next().expect("peeked shock");
                ensure(keys.insert(shock.event.logical_key), "GOV_DUPLICATE_LOGICAL_KEY", "shock logical key already settled")?;
                shock.apply(&mut shared_ordinal, &mut reserves)?;
            }
        }
        shared_ordinal += 1;
        ensure(ordinal == shared_ordinal, "GOV_ORDINAL_GAP", at("shared ordinals must be contiguous from 1"))?;
        let amount_in = number(&row["amountIn"], "GOV_SETTLEMENT", &at("amountIn"))?;
        let amount_out = number(&row["amountOut"], "GOV_SETTLEMENT", &at("amountOut"))?;

        // Account terminal outcome, by Account emitter.
        let outcomes = &row["accountOutcomes"];
        let outer_success = match &chain {
            Some(chain) => Some(chain.receipt(&tx)?.status == 1),
            None => Some(true),
        };
        let class = classify_account_outcome(outer_success, outcomes, &hex_address(&account),
            row["u2EventsInSameReceipt"] == true);
        if matches!(class, "FAILED_SUBMISSION" | "INCONSISTENT_OUTCOME")
            && outcomes.as_array().is_some_and(|events| events.iter().any(|event|
                same_address(&event["address"], &row["account"]) && event["status"].as_u64() == Some(STATUS_FAILED)))
        {
            return fail("GOV_FAILED_SUBMISSION_NOT_SETTLEMENT",
                at("outer success with Account FAILED=6 is a failed submission, not an economic settlement"));
        }
        ensure(class == "ECONOMIC_SETTLEMENT", "GOV_ACCOUNT_OUTCOME", at(&format!("classified {class}")))?;
        let outcome = outcomes.as_array().into_iter().flatten()
            .find(|outcome| same_address(&outcome["address"], &row["account"])
                && outcome["status"].as_u64() == Some(STATUS_COMPLETED))
            .ok_or(("GOV_ACCOUNT_OUTCOME".to_owned(), at("missing terminal outcome")))?;
        let ledger_id = uint(&outcome["txId"], 256).filter(|id| !id.is_zero())
            .ok_or(("GOV_ACCOUNT_OUTCOME".to_owned(), at("invalid Account ledger ID")))?;
        ensure(ledger_ids.insert((account, ledger_id)), "GOV_ACCOUNT_OUTCOME", at("Account ledger ID repeated"))?;
        ensure(same_address(&outcome["address"], &json!(hex_address(&account))), "GOV_ACCOUNT_EMITTER",
            at("Account outcome not emitted by the Account"))?;
        ensure(outcome["functionHash"] == row["accountSelector"]
            && address(&outcome["requester"], "GOV_ACCOUNT_OUTCOME", &at("requester"))? == m.operator
            && address(&outcome["target"], "GOV_ACCOUNT_OUTCOME", &at("target"))? == adapter
            && word(&outcome["operationType"], "GOV_ACCOUNT_OUTCOME", &at("operationType"))? == operation_type(method),
            "GOV_ACCOUNT_OUTCOME",
            at("Account outcome selector/requester/target"))?;
        let result = hex_bytes(&outcome["result"]).ok_or(("GOV_ACCOUNT_RESULT".to_owned(), at("result bytes")))?;
        ensure(result.len() == 64 && U256::from_be_slice(&result[..32]) == U256::from(amount_in)
            && U256::from_be_slice(&result[32..]) == U256::from(amount_out), "GOV_ACCOUNT_RESULT",
            at("Account result does not decode to (amountIn, amountOut)"))?;
        match outcome["resultHash"].as_str() {
            Some(observed) => ensure(observed.eq_ignore_ascii_case(&hex_word(&account_result_hash(&result))),
                "GOV_RESULT_HASH", at("resultHash is not keccak256(result) (zero for empty)"))?,
            None if chain.is_none() && !report.not_evaluated.iter().any(|row| row["id"] == "ACCOUNT_RESULT_HASH") =>
                report.not_evaluated("ACCOUNT_RESULT_HASH", "one or more sidecar outcomes omit resultHash and have no capture"),
            None => {}
        }
        // Same receipt: adapter, Custodian and Hook events.
        ensure(receipt["transactionHash"] == row["transactionHash"] && receipt["blockNumber"] == row["blockNumber"]
            && receipt["blockHash"] == row["blockHash"] && receipt["accountOutcome"] == *outcome
            && receipt["sameTransaction"] == true && row["u2EventsInSameReceipt"] == true, "GOV_RECEIPT_MISMATCH",
            at("receipt record differs from the settlement row"))?;
        let payload = word(&row["payloadCommitment"], "GOV_SETTLEMENT", &at("payloadCommitment"))?;
        let event_ok = |e: &Value| word(&e["logicalKey"], "x", "x").ok() == Some(key)
            && word(&e["payloadCommitment"], "x", "x").ok() == Some(payload)
            && e["seat"].as_u64() == Some(m.seat_index as u64)
            && number(&e["amountIn"], "x", "x").ok() == Some(amount_in)
            && number(&e["amountOut"], "x", "x").ok() == Some(amount_out);
        let adapter_event = &receipt["governedOperation"];
        ensure(event_ok(adapter_event) && word(&adapter_event["attemptId"], "x", "x").ok() == Some(attempt_id)
            && word(&adapter_event["bindingDigest"], "x", "x").ok() == Some(binding_digest)
            && address(&adapter_event["account"], "x", "x").ok() == Some(account)
            && address(&adapter_event["operator"], "x", "x").ok() == Some(m.operator)
            && number(&adapter_event["ordinal"], "x", "x").ok() == Some(ordinal)
            && adapter_event["direction"].as_u64() == Some(direction as u64), "GOV_ADAPTER_EVENT",
            at("adapter GovernedOperation event differs"))?;
        let resource = if direction < 2 { binding.raw } else { binding.part };
        let buy = direction % 2 == 0;
        let (token_in, token_out) = if buy { (binding.gc, resource) } else { (resource, binding.gc) };
        let custodian = &receipt["settlementEvent"];
        ensure(event_ok(custodian) && number(&custodian["ordinal"], "x", "x").ok() == Some(ordinal)
            && address(&custodian["tokenIn"], "x", "x").ok() == Some(token_in)
            && address(&custodian["tokenOut"], "x", "x").ok() == Some(token_out), "GOV_CUSTODIAN_EVENT",
            at("Custodian settlement event differs"))?;
        let hook = &receipt["operationSettledEvent"];
        ensure(event_ok(hook), "GOV_HOOK_EVENT", at("Hook OperationSettled event differs"))?;
        let log = |e: &Value| e["logIndex"].as_u64();
        ensure(matches!((log(hook), log(custodian), log(adapter_event)), (Some(h), Some(c), Some(a)) if h < c && c < a),
            "GOV_EVENT_ORDER", at("expected Hook < Custodian < adapter log order"))?;
        // Canonical U2 identities.
        let turn = hook["turn"].as_u64().filter(|t| *t <= u32::MAX as u64)
            .ok_or(("GOV_HOOK_EVENT".to_owned(), at("turn")))? as u32;
        let intent = hook["intentIndex"].as_u64().filter(|t| *t <= u32::MAX as u64)
            .ok_or(("GOV_HOOK_EVENT".to_owned(), at("intentIndex")))? as u32;
        let recomputed_key = logical_swap_key(chain_id, &binding.hook, &binding.match_domain, &binding.scenario_id, turn,
            m.seat_index as u8, intent);
        ensure(recomputed_key == key, "GOV_LOGICAL_KEY", at("logicalKey is not the recomputed U2 logical key"))?;
        let pool = pools[direction / 2];
        let zero_for_one = token_in == pool.currency0;
        let amount_specified = I256::try_from(amount_in).map(|a| -a)
            .map_err(|_| ("GOV_SETTLEMENT".to_owned(), at("amountIn range")))?;
        let min_out = if legacy_policy {
            // The imported fixture prepared minOut from its quoted (and settled) output.
            U256::from(amount_out)
        } else {
            let found = auth_by_tx.get(&tx).ok_or(("GOV_AUTH_MISSING".to_owned(), at("no Engine authorization recorded")))?;
            let parsed = Authorization::parse(&found["inputs"]).ok_or(("GOV_AUTH_SCHEMA".to_owned(), at("invalid authorization inputs")))?;
            ensure(parsed.op.turn == turn && parsed.op.intent_index == intent, "GOV_AUTH_OP_MISMATCH", at("authorization turn/intent"))?;
            parsed.op.min_out
        };
        ensure(amount_in > 0 && amount_out > 0 && min_out <= U256::from(amount_out), "GOV_SETTLEMENT", at("invalid exact input/output or minOut"))?;
        let recomputed_payload = swap_payload(&key, &pool.id(), zero_for_one, &word_i256(&amount_specified),
            &word_u256(&min_out), &m.seat_custody, &m.seat_custody);
        ensure(recomputed_payload == payload, "GOV_PAYLOAD_COMMITMENT", at("payloadCommitment differs from recomputed U2 payload"))?;
        // Reserves.
        let pool_index = direction / 2;
        let (qty, mgc) = reserves[pool_index];
        let before = (number(&row["reservesBefore"]["qty"], "GOV_RESERVES", &at("reservesBefore"))?,
            number(&row["reservesBefore"]["mgc"], "GOV_RESERVES", &at("reservesBefore"))?);
        ensure(before == (qty, mgc), "GOV_RESERVES", at("reservesBefore is not the previous settlement's reserves"))?;
        let after = if buy {
            (qty.checked_sub(amount_out), mgc.checked_add(amount_in))
        } else {
            (qty.checked_add(amount_in), mgc.checked_sub(amount_out))
        };
        let after = match after { (Some(q), Some(g)) => (q, g), _ => return fail("GOV_RESERVES", at("reserve underflow")) };
        ensure(after == (number(&row["reservesAfter"]["qty"], "GOV_RESERVES", &at("reservesAfter"))?,
            number(&row["reservesAfter"]["mgc"], "GOV_RESERVES", &at("reservesAfter"))?), "GOV_RESERVES",
            at("reservesAfter is not reservesBefore plus the settled amounts"))?;
        reserves[pool_index] = after;
        // Canonical per-operation authorization and its binding to the captured receipt and adapter input.
        let mut authorization_digest = Value::Null;
        if let Some(chain) = &chain {
            chain.check_settlement(&tx, m, &binding, receipt, outcome, &result, ordinal as u64, method)?;
        }
        if !legacy_policy {
            let found = auth_by_tx[&tx];
            let expectation = json!({"chainId": chain_id, "adapter": hex_address(&adapter), "attemptId": hex_word(&attempt_id),
                "bindingDigest": hex_word(&binding_digest), "governedAccount": hex_address(&account),
                "seat": m.seat_index, "signer": hex_address(&signer), "activeEpoch": epoch,
                "revokedEpochs": revoked.iter().collect::<Vec<_>>(), "blockNumber": block.to_string(),
                "gc": hex_address(&binding.gc), "raw": hex_address(&binding.raw), "part": hex_address(&binding.part),
                "hook": hex_address(&binding.hook), "matchDomain": hex_word(&binding.match_domain),
                "scenarioId": hex_word(&binding.scenario_id), "seatCustody": hex_address(&m.seat_custody),
                "logicalKey": hex_word(&key), "payloadCommitment": hex_word(&payload), "ordinal": ordinal.to_string(),
                "expectedAmountIn": amount_in.to_string(), "expectedAmountOut": amount_out.to_string(),
                "expectedPrevQty": qty.to_string(), "expectedPrevMgc": mgc.to_string()});
            ensure(found["functionName"] == method, "GOV_AUTH_METHOD", at("authorization typed method"))?;
            let verdict = check_engine_authorization(found, &expectation);
            if verdict["ok"] != true {
                return fail(&format!("GOV_{}", verdict["code"].as_str().unwrap_or("AUTH")), at(verdict["detail"]
                    .as_str().unwrap_or_default()));
            }
            authorization_digest = verdict["authorization"]["digest"].clone();
            if let Some(claim) = found.get("authorizationDigest") {
                ensure(claim == &authorization_digest, "GOV_AUTH_DIGEST", at("claimed authorization digest differs"))?;
            }
            let signature = found["signature"].as_str().and_then(parse_signature)
                .ok_or(("GOV_AUTH_SCHEMA".to_owned(), at("invalid signature encoding")))?;
            let parsed = Authorization::parse(&found["inputs"])
                .ok_or(("GOV_AUTH_SCHEMA".to_owned(), at("invalid authorization inputs")))?;
            let chain = chain.as_ref().ok_or(("GOV_CAPTURE_REQUIRED".to_owned(), at("canonical capture missing")))?;
            chain.check_authorization(&tx, &parsed.adapter_input(method, &signature), signer, epoch, &revoked)?;
            canonical_verified += 1;
        }
        report.settlements.push(json!({"ordinal": ordinal.to_string(), "transactionHash": hex_word(&tx),
            "classification": class, "agentId": m.agent_id, "account": hex_address(&account), "seat": m.seat_index,
            "direction": method, "logicalKey": hex_word(&key), "amountIn": amount_in.to_string(),
            "amountOut": amount_out.to_string(), "authorizationDigest": authorization_digest}));
    }
    if let Some(shocks) = shocks {
        for shock in shocks {
            ensure(keys.insert(shock.event.logical_key), "GOV_DUPLICATE_LOGICAL_KEY", "shock logical key already settled")?;
            shock.apply(&mut shared_ordinal, &mut reserves)?;
        }
    }
    report.pass("SETTLEMENTS", format!("{} reported Account COMPLETED settlements reconcile with U2 identities, events and reserves; shared ordinal {shared_ordinal}", results.len()));
    if legacy_policy {
        report.not_evaluated("SETTLEMENT_SIGNATURES",
            "sidecar records no per-settlement Engine signature; legacy EIP-191 checked only on separate observed vectors");
    } else {
        ensure(canonical_verified == results.len(), "GOV_AUTH_MISSING",
            "canonical profile requires a verified EIP-712 authorization per settlement")?;
        report.pass("CANONICAL_AUTHORIZATION", format!("{canonical_verified} EIP-712 authorizations recomputed from captured adapter inputs and recovered against transaction-position signer state"));
        report.pass("CHAIN_CAPTURE", "pinned capture matched block and transaction positions, emitters, raw receipts, Account ledger IDs, result hashes and shared ordinals");
        report.not_evaluated("SIGNER_LIFECYCLE", "this profile checks transaction-position observations for one anchored epoch; independent rotation and revocation history is not evaluated");
    }

    // ---- shared ordinal, reserves and custody ----
    let last = shared_ordinal;
    if let Some(chain) = &chain {
        chain.check_final(&hashes, last, reserves)?;
    }
    ensure(number(&sidecar["sharedOrdinalAfter"], "GOV_SHARED_ORDINAL", "sharedOrdinalAfter")? == last,
        "GOV_SHARED_ORDINAL", "shared U2 ordinal after the run differs from the last settlement ordinal")?;
    let final_state = &sidecar["finalProtectedBalanceReadback"];
    for (name, (qty, mgc)) in [("raw", reserves[0]), ("part", reserves[1])] {
        let current = &final_state["currentReserves"][name];
        ensure(number(&current[0], "GOV_RESERVES", name)? == qty && number(&current[1], "GOV_RESERVES", name)? == mgc,
            "GOV_RESERVES", format!("final {name} reserves differ from the chained settlements"))?;
    }
    check_custody(&sidecar, &binding, &reserves)?;
    report.pass("RESERVES_CUSTODY", "final reserves, pool/Custodian deltas, supply conservation and ERC-6909 backing reconcile");

    // ---- refusals ----
    let shared_after = last;
    let mut refusal_records = Vec::new();
    if let Some(d) = &denials {
        ensure(word(&d["attemptId"], "GOV_REFUSAL", "attemptId")? == attempt_id
            && word(&d["bindingDigest"], "GOV_REFUSAL", "bindingDigest")? == binding_digest
            && d["chainId"].as_u64() == Some(chain_id), "GOV_REFUSAL", "denial records are for another attempt")?;
        let records = d["denials"].as_array().ok_or(("GOV_REFUSAL".to_owned(), "missing denials array".to_owned()))?;
        for record in records {
            refusal_records.push(record.clone());
        }
        if d["crossSeat"].is_object() {
            let mut record = d["crossSeat"].clone();
            record["kind"] = json!("crossSeat");
            record["account"] = record["callerAccount"].clone();
            record["outerStatus"] = json!("success");
            refusal_records.push(record);
        }
    }
    if let Some(p) = &probe {
        ensure(word(&p["attemptId"], "GOV_REFUSAL", "attemptId")? == attempt_id, "GOV_REFUSAL", "probe attempt")?;
        refusal_records.push(p["denial"].clone());
    }
    for (index, record) in refusal_records.iter().enumerate() {
        let entry = check_refusal(record, index, &mappings, &selectors, &adapter, &hashes, shared_after)?;
        if let Some(chain) = &chain {
            let tx = word(&record["transactionHash"], "GOV_REFUSAL", "refusal transactionHash")?;
            chain.check_refusal(&tx, &binding, record, &entry)?;
        }
        report.refusals.push(entry);
    }
    if refusal_records.is_empty() {
        report.not_evaluated("REFUSALS", "no refusal records supplied");
    } else {
        report.pass("REFUSALS", format!("{} refusals: no economic application, ordinal {shared_after} and balances \
            unchanged, revert selectors recomputed from error names", refusal_records.len()));
    }

    // ---- legacy observed vectors ----
    if let Some(v) = &legacy_vectors {
        ensure(legacy_policy, "GOV_SELECTOR_UNKNOWN", "legacy EIP-191 vectors supplied for canonical evidence")?;
        report.legacy = check_legacy_vectors(v, chain_id, &adapter, &attempt_id, &binding_digest, &signer, &mappings,
            &binding)?;
        report.pass("LEGACY_SIGNATURES", "observed EIP-191 vectors recomputed and recovered to the anchored signer; \
            LEGACY_PROVISIONAL, not canonical EIP-712");
    } else if legacy_policy {
        report.not_evaluated("LEGACY_SIGNATURES", "no observed legacy vectors supplied");
    }
    Ok(())
}

fn operation_type(method: &str) -> Word {
    keccak(format!("PARTICLECS_U2_{}", method.to_ascii_uppercase()).as_bytes())
}

fn parse_binding(b: &Value) -> R<BindingV2> {
    let w = |k: &str| word(&b[k], "GOV_BINDING_DIGEST", k);
    let a = |k: &str| address(&b[k], "GOV_BINDING_DIGEST", k);
    let n = |k: &str| number(&b[k], "GOV_BINDING_DIGEST", k);
    let small = |k: &str| b[k].as_u64().filter(|v| *v <= u32::MAX as u64).map(|v| v as u32)
        .ok_or(("GOV_BINDING_DIGEST".to_owned(), k.to_owned()));
    Ok(BindingV2 {
        logical_match_id: w("logicalMatchId")?, attempt: small("attempt")?, attempt_id: w("attemptId")?,
        scenario_id: w("scenarioId")?, ruleset_sha256: w("rulesetSha256")?,
        chain_id: b["chainId"].as_u64().ok_or(("GOV_BINDING_DIGEST".to_owned(), "chainId".to_owned()))?,
        match_domain: w("matchDomain")?, first_turn: small("firstTurn")?, pool_manager: a("poolManager")?,
        hook: a("hook")?, router: a("router")?, gc: a("gc")?, raw: a("raw")?, part: a("part")?, vault: a("vault")?,
        controller: a("controller")?, authority: a("authority")?, swap_operator: a("swapOperator")?,
        shock_operator: a("shockOperator")?, shock_schedule_root: w("shockScheduleRoot")?, seats_hash: w("seatsHash")?,
        routes_hash: w("routesHash")?, raw_genesis_qty: n("rawGenesisQty")?, raw_genesis_mgc: n("rawGenesisMgc")?,
        part_genesis_qty: n("partGenesisQty")?, part_genesis_mgc: n("partGenesisMgc")?, gc_supply: n("gcSupply")?,
    })
}

fn check_custody(sidecar: &Value, binding: &BindingV2, reserves: &[(u128, u128); 2]) -> R<()> {
    let tokens = [(binding.gc, None), (binding.raw, Some(0usize)), (binding.part, Some(1))];
    let genesis = [(binding.raw_genesis_qty, binding.raw_genesis_mgc), (binding.part_genesis_qty, binding.part_genesis_mgc)];
    let wide = |x: u128| I256::try_from(x).expect("u128 fits i256");
    for (token, pool) in tokens {
        let token_value = json!(hex_address(&token));
        let find = |list: &Value, key: &str| list.as_array().and_then(|l| l.iter()
            .find(|e| same_address(&e[key], &token_value)).cloned());
        let before = find(&sidecar["protectedCustodyBefore"], "address")
            .ok_or(("GOV_CUSTODY".to_owned(), "protectedCustodyBefore".to_owned()))?;
        let after = find(&sidecar["finalProtectedBalanceReadback"]["tokens"], "token")
            .ok_or(("GOV_CUSTODY".to_owned(), "final tokens".to_owned()))?;
        let backing = find(&sidecar["finalProtectedBalanceReadback"]["erc6909BackingChecks"], "token")
            .ok_or(("GOV_CUSTODY".to_owned(), "erc6909BackingChecks".to_owned()))?;
        let n = |v: &Value| number(v, "GOV_CUSTODY", "balance");
        let pool_delta = match pool {
            Some(i) => wide(reserves[i].0) - wide(genesis[i].0),
            None => (0..2).map(|i| wide(reserves[i].1) - wide(genesis[i].1)).sum(),
        };
        let pm_before = n(&before["poolManager"])?;
        let pm_after = n(&after["poolManagerERC20"])?;
        let cust_before = n(&before["custodian"])?;
        let cust_after = n(&after["custodian"])?;
        let seat_balances = after["keylessSeatBalances"].as_array()
            .ok_or(("GOV_CUSTODY".to_owned(), "missing keylessSeatBalances".to_owned()))?;
        ensure(seat_balances.len() == sidecar["deployment"]["seats"].as_array().map_or(0, Vec::len),
            "GOV_CUSTODY", "seat balance count differs from admitted seats")?;
        let seats = seat_balances.iter().try_fold(I256::ZERO, |total, balance| -> R<I256> {
            Ok(total + wide(n(balance)?))
        })?;
        // DeploymentAuthority fixes the two resource supplies at admission.
        let expected_supply = match pool {
            Some(0) => 16_000,
            Some(_) => 6_000,
            None => binding.gc_supply,
        };
        ensure(wide(pm_after) - wide(pm_before) == pool_delta && wide(cust_after) - wide(cust_before) == -pool_delta
            && wide(cust_after) + wide(pm_after) + seats == wide(n(&after["totalSupply"])?)
            && n(&after["totalSupply"])? == expected_supply
            && n(&after["poolManagerERC6909ClaimForHook"])? == pm_after && n(&backing["expected"])? == pm_after,
            "GOV_CUSTODY", format!("custody for {} does not reconcile", hex_address(&token)))?;
    }
    Ok(())
}

fn error_selector(expected_revert: &str) -> String {
    let name = expected_revert.rsplit('.').next().unwrap_or(expected_revert);
    format!("0x{}", hex::encode(&keccak(name.as_bytes())[..4]))
}

fn check_refusal(record: &Value, index: usize, mappings: &[Mapping], selectors: &[String], adapter: &Address,
    settled: &BTreeSet<Word>, shared_after: u128) -> R<Value> {
    let kind = record["kind"].as_str().unwrap_or("?").to_owned();
    let at = |what: &str| format!("refusal[{index}] {kind}: {what}");
    let tx = word(&record["transactionHash"], "GOV_REFUSAL", &at("transactionHash"))?;
    ensure(!settled.contains(&tx), "GOV_REFUSAL_SETTLED", at("refusal transaction is also a settlement"))?;
    ensure(!record.get("governedOperation").is_some_and(|v| !v.is_null())
        && !record.get("settlementEvent").is_some_and(|v| !v.is_null()), "GOV_REFUSAL_SETTLED",
        at("refusal carries settlement events"))?;
    let failure = record["failureSelector"].as_str().unwrap_or_default().to_ascii_lowercase();
    let selector_check = match record["expectedRevert"].as_str() {
        Some(name) => {
            ensure(error_selector(name) == failure, "GOV_REFUSAL_SELECTOR",
                at("failureSelector is not keccak256 of the expected error"))?;
            "RECOMPUTED"
        }
        None => "NOT_EVALUATED",
    };
    let outer_success = match record["outerStatus"].as_str() {
        Some("success") => Some(true),
        Some("reverted") => Some(false),
        _ => None,
    };
    let account_text = record["account"].as_str().or(record["caller"].as_str()).unwrap_or_default().to_owned();
    let class = classify_account_outcome(outer_success, &record["outcomes"], &account_text, false);
    let account = parse_address(&account_text);
    let mapped = mappings.iter().find(|m| Some(m.account) == account);
    match class {
        "FAILED_SUBMISSION" => {
            let outcome = record["outcomes"].as_array().and_then(|outcomes| outcomes.iter().find(|outcome|
                outcome["address"].as_str().and_then(parse_address) == account && outcome["status"] == STATUS_FAILED))
                .ok_or(("GOV_REFUSAL_OUTCOME".to_owned(), at("missing failed outcome")))?;
            ensure(outcome["result"].as_str().map(str::to_ascii_lowercase).as_deref() == Some(failure.as_str())
                && outcome["functionHash"].as_str().is_some_and(|f| selectors.contains(&f.to_ascii_lowercase()))
                && outcome["target"].as_str().and_then(parse_address) == Some(*adapter), "GOV_REFUSAL_OUTCOME",
                at("Account FAILED outcome does not carry the refusal selector to the adapter"))?;
            if let Some(result_hash) = outcome.get("resultHash") {
                let result = hex_bytes(&outcome["result"]).ok_or(("GOV_REFUSAL_OUTCOME".to_owned(), at("malformed result bytes")))?;
                ensure(word(result_hash, "GOV_RESULT_HASH", "failed resultHash")? == account_result_hash(&result),
                    "GOV_RESULT_HASH", at("failed resultHash differs from result bytes"))?;
            }
            if let Some(m) = mapped {
                ensure(outcome["requester"].as_str().and_then(parse_address) == Some(m.operator),
                    "GOV_REFUSAL_MAPPING", at("requester is not the Account's anchored operator"))?;
            }
            if !record["nonceBefore"].is_null() {
                ensure(number(&record["nonceAfter"], "GOV_REFUSAL", "nonce")?
                    .checked_sub(1).is_some_and(|before| number(&record["nonceBefore"], "GOV_REFUSAL", "nonce").ok() == Some(before)), "GOV_REFUSAL_NONCE",
                    at("a failed submission spends exactly one Account nonce"))?;
            }
        }
        "REVERTED_SUBMISSION" => {
            ensure(record["nonceAfter"] == record["nonceBefore"], "GOV_REFUSAL_NONCE",
                at("an outer revert leaves the Account nonce untouched"))?;
        }
        other => return fail("GOV_REFUSAL_OUTCOME", at(&format!("classified {other}"))),
    }
    // Unassociated probe must really be outside the anchored mapping; other Account refusals inside it.
    if kind == "unassociatedAccount" || kind == "unassociatedCaller" {
        ensure(mapped.is_none(), "GOV_REFUSAL_MAPPING", at("refused caller is in fact associated"))?;
    } else if class == "FAILED_SUBMISSION" {
        ensure(mapped.is_some(), "GOV_REFUSAL_MAPPING", at("Account is not anchored"))?;
    }
    if !record["consumedBefore"].is_null() {
        ensure(record["consumedAfter"] == record["consumedBefore"], "GOV_REFUSAL_STATE_CHANGED",
            at("adapter/hook consumed flags changed"))?;
    }
    ensure(number(&record["sharedOrdinalUnchanged"], "GOV_REFUSAL", &at("sharedOrdinalUnchanged"))? == shared_after,
        "GOV_REFUSAL_STATE_CHANGED", at("shared ordinal moved"))?;
    ensure(!record["balancesBefore"].is_null() || class == "REVERTED_SUBMISSION", "GOV_REFUSAL",
        at("balances not recorded"))?;
    ensure(record["balancesBefore"] == record["balancesAfter"], "GOV_REFUSAL_STATE_CHANGED",
        at("reserves/custody/backing changed"))?;
    Ok(json!({"kind": kind, "transactionHash": hex_word(&tx), "classification": class, "failureSelector": failure,
        "expectedRevertSelector": selector_check, "economicApplication": false}))
}

#[allow(clippy::too_many_arguments)]
fn check_legacy_vectors(v: &Value, chain_id: u64, adapter: &Address, attempt_id: &Word, binding_digest: &Word,
    signer: &Address, mappings: &[Mapping], binding: &BindingV2) -> R<Value> {
    let list = v["vectors"].as_array().filter(|l| !l.is_empty())
        .ok_or(("GOV_LEGACY_SIGNATURE".to_owned(), "vectors".to_owned()))?;
    let mut rows = Vec::new();
    for (index, vector) in list.iter().enumerate() {
        let at = |what: &str| format!("legacy[{index}]: {what}");
        ensure(vector["chainId"].as_u64() == Some(chain_id)
            && address(&vector["adapter"], "GOV_LEGACY_SIGNATURE", "adapter")? == *adapter
            && word(&vector["attemptId"], "GOV_LEGACY_SIGNATURE", "attemptId")? == *attempt_id
            && word(&vector["bindingDigest"], "GOV_LEGACY_SIGNATURE", "bindingDigest")? == *binding_digest,
            "GOV_LEGACY_SIGNATURE", at("domain fields differ from the anchor"))?;
        let account = address(&vector["account"], "GOV_LEGACY_SIGNATURE", "account")?;
        let m = mappings.iter().find(|m| m.account == account)
            .ok_or(("GOV_UNASSOCIATED_ACCOUNT".to_owned(), at("Account not anchored")))?;
        let op = CustodianOp::parse(&vector["op"]).ok_or(("GOV_LEGACY_SIGNATURE".to_owned(), at("op")))?;
        ensure(op.seat as usize == m.seat_index, "GOV_WRONG_SEAT", at("op seat is not the Account's Seat"))?;
        let key = logical_swap_key(chain_id, &binding.hook, &binding.match_domain, &binding.scenario_id, op.turn, op.seat,
            op.intent_index);
        ensure(key == op.logical_key, "GOV_LOGICAL_KEY", at("logicalKey is not recomputed"))?;
        let direction = vector["direction"].as_u64().filter(|d| *d < 4)
            .ok_or(("GOV_LEGACY_SIGNATURE".to_owned(), at("direction")))? as u8;
        let valid_until = uint(&vector["validUntilBlock"], 64)
            .ok_or(("GOV_LEGACY_SIGNATURE".to_owned(), at("validUntilBlock")))?.to::<u64>();
        let (op_hash, body, digest) = eip712::legacy_digest(chain_id, adapter, attempt_id, binding_digest, &account, &op,
            valid_until, direction);
        ensure(vector["opHash"].as_str() == Some(hex_word(&op_hash).as_str())
            && vector["body"].as_str() == Some(hex_word(&body).as_str())
            && vector["digest"].as_str() == Some(hex_word(&digest).as_str()), "GOV_LEGACY_SIGNATURE",
            at("opHash/body/digest differ from the recomputed EIP-191 preimage"))?;
        let signature = vector["signature"].as_str().and_then(parse_signature)
            .ok_or(("GOV_LEGACY_SIGNATURE".to_owned(), at("signature")))?;
        let recovered = recover(&digest, &signature).map_err(|c| ("GOV_LEGACY_SIGNATURE".to_owned(), at(c)))?;
        ensure(recovered == *signer, "GOV_LEGACY_SIGNATURE", at("recovered signer is not the anchored signer"))?;
        rows.push(json!({"transactionHash": vector["transactionHash"], "direction": direction,
            "recoveredSigner": hex_address(&recovered), "digest": hex_word(&digest)}));
    }
    Ok(json!({"scheme": "EIP191_LEGACY_TEST_ONLY", "classification": "LEGACY_PROVISIONAL", "canonical": false,
        "verified": rows.len(), "vectors": rows,
        "note": "observed in a separate pre-refusal snapshot; transaction hashes are not the sidecar settlements"}))
}
