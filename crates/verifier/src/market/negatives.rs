//! Targeted negative cases (profile §6) on REAL evidence: the smoke1 contract-match bundle produced by the U4 runner
//! and the verifier's own capture of its live Anvil chain (`tests/fixtures/market/smoke1`, see `provenance.json`).
//!
//! smoke1 is non-qualifying: it settles each Turn's shock after the Agent frames (legacy `run_turn`). Its baseline
//! is therefore A PASS, C PASS, B FAIL with START_GATE_VIOLATION only. Each test mutates a copy of the bundle, the
//! capture, the expectation or (for checks that A guards first) the replay result, recomputes every dependent
//! digest, and asserts that the named check fires. The 60-Turn replay is run once and reused while its inputs are
//! byte-identical.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::{Value, json};

use super::expect::{ExpectedOp, Rejection, Replayed};
use super::identity::{self, hex_word, parse_word};
use super::{Expectation, Failure, bundle, expect, project_report, verify_with};
use crate::{EvidenceFiles, codec};

const A_INPUTS: [&str; 6] = ["match/match-manifest.json", "match/ruleset.json", "match/trace.jsonl",
    "match/agent-inputs.json", "match/observations.json", "match/byte-counters.json"];

struct Fixture {
    files: EvidenceFiles,
    capture: Value,
    expectation: Value,
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/market/smoke1")
}

fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let root = root();
        let files = bundle::read_directory(&root.join("contract-match-v1")).expect("smoke1 bundle fixture");
        let read = |name: &str| serde_json::from_slice(&std::fs::read(root.join(name)).expect(name)).expect(name);
        Fixture { files, capture: read("chain-capture.v1.json"), expectation: read("expectation.json") }
    })
}

fn a_inputs(files: &BTreeMap<String, Vec<u8>>) -> Vec<Option<Vec<u8>>> {
    A_INPUTS.iter().map(|path| files.get(*path).cloned()).collect()
}

/// `expect::replay_match`, memoized for the fixture's unchanged replay inputs and anchors.
fn replay_cached(files: &BTreeMap<String, Vec<u8>>, expectation: &Expectation) -> Result<Replayed, Failure> {
    static CACHE: OnceLock<(Vec<Option<Vec<u8>>>, Expectation, Result<Replayed, Failure>)> = OnceLock::new();
    let (inputs, anchor, result) = CACHE.get_or_init(|| {
        let f = fixture();
        let anchor = Expectation::parse(&f.expectation).unwrap();
        (a_inputs(&f.files), anchor.clone(), expect::replay_match(&f.files, &anchor))
    });
    if a_inputs(files) == *inputs && expectation.match_manifest_sha256 == anchor.match_manifest_sha256
        && expectation.ruleset_sha256 == anchor.ruleset_sha256 {
        result.clone()
    } else {
        expect::replay_match(files, expectation)
    }
}

fn run(files: &EvidenceFiles, capture: &Value, expectation: &Value) -> Value {
    verify_with(files, capture.to_string().as_bytes(), expectation, &replay_cached)
}

fn run_with(capture: &Value, edit: impl Fn(&mut Replayed)) -> Value {
    let f = fixture();
    verify_with(&f.files, capture.to_string().as_bytes(), &f.expectation,
        &|files: &BTreeMap<String, Vec<u8>>, expectation: &Expectation| {
        replay_cached(files, expectation).map(|mut replayed| {
            edit(&mut replayed);
            replayed
        })
    })
}

fn codes(report: &Value) -> BTreeSet<String> {
    report["failedChecks"].as_array().unwrap().iter().map(|row| row["code"].as_str().unwrap().to_owned()).collect()
}

fn results(report: &Value) -> [&str; 3] {
    ["A_nativeReplay", "B_contractReconciliation", "C_chainEvidence"].map(|key| report["results"][key].as_str().unwrap())
}

/// The named check fires and the report is never verified.
fn assert_fires(report: &Value, code: &str) {
    assert_eq!(report["overall"], "REJECTED", "{code}");
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    assert!(codes(report).contains(code), "expected {code}, got {:?} {:?}", results(report), codes(report));
}

/// Reached B (A and C passed) and B fired `code`.
fn assert_b(report: &Value, code: &str) {
    assert_eq!(results(report), ["PASS", "FAIL", "PASS"], "{code}: {:?}", codes(report));
    assert_fires(report, code);
}

/// C fired `code`; B is then not evaluated.
fn assert_c(report: &Value, code: &str) {
    assert_eq!(results(report)[2], "FAIL", "{code}");
    assert_eq!(results(report)[1], "NOT_EVALUATED", "{code}");
    assert_fires(report, code);
}

fn json_file(files: &EvidenceFiles, path: &str) -> Value {
    serde_json::from_slice(&files[path]).unwrap()
}

fn edit_json(files: &mut EvidenceFiles, path: &str, edit: impl FnOnce(&mut Value)) {
    let mut value = json_file(files, path);
    edit(&mut value);
    files.insert(path.to_owned(), serde_json::to_vec(&value).unwrap());
}

/// Recompute every row of `bundle.json` and re-anchor the expectation on the new index (an attacker-consistent
/// bundle: the strict parser's hashes all hold, so the semantic check is the one that fires).
fn reindex(files: &mut EvidenceFiles, expectation: &mut Value) {
    let mut index = json_file(files, "bundle.json");
    for row in index["files"].as_array_mut().unwrap() {
        let bytes = &files[row["path"].as_str().unwrap()];
        row["sha256"] = json!(bundle::sha256_hex(bytes));
        row["bytes"] = json!(bytes.len().to_string());
    }
    let bytes = serde_json::to_vec(&index).unwrap();
    expectation["bundleSha256"] = json!(bundle::sha256_hex(&bytes));
    files.insert("bundle.json".to_owned(), bytes);
}

