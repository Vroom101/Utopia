//! Standings release gate and the Season feed projection.
//!
//! Standings are released only for a confirmed FINALIZED Exhibition whose committed evidence can be
//! retrieved from the content-bound store and re-derived: typed digests, attempt ledgers, rankings and
//! schedules are recomputed from chain facts and the retained files, never read back from the publisher's
//! summary. Qualification-only completion is reported as such and is never a finalization claim.
use std::collections::BTreeMap;

use canonical_codec::{encode_final_roster, keccak256, sha256_json};
use serde_json::{Value, json};

use crate::{
    attempts::{audit_ledger, ledger_from_json},
    coordinator::{ChainView, Commitment, wire_rows},
    evidence::{EvidenceError, EvidenceStore, evidence_manifest_digest, raw_sha256_hex},
    lifecycle::State,
    schedule::{RetailSchedule, final_roster, final_schedule, qualification_result, qualification_schedule, rank_final,
        select_finalists},
};

pub const FEED_SCHEMA: &str = "agentcapital.season-feed.proposal-1";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    /// Nothing is committed on chain yet.
    NotStarted,
    /// Qualification committed and retrievable. Not a finalization and never "complete".
    QualificationOnly,
    /// Results committed; the challenge window may still cancel them.
    ResultsCommitted,
    Finalized,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub scope: Scope,
    /// Reason codes for every check that failed; empty only when the claim is fully supported.
    pub failures: Vec<String>,
    pub standings: Option<Value>,
}

pub struct ReleaseInputs<'a> {
    pub season_id: u64,
    pub policy: &'a Value,
    pub baselines: &'a Value,
    pub retail: Option<&'a RetailSchedule>,
}

/// Trusted application adapter invoking the independent public verifier on the exact bytes and its
/// separately retrieved chain facts. Implementations must reject a mismatch with this chain view.
pub trait IndependentVerifier {
    fn verify_finalized(&self, view: &ChainView, files: &BTreeMap<String, Vec<u8>>) -> Result<Value, String>;
}

fn typed(domain: &str, schema: &str, bytes: &[u8]) -> Option<String> {
    sha256_json(domain, schema, bytes).ok().map(hex::encode)
}

fn json_file(files: &BTreeMap<String, Vec<u8>>, path: &str) -> Result<Value, String> {
    let bytes = files.get(path).ok_or_else(|| format!("MISSING_EVIDENCE_FILE:{path}"))?;
    serde_json::from_slice(bytes).map_err(|_| format!("UNPARSEABLE_EVIDENCE_FILE:{path}"))
}

fn retrieval_failure(error: EvidenceError) -> String {
    match error {
        EvidenceError::Missing(what) => format!("MISSING_EVIDENCE:{what}"),
        EvidenceError::Tampered { .. } => "TAMPERED_EVIDENCE".into(),
        EvidenceError::ManifestInvalid(why) => format!("EVIDENCE_MANIFEST_INVALID:{why}"),
        EvidenceError::Io(why) => format!("EVIDENCE_IO:{why}"),
    }
}

fn want(failures: &mut Vec<String>, ok: bool, code: &str) {
    if !ok {
        failures.push(code.to_string());
    }
}

