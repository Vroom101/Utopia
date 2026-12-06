//! Trust-anchor issuance: the orchestrator builds the expectation from authorized inputs, never from the bundle.
//!
//! Stage 1 (before the run): from the Match manifest the orchestrator issues and the Ruleset it authorizes, derive
//! the logical Match, the attempt, `scenarioId = keccak256(abi.encode(SCENARIO_TYPEHASH_V1, scenarioSeed))`, the
//! Match domain and the typed manifest and Ruleset digests. The manifest also commits the roster (Seat artifacts and
//! Agent seeds).
//! Stage 2 (after admission, before results): read the admission of exactly that attempt from the authority the
//! orchestrator deployed, require every identity field of the admitted ExecutionBindingV2 to equal stage 1,
//! recompute the binding digest and confirm it in the authority's `attempt(attemptId)` state. TRUSTED_LOCAL_RPC.
//! Seal verifies the signed stages, rereads the completed authority state and records the bundle index digest.

use serde_json::{Value, json};

use super::abi::{self, AttemptAdmitted};
use super::capture::{Reader, data, log_topics, logs, quantity, word};
use super::identity::{self, Address, Word, hex_address, hex_word, parse_address, parse_word, word_u64};
use super::model::{AuthorityView, STATUS_ADMITTED, STATUS_COMPLETED};
use super::rpc::Rpc;
use super::{EXPECTATION_FORMAT, Failure, bundle};
use crate::{codec, retail_digest, retail_document};
use crate::anchor_wire::{self as wire, AckError};
use crate::contract_anchor::AnchorCommands;

pub(crate) const STAGE1_FORMAT: &str = "utopia-contract-expectation-stage1/v1";
pub(crate) const STAGE2_FORMAT: &str = "utopia-contract-expectation-stage2/v1";

fn fail<T>(code: &'static str, locator: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::new(code, locator))
}

fn unsigned<T: TryFrom<u64>>(value: &Value, locator: &str) -> Result<T, Failure> {
    value.as_str().and_then(|text| codec::parse_unsigned::<u64>(text).ok()).and_then(|value| T::try_from(value).ok())
        .ok_or_else(|| Failure::new("ANCHOR_INPUT", locator))
}

fn hex32(text: &str) -> Option<Word> {
    (text.len() == 64 && !text.bytes().any(|byte| byte.is_ascii_uppercase())).then(|| hex::decode(text).ok()?.try_into().ok())?
}

/// Stage 1 from the issued Match manifest and the authorized Ruleset bytes.
pub(crate) fn stage1(manifest: &[u8], ruleset: &[u8], chain_id: u64) -> Result<Value, Failure> {
    let manifest = retail_document("match-manifest", manifest).map_err(|code| Failure::new(code, "match-manifest"))?;
    let rules = retail_document("ruleset", ruleset).map_err(|code| Failure::new(code, "ruleset"))?;
    let manifest_digest = retail_digest(&manifest, "MATCH_MANIFEST", "match-manifest")
        .map_err(|code| Failure::new(code, "match-manifest"))?;
    let ruleset_digest = retail_digest(&rules, "RULESET", "ruleset").map_err(|code| Failure::new(code, "ruleset"))?;
    if manifest["rulesetSha256"].as_str().and_then(hex32) != Some(ruleset_digest) {
        return fail("RULESET_MISMATCH", "match-manifest/rulesetSha256");
    }
    let season: u64 = unsigned(&manifest["seasonId"], "match-manifest/seasonId")?;
    let stage: u8 = unsigned(&manifest["stage"], "match-manifest/stage")?;
    let index: u32 = unsigned(&manifest["matchIndex"], "match-manifest/matchIndex")?;
    let manifest_attempt: u32 = unsigned(&manifest["attempt"], "match-manifest/attempt")?;
    let Some(attempt) = manifest_attempt.checked_sub(1) else { return fail("ANCHOR_INPUT", "match-manifest/attempt") };
    let seed = manifest["scenarioSeed"].as_str().and_then(hex32)
        .ok_or_else(|| Failure::new("ANCHOR_INPUT", "match-manifest/scenarioSeed"))?;
    let logical = identity::logical_match_id(&word_u64(season), stage, index);
    let attempt_id = identity::attempt_id(&logical, attempt);
    let scenario = identity::scenario_id(&seed);
    let domain = identity::match_domain(chain_id, &attempt_id, &scenario, &ruleset_digest);
    Ok(json!({
        "format": STAGE1_FORMAT, "bundleFormat": bundle::FORMAT, "mode": bundle::MODE, "profile": bundle::PROFILE,
        "chainId": chain_id.to_string(), "seasonId": season.to_string(), "seasonWord": hex_word(&word_u64(season)),
        "stage": stage.to_string(), "matchIndex": index.to_string(), "manifestAttempt": manifest_attempt.to_string(),
        "attempt": attempt.to_string(), "firstTurn": "1", "logicalMatchId": hex_word(&logical),
        "attemptId": hex_word(&attempt_id), "scenarioSeedCommitment": hex_word(&seed), "scenarioId": hex_word(&scenario),
        "rulesetSha256": hex::encode(ruleset_digest), "matchDomain": hex_word(&domain),
        "matchManifestSha256": hex::encode(manifest_digest),
        "seats": manifest["seats"].as_array().map_or(0, Vec::len).to_string(),
    }))
}

