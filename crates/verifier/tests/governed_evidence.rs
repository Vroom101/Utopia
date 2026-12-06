//! `utopia-governance-evidence/v1` over Person B's genuine sprint-six local evidence (copied, unmodified), and
//! mutations of in-memory copies. The genuine set must be LEGACY_PROVISIONAL (EIP-191 fixture adapter), never
//! canonical; each mutation must be REFUSED with its specific code.
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use verifier::EvidenceFiles;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/governed/sprint-six");

fn files() -> EvidenceFiles {
    let mut files = EvidenceFiles::new();
    for entry in std::fs::read_dir(DIR).unwrap() {
        let entry = entry.unwrap();
        files.insert(entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path()).unwrap());
    }
    files
}

fn mutate(name: &str, edit: impl FnOnce(&mut Value)) -> EvidenceFiles {
    let mut files = files();
    let mut value: Value = serde_json::from_slice(&files[name]).unwrap();
    edit(&mut value);
    files.insert(name.to_owned(), serde_json::to_vec(&value).unwrap());
    files
}

fn refusal(files: &EvidenceFiles) -> String {
    let report = verifier::verify_governance_evidence(files);
    assert_eq!(report["overall"], "REFUSED", "{}", report["checks"]);
    report["refusal"]["code"].as_str().unwrap().to_owned()
}

#[test]
fn governed_sprint_six_is_legacy_provisional_not_canonical() {
    let report = verifier::verify_governance_evidence(&files());
    assert_eq!(report["refusal"], Value::Null, "{report:#}");
    assert_eq!(report["overall"], "LEGACY_PROVISIONAL");
    assert_eq!(report["authorizationClass"], "LEGACY_PROVISIONAL_EIP191");
    assert_eq!(report["execution"], "EXECUTION_NOT_VERIFIED");
    assert_eq!(report["settlements"].as_array().unwrap().len(), 24);
    assert!(report["settlements"].as_array().unwrap().iter().all(|s| s["classification"] == "ECONOMIC_SETTLEMENT"));
    let refusals = report["refusals"].as_array().unwrap();
    assert_eq!(refusals.len(), 14);
    let failed = refusals.iter().filter(|r| r["classification"] == "FAILED_SUBMISSION").count();
    let reverted = refusals.iter().filter(|r| r["classification"] == "REVERTED_SUBMISSION").count();
    assert_eq!((failed, reverted), (12, 2));
    let d6 = refusals.iter().find(|r| r["kind"] == "failedSettlement").unwrap();
    assert_eq!(d6["classification"], "FAILED_SUBMISSION");
    assert_eq!(d6["failureSelector"], "0x55e97b0d");
    assert_eq!(report["legacyAuthorization"]["classification"], "LEGACY_PROVISIONAL");
    assert_eq!(report["legacyAuthorization"]["canonical"], false);
    assert_eq!(report["legacyAuthorization"]["verified"], 4);
    let not_evaluated: Vec<_> = report["notEvaluated"].as_array().unwrap().iter().map(|n| n["id"].clone()).collect();
    for id in ["ADAPTER_CODE_HASH", "SIGNER_EPOCH", "ACCOUNT_RESULT_HASH", "SETTLEMENT_SIGNATURES", "CHAIN_CAPTURE"] {
        assert!(not_evaluated.contains(&json!(id)), "{id} must be NOT_EVALUATED");
    }
}

#[test]
fn governed_cli_reports_and_exits() {
    let output = Command::new(env!("CARGO_BIN_EXE_verifier")).args(["--verify-governance-evidence", DIR]).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["output"]["overall"], "LEGACY_PROVISIONAL");
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/governed/abi2-vectors.json");
    let output = Command::new(env!("CARGO_BIN_EXE_verifier")).arg("--verify-engine-authorization-vectors").arg(vectors)
        .output().unwrap();
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn governed_refuses_unassociated_account() {
    let files = mutate("governed-u2-local.json", |v| {
        v["results"][3]["account"] = json!("0x61c36a8d610163660E21a8b7359e1Cac0C9133e1");
    });
    assert_eq!(refusal(&files), "GOV_UNASSOCIATED_ACCOUNT");
}