/// Qualification files are checked against the on-chain Qualification commitment.
fn check_qualification(files: &BTreeMap<String, Vec<u8>>, commitment: &Commitment, view: &ChainView,
    inputs: &ReleaseInputs<'_>, failures: &mut Vec<String>) -> Option<(Value, Value)> {
    let result = match json_file(files, "stages/qualification-result.json") {
        Ok(v) => v,
        Err(code) => return { failures.push(code); None },
    };
    let roster = json_file(files, "stages/final-roster.json");
    let matrix = json_file(files, "stages/final-matrix.json");
    let (Ok(roster), Ok(matrix)) = (roster, matrix) else {
        failures.push("MISSING_EVIDENCE_FILE:final roster or matrix".into());
        return None;
    };
    want(failures, typed("STAGE_RESULT", "stage-result", result.to_string().as_bytes()).as_deref() == Some(&commitment.digests[0]),
        "QUALIFICATION_RESULT_DIGEST_MISMATCH");
    let baseline_set = json!({"schemaVersion": "0.8", "baselines": inputs.baselines});
    let keccak = encode_final_roster(&roster, &baseline_set).map(|b| hex::encode(keccak256(b))).ok();
    want(failures, keccak.as_deref() == Some(&commitment.digests[1]), "FINAL_ROSTER_DIGEST_MISMATCH");
    want(failures, typed("SCHEDULE_MANIFEST", "final-matrix", matrix.to_string().as_bytes()).as_deref() == Some(&commitment.digests[2]),
        "FINAL_MATRIX_DIGEST_MISMATCH");

    // Reconstruct from chain facts: schedule, complete attempt selection and the ranking itself.
    let seed = view.master_seed.clone().unwrap_or_default();
    let season = inputs.season_id.to_string();
    let schedule_input = json!({"seasonId": season, "policy": inputs.policy, "masterSeed": seed,
        "submissions": view.approved, "baselines": inputs.baselines});
    let expected = match inputs.retail {
        Some(retail) => retail.qualification(&schedule_input),
        None => qualification_schedule(&schedule_input),
    }.ok();
    let rows = expected.as_ref().and_then(|s| s["matches"].as_array().cloned()).unwrap_or_default();
    let stored = json_file(files, "stages/qualification-matrix.json");
    want(failures, stored.as_ref().map(|s| s["matches"] == json!(wire_rows(&rows))).unwrap_or(false),
        "QUALIFICATION_SCHEDULE_MISMATCH");
    let records = json_file(files, "ledger/qualification-attempts.json").ok().and_then(|v| ledger_from_json(&v));
    let selected = records.and_then(|r| audit_ledger(0, rows.len(), &r).ok());
    match selected {
        None => failures.push("QUALIFICATION_ATTEMPTS_INCOMPLETE".into()),
        Some(selected) => {
            let scoring = json!({"seasonId": season, "policy": inputs.policy,
                "submissions": view.approved, "results": selected});
            let recomputed = qualification_result(&scoring).ok();
            want(failures, recomputed.as_ref() == Some(&result), "QUALIFICATION_RANKING_MISMATCH");
            let rebuilt_roster = select_finalists(&scoring).and_then(|selection| final_roster(&json!({
                "seasonId": season, "finalists": selection["finalists"], "baselines": inputs.baselines
            }))).ok();
            want(failures, rebuilt_roster.as_ref() == Some(&roster), "FINALIST_SELECTION_MISMATCH");
        }
    }
    Some((roster, result))
}

fn bundle_failure(failures: &mut Vec<String>, error: EvidenceError) {
    failures.push(retrieval_failure(error));
}

pub fn assess(view: &ChainView, store: &EvidenceStore, inputs: &ReleaseInputs<'_>) -> Release {
    assess_verified(view, store, inputs, None)
}