fn stage_word(stage: &Value, key: &str) -> Result<Word, Failure> {
    stage[key].as_str().and_then(parse_word).ok_or_else(|| Failure::new("ANCHOR_INPUT", format!("stage/{key}")))
}

/// Stage 2: check the admission read from the authority against stage 1. Pure; `stage2_live` does the reads.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stage2(stage1: &Value, stage1_sha256: &str, chain_id: u64, genesis: &Word, authority: &Address,
    admitted: &AttemptAdmitted, admission_tx: &Word, admission_block: u64, view: &AuthorityView) -> Result<Value, Failure> {
    if stage1["format"] != STAGE1_FORMAT || stage1["profile"] != bundle::PROFILE || stage1["mode"] != bundle::MODE {
        return fail("UNSUPPORTED_PROFILE", "stage1");
    }
    let b = &admitted.binding;
    let ruleset = stage1["rulesetSha256"].as_str().and_then(hex32)
        .ok_or_else(|| Failure::new("ANCHOR_INPUT", "stage/rulesetSha256"))?;
    let checks = [
        ("chainId", unsigned::<u64>(&stage1["chainId"], "stage/chainId")? == chain_id && b.chain_id == chain_id),
        ("logicalMatchId", b.logical_match_id == stage_word(stage1, "logicalMatchId")?
            && admitted.logical_match_id == b.logical_match_id),
        ("attempt", u64::from(b.attempt) == unsigned::<u64>(&stage1["attempt"], "stage/attempt")?),
        ("attemptId", b.attempt_id == stage_word(stage1, "attemptId")? && admitted.attempt_id == b.attempt_id),
        ("scenarioId", b.scenario_id == stage_word(stage1, "scenarioId")?),
        ("rulesetSha256", b.ruleset_sha256 == ruleset),
        ("matchDomain", b.match_domain == stage_word(stage1, "matchDomain")?),
        ("firstTurn", b.first_turn == 1 && stage1["firstTurn"] == "1"),
        ("authority", b.authority == *authority),
        ("bindingDigest", b.digest() == admitted.digest && view.binding_digest == admitted.digest),
    ];
    if let Some((field, _)) = checks.iter().find(|(_, ok)| !ok) {
        return fail("ADMISSION_MISMATCH", format!("admission/{field}"));
    }
    if view.status != STATUS_ADMITTED {
        return fail("ATTEMPT_NOT_ADMITTED", "authority/status");
    }
    if view.journal_digest != [0; 32] || view.swap_operator != b.swap_operator || view.shock_operator != b.shock_operator {
        return fail("ADMISSION_MISMATCH", "authority/admission state");
    }
    let mut result = json!({
        "format": STAGE2_FORMAT, "stage1Sha256": stage1_sha256, "mode": bundle::MODE, "profile": bundle::PROFILE,
        "chainId": chain_id.to_string(), "genesisHash": hex_word(genesis), "authority": hex_address(authority),
        "logicalMatchId": hex_word(&b.logical_match_id), "attempt": b.attempt.to_string(),
        "attemptId": hex_word(&b.attempt_id), "bindingDigest": hex_word(&admitted.digest),
        "rulesetSha256": stage1["rulesetSha256"], "matchManifestSha256": stage1["matchManifestSha256"],
        "admissionTransaction": hex_word(admission_tx), "admissionBlock": admission_block.to_string(),
        "authorityStatusAtIssue": view.status.to_string(),
        "issuedBeforeCompletion": true,
        "operators": {"swapOperator": hex_address(&view.swap_operator), "shockOperator": hex_address(&view.shock_operator)},
    });
    for key in wire::INPUT_FIELDS {
        result[key] = stage1[key].clone();
    }
    Ok(result)
}