#[test]
fn governed_refuses_wrong_signer_and_epoch() {
    let files = mutate("anchor.json", |v| v["engineSigner"]["address"] = json!("0x976ea74026e726554db657fa54763abd0c3a0aa9"));
    assert_eq!(refusal(&files), "GOV_WRONG_SIGNER");
    let mut files = mutate("anchor.json", |v| v["engineSigner"]["epoch"] = json!(2));
    let mut sidecar: Value = serde_json::from_slice(&files["governed-u2-local.json"]).unwrap();
    sidecar["engineAuthorization"]["signerEpoch"] = json!(1);
    files.insert("governed-u2-local.json".into(), serde_json::to_vec(&sidecar).unwrap());
    assert_eq!(refusal(&files), "GOV_STALE_EPOCH");
    let files = mutate("governed-u2-local.json", |v| v["engineAuthorization"]["signerEpoch"] = json!(3));
    assert_eq!(refusal(&files), "GOV_WRONG_EPOCH");
}

#[test]
fn governed_refuses_duplicate_logical_key() {
    let files = mutate("governed-u2-local.json", |v| {
        v["results"][5]["logicalKey"] = v["results"][4]["logicalKey"].clone();
    });
    assert_eq!(refusal(&files), "GOV_DUPLICATE_LOGICAL_KEY");
}

#[test]
fn governed_refuses_wrong_attempt_and_binding() {
    let other = json!("0x1582dcb9ca1c8e9aa25d8a6e6b8c0577b6688a4af1ceee025bd47fcc99f196e4");
    let files = mutate("governed-u2-local.json", |v| v["results"][0]["attemptId"] = other.clone());
    assert_eq!(refusal(&files), "GOV_ATTEMPT_MISMATCH");
    let files = mutate("governed-u2-local.json", |v| v["results"][2]["bindingDigest"] = other.clone());
    assert_eq!(refusal(&files), "GOV_BINDING_MISMATCH");
    let files = mutate("anchor.json", |v| v["bindingDigest"] = other.clone());
    assert_eq!(refusal(&files), "GOV_BINDING_DIGEST");
    let files = mutate("governed-u2-local.json", |v| v["deployment"]["binding"]["gcSupply"] = json!("229000001"));
    assert_eq!(refusal(&files), "GOV_BINDING_DIGEST");
}

#[test]
fn governed_refuses_altered_expected_output() {
    let files = mutate("governed-u2-local.json", |v| v["results"][2]["amountOut"] = json!("4"));
    assert_eq!(refusal(&files), "GOV_ACCOUNT_RESULT");
    let files = mutate("governed-u2-local.json", |v| v["receiptVerification"][6]["settlementEvent"]["amountOut"] = json!("1"));
    assert_eq!(refusal(&files), "GOV_CUSTODIAN_EVENT");
    let files = mutate("governed-u2-local.json", |v| v["results"][7]["reservesAfter"]["qty"] = json!("1"));
    assert_eq!(refusal(&files), "GOV_RESERVES");
}

#[test]
fn governed_failed_account_outcome_is_not_settlement() {
    let files = mutate("governed-u2-local.json", |v| {
        v["results"][1]["accountOutcomes"][0]["status"] = json!(6);
        v["results"][1]["accountOutcomes"][0]["statusName"] = json!("FAILED");
    });
    assert_eq!(refusal(&files), "GOV_FAILED_SUBMISSION_NOT_SETTLEMENT");
}