fn operations() -> Vec<Value> {
    json_file(&fixture().files, "settlement/operations.json")["operations"].as_array().unwrap().clone()
}

fn op(kind: &str, turn: &str) -> Value {
    operations().into_iter().find(|row| row["kind"] == kind && row["turn"] == turn).unwrap()
}

fn block_number(capture: &Value, tx: &str) -> usize {
    capture["blocks"].as_array().unwrap().iter().position(|block| block["txs"].as_array().unwrap().iter()
        .any(|row| row["hash"] == tx)).unwrap()
}

/// Replace a 32-byte value everywhere in one transaction's calldata and receipt logs.
fn relabel(capture: &mut Value, tx: &str, old: &str, new: &str) {
    let (old, new) = (old.trim_start_matches("0x"), new.trim_start_matches("0x"));
    let block = block_number(capture, tx);
    for row in capture["blocks"][block]["txs"].as_array_mut().unwrap().iter_mut().filter(|row| row["hash"] == tx) {
        let input = row["input"].as_str().unwrap().replace(old, new);
        row["input"] = json!(input);
    }
    for log in capture["receipts"][tx]["logs"].as_array_mut().unwrap() {
        let data = log["data"].as_str().unwrap().replace(old, new);
        log["data"] = json!(data);
        for topic in log["topics"].as_array_mut().unwrap() {
            let replaced = topic.as_str().unwrap().replace(old, new);
            *topic = json!(replaced);
        }
    }
}

fn other_word(text: &str) -> String {
    let mut word = parse_word(text).unwrap();
    word[31] ^= 1;
    hex_word(&word)
}

fn bump(value: &mut Value, delta: i128) {
    let current: i128 = value.as_str().unwrap().parse().unwrap();
    *value = json!((current + delta).to_string());
}

// --- Baseline on real evidence ---------------------------------------------------------------------------------

#[test]
fn smoke1_reaches_b_and_fails_only_the_start_gate() {
    let f = fixture();
    let report = run(&f.files, &f.capture, &f.expectation);
    assert_eq!(results(&report), ["PASS", "FAIL", "PASS"], "{:?}", report["failedChecks"]);
    assert_eq!(report["overall"], "REJECTED");
    assert_eq!(report["journalConsistency"]["status"], "FAIL");
    assert_eq!(codes(&report), BTreeSet::from(["START_GATE_VIOLATION".to_owned()]));
    let locators: BTreeSet<String> = report["failedChecks"].as_array().unwrap().iter()
        .map(|row| row["locator"].as_str().unwrap().to_owned()).collect();
    // Every Turn lacks START_SEALED; the shocks of Turns 9, 34, 36 and 57 were settled after the frames.
    for turn in 1..=60 {
        assert!(locators.contains(&format!("settlement/journal.jsonl/turn/{turn}/startSealedMissing")), "{turn}");
    }
    for turn in [9, 34, 36, 57] {
        assert!(locators.contains(&format!("settlement/journal.jsonl/turn/{turn}/shockPreparedAfterFrames")));
        assert!(locators.contains(&format!("settlement/journal.jsonl/turn/{turn}/shockConfirmedAfterFrames")));
    }
    assert_eq!(locators.len(), 60 + 8);
    let counts = &report["counts"];
    assert_eq!((counts["turns"].as_str(), counts["swaps"].as_str(), counts["shocks"].as_str()),
        (Some("60"), Some("41"), Some("4")));
    assert_eq!((counts["settlementTxs"].as_str(), counts["blocks"].as_str()), (Some("45"), Some("74")));
    assert_eq!(report["anchors"]["bundleAnchor"], "BUNDLE_INDEX_SHA256");
    // On-chain order holds; the producer-recorded observation timing (journal) does not, and is never chain proof.
    assert_eq!(report["ordering"]["onChain"]["status"], "PASS");
    assert_eq!(report["ordering"]["observationTiming"]["status"], "FAIL");
    assert_eq!(report["ordering"]["observationTiming"]["chainProven"], false);
    let not_claimed: Vec<&str> = report["notClaimed"].as_array().unwrap().iter()
        .map(|row| row["case"].as_str().unwrap()).collect();
    assert_eq!(not_claimed, ["6", "19"]);
    // The producer's core digest (contract-evidence-ref.json) is also an accepted anchor.
    let mut core = f.expectation.clone();
    core["bundleSha256"] = report["anchors"]["bundleCoreSha256"].clone();
    assert_eq!(core["bundleSha256"], "b61542b9e54c6bdd58a4744de794df116435e9389caea7267164b5429d516a2a");
    assert_eq!(run(&f.files, &f.capture, &core)["anchors"]["bundleAnchor"], "BUNDLE_CORE_SHA256");
}

#[test]
fn viewer_projection_of_smoke1_is_a_frozen_unverified_report() {
    let f = fixture();
    let report = run(&f.files, &f.capture, &f.expectation);
    let projected = project_report(&report).unwrap();
    assert_eq!(projected["transitions"], "VERIFICATION_FAILED");
    assert_eq!(projected["commitment"], "COMMITMENT_UNVERIFIED");
    assert_eq!(projected["evidence"], "COMPLETE");
    assert_eq!(projected["failedChecks"], json!(["START_GATE_VIOLATION"]));
    assert_eq!((&projected["execution"], &projected["ruleset"], &projected["mode"]),
        (&json!("EXECUTION_NOT_VERIFIED"), &json!("NOT_CALIBRATED"), &json!("EXHIBITION")));
    // Mapping only: a report that is verified in every field projects to the positive values ...
    let mut verified = report.clone();
    verified["results"]["B_contractReconciliation"] = json!("PASS");
    verified["failedChecks"] = json!([]);
    verified["overall"] = json!("CONTRACT_BACKED_VERIFIED");
    let projected = project_report(&verified).unwrap();
    assert_eq!((&projected["transitions"], &projected["commitment"], &projected["evidence"]),
        (&json!("TRACE_VERIFIED"), &json!("COMMITMENT_VERIFIED"), &json!("COMPLETE")));
    assert_eq!(projected["failedChecks"], json!([]));
    // ... but a self-contradictory one (overall claims verification while a check failed) does not.
    let mut forged = report.clone();
    forged["overall"] = json!("CONTRACT_BACKED_VERIFIED");
    assert_eq!(project_report(&forged).unwrap()["transitions"], "VERIFICATION_FAILED");
    let mut upgraded = verified;
    upgraded["execution"] = json!("EXECUTION_VERIFIED");
    assert_eq!(project_report(&upgraded).unwrap_err(), "UNSUPPORTED_PROFILE");
}

