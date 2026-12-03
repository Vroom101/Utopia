mod common;

use common::*;
use canonical_codec::sha256_json;
use serde_json::{Value, json};
use tournament_runner::{
    coordinator::{ChainPort, ChainView},
    lifecycle::{Call, Role},
    release::{IndependentVerifier, ReleaseInputs, Scope, assess, assess_verified},
    schedule::RetailSchedule,
};

#[test]
fn qualification_with_complete_local_evidence_has_qualification_scope() {
    let mut h = harness("qualification-scope", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION_COMMITTED"));
    let view = h.chain.view().unwrap();
    let plan = &h.coordinator.plan;
    let release = assess(&view, &h.coordinator.store, &ReleaseInputs {
        season_id: plan.season_id, policy: &plan.policy, baselines: &plan.baselines, retail: plan.retail.as_ref()
    });
    assert_eq!(release.scope, Scope::QualificationOnly);
    assert!(release.failures.is_empty(), "{:?}", release.failures);
    assert!(release.standings.is_none());
}

#[test]
fn local_synthetic_final_evidence_cannot_release_public_standings() {
    let mut h = harness("synthetic-release", ascending);
    drive(&mut h.coordinator, &h.chain, None);
    h.chain.mine(4);
    let view = h.chain.view().unwrap();
    let plan = &h.coordinator.plan;
    let release = assess(&view, &h.coordinator.store, &ReleaseInputs {
        season_id: plan.season_id, policy: &plan.policy, baselines: &plan.baselines, retail: plan.retail.as_ref()
    });
    assert_eq!(release.scope, Scope::Finalized);
    assert!(release.standings.is_none(), "local attempt rows cannot authorize standings");
    assert_eq!(release.failures, ["INDEPENDENT_VERIFICATION_REQUIRED"]);
}

struct VerifiedReportFixture;

impl IndependentVerifier for VerifiedReportFixture {
    fn verify_finalized(&self, view: &ChainView, files: &std::collections::BTreeMap<String, Vec<u8>>) -> Result<Value, String> {
        let committed = view.results.as_ref().unwrap();
        let sha = |domain, schema, path: &str| {
            hex::encode(sha256_json::retail(domain, schema, &files[path], "0.9").unwrap())
        };
        assert_eq!(sha("RESULT_MANIFEST", "result-manifest", "stages/result-manifest.json"), committed.digests[0]);
        assert_eq!(sha("EVIDENCE_MANIFEST", "evidence-manifest", "evidence-manifest.json"), committed.digests[1]);
        let schedule: Value = serde_json::from_slice(&files["schedule-manifest.json"]).unwrap();
        assert_eq!(schedule["matches"].as_array().unwrap().len(), 54 + 36);
        Ok(json!({"mode": "EXHIBITION", "ruleset": "NOT_CALIBRATED", "evidence": "COMPLETE",
            "commitment": "COMMITMENT_VERIFIED", "transitions": "TRACE_VERIFIED", "execution": "EXECUTION_NOT_VERIFIED",
            "validity": "NOT_INVALIDATED", "failedChecks": []}))
    }
}

#[test]
fn retail_release_fixture_requires_depth_and_withholds_tied_standings_after_invalidity() {
    let mut h = harness("retail-release", |id| if id < 3 { 100 } else { 25 });
    let ruleset = include_bytes!("../../../fixtures/golden/retail/ruleset-0.9.p20.json");
    let digest = "be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb";
    h.coordinator.plan.retail = Some(RetailSchedule::new(ruleset, digest).unwrap());
    drive(&mut h.coordinator, &h.chain, Some("RESULTS_COMMITTED"));
    let plan = &h.coordinator.plan;
    let inputs = ReleaseInputs { season_id: plan.season_id, policy: &plan.policy,
        baselines: &plan.baselines, retail: plan.retail.as_ref() };
    let pending = assess_verified(&h.chain.view().unwrap(), &h.coordinator.store, &inputs, Some(&VerifiedReportFixture));
    assert_eq!(pending.scope, Scope::ResultsCommitted);
    assert!(pending.failures.is_empty(), "{:?}", pending.failures);
    assert!(pending.standings.is_none());
    drive(&mut h.coordinator, &h.chain, None);
    let plan = &h.coordinator.plan;
    let inputs = ReleaseInputs { season_id: plan.season_id, policy: &plan.policy,
        baselines: &plan.baselines, retail: plan.retail.as_ref() };
    let unconfirmed = assess_verified(&h.chain.view().unwrap(), &h.coordinator.store, &inputs, Some(&VerifiedReportFixture));
    assert_eq!(unconfirmed.failures, ["FINALIZATION_CONFIRMATION_DEPTH"]);
    assert!(unconfirmed.standings.is_none());
    h.chain.mine(4);
    let release = assess_verified(&h.chain.view().unwrap(), &h.coordinator.store, &inputs, Some(&VerifiedReportFixture));
    assert!(release.failures.is_empty(), "{:?}", release.failures);
    let standings = release.standings.unwrap();
    let rankings = standings["rankings"].as_array().unwrap();
    assert_eq!(rankings.iter().filter_map(|row| row["rank"].as_str()).collect::<Vec<_>>(), ["1", "1", "3"]);
    assert_eq!(rankings.iter().filter(|row| row["kind"] == "1" && row.get("rank").is_none()).count(), 3);
    h.chain.call(Role::Admin, Call::RecordInvalidity { evidence_present: true }, None).unwrap();
    let invalidated = assess_verified(&h.chain.view().unwrap(), &h.coordinator.store, &inputs, Some(&VerifiedReportFixture));
    assert_eq!(invalidated.failures, ["INVALIDITY_RECORDED"]);
    assert!(invalidated.standings.is_none());
}