#[test]
fn governed_refuses_event_and_identity_tampering() {
    let files = mutate("governed-u2-local.json", |v| {
        v["results"][0]["accountOutcomes"][0]["address"] = json!("0xd292988441C632e0daf527b0bce9a47e76066eeE");
    });
    assert_eq!(refusal(&files), "GOV_ACCOUNT_OUTCOME");
    let files = mutate("governed-u2-local.json", |v| v["receiptVerification"][9]["operationSettledEvent"]["intentIndex"] = json!(3));
    assert_eq!(refusal(&files), "GOV_LOGICAL_KEY");
    let files = mutate("governed-u2-local.json", |v| v["receiptVerification"][4]["governedOperation"]["ordinal"] = json!("4"));
    assert_eq!(refusal(&files), "GOV_ADAPTER_EVENT");
    let files = mutate("governed-u2-local.json", |v| {
        let results = v["results"].as_array_mut().unwrap();
        results.remove(10);
        v["receiptVerification"].as_array_mut().unwrap().remove(10);
    });
    assert_eq!(refusal(&files), "GOV_ORDINAL_GAP");
    let files = mutate("governed-u2-local.json", |v| v["sharedOrdinalAfter"] = json!("25"));
    assert_eq!(refusal(&files), "GOV_SHARED_ORDINAL");
}

#[test]
fn governed_refuses_mapping_and_policy_drift() {
    let files = mutate("anchor.json", |v| v["accounts"][2]["seatIndex"] = json!(3));
    assert_eq!(refusal(&files), "GOV_ANCHOR_SCHEMA");
    let files = mutate("anchor.json", |v| v["accounts"][2]["operator"] = json!("0x0000000000000000000000000000000000000bad"));
    assert_eq!(refusal(&files), "GOV_MAPPING");
    let files = mutate("agent-provisioning.json", |v| {
        v["agents"][1]["marketPermissions"]["selectorTargetsReadback"][0][0] = json!("0x0000000000000000000000000000000000000bad");
    });
    assert_eq!(refusal(&files), "GOV_PERMISSION_POLICY");
    // Anchoring the canonical selectors cannot make legacy EIP-191 evidence canonical.
    let files = mutate("anchor.json", |v| v["permissionPolicy"]["marketSelectors"] =
        json!(["0x749d5dce", "0x7fd54083", "0x79afa135", "0x80348b79"]));
    assert_eq!(refusal(&files), "GOV_SELECTOR_UNKNOWN");
}

#[test]
fn governed_refuses_tampered_refusals_and_legacy_signatures() {
    let files = mutate("targeted-denials.json", |v| v["denials"][1]["balancesAfter"]["currentReserves"]["raw"][0] = json!("1"));
    assert_eq!(refusal(&files), "GOV_REFUSAL_STATE_CHANGED");
    let files = mutate("targeted-denials.json", |v| v["denials"][0]["outcomes"][0]["status"] = json!(5));
    assert_eq!(refusal(&files), "GOV_REFUSAL_OUTCOME");
    let files = mutate("targeted-denials.json", |v| v["denials"][3]["failureSelector"] = json!("0x55e97b0d"));
    assert_eq!(refusal(&files), "GOV_REFUSAL_SELECTOR");
    let files = mutate("targeted-denials.json", |v| v["denials"][4]["nonceAfter"] = json!(v["denials"][4]["nonceBefore"].clone()));
    assert_eq!(refusal(&files), "GOV_REFUSAL_NONCE");
    // The unassociated probe must really be unassociated.
    let files = mutate("unassociated-account-probe.json", |v| {
        v["denial"]["account"] = json!("0x85FdC019CED2E45cf702ecc3ccBdfd01C7D78269");
        v["denial"]["outcomes"][0]["address"] = json!("0x85fdc019ced2e45cf702ecc3ccbdfd01c7d78269");
    });
    assert_eq!(refusal(&files), "GOV_REFUSAL_MAPPING");
    let files = mutate("provisional-eip191-vectors.json", |v| v["vectors"][2]["op"]["expectedAmountOut"] = json!("4"));
    assert_eq!(refusal(&files), "GOV_LEGACY_SIGNATURE");
    let files = mutate("provisional-eip191-vectors.json", |v| {
        let sig = v["vectors"][1]["signature"].as_str().unwrap().to_owned();
        let flipped = if sig.ends_with("1b") { format!("{}1c", &sig[..sig.len() - 2]) } else { format!("{}1b", &sig[..sig.len() - 2]) };
        v["vectors"][1]["signature"] = json!(flipped);
    });
    assert_eq!(refusal(&files), "GOV_LEGACY_SIGNATURE");
}