// --- §6 negatives -----------------------------------------------------------------------------------------------

#[test]
fn wrong_binding_digest() {
    let f = fixture();
    let mut expectation = f.expectation.clone();
    expectation["bindingDigest"] = json!(other_word(expectation["bindingDigest"].as_str().unwrap()));
    assert_b(&run(&f.files, &f.capture, &expectation), "BINDING_DIGEST_MISMATCH");
}

#[test]
fn wrong_match() {
    let f = fixture();
    let mut expectation = f.expectation.clone();
    // The caller expects Match 1 of the same Season and stage; the bundle and chain are Match 0.
    expectation["logicalMatchId"] = json!(hex_word(&identity::logical_match_id(&identity::word_u64(1), 0, 1)));
    assert_b(&run(&f.files, &f.capture, &expectation), "WRONG_MATCH");
}

#[test]
fn wrong_attempt() {
    let f = fixture();
    let mut expectation = f.expectation.clone();
    expectation["attempt"] = json!("1");
    assert_b(&run(&f.files, &f.capture, &expectation), "WRONG_ATTEMPT");
}

#[test]
fn wrong_scenario() {
    // Replay over another scenario seed than the admitted one: B recomputes scenarioId, the domain and every key.
    let report = run_with(&fixture().capture, |replayed| replayed.scenario_seed[0] ^= 1);
    assert_b(&report, "WRONG_SCENARIO");
    assert_fires(&report, "LOGICAL_KEY_MISMATCH");
    // In the full pipeline a correctly re-hashed manifest with another seed is stopped earlier, by A: the trace
    // header binds the original manifest.
    let f = fixture();
    let (mut files, mut expectation) = (f.files.clone(), f.expectation.clone());
    edit_json(&mut files, "match/match-manifest.json", |manifest| manifest["scenarioSeed"] = json!("11".repeat(32)));
    let manifest = json_file(&files, "match/match-manifest.json");
    expectation["matchManifestSha256"] = json!(hex::encode(crate::retail_digest(&manifest, "MATCH_MANIFEST",
        "match-manifest").unwrap()));
    reindex(&mut files, &mut expectation);
    let report = run(&files, &f.capture, &expectation);
    assert_eq!(results(&report)[0], "FAIL");
    assert_fires(&report, "WRONG_MATCH_MANIFEST");
}

#[test]
fn wrong_logical_key() {
    // A settlement relabelled on chain (calldata and every event) with another logical key: C recomputes the key
    // from the call's own Turn, Seat and intent index.
    let f = fixture();
    let swap = op("SWAP", "1");
    let (tx, key) = (swap["txHash"].as_str().unwrap(), swap["logicalKey"].as_str().unwrap());
    let mut capture = f.capture.clone();
    relabel(&mut capture, tx, key, &other_word(key));
    assert_c(&run(&f.files, &capture, &f.expectation), "CALLDATA_COMMITMENT_MISMATCH");
}

#[test]
fn wrong_payload_commitment() {
    // On chain: a payload commitment that the call's own fields do not produce.
    let f = fixture();
    let swap = op("SWAP", "1");
    let (tx, payload) = (swap["txHash"].as_str().unwrap(), swap["payloadCommitment"].as_str().unwrap());
    let mut capture = f.capture.clone();
    relabel(&mut capture, tx, payload, &other_word(payload));
    assert_c(&run(&f.files, &capture, &f.expectation), "CALLDATA_COMMITMENT_MISMATCH");
    // Against the replay: the native intent's minOut differs from the committed one (self-consistent chain).
    let report = run_with(&f.capture, |replayed| {
        if let Some(ExpectedOp::Swap(swap)) = replayed.ops.iter_mut().find(|op| matches!(op, ExpectedOp::Swap(_))) {
            swap.min_out += 1;
        }
    });
    assert_b(&report, "PAYLOAD_COMMITMENT_MISMATCH");
}

#[test]
fn receipt_swapped_from_another_op() {
    let f = fixture();
    let (first, second) = (op("SWAP", "1"), op("SWAP", "2"));
    let (a, b) = (first["txHash"].as_str().unwrap(), second["txHash"].as_str().unwrap());
    let mut capture = f.capture.clone();
    let receipt_a = capture["receipts"][a].clone();
    capture["receipts"][a] = capture["receipts"][b].clone();
    capture["receipts"][b] = receipt_a;
    assert_c(&run(&f.files, &capture, &f.expectation), "RECEIPT_POSITION_MISMATCH");
}

#[test]
fn tx_missing_from_window() {
    let f = fixture();
    let tx = op("SWAP", "3")["txHash"].as_str().unwrap().to_owned();
    // The transaction is dropped from its block while its receipt and the producer's claim remain.
    let mut capture = f.capture.clone();
    let block = block_number(&capture, &tx);
    capture["blocks"][block]["txs"].as_array_mut().unwrap().retain(|row| row["hash"] != tx.as_str());
    assert_c(&run(&f.files, &capture, &f.expectation), "NOT_CHAIN_EVIDENCE");
    // A whole block missing from the window.
    let mut capture = f.capture.clone();
    capture["blocks"].as_array_mut().unwrap().remove(block);
    assert_c(&run(&f.files, &capture, &f.expectation), "INCOMPLETE_CHAIN_WINDOW");
}

