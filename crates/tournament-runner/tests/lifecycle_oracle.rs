use serde_json::Value;
use tournament_runner::lifecycle::{Call, Facts, Outcome, Reason, Role, State, check};

const CASES: &str = include_str!("../../../tests/scheduler/lifecycle-cases.json");

fn facts(defaults: &Value, overrides: &Value) -> Facts {
    let get = |key: &str| if overrides[key].is_null() { &defaults[key] } else { &overrides[key] };
    let num = |key: &str| get(key).as_u64().unwrap_or_else(|| panic!("number {key}"));
    Facts {
        state: State::from_name(get("state").as_str().unwrap()).expect("state"),
        caller: Role::from_name(get("caller").as_str().unwrap()).expect("caller"),
        block: num("block"),
        timestamp: num("timestamp"),
        submission_deadline: num("submissionDeadline"),
        target_block: num("targetBlock"),
        confirm_depth: num("confirmDepth"),
        qualification_block: num("qualificationBlock"),
        stage_deadline: num("stageDeadline"),
        result_committed_at: num("resultCommittedAt"),
        challenge_window: num("challengeWindow"),
        approved_participants: num("approvedParticipants") as u32,
        min_participants: num("minParticipants") as u32,
        ranked: get("ranked").as_bool().unwrap(),
    }
}

fn call(case: &Value) -> Call {
    let evidence_present = case["evidence"].as_bool().unwrap_or(true);
    let reason = || Reason::from_name(case["reason"].as_str().unwrap()).expect("reason");
    match case["call"].as_str().unwrap() {
        "openRegistration" => Call::OpenRegistration,
        "closeSubmissions" => Call::CloseSubmissions,
        "freeze" => Call::Freeze,
        "finalizeSeed" => Call::FinalizeSeed,
        "startQualification" => Call::StartQualification,
        "commitQualification" => Call::CommitQualification,
        "startFinal" => Call::StartFinal,
        "commitResults" => Call::CommitResults,
        "finalize" => Call::Finalize,
        "cancel" => Call::Cancel { reason: reason(), evidence_present },
        "recordInvalidity" => Call::RecordInvalidity { evidence_present },
        other => panic!("unknown call {other}"),
    }
}

#[test]
fn every_oracle_case_matches_the_frozen_guard_semantics() {
    let doc: Value = serde_json::from_str(CASES).unwrap();
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 50);
    let mut failures = Vec::new();
    for case in cases {
        let got = check(call(case), &facts(&doc["defaults"], &case["facts"]));
        let want = &case["expect"];
        let ok = match (&got, want["ok"].as_str(), want["err"].as_str()) {
            (Ok(Outcome::Moves(state)), Some(name), _) => state.name() == name,
            (Ok(Outcome::EventOnly), Some("EVENT_ONLY"), _) => true,
            (Err(refusal), _, Some(name)) => refusal.name() == name,
            _ => false,
        };
        if !ok {
            failures.push(format!("{}: got {:?}, want {}", case["name"], got, want));
        }
    }
    assert!(failures.is_empty(), "{} oracle mismatches:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn case_names_are_unique_and_every_refusal_is_exercised() {
    let doc: Value = serde_json::from_str(CASES).unwrap();
    let mut names = std::collections::BTreeSet::new();
    let mut refusals = std::collections::BTreeSet::new();
    for case in doc["cases"].as_array().unwrap() {
        assert!(names.insert(case["name"].as_str().unwrap()), "duplicate case name {}", case["name"]);
        if let Some(err) = case["expect"]["err"].as_str() {
            refusals.insert(err);
        }
    }
    for needed in [
        "AdminRequired", "PublisherRequired", "InvalidState", "InsufficientApprovedParticipants",
        "SubmissionDeadlineNotReached", "SeedTargetNotPassed", "SeedWindowExpired", "InsufficientConfirmations",
        "ChallengeWindowOpen", "ChallengeWindowExpired", "StageDeadlineNotPassed", "SeedWindowStillOpen",
        "InvalidCancellationReason", "CancellationEvidenceRequired", "CancellationAfterResultsCommit",
        "InvalidityEvidenceRequired",
    ] {
        assert!(refusals.contains(needed), "no case exercises {needed}");
    }
}