/// Admission state derived from the trusted RPC at concrete block numbers.
struct Admission {
    stage: Value,
    head: u64,
    block: u64,
    current: AuthorityView,
    ordinal: u128,
}

fn read_admission(stage1: &Value, stage1_sha256: &str, port: u16, authority: &Address) -> Result<Admission, Failure> {
    let rpc_error = |reason: String| Failure::new("ANCHOR_RPC", reason);
    let mut rpc = Rpc::loopback(port).map_err(rpc_error)?;
    let chain_id = quantity(&rpc.call("eth_chainId", json!([])).map_err(rpc_error)?, "eth_chainId").map_err(rpc_error)?;
    let genesis = word(&rpc.call("eth_getBlockByNumber", json!(["0x0", false])).map_err(rpc_error)?["hash"], "genesis")
        .map_err(rpc_error)?;
    let attempt_id = stage_word(stage1, "attemptId")?;
    let admissions = logs(&mut rpc, authority, json!([hex_word(&abi::topic(abi::ATTEMPT_ADMITTED)), Value::Null,
        hex_word(&attempt_id)])).map_err(rpc_error)?;
    let [admission] = admissions.as_slice() else {
        return fail("ADMISSION_NOT_FOUND", format!("admissions/{}", admissions.len()));
    };
    if admission["address"].as_str().and_then(parse_authority) != Some(*authority) || admission["removed"] == true {
        return fail("ADMISSION_MISMATCH", "admission/emitter");
    }
    let admitted = AttemptAdmitted::decode(&log_topics(admission).map_err(rpc_error)?,
        &data(&admission["data"], "admission data").map_err(rpc_error)?).map_err(|code| Failure::new(code, "admission"))?;
    let tx = word(&admission["transactionHash"], "admission tx").map_err(rpc_error)?;
    let block = quantity(&admission["blockNumber"], "admission block").map_err(rpc_error)?;
    let hash = word(&admission["blockHash"], "admission block hash").map_err(rpc_error)?;
    let receipt = rpc.call("eth_getTransactionReceipt", json!([hex_word(&tx)])).map_err(rpc_error)?;
    let mined = rpc.call("eth_getBlockByNumber", json!([format!("0x{block:x}"), false])).map_err(rpc_error)?;
    if quantity(&receipt["status"], "status").map_err(rpc_error)? != 1
        || receipt["to"].as_str().and_then(parse_authority) != Some(*authority)
        || word(&receipt["transactionHash"], "receipt tx").map_err(rpc_error)? != tx
        || quantity(&receipt["blockNumber"], "receipt block").map_err(rpc_error)? != block
        || word(&receipt["blockHash"], "receipt block hash").map_err(rpc_error)? != hash
        || word(&mined["hash"], "canonical admission block hash").map_err(rpc_error)? != hash
        || !receipt["logs"].as_array().is_some_and(|logs| logs.iter().any(|log|
            ["address", "topics", "data", "blockHash", "transactionHash"].into_iter().all(|key| log[key] == admission[key])))
        || !mined["transactions"].as_array().is_some_and(|txs| txs.iter().any(|item| item == &hex_word(&tx))) {
        return fail("ADMISSION_MISMATCH", "admission/receipt");
    }
    let head = quantity(&rpc.call("eth_blockNumber", json!([])).map_err(rpc_error)?, "head").map_err(rpc_error)?;
    if head < block {
        return fail("ADMISSION_MISMATCH", "admission/head");
    }
    let mut reader = Reader { rpc };
    let view = reader.authority_view(&admitted.binding, block).map_err(rpc_error)?;
    let mut stage = stage2(stage1, stage1_sha256, chain_id, &genesis, authority, &admitted, &tx, block, &view)?;
    let ordinal_at_admission = reader.amount(&admitted.binding.vault, "lastOrdinal()", &[], block).map_err(rpc_error)?;
    if ordinal_at_admission != 0 {
        return fail("ATTEMPT_ALREADY_SETTLING", "admission/lastOrdinal");
    }
    let current = if head == block { view } else { reader.authority_view(&admitted.binding, head).map_err(rpc_error)? };
    let ordinal = if head == block { ordinal_at_admission } else {
        reader.amount(&admitted.binding.vault, "lastOrdinal()", &[], head).map_err(rpc_error)?
    };
    let latest = quantity(&reader.rpc.call("eth_blockNumber", json!([])).map_err(rpc_error)?, "head").map_err(rpc_error)?;
    if latest != head {
        return fail("ANCHOR_HEAD_CHANGED", "chain head changed during admission readback");
    }
    stage["admissionBlockHash"] = json!(hex_word(&hash));
    stage["headBlockAtIssue"] = json!(block.to_string());
    stage["lastOrdinalAtIssue"] = json!("0");
    Ok(Admission { stage, head, block, current, ordinal })
}