/// Remove one settlement from the chain view and from every producer claim that lists it.
fn without_settlement(kind: &str, turn: &str) -> (EvidenceFiles, Value, Value) {
    let f = fixture();
    let row = op(kind, turn);
    let (tx, key) = (row["txHash"].as_str().unwrap().to_owned(), row["logicalKey"].clone());
    let mut capture = f.capture.clone();
    let block = block_number(&capture, &tx);
    capture["blocks"][block]["txs"].as_array_mut().unwrap().retain(|row| row["hash"] != tx.as_str());
    capture["receipts"].as_object_mut().unwrap().remove(&tx);
    let (mut files, mut expectation) = (f.files.clone(), f.expectation.clone());
    edit_json(&mut files, "settlement/operations.json", |ops| ops["operations"].as_array_mut().unwrap()
        .retain(|row| row["txHash"] != tx.as_str()));
    edit_json(&mut files, "settlement/turns.json", |turns| for row in turns["turns"].as_array_mut().unwrap() {
        row["opIds"].as_array_mut().unwrap().retain(|id| *id != key);
    });
    reindex(&mut files, &mut expectation);
    (files, capture, expectation)
}

#[test]
fn missing_settlement() {
    let (files, capture, expectation) = without_settlement("SWAP", "5");
    assert_b(&run(&files, &capture, &expectation), "MISSING_SETTLEMENT");
}

#[test]
fn missing_shock() {
    let (files, capture, expectation) = without_settlement("SHOCK", "36");
    assert_b(&run(&files, &capture, &expectation), "MISSING_SHOCK_SETTLEMENT");
}

#[test]
fn duplicate_settlement() {
    // A second successful transaction with the same logical slot, in the same block.
    let f = fixture();
    let tx = op("SWAP", "1")["txHash"].as_str().unwrap().to_owned();
    let mut capture = f.capture.clone();
    let block = block_number(&capture, &tx);
    let duplicate = other_word(&tx);
    let mut row = capture["blocks"][block]["txs"][0].clone();
    row["hash"] = json!(duplicate);
    row["index"] = json!("1");
    capture["blocks"][block]["txs"].as_array_mut().unwrap().push(row);
    let mut receipt = capture["receipts"][&tx].clone();
    receipt["transactionIndex"] = json!("1");
    capture["receipts"][&duplicate] = receipt;
    assert_b(&run(&f.files, &capture, &f.expectation), "DUPLICATE_SETTLEMENT");
}

#[test]
fn ordinal_gap() {
    // Ordinal 2 relabelled as 3 in the calldata and the custodian's Settled event (internally consistent).
    let f = fixture();
    let tx = op("SWAP", "2")["txHash"].as_str().unwrap().to_owned();
    let mut capture = f.capture.clone();
    let block = block_number(&capture, &tx);
    let input = capture["blocks"][block]["txs"][0]["input"].as_str().unwrap().to_owned();
    let start = 2 + 8 + 64 * 20;
    assert_eq!(&input[start..], format!("{:064x}", 2));
    capture["blocks"][block]["txs"][0]["input"] = json!(format!("{}{:064x}", &input[..start], 3));
    let settled = hex_word(&super::abi::topic(super::abi::SETTLED));
    for log in capture["receipts"][&tx]["logs"].as_array_mut().unwrap().iter_mut().filter(|log| log["topics"][0] == settled.as_str()) {
        log["topics"][3] = json!(hex_word(&identity::word_u64(3)));
    }
    assert_b(&run(&f.files, &capture, &f.expectation), "ORDINAL_GAP");
}

#[test]
fn one_unit_reserve_error() {
    let f = fixture();
    let block = op("SWAP", "1")["blockNumber"].as_str().unwrap().to_owned();
    let mut capture = f.capture.clone();
    bump(&mut capture["state"][&block]["RAW"]["qty"], 1);
    assert_b(&run(&f.files, &capture, &f.expectation), "RESERVE_MISMATCH");
    // A one-unit ERC-6909 claim error with correct reserves.
    let mut capture = f.capture.clone();
    bump(&mut capture["state"][&block]["claims"]["RAW"], 1);
    assert_b(&run(&f.files, &capture, &f.expectation), "CUSTODY_INVARIANT");
}

#[test]
fn wrong_fee() {
    // One Agent action fee recorded as 1 mGC more, with the trace's event hash chain recomputed: the replay's own
    // fee rule rejects it (A), not the hash chain.
    let f = fixture();
    let text = String::from_utf8(f.files["match/trace.jsonl"].clone()).unwrap();
    let manifest = json_file(&f.files, "match/match-manifest.json");
    let mut previous = codec::sha256_event_genesis(&crate::retail_digest(&manifest, "MATCH_MANIFEST", "match-manifest").unwrap());
    let mut mutated = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut line = line.to_owned();
        if !mutated && line.contains("\"reason\":\"ACTION_FEE\"") {
            let fee = "\"amountMgc\":\"1000\"";
            assert!(line.contains(fee), "{line}");
            line = line.replacen(fee, "\"amountMgc\":\"1001\"", 1);
            mutated = true;
        }
        let record: Value = serde_json::from_str(&line).unwrap();
        if record["type"] == "EVENT" {
            previous = codec::sha256_event::retail(&previous, &serde_json::to_vec(&record["event"]).unwrap(), "0.9").unwrap();
            line = line.replace(record["eventSha256"].as_str().unwrap(), &hex::encode(previous));
        }
        lines.push(line);
    }
    assert!(mutated);
    let (mut files, mut expectation) = (f.files.clone(), f.expectation.clone());
    files.insert("match/trace.jsonl".to_owned(), format!("{}\n", lines.join("\n")).into_bytes());
    reindex(&mut files, &mut expectation);
    let report = run(&files, &f.capture, &expectation);
    assert_eq!(results(&report)[0], "FAIL", "{:?}", codes(&report));
    assert_eq!(results(&report)[1], "NOT_EVALUATED");
    assert_eq!(report["overall"], "REJECTED");
    let failure = report["failedChecks"].as_array().unwrap().iter().find(|row| row["locator"] == "match/trace.jsonl").unwrap();
    assert!(!matches!(failure["code"].as_str(), Some("WRONG_EVENT_HASH" | "EVIDENCE_FILE_HASH")), "{failure}");
}