pub fn assess_verified(view: &ChainView, store: &EvidenceStore, inputs: &ReleaseInputs<'_>,
    verifier: Option<&dyn IndependentVerifier>) -> Release {
    let mut failures = Vec::new();
    let scope = match view.state {
        State::Cancelled => Scope::Cancelled,
        State::Finalized => Scope::Finalized,
        State::ResultsCommitted => Scope::ResultsCommitted,
        State::QualificationCommitted | State::Final => Scope::QualificationOnly,
        _ => Scope::NotStarted,
    };
    if !view.exhibition || view.season_id != inputs.season_id {
        return Release { scope, failures: vec!["EXHIBITION_SEASON_MISMATCH".into()], standings: None };
    }
    if matches!(scope, Scope::NotStarted | Scope::Cancelled) {
        if view.invalidity_recorded {
            failures.push("INVALIDITY_RECORDED".into());
        }
        return Release { scope, failures, standings: None };
    }
    if view.invalidity_recorded {
        failures.push("INVALIDITY_RECORDED".into());
    }
    let Some(q) = view.qualification.as_ref() else {
        failures.push("QUALIFICATION_COMMITMENT_ABSENT".into());
        return Release { scope, failures, standings: None };
    };
    if scope == Scope::QualificationOnly {
        match retrieve(store, q, 4) {
            Ok(files) => {
                check_qualification(&files, q, view, inputs, &mut failures);
            }
            Err(error) => bundle_failure(&mut failures, error),
        }
        return Release { scope, failures, standings: None };
    }

    let Some(r) = view.results.as_ref() else {
        failures.push("RESULTS_COMMITMENT_ABSENT".into());
        return Release { scope, failures, standings: None };
    };
    let mut files = match retrieve(store, r, 2) {
        Ok(files) => files,
        Err(error) => {
            bundle_failure(&mut failures, error);
            return Release { scope, failures, standings: None };
        }
    };
    // The Qualification evidence manifest carried inside the Final bundle must be the committed one.
    let carried = files.get("stages/qualification-evidence-manifest.json");
    want(&mut failures, q.digests.len() == 4 && carried.is_some_and(|bytes| {
        evidence_manifest_digest(bytes).ok().as_ref() == q.digests.get(3)
            && store.uri(&raw_sha256_hex(bytes)) == q.uri
            && carried_entries_match(bytes, &files)
    }),
        "QUALIFICATION_EVIDENCE_NOT_CARRIED");
    let qualification = (q.digests.len() == 4)
        .then(|| check_qualification(&files, q, view, inputs, &mut failures)).flatten();

    let manifest = json_file(&files, "stages/result-manifest.json");
    let result = json_file(&files, "stages/final-result.json");
    let (Ok(manifest), Ok(result)) = (manifest, result) else {
        failures.push("MISSING_FINAL_EVIDENCE".into());
        return Release { scope, failures, standings: None };
    };
    let manifest_bytes = manifest.to_string();
    let manifest_digest = if inputs.retail.is_some() {
        sha256_json::retail("RESULT_MANIFEST", "result-manifest", manifest_bytes.as_bytes(), "0.9").ok().map(hex::encode)
    } else {
        typed("RESULT_MANIFEST", "result-manifest", manifest_bytes.as_bytes())
    };
    want(&mut failures, manifest_digest.as_deref() == Some(&r.digests[0]),
        "RESULT_MANIFEST_DIGEST_MISMATCH");
    want(&mut failures, typed("STAGE_RESULT", "stage-result", result.to_string().as_bytes()).as_deref()
        == manifest["finalResultSha256"].as_str(), "FINAL_RESULT_DIGEST_MISMATCH");
    want(&mut failures, q.digests.len() == 4 && manifest["qualificationResultSha256"] == json!(q.digests[0])
        && manifest["finalRosterKeccak256"] == json!(q.digests[1]) && manifest["finalMatrixSha256"] == json!(q.digests[2]),
        "RESULT_MANIFEST_BINDING_MISMATCH");

    if let Some((roster, _)) = qualification {
        let input = json!({"policy": inputs.policy, "masterSeed": view.master_seed,
            "roster": roster, "finalists": finalists_from(&roster, view)});
        let finals = match inputs.retail {
            Some(retail) => retail.final_stage(&input),
            None => final_schedule(&input),
        }.ok();
        let rows = finals.as_ref().and_then(|s| s["matches"].as_array().cloned()).unwrap_or_default();
        let stored = json_file(&files, "stages/final-matrix.json");
        want(&mut failures, stored.as_ref().map(|s| s["matches"] == json!(wire_rows(&rows))).unwrap_or(false),
            "FINAL_SCHEDULE_MISMATCH");
        let records = json_file(&files, "ledger/final-attempts.json").ok().and_then(|v| ledger_from_json(&v));
        match records.and_then(|r| audit_ledger(1, rows.len(), &r).ok()) {
            None => failures.push("FINAL_ATTEMPTS_INCOMPLETE".into()),
            Some(selected) => {
                let ranking = rank_final(&json!({"policy": inputs.policy, "roster": roster,
                    "submissions": finalists_from(&roster, view), "results": selected})).ok();
                want(&mut failures, ranking.as_ref() == Some(&result), "FINAL_RANKING_MISMATCH");
            }
        }
    }

    if scope == Scope::Finalized {
        let confirmed = view.finalized_block.is_some_and(|block|
            block >= r.block.saturating_add(view.confirm_depth)
                && view.block >= block.saturating_add(view.confirm_depth));
        want(&mut failures, confirmed, "FINALIZATION_CONFIRMATION_DEPTH");
        if failures.is_empty() {
            match verifier {
                None => failures.push("INDEPENDENT_VERIFICATION_REQUIRED".into()),
                Some(verifier) => {
                    match store.retrieve_bundle_manifest(&r.digests[1]) {
                        Err(error) => bundle_failure(&mut failures, error),
                        Ok(bytes) => {
                            files.insert("evidence-manifest.json".into(), bytes);
                            match verifier.verify_finalized(view, &files) {
                                Ok(report) if verified_final(&report) => {}
                                _ => failures.push("INDEPENDENT_VERIFICATION_FAILED".into()),
                            }
                        }
                    }
                }
            }
        }
    }
    let standings = (scope == Scope::Finalized && failures.is_empty()).then(|| standings_of(view, &result, r));
    Release { scope, failures, standings }
}