fn require_unplayed(admission: &Admission) -> Result<(), Failure> {
    if admission.current.status != STATUS_ADMITTED {
        return fail("ATTEMPT_NOT_ADMITTED", "authority/status");
    }
    if admission.ordinal != 0 {
        return fail("ATTEMPT_ALREADY_SETTLING", "authority/lastOrdinal");
    }
    if admission.head != admission.block {
        return fail("ANCHOR_HEAD_MISMATCH", "head must equal the admission block");
    }
    Ok(())
}

/// Stage 2 over loopback RPC from the node the orchestrator started.
pub(crate) fn stage2_live(stage1: &Value, stage1_sha256: &str, port: u16, authority: &Address) -> Result<Value, Failure> {
    if !wire::signer(&stage1["ackSigner"]) {
        return fail("ANCHOR_SIGNER_PIN", "stage1/ackSigner");
    }
    let admission = read_admission(stage1, stage1_sha256, port, authority)?;
    require_unplayed(&admission)?;
    Ok(admission.stage)
}

fn expectation(stage2: &Value, bundle_index: &[u8]) -> Result<Value, Failure> {
    if stage2["format"] != STAGE2_FORMAT || stage2["profile"] != bundle::PROFILE || stage2["mode"] != bundle::MODE {
        return fail("UNSUPPORTED_PROFILE", "stage2");
    }
    if stage2["issuedBeforeCompletion"] != true {
        return fail("ANCHOR_STAGE2_RETROSPECTIVE", "stage2/issuedBeforeCompletion");
    }
    let mut expectation = json!({"format": EXPECTATION_FORMAT, "mode": bundle::MODE, "profile": bundle::PROFILE,
        "bundleSha256": bundle::sha256_hex(bundle_index)});
    for key in ["chainId", "genesisHash", "authority", "logicalMatchId", "attempt", "attemptId", "bindingDigest",
        "rulesetSha256", "matchManifestSha256"] {
        expectation[key] = stage2[key].clone();
    }
    super::Expectation::parse(&expectation)?;
    Ok(expectation)
}

/// The old seal entry point cannot authorize a Match without a signed acknowledgement.
pub(crate) fn seal(stage2: &Value, bundle_index: &[u8]) -> Result<Value, Failure> {
    expectation(stage2, bundle_index)?;
    fail("ANCHOR_ACK_MISSING", "seal requires stage1, stage2, ack and RPC readback")
}

impl From<Failure> for AckError {
    fn from(value: Failure) -> Self {
        Self(value.code, value.locator)
    }
}

impl AnchorCommands {
    pub(crate) const MAX_CAPTURE_BYTES: usize = super::model::MAX_CAPTURE_BYTES;

    pub(crate) fn bundle_error(code: &'static str, locator: String) -> Value {
        super::rejected_early("FAIL", Failure::new(code, locator))
    }

    pub(crate) fn stage1(manifest: &[u8], ruleset: &[u8], chain_id: u64, signer: &str) -> Result<Value, AckError> {
        let signer = json!(signer.to_ascii_lowercase());
        if !wire::signer(&signer) {
            return Err(wire::error("ANCHOR_SIGNER_PIN", "ackSigner"));
        }
        let mut stage = stage1(manifest, ruleset, chain_id)?;
        stage["ackSigner"] = signer;
        Ok(stage)
    }