#[test]
fn governed_requires_anchor_and_profile() {
    let mut files = files();
    files.remove("anchor.json");
    assert_eq!(refusal(&files), "GOV_INPUT_MISSING");
    let files = mutate("anchor.json", |v| v["format"] = json!("utopia-contract-match/v1"));
    assert_eq!(refusal(&files), "GOV_ANCHOR_FORMAT");
}

const CANONICAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/governed/canonical");

fn canonical() -> (EvidenceFiles, Value) {
    let mut evidence = EvidenceFiles::new();
    for name in ["anchor.json", "agent-provisioning.json", "governed-u2-local.json", "engine-authorizations.json"] {
        evidence.insert(name.into(), std::fs::read(Path::new(CANONICAL).join(name)).unwrap());
    }
    let capture = serde_json::from_slice(&std::fs::read(Path::new(CANONICAL).join("governance-capture.json")).unwrap()).unwrap();
    (evidence, capture)
}

fn sha256(bytes: &[u8]) -> String {
    // Use the same fixture-independent SHA-256 implementation as the frozen profile.
    hex::encode(canonical_codec::sha256_raw(bytes))
}

fn captured_report(files: &EvidenceFiles, capture: &Value) -> Value {
    let bytes = serde_json::to_vec(capture).unwrap();
    verifier::verify_captured_governance_evidence(files, &bytes, &sha256(&files["anchor.json"]), &sha256(&bytes))
}

#[test]
fn governed_canonical_capture_binds_receipts_and_signed_calldata() {
    let (files, capture) = canonical();
    assert_eq!(verifier::verify_governance_evidence(&files)["refusal"]["code"], "GOV_CAPTURE_REQUIRED");
    let report = captured_report(&files, &capture);
    assert_eq!(report["overall"], "GOVERNED_CANONICAL_CAPTURE_VERIFIED", "{report:#}");
    assert_eq!(report["settlements"].as_array().unwrap().len(), 1);
    assert!(report["settlements"][0]["authorizationDigest"].is_string());
    let raw = serde_json::to_vec(&capture).unwrap();
    let rejected = verifier::verify_captured_governance_evidence(&files, &raw, "invalid", &sha256(&raw));
    assert_eq!(rejected["refusal"]["code"], "GOV_ANCHOR_PIN");
    let rejected = verifier::verify_captured_governance_evidence(&files, &raw, &sha256(&files["anchor.json"]), "invalid");
    assert_eq!(rejected["refusal"]["code"], "GOV_CAPTURE_PIN");
}

#[test]
fn governed_canonical_capture_rejects_tampered_receipts_calls_and_state() {
    let (files, capture) = canonical();
    let tx = capture["chain"]["blocks"][2]["txs"][0]["hash"].as_str().unwrap();
    let mut changed = capture.clone();
    changed["chain"]["receipts"][tx]["logs"][3]["data"] = json!("0x".to_owned() + &"00".repeat(128));
    assert_eq!(captured_report(&files, &changed)["refusal"]["code"], "GOV_CAPTURE_ACCOUNT");
    let mut changed = capture.clone();
    let data = changed["chain"]["receipts"][tx]["logs"][3]["data"].as_str().unwrap();
    changed["chain"]["receipts"][tx]["logs"][3]["data"] = json!(data[..data.len() - 64].to_owned() + &"00".repeat(32));
    assert_eq!(captured_report(&files, &changed)["refusal"]["code"], "GOV_RESULT_HASH");
    let mut changed = capture.clone();
    changed["chain"]["receipts"][tx]["logs"][4]["topics"][1] = json!(format!("0x{:064x}", 99));
    assert_eq!(captured_report(&files, &changed)["refusal"]["code"], "GOV_CAPTURE_ACCOUNT");
    let mut changed = capture.clone();
    changed["operations"][tx]["adapterCall"]["input"] = json!("0x749d5dce");
    assert_eq!(captured_report(&files, &changed)["refusal"]["code"], "GOV_CAPTURE_AUTHORIZATION");
    let mut changed = capture.clone();
    changed["operations"][tx]["permissionReadback"]["marketPermissions"][0]["targets"] = json!([]);
    assert_eq!(captured_report(&files, &changed)["refusal"]["code"], "GOV_CAPTURE_PERMISSION_POLICY");
    let mut changed = capture.clone();
    changed["operations"][tx]["signerReadback"]["epoch"] = json!(2);
    assert_eq!(captured_report(&files, &changed)["refusal"]["code"], "GOV_STALE_EPOCH");
    let mut changed = capture.clone();
    changed["chain"]["state"]["2"]["lastOrdinal"] = json!("2");
    assert_eq!(captured_report(&files, &changed)["refusal"]["code"], "GOV_CAPTURE_STATE");
}

