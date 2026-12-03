use super::*;

fn ruleset() -> Value {
    serde_json::from_str(include_str!("../../fixtures/golden/retail/ruleset-0.9.p20.json")).unwrap()
}

fn report() -> Value {
    serde_json::from_str(include_str!("../schema/fixtures/retail/valid/calibration-report--not-run.json")).unwrap()
}

const DIGEST: &str = "be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb";

fn verify(report: &Value, bundle: &EvidenceFiles) -> Result<&'static str> {
    let files = bundle.keys().cloned().collect();
    verify_retail_calibration(bundle, &files, report, &ruleset(), DIGEST)
}

// T42 guard: the authentic unevaluated report binds and is never reported as passed.
#[test]
fn retail_calibration_not_run_report_binds_and_never_authorizes() {
    assert_eq!(verify(&report(), &EvidenceFiles::new()), Ok("NOT_CALIBRATED"));
}

#[test]
fn retail_calibration_report_bound_to_another_ruleset_or_runtime_is_rejected() {
    let mut other_ruleset = report();
    other_ruleset["rulesetSha256"] = json!("00".repeat(32));
    assert_eq!(verify(&other_ruleset, &EvidenceFiles::new()), Err("CALIBRATION_BINDING_MISMATCH"));
    let mut other_runtime = report();
    other_runtime["runtimeConfiguration"]["memoryBytes"] = json!("268435457");
    assert_eq!(verify(&other_runtime, &EvidenceFiles::new()), Err("CALIBRATION_BINDING_MISMATCH"));
}

#[test]
fn retail_calibration_gate_coverage_cannot_be_altered_without_evidence() {
    let mut evaluated = report();
    evaluated["gates"][1]["status"] = json!("PASSED");
    assert_eq!(verify(&evaluated, &EvidenceFiles::new()), Err("CALIBRATION_BINDING_MISMATCH"));
    let mut orphan = report();
    orphan["retailCheckEvidence"] = json!([{"name": "retail independent verification", "evidenceSha256": "11".repeat(32)}]);
    assert_eq!(verify(&orphan, &EvidenceFiles::new()), Err("CALIBRATION_BINDING_MISMATCH"));
}

// The digest string alone is never evidence: a referenced file must exist and, because B0 specifies
// no gate artifact with Match coverage, even byte-matching content cannot authorize an evaluated gate.
#[test]
fn retail_calibration_referenced_evidence_bytes_are_checked_not_merely_the_digest() {
    let content = b"claimed verifier evidence".to_vec();
    let mut claim = report();
    claim["overallResult"] = json!("INCOMPLETE");
    claim["gates"][1]["status"] = json!("FAILED");
    claim["retailCheckEvidence"] = json!([{"name": "retail independent verification", "evidenceSha256": raw(&content)}]);
    assert_eq!(verify(&claim, &EvidenceFiles::new()), Err("CALIBRATION_BINDING_MISMATCH"));
    let bundle = EvidenceFiles::from([("calibration/retail-verification.json".to_owned(), content)]);
    assert_eq!(verify(&claim, &bundle), Err("CALIBRATION_BINDING_MISMATCH"));
}

#[test]
fn plan2_12_resolvable_offline_inventory_is_rejected_as_retail_check_evidence() {
    let content = include_bytes!("../../fixtures/offline-calibration/agent-failure-case/bundle/offline-calibration/evidence-inventory.json").to_vec();
    let mut claim = report();
    claim["overallResult"] = json!("CALIBRATION_INCOMPLETE");
    let gate = claim["gates"].as_array_mut().unwrap().iter_mut()
        .find(|gate| gate["name"] == "retail independent verification").unwrap();
    gate["status"] = json!("INCOMPLETE");
    claim["retailCheckEvidence"] = json!([{
        "name": "retail independent verification", "evidenceSha256": raw(&content),
    }]);
    retail_document("calibration-report", &serde_json::to_vec(&claim).unwrap()).unwrap();
    assert_eq!(calibration::validate_retail(&claim, &ruleset(), DIGEST).map_err(|error| error.code), Ok("CALIBRATION_INCOMPLETE"));
    // Use a tournament path so the narrow offline namespace guard cannot mask this check.
    let bundle = EvidenceFiles::from([("calibration/retail-verification.json".to_owned(), content)]);
    assert_eq!(verify(&claim, &bundle), Err("CALIBRATION_BINDING_MISMATCH"));
}