    pub(crate) fn confirm_stage2(one: &Value, pin: &str, two: &Value, port: u16) -> Result<(), AckError> {
        let authority = two["authority"].as_str().and_then(parse_authority)
            .ok_or_else(|| wire::error("ANCHOR_INPUT", "stage2/authority"))?;
        if stage2_live(one, pin, port, &authority)? != *two {
            return Err(wire::error("ANCHOR_CHAIN_MISMATCH", "stage2 differs from fresh RPC admission"));
        }
        Ok(())
    }

    pub(crate) fn seal(one: &Value, pin: &str, two: &Value, port: u16, files: &crate::EvidenceFiles) -> Result<Value, AckError> {
        let index = files.get(bundle::INDEX).ok_or_else(|| wire::error("MISSING_BUNDLE_INDEX", bundle::INDEX))?;
        let expected = expectation(two, index)?;
        let parsed = bundle::parse(files, expected["bundleSha256"].as_str().expect("generated SHA-256"))
            .map_err(|(code, locator)| wire::error(code, locator))?;
        let authority = parse_authority(two["authority"].as_str().unwrap_or_default())
            .ok_or_else(|| wire::error("ANCHOR_INPUT", "stage2/authority"))?;
        let admission = read_admission(one, pin, port, &authority)?;
        if admission.stage != *two || admission.current.binding_digest != stage_word(two, "bindingDigest")? {
            return Err(wire::error("ANCHOR_CHAIN_MISMATCH", "stage2 differs from RPC admission at the admitted block"));
        }
        if admission.current.status != STATUS_COMPLETED || admission.head <= admission.block {
            return Err(wire::error("ATTEMPT_NOT_COMPLETED", "authority/status"));
        }
        let completion = parsed.files.get("settlement/completion.json")
            .ok_or_else(|| wire::error("MISSING_EVIDENCE_FILE", "settlement/completion.json"))?;
        let completion = codec::parse_json(completion).map_err(|e| wire::error(e.code, "settlement/completion.json"))?;
        if word(&completion["journalDigest"], "completion journal digest").ok() != Some(admission.current.journal_digest) {
            return Err(wire::error("ANCHOR_CHAIN_MISMATCH", "completion/journalDigest"));
        }
        Ok(expected)
    }