#[test]
fn shock_after_swap_in_its_turn() {
    // Turn 9: the shock and the Turn's first swap exchange positions on chain.
    let f = fixture();
    let (shock, swap) = (op("SHOCK", "9")["txHash"].as_str().unwrap().to_owned(), op("SWAP", "9")["txHash"].as_str().unwrap().to_owned());
    let mut capture = f.capture.clone();
    let (a, b) = (block_number(&capture, &shock), block_number(&capture, &swap));
    let txs_a = capture["blocks"][a]["txs"].clone();
    capture["blocks"][a]["txs"] = capture["blocks"][b]["txs"].clone();
    capture["blocks"][b]["txs"] = txs_a;
    capture["receipts"][&shock]["blockNumber"] = json!(b.to_string());
    capture["receipts"][&swap]["blockNumber"] = json!(a.to_string());
    // The producer's claims follow the reordered chain, so C's claim membership check holds.
    let (mut files, mut expectation) = (f.files.clone(), f.expectation.clone());
    edit_json(&mut files, "settlement/operations.json", |ops| for row in ops["operations"].as_array_mut().unwrap() {
        if row["txHash"] == shock.as_str() {
            row["blockNumber"] = json!(b.to_string());
        } else if row["txHash"] == swap.as_str() {
            row["blockNumber"] = json!(a.to_string());
        }
    });
    reindex(&mut files, &mut expectation);
    let report = run(&files, &capture, &expectation);
    assert_b(&report, "SHOCK_AFTER_SWAP");
    assert!(report["failedChecks"].as_array().unwrap().iter()
        .any(|row| row["locator"] == "settlement/journal.jsonl/turn/9/shockMinedAfterSwap"));
}

#[test]
fn wrong_terminal_state() {
    let f = fixture();
    let completion = json_file(&f.files, "settlement/completion.json")["blockNumber"].as_str().unwrap().to_owned();
    let mut capture = f.capture.clone();
    bump(&mut capture["state"][&completion]["PART"]["mgc"], 1);
    assert_b(&run(&f.files, &capture, &f.expectation), "TERMINAL_STATE_MISMATCH");
}

#[test]
fn test_double_receipt() {
    let f = fixture();
    let (mut files, mut expectation) = (f.files.clone(), f.expectation.clone());
    edit_json(&mut files, "settlement/operations.json", |ops| ops["operations"][0]["testDouble"] = json!(true));
    reindex(&mut files, &mut expectation);
    assert_c(&run(&files, &f.capture, &expectation), "NOT_CHAIN_EVIDENCE");
}

#[test]
fn stripped_bundle_json_on_the_contract_route() {
    let f = fixture();
    let mut files = f.files.clone();
    files.remove("bundle.json");
    let report = run(&files, &f.capture, &f.expectation);
    assert_eq!(codes(&report), BTreeSet::from(["MISSING_BUNDLE_INDEX".to_owned()]));
    assert_eq!(report["overall"], "REJECTED");
}

#[test]
fn contract_bundle_on_the_legacy_route() {
    let report = crate::verify_evidence(&fixture().files, &json!({}));
    assert_eq!(report["transitions"], "VERIFICATION_FAILED");
    assert_eq!(report["failedChecks"], json!(["CONTRACT_EVIDENCE_REQUIRES_CONTRACT_VERIFIER"]));
}

#[test]
fn unsupported_profile() {
    let f = fixture();
    let (mut files, mut expectation) = (f.files.clone(), f.expectation.clone());
    edit_json(&mut files, "bundle.json", |index| index["profile"] = json!("FULL_EVM_REEXECUTION"));
    let bytes = files["bundle.json"].clone();
    expectation["bundleSha256"] = json!(bundle::sha256_hex(&bytes));
    assert_fires(&run(&files, &f.capture, &expectation), "UNSUPPORTED_PROFILE");
    let mut capture = f.capture.clone();
    capture["profile"] = json!("FULL_EVM_REEXECUTION");
    assert_fires(&run(&f.files, &capture, &f.expectation), "UNSUPPORTED_PROFILE");
    let mut expectation = f.expectation.clone();
    expectation["mode"] = json!("NATIVE");
    assert_fires(&run(&f.files, &f.capture, &expectation), "UNSUPPORTED_PROFILE");
}

// --- Further brief cases on the same evidence -------------------------------------------------------------------

#[test]
fn reset_node_with_the_same_chain_id() {
    let f = fixture();
    let mut expectation = f.expectation.clone();
    expectation["genesisHash"] = json!(other_word(expectation["genesisHash"].as_str().unwrap()));
    assert_c(&run(&f.files, &f.capture, &expectation), "GENESIS_HASH_MISMATCH");
}