fn retrieve(store: &EvidenceStore, commitment: &Commitment, count: usize) -> Result<BTreeMap<String, Vec<u8>>, EvidenceError> {
    if commitment.digests.len() != count {
        return Err(EvidenceError::ManifestInvalid("wrong commitment digest count".into()));
    }
    let digest = &commitment.digests[count - 1];
    let manifest = store.retrieve_bundle_manifest(digest)?;
    if commitment.uri != store.uri(&raw_sha256_hex(&manifest)) {
        return Err(EvidenceError::ManifestInvalid("commitment URI does not identify the manifest".into()));
    }
    store.retrieve_bundle(digest)
}

fn carried_entries_match(bytes: &[u8], files: &BTreeMap<String, Vec<u8>>) -> bool {
    let Ok(manifest) = canonical_codec::parse_json(bytes) else { return false };
    manifest["files"].as_array().is_some_and(|entries| entries.iter().all(|entry| {
        entry["path"].as_str().and_then(|path| files.get(path))
            .is_some_and(|bytes| entry["sha256"] == raw_sha256_hex(bytes))
    }))
}

fn verified_final(report: &Value) -> bool {
    report["mode"] == "EXHIBITION" && report["ruleset"] == "NOT_CALIBRATED"
        && report["evidence"] == "COMPLETE" && report["commitment"] == "COMMITMENT_VERIFIED"
        && report["transitions"] == "TRACE_VERIFIED" && report["execution"] == "EXECUTION_NOT_VERIFIED"
        && report["validity"] == "NOT_INVALIDATED"
        && report["failedChecks"].as_array().is_some_and(Vec::is_empty)
}

/// Finalist Submission rows come from chain-sourced approved Submissions, matched by the roster entries.
fn finalists_from(roster: &Value, view: &ChainView) -> Vec<Value> {
    roster["entrants"].as_array().into_iter().flatten().filter(|e| e["kind"] == "0")
        .filter_map(|e| view.approved.iter().find(|row| row["participantId"] == e["participantId"] && row["slot"] == e["slot"]).cloned())
        .collect()
}

fn standings_of(view: &ChainView, result: &Value, results: &Commitment) -> Value {
    let rows: Vec<_> = result["rankings"].as_array().into_iter().flatten().map(|row| {
        let mut out = row.clone();
        // Baselines are reference rows: no rank key at all.
        if row["kind"] == "1" {
            out.as_object_mut().expect("row").remove("rank");
        }
        out
    }).collect();
    json!({
        "schema": FEED_SCHEMA,
        "season": {"chainId": view.chain_id, "registryAddress": view.registry_address, "seasonId": view.season_id.to_string()},
        "mode": "EXHIBITION",
        "calibration": "NOT_CALIBRATED",
        "execution": "EXECUTION_NOT_VERIFIED",
        "rankedAuthorized": false,
        "championClaim": false,
        "chainState": view.state.name(),
        "resultsCommitmentBlock": results.block.to_string(),
        "resultsManifestSha256": results.digests[0],
        "rankings": rows,
    })
}