    pub(crate) fn check_capture(bytes: &[u8], signed: &Value, report: &Value) -> Result<(), AckError> {
        let capture = super::parse_capture(bytes)?;
        let block = unsigned::<u64>(&signed["admissionBlock"], "anchor-ack/admissionBlock")?;
        let admission = capture.blocks.iter().find(|item| item.number == block)
            .ok_or_else(|| wire::error("ANCHOR_CAPTURE_MISMATCH", "capture/admissionBlock"))?;
        let point = capture.state.get(&block).ok_or_else(|| wire::error("ANCHOR_CAPTURE_MISMATCH", "capture/admission state"))?;
        let checked = json!({
            "chainId": capture.chain_id.to_string(), "genesisHash": hex_word(&capture.genesis),
            "admissionBlock": report["anchors"]["admissionBlock"],
            "admissionBlockHash": hex_word(&admission.hash),
            "admissionTransaction": report["anchors"]["admissionTx"],
            "scenarioId": report["anchors"]["scenarioId"], "matchDomain": report["anchors"]["matchDomain"],
            "bindingDigest": hex_word(&point.authority.binding_digest),
            "operators": {"swapOperator": hex_address(&point.authority.swap_operator),
                "shockOperator": hex_address(&point.authority.shock_operator)},
        });
        wire::compare(signed, &checked, &["chainId", "genesisHash", "admissionBlock", "admissionBlockHash",
            "admissionTransaction", "scenarioId", "matchDomain", "bindingDigest", "operators"], "ANCHOR_CAPTURE_MISMATCH")?;
        if point.authority.status != STATUS_ADMITTED || point.last_ordinal != 0 || point.authority.journal_digest != [0; 32] {
            return Err(wire::error("ANCHOR_CAPTURE_MISMATCH", "capture/admission state"));
        }
        Ok(())
    }
}
pub(crate) fn parse_authority(text: &str) -> Option<Address> {
    parse_address(&text.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::model::Capture;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/market/smoke1/{name}", env!("CARGO_MANIFEST_DIR"))).expect(name)
    }

    fn admission(capture: &Capture, authority: &Address) -> (AttemptAdmitted, Word, u64) {
        for block in &capture.blocks {
            for tx in &block.txs {
                for log in &capture.receipts[&tx.hash].logs {
                    if log.address == *authority && log.topics[0] == abi::topic(abi::ATTEMPT_ADMITTED) {
                        return (AttemptAdmitted::decode(&log.topics, &log.data).unwrap(), tx.hash, block.number);
                    }
                }
            }
        }
        panic!("no admission")
    }

    /// Stage 1 from the manifest and Ruleset alone reproduces the identities of the admitted smoke1 attempt;
    /// stage 2 confirms them against the captured admission and authority state; the seal yields the expectation.
    #[test]
    fn issuance_from_authorized_inputs_matches_the_admitted_attempt() {
        let manifest = fixture("contract-match-v1/match/match-manifest.json");
        let ruleset = fixture("contract-match-v1/match/ruleset.json");
        let one = stage1(&manifest, &ruleset, 31337).unwrap();
        assert_eq!(one["scenarioId"], "0x0f612c9df0ea1b7df0f9aacb84bd7e17a799ea932dec170724c07de6e0573e52");
        assert_eq!(one["logicalMatchId"], "0xdf5ad120495bc42b1355b28881acf4b9cbcbc55ce9ad4f26d468da7484b29930");
        assert_eq!(one["attemptId"], "0x1582dcb9ca1c8e9aa25d8a6e6b8c0577b6688a4af1ceee025bd47fcc99f196e4");
        assert_eq!(one["matchDomain"], "0x2ebdf367127dd906cfbacd90991da33795c427cfb6f0e5b07f7785fde4d0b497");
        let capture = Capture::from_json(&serde_json::from_slice(&fixture("chain-capture.v1.json")).unwrap()).unwrap();
        let expected: Value = serde_json::from_slice(&fixture("expectation.json")).unwrap();
        let authority = parse_authority(expected["authority"].as_str().unwrap()).unwrap();
        let (admitted, tx, block) = admission(&capture, &authority);
        let view = capture.state[&block].authority;
        let two = stage2(&one, "00", 31337, &capture.genesis, &authority, &admitted, &tx, block, &view).unwrap();
        assert_eq!(two["issuedBeforeCompletion"], true);
        let sealed = expectation(&two, &fixture("contract-match-v1/bundle.json")).unwrap();
        assert_eq!(sealed, expected);
        // A manifest for another Match index does not match the admitted binding.
        let mut other: Value = serde_json::from_slice(&manifest).unwrap();
        other["matchIndex"] = json!("1");
        let other = stage1(&serde_json::to_vec(&other).unwrap(), &ruleset, 31337).unwrap();
        let error = stage2(&other, "00", 31337, &capture.genesis, &authority, &admitted, &tx, block, &view).unwrap_err();
        assert_eq!((error.code, error.locator.as_str()), ("ADMISSION_MISMATCH", "admission/logicalMatchId"));
        let completed = AuthorityView { status: STATUS_COMPLETED, ..view };
        assert!(stage2(&one, "00", 31337, &capture.genesis, &authority, &admitted, &tx, block, &completed).is_err(),
            "stage 2 must refuse after completion");
        let mut retrospective = two.clone();
        retrospective["issuedBeforeCompletion"] = json!(false);
        assert!(seal(&retrospective, &fixture("contract-match-v1/bundle.json")).is_err(),
            "seal must refuse a retrospective stage 2");
        // Another authority, or a fenced attempt, is refused.
        assert_eq!(stage2(&one, "00", 31337, &capture.genesis, &[1; 20], &admitted, &tx, block, &view).unwrap_err().locator,
            "admission/authority");
        let fenced = AuthorityView { status: crate::market::model::STATUS_FENCED, ..view };
        assert_eq!(stage2(&one, "00", 31337, &capture.genesis, &authority, &admitted, &tx, block, &fenced).unwrap_err().code,
            "ATTEMPT_NOT_ADMITTED");
        // A Ruleset that the manifest does not name is refused at stage 1.
        let mut rules: Value = serde_json::from_slice(&ruleset).unwrap();
        rules["actionFeeMgc"] = json!("1001");
        assert!(stage1(&manifest, &serde_json::to_vec(&rules).unwrap(), 31337).is_err());
    }
}