#[test]
fn settlement_for_a_natively_rejected_intent() {
    // The replay rejects the intent that the chain settled for Turn 1 (no rejection exists in smoke1 itself).
    let report = run_with(&fixture().capture, |replayed| {
        let position = replayed.ops.iter().position(|op| matches!(op, ExpectedOp::Swap(_))).unwrap();
        let ExpectedOp::Swap(swap) = replayed.ops.remove(position) else { unreachable!() };
        replayed.rejections.push(Rejection { turn: swap.turn, seat: swap.seat, intent_index: swap.intent_index,
            intent_type: "swap".into(), code: "SLIPPAGE".into(), fee_mgc: 1000 });
    });
    assert_b(&report, "SETTLEMENT_FOR_REJECTED_INTENT");
}

#[test]
fn shock_in_an_unscheduled_slot() {
    // The replay's schedule has no shock on Turn 36; the chain settled one there.
    let report = run_with(&fixture().capture, |replayed| {
        replayed.schedule[35] = None;
        replayed.ops.retain(|op| !(matches!(op, ExpectedOp::Shock(_)) && op.turn() == 36));
    });
    assert_b(&report, "UNSCHEDULED_SHOCK_SETTLEMENT");
    assert_fires(&report, "SHOCK_SCHEDULE_ROOT_MISMATCH");
}

// --- Real fork executions of governance paths (tests/fixtures/market/forks, see provenance.json) ---------------

const SWAP57: &str = "0xb2ce1ad201cab5d1f96ac2e6c4a41305f88b612b76a7537a3ce0df12a1c66c4a";
const SWAP58: &str = "0xfecb344ab3f0e61554f1915b06eec0c504a1b81e83b869d9422e6541e452a7b3";

fn fork_capture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/market/forks/capture-{name}.v1.json"));
    serde_json::from_slice(&std::fs::read(&path).expect("fork capture fixture")).unwrap()
}

/// Point the producer's position claims at the transactions of another (real) chain view: `moves` rewrites
/// (old txHash -> new txHash, block, index); `completion` rewrites (txHash, block). Re-indexes the bundle.
fn repositioned(moves: &[(&str, &str, u64, u64)], completion: Option<(&str, u64)>) -> (EvidenceFiles, Value) {
    let f = fixture();
    let (mut files, mut expectation) = (f.files.clone(), f.expectation.clone());
    edit_json(&mut files, "settlement/operations.json", |ops| for row in ops["operations"].as_array_mut().unwrap() {
        if let Some((_, new, block, index)) = moves.iter().find(|(old, ..)| row["txHash"] == *old) {
            row["txHash"] = json!(new);
            row["blockNumber"] = json!(block.to_string());
            row["txIndex"] = json!(index.to_string());
        }
    });
    if let Some((hash, block)) = completion {
        edit_json(&mut files, "settlement/completion.json", |completion| {
            completion["completeTxHash"] = json!(hash);
            completion["blockNumber"] = json!(block.to_string());
        });
    }
    reindex(&mut files, &mut expectation);
    (files, expectation)
}

fn rotation_bundle() -> (EvidenceFiles, Value) {
    repositioned(&[(SWAP58, "0x06c1a9bd76e107cd8c148330ac4669fefa010561027f9e2bfc055f6bf1899977", 74, 0)],
        Some(("0xace14fd10d75e951a0dfa6f096aa1a8e7963d8049689eeebc48cfa4afe40f870", 75)))
}

#[test]
fn authorized_operator_rotation_on_a_real_chain_is_accepted() {
    // Real fork: owner rotates both operators (block 72); the old swap operator's attempt reverts (73); the rotated
    // operator settles Turn 58 (74); completion (75). Only smoke1's own START-gate baseline remains.
    let (files, expectation) = rotation_bundle();
    let report = run(&files, &fork_capture("rotation"), &expectation);
    assert_eq!(results(&report), ["PASS", "FAIL", "PASS"], "{:?}", report["failedChecks"]);
    assert_eq!(codes(&report), BTreeSet::from(["START_GATE_VIOLATION".to_owned()]));
    assert_eq!(report["counts"]["revertedTouchingTxs"], "1");
    assert_eq!(report["counts"]["settlementTxs"], "45");
}

#[test]
fn unauthorized_signer_after_rotation() {
    let (files, expectation) = rotation_bundle();
    let new_swap = "0x06c1a9bd76e107cd8c148330ac4669fefa010561027f9e2bfc055f6bf1899977";
    // The settlement presented as signed by the pre-rotation operator.
    let mut capture = fork_capture("rotation");
    let block = block_number(&capture, new_swap);
    capture["blocks"][block]["txs"][0]["from"] = json!("0x3c44cdddb6a900fa2b585dd299e03d12fa4293bc");
    assert_c(&run(&files, &capture, &expectation), "SIGNER_NOT_OPERATOR");
    // The rotation hidden from the window: the event-derived operator disagrees with the authority's own state.
    let mut capture = fork_capture("rotation");
    let rotation = "0xd49c9297450a558f98f78b8e779158868cf459dcae828a9b5c16ea6ec16267bf";
    let block = block_number(&capture, rotation);
    capture["blocks"][block]["txs"].as_array_mut().unwrap().clear();
    capture["receipts"].as_object_mut().unwrap().remove(rotation);
    let report = run(&files, &capture, &expectation);
    assert_c(&report, "SIGNER_NOT_OPERATOR");
    assert_fires(&report, "OPERATOR_STATE_MISMATCH");
    // A signer that no rotation authorized, with the authority state forged to match it.
    let mut capture = smoke_capture_with_signer("0x70997970c51812dc3a010c7d01b50e0d17dc79c8");
    let report = run(&fixture().files, &capture, &fixture().expectation);
    assert_c(&report, "SIGNER_NOT_OPERATOR");
    capture["state"].as_object_mut().unwrap().values_mut().for_each(|point| point["authority"]["swapOperator"] =
        json!("0x70997970c51812dc3a010c7d01b50e0d17dc79c8"));
    assert_c(&run(&fixture().files, &capture, &fixture().expectation), "OPERATOR_STATE_MISMATCH");
}