#[test]
fn governed_canonical_empty_failed_result_spends_no_economic_ordinal() {
    let (mut files, mut capture) = canonical();
    let source = capture["chain"]["blocks"][2]["txs"][0].clone();
    let tx = source["hash"].as_str().unwrap();
    let failed_tx = format!("0x{:064x}", 301);
    let failed_ledger = format!("0x{:064x}", 4);
    let adapter = capture["operations"][tx]["adapterCall"]["to"].as_str().unwrap();
    let operator = capture["operations"][tx]["permissionReadback"]["operator"].as_str().unwrap();
    let account = source["to"].as_str().unwrap();
    let mut terminal = capture["chain"]["receipts"][tx]["logs"][3].clone();
    let mut result = capture["chain"]["receipts"][tx]["logs"][4].clone();
    let prior_data = terminal["data"].as_str().unwrap();
    terminal["data"] = json!(format!("0x{:064x}{}{}", 6, &prior_data[66..194], "00".repeat(32)));
    terminal["topics"][1] = json!(failed_ledger);
    terminal["logIndex"] = json!("15");
    result["topics"][1] = json!(failed_ledger);
    result["data"] = json!(format!("0x{:064x}{:064x}", 32, 0));
    result["logIndex"] = json!("16");
    let sidecar: Value = serde_json::from_slice(&files["governed-u2-local.json"]).unwrap();
    let final_state = &sidecar["finalProtectedBalanceReadback"];
    let outcome = json!({"address":account, "txId":"4", "status":6, "requester":operator, "target":adapter,
        "operationType":sidecar["results"][0]["accountOutcomes"][0]["operationType"], "functionHash":"0x749d5dce",
        "result":"0x", "resultHash":format!("0x{:064x}",0)});
    let denials = json!({"chainId":sidecar["chainId"],"attemptId":sidecar["deployment"]["attemptId"],
        "bindingDigest":sidecar["deployment"]["bindingDigest"], "denials":[{"kind":"emptyRevert",
        "account":account, "transactionHash":failed_tx, "blockNumber":"2", "blockHash":sidecar["results"][0]["blockHash"],
        "outerStatus":"success", "failureSelector":"0x", "outcomes":[outcome], "nonceBefore":"1","nonceAfter":"2",
        "sharedOrdinalUnchanged":"1","balancesBefore":final_state,"balancesAfter":final_state}]});
    files.insert("targeted-denials.json".into(), serde_json::to_vec(&denials).unwrap());
    let mut failed = source;
    failed["hash"] = json!(failed_tx);
    failed["index"] = json!("1");
    failed["nonce"] = json!("1");
    capture["chain"]["blocks"][2]["txs"].as_array_mut().unwrap().push(failed);
    capture["chain"]["receipts"][&failed_tx] = json!({"status":"1","blockNumber":"2","transactionIndex":"1","gasUsed":"0",
        "logs":[terminal,result]});
    let report = captured_report(&files, &capture);
    assert_eq!(report["overall"], "GOVERNED_CANONICAL_CAPTURE_VERIFIED", "{report:#}");
    assert_eq!(report["settlements"].as_array().unwrap().len(), 1);
    assert_eq!(report["refusals"][0]["classification"], "FAILED_SUBMISSION");
    assert_eq!(report["refusals"][0]["economicApplication"], false);
}