/// smoke1's Turn-1 swap presented as signed by `signer`.
fn smoke_capture_with_signer(signer: &str) -> Value {
    let mut capture = fixture().capture.clone();
    let tx = op("SWAP", "1")["txHash"].as_str().unwrap().to_owned();
    let block = block_number(&capture, &tx);
    capture["blocks"][block]["txs"][0]["from"] = json!(signer);
    capture
}

#[test]
fn fenced_attempt_on_a_real_chain_is_refused() {
    // Real fork: the owner fences the attempt before Turn 58; the original signed swap then reverts (NotAdmitted)
    // and no completion exists.
    let f = fixture();
    let report = run(&f.files, &fork_capture("fence"), &f.expectation);
    assert_eq!(results(&report)[1], "NOT_EVALUATED");
    assert_c(&report, "ATTEMPT_NOT_COMPLETED");
    let locators: Vec<&str> = report["failedChecks"].as_array().unwrap().iter()
        .map(|row| row["locator"].as_str().unwrap()).collect();
    assert!(locators.contains(&"chain/AttemptFenced"), "{locators:?}");
    assert!(locators.contains(&"state/72/authority/status"), "{locators:?}");
    assert!(locators.contains(&"chain/AttemptCompleted"), "{locators:?}");
    let projected = project_report(&report).unwrap();
    assert_eq!(projected["transitions"], "VERIFICATION_FAILED");
    assert_eq!(projected["evidence"], "INCOMPLETE");
}

#[test]
fn settlement_after_completion() {
    // Completion moved before the Turn-58 settlement (claims and authority state made consistent with it).
    let f = fixture();
    let completion = "0x4ec3ef2acd419947c14c960e40351376f89977c4d390f862c529cc8feb38a955";
    let mut capture = f.capture.clone();
    let (a, b) = (block_number(&capture, SWAP58), block_number(&capture, completion));
    let txs = capture["blocks"][a]["txs"].clone();
    capture["blocks"][a]["txs"] = capture["blocks"][b]["txs"].clone();
    capture["blocks"][b]["txs"] = txs;
    capture["receipts"][SWAP58]["blockNumber"] = json!(b.to_string());
    capture["receipts"][completion]["blockNumber"] = json!(a.to_string());
    capture["state"][a.to_string()]["authority"] = capture["state"][b.to_string()]["authority"].clone();
    let (files, expectation) = repositioned(&[(SWAP58, SWAP58, b as u64, 0)], Some((completion, a as u64)));
    let report = run(&files, &capture, &expectation);
    assert_b(&report, "SETTLEMENT_AFTER_COMPLETION");
    // On the real authority such a call reverts (NotAdmitted): see the fence fork, where the original signed swap
    // after a terminal transition reverted and settled nothing.
    assert_eq!(report["ordering"]["onChain"]["status"], "FAIL");
}

#[test]
fn authority_rotation_after_completion() {
    // SYNTHETIC chain view (not a real execution): the real fork's successful rotateOperators transaction and
    // receipt appended to smoke1 as a block after AttemptCompleted, with the authority state made consistent with
    // it. The real authority refuses this (`_live` requires an ADMITTED attempt); the verifier must too.
    let f = fixture();
    let rotation = "0xd49c9297450a558f98f78b8e779158868cf459dcae828a9b5c16ea6ec16267bf";
    let fork = fork_capture("rotation");
    let mut capture = f.capture.clone();
    let last = capture["blocks"].as_array().unwrap().last().unwrap().clone();
    let number: u64 = last["number"].as_str().unwrap().parse().unwrap();
    let next = (number + 1).to_string();
    let mut tx = fork["blocks"][block_number(&fork, rotation)]["txs"][0].clone();
    tx["index"] = json!("0");
    capture["blocks"].as_array_mut().unwrap().push(json!({"hash": other_word(last["hash"].as_str().unwrap()),
        "number": next, "parentHash": last["hash"], "txs": [tx]}));
    let mut receipt = fork["receipts"][rotation].clone();
    receipt["blockNumber"] = json!(next);
    capture["receipts"][rotation] = receipt;
    let mut point = capture["state"][number.to_string()].clone();
    point["authority"]["swapOperator"] = json!("0x9965507d1a55bcc2695c58ba16fb37d819b0a4dc");
    point["authority"]["shockOperator"] = json!("0x976ea74026e726554db657fa54763abd0c3a0aa9");
    capture["state"][&next] = point;
    capture["toBlock"] = json!(next);
    let report = run(&f.files, &capture, &f.expectation);
    assert_c(&report, "AUTHORITY_EFFECT_AFTER_COMPLETION");
    assert_eq!(codes(&report), BTreeSet::from(["AUTHORITY_EFFECT_AFTER_COMPLETION".to_owned()]));
    assert_eq!(report["ordering"]["onChain"]["status"], "FAIL");
}

#[test]
fn shared_block_settlements_on_a_real_chain_fail_closed() {
    // Real fork with automine off: Turn 57 and Turn 58 swaps mined in one block. eth_call at block granularity
    // cannot show the state between them, so the profile refuses to reconcile them (brief case 19 boundary).
    let (files, expectation) = repositioned(&[(SWAP57, SWAP57, 71, 0), (SWAP58, SWAP58, 71, 1)],
        Some(("0x4ec3ef2acd419947c14c960e40351376f89977c4d390f862c529cc8feb38a955", 72)));
    let report = run(&files, &fork_capture("shared"), &expectation);
    assert_b(&report, "SHARED_BLOCK_STATE_UNAVAILABLE");
    assert_eq!(report["failedChecks"].as_array().unwrap().iter()
        .filter(|row| row["code"] == "SHARED_BLOCK_STATE_UNAVAILABLE").count(), 2);
    // The two operations shifted within the shared block: chain order no longer equals replay order.
    let mut capture = fork_capture("shared");
    let block = block_number(&capture, SWAP57);
    capture["blocks"][block]["txs"].as_array_mut().unwrap().reverse();
    for (index, row) in capture["blocks"][block]["txs"].as_array_mut().unwrap().iter_mut().enumerate() {
        row["index"] = json!(index.to_string());
    }
    capture["receipts"][SWAP57]["transactionIndex"] = json!("1");
    capture["receipts"][SWAP58]["transactionIndex"] = json!("0");
    let (files, expectation) = repositioned(&[(SWAP57, SWAP57, 71, 1), (SWAP58, SWAP58, 71, 0)],
        Some(("0x4ec3ef2acd419947c14c960e40351376f89977c4d390f862c529cc8feb38a955", 72)));
    let report = run(&files, &capture, &expectation);
    assert_b(&report, "OPERATION_ORDER_MISMATCH");
    assert_fires(&report, "ORDINAL_GAP");
}

// --- Stronger-proof boundary cases at TRUSTED_LOCAL_RPC ---------------------------------------------------------

/// Rewrite the Turn-1 swap's PoolKey in calldata (fee, or a currency), with the pool id and the payload
/// commitment recomputed consistently in the calldata and every event (brief case 8).
fn with_pool_key(edit: impl Fn(&mut identity::PoolKey)) -> Value {
    let f = fixture();
    let row = op("SWAP", "1");
    let tx = row["txHash"].as_str().unwrap();
    let mut capture = f.capture.clone();
    let block = block_number(&capture, tx);
    let input = hex::decode(capture["blocks"][block]["txs"][0]["input"].as_str().unwrap().trim_start_matches("0x")).unwrap();
    let call = super::abi::SwapCall::decode(&input).unwrap();
    let mut key = call.key;
    edit(&mut key);
    let seats: Vec<identity::Address> = capture["seats"].as_array().unwrap().iter()
        .map(|seat| identity::parse_address(seat.as_str().unwrap()).unwrap()).collect();
    let account = seats[usize::from(call.seat)];
    let payload = identity::swap_payload(&call.logical_key, &key.id(), call.zero_for_one, &call.amount_specified,
        &call.min_out, &account, &account);
    let mut bytes = input.clone();
    for (offset, word) in key.words().iter().enumerate() {
        let start = 4 + 32 * (2 + offset);
        bytes[start..start + 32].copy_from_slice(word);
    }
    capture["blocks"][block]["txs"][0]["input"] = json!(format!("0x{}", hex::encode(bytes)));
    relabel(&mut capture, tx, &hex_word(&call.payload_commitment), &hex_word(&payload));
    relabel(&mut capture, tx, &hex_word(&call.key.id()), &hex_word(&key.id()));
    capture
}

#[test]
fn pool_key_with_changed_fee_or_currency() {
    let f = fixture();
    let capture = with_pool_key(|key| key.fee = 3000);
    assert_c(&run(&f.files, &capture, &f.expectation), "CALLDATA_BINDING_MISMATCH");
    let capture = with_pool_key(|key| key.tick_spacing = 60);
    assert_c(&run(&f.files, &capture, &f.expectation), "CALLDATA_BINDING_MISMATCH");
    // The PART token in place of RAW in the RAW pool's key: an (unsorted) key that is neither admitted pool.
    let part = identity::parse_address("0x58b8719bbc03b89b3915f9afc725984e515d8f17").unwrap();
    let capture = with_pool_key(|key| if key.currency1 != part { key.currency1 = part });
    assert_c(&run(&f.files, &capture, &f.expectation), "CALLDATA_BINDING_MISMATCH");
}

#[test]
fn runtime_code_missing_or_changed() {
    // Brief case 6 at this profile: code must exist at admission and be unchanged to the end of the window. It is
    // not compared with an approved build (no allowlist is anchored), so a recompiled hook deployed and admitted
    // as such is NOT detected here.
    let f = fixture();
    let hook = "0x65efeedc49f0a001c64d981f2010cdef91deaa88";
    let mut capture = f.capture.clone();
    capture["code"][hook]["last"] = json!(other_word(capture["code"][hook]["last"].as_str().unwrap()));
    assert_c(&run(&f.files, &capture, &f.expectation), "RUNTIME_CODE_CHANGED");
    let mut capture = f.capture.clone();
    let empty = hex_word(&identity::keccak(&[]));
    capture["code"][hook] = json!({"admission": empty, "last": empty});
    assert_c(&run(&f.files, &capture, &f.expectation), "RUNTIME_CODE_MISSING");
    let mut capture = f.capture.clone();
    capture["code"].as_object_mut().unwrap().remove(hook);
    assert_c(&run(&f.files, &capture, &f.expectation), "INCOMPLETE_CHAIN_WINDOW");
    let report = run(&f.files, &f.capture, &f.expectation);
    assert_eq!(report["anchors"]["runtimeCodeKeccak"].as_object().unwrap().len(), 9);
}

#[test]
fn authority_lifecycle_state_must_match_the_events() {
    let f = fixture();
    // The authority still reports ADMITTED after the completion block.
    let completion = json_file(&f.files, "settlement/completion.json")["blockNumber"].as_str().unwrap().to_owned();
    let mut capture = f.capture.clone();
    capture["state"][&completion]["authority"]["status"] = json!("1");
    assert_c(&run(&f.files, &capture, &f.expectation), "AUTHORITY_STATE_MISMATCH");
    // Another binding digest in the authority's state.
    let mut capture = f.capture.clone();
    let digest = other_word(f.expectation["bindingDigest"].as_str().unwrap());
    capture["state"][&completion]["authority"]["bindingDigest"] = json!(digest);
    assert_c(&run(&f.files, &capture, &f.expectation), "AUTHORITY_STATE_MISMATCH");
}
