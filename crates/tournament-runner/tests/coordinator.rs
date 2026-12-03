mod common;

use canonical_codec::{encode_final_roster, keccak256, sha256_json};
use common::*;
use serde_json::{Value, json};
use tournament_runner::{
    coordinator::{CoordinatorError, Finish, Payload, Step, Wait},
    evidence::{EvidenceError, raw_sha256_hex},
    lifecycle::{Call, Reason, Role, State},
    schedule::{final_schedule, qualification_result, select_finalists},
};

#[test]
fn bounded_exhibition_commits_only_three_qualification_matches() {
    let mut h = harness("bounded-exhibition", ascending);
    let original = plan(7);
    h.coordinator.plan.intake = vec![
        original.intake[1].clone(), original.intake[4].clone(), original.intake[9].clone(),
    ];
    h.chain.0.borrow_mut().min_participants = 1;
    h.coordinator.plan.policy = json!({
        "schemaVersion": "0.8", "qualificationScenarios": "1", "qualificationEvaluatedSeats": ["0"],
        "finalScenarios": "1", "tiers": ["0", "1", "2"],
    });
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION"));
    assert_eq!(h.coordinator.advance().expect("commit bounded Qualification"), Step::Sent("commitQualification"));
    assert_eq!(h.coordinator.executor.calls, vec![(0, 0, 1), (0, 1, 1), (0, 2, 1)]);
    h.chain.mine(10);
    assert_eq!(h.coordinator.advance().unwrap(), Step::Finished(Finish::QualificationCommitted));
    assert_eq!(h.chain.state(), State::QualificationCommitted);
}

#[test]
fn full_lifecycle_runs_in_frozen_order_with_the_authorised_callers_and_no_refused_call() {
    let mut h = harness("order", ascending);
    assert_eq!(drive(&mut h.coordinator, &h.chain, None), Some(Finish::Finalized));
    let state = h.chain.0.borrow();
    assert_eq!(
        state.accepted,
        vec![
            (Role::Admin, "openRegistration"),
            (Role::Anyone, "closeSubmissions"),
            (Role::Admin, "freeze"),
            (Role::Anyone, "finalizeSeed"),
            (Role::Admin, "startQualification"),
            (Role::Publisher, "commitQualification"),
            (Role::Publisher, "startFinal"),
            (Role::Publisher, "commitResults"),
            (Role::Anyone, "finalize"),
        ]
    );
    assert!(state.refused.is_empty(), "the coordinator must wait rather than send early: {:?}", state.refused);
    assert_eq!(state.state, State::Finalized);
    // 3 approved Participants x 18 Qualification Matches + 36 Final Matches; the rejected and pending slots never play.
    drop(state);
    assert_eq!(h.coordinator.executor.calls_in(0), 54);
    assert_eq!(h.coordinator.executor.calls_in(1), 36);
}

#[test]
fn approved_roster_excludes_rejected_and_pending_submissions() {
    let mut h = harness("roster", ascending);
    drive(&mut h.coordinator, &h.chain, Some("SEEDED"));
    let view = tournament_runner::coordinator::ChainPort::view(&mut h.chain.clone()).unwrap();
    let approved: Vec<_> = view.approved.iter().map(|r| (r["participantId"].as_str().unwrap(), r["slot"].as_str().unwrap())).collect();
    assert_eq!(approved, vec![("1", "0"), ("2", "0"), ("3", "0")]);
    assert_eq!(view.approved_participants, 3);
}

#[test]
fn early_transitions_are_waited_out_not_sent() {
    let mut h = harness("early", ascending);
    // Registration, then intake calls, then wait for the submission deadline.
    let mut waited = false;
    for _ in 0..40 {
        match h.coordinator.advance().unwrap() {
            Step::Waiting(Wait::SubmissionDeadline) => {
                waited = true;
                assert_eq!(h.chain.state(), State::RegistrationOpen);
                break;
            }
            Step::Sent(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(waited);
    h.chain.0.borrow_mut().timestamp = 1_498;
    assert_eq!(h.coordinator.advance().unwrap(), Step::Waiting(Wait::SubmissionDeadline));
    h.chain.0.borrow_mut().timestamp = 1_499; // the call lands at 1,500 == deadline
    assert_eq!(h.coordinator.advance().unwrap(), Step::Sent("closeSubmissions"));
    assert!(h.chain.0.borrow().refused.is_empty());
}

#[test]
fn seed_waits_for_target_block_and_missed_window_cancels_by_anyone() {
    let mut h = harness("seed", ascending);
    drive(&mut h.coordinator, &h.chain, Some("FROZEN"));
    let target = h.chain.0.borrow().target_block;
    // Block == target: the seed hash is not yet final. Coordinator waits.
    h.chain.0.borrow_mut().block = target - 1;
    assert_eq!(h.coordinator.advance().unwrap(), Step::Waiting(Wait::SeedTargetBlock));
    // Window expired: the Season is cancelled for SEED_WINDOW_MISSED, callable by anyone.
    h.chain.0.borrow_mut().block = target + 256;
    assert_eq!(h.coordinator.advance().unwrap(), Step::Finished(Finish::Cancelled));
    let state = h.chain.0.borrow();
    assert_eq!(state.cancellation.as_ref().map(|c| (c.0, c.1)), Some((Reason::SeedWindowMissed, Role::Anyone)));
    assert!(state.refused.is_empty());
}

#[test]
fn restart_after_qualification_commit_resumes_without_replaying_qualification() {
    let mut h = harness("restart", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION_COMMITTED"));
    let before = h.chain.0.borrow().qualification.clone().unwrap();
    let mut resumed = restart(&h.chain, &h.dir, Sim::new(ascending));
    assert_eq!(drive(&mut resumed, &h.chain, None), Some(Finish::Finalized));
    assert_eq!(resumed.executor.calls_in(0), 0, "Qualification Matches must not be replayed");
    assert_eq!(resumed.executor.calls_in(1), 36);
    assert_eq!(h.chain.0.borrow().qualification.clone().unwrap(), before, "the commitment is never replaced");
}

#[test]
fn restart_before_commit_resends_the_journaled_digests_even_if_the_executor_now_differs() {
    let mut h = harness("resend", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION"));
    // Crash between journaling and sending: run the stage, then roll the chain back to QUALIFICATION.
    h.coordinator.advance().unwrap();
    let committed = h.chain.0.borrow().qualification.clone().unwrap();
    {
        let mut state = h.chain.0.borrow_mut();
        state.state = State::Qualification;
        state.qualification = None;
        state.accepted.pop();
    }
    fn reversed(id: u32) -> i64 {
        -i64::from(id) * 100
    }
    let mut resumed = restart(&h.chain, &h.dir, Sim::new(reversed));
    assert!(matches!(resumed.advance().unwrap(), Step::Sent("commitQualification")));
    assert_eq!(resumed.executor.calls_in(0), 0, "a journaled stage is not re-executed");
    assert_eq!(h.chain.0.borrow().qualification.clone().unwrap().digests, committed.digests);
}

#[test]
fn replacement_qualification_commitment_is_rejected_and_final_never_starts() {
    let mut h = harness("replace-q", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION_COMMITTED"));
    h.chain.0.borrow_mut().qualification.as_mut().unwrap().digests[0] = digest(0xbad);
    h.chain.mine(10);
    let error = h.coordinator.advance().unwrap_err();
    assert!(matches!(error, CoordinatorError::ReplacementRejected("qualification")), "{error:?}");
    assert_eq!(h.chain.state(), State::QualificationCommitted);
}

#[test]
fn replacement_results_commitment_is_rejected_and_finalize_is_never_sent() {
    let mut h = harness("replace-r", ascending);
    drive(&mut h.coordinator, &h.chain, Some("RESULTS_COMMITTED"));
    h.chain.0.borrow_mut().results.as_mut().unwrap().digests[1] = digest(0xbad);
    h.chain.advance_time(1_000);
    let error = h.coordinator.advance().unwrap_err();
    assert!(matches!(error, CoordinatorError::ReplacementRejected("final")), "{error:?}");
    assert_eq!(h.chain.state(), State::ResultsCommitted);
}

#[test]
fn a_commitment_without_a_journal_is_not_adopted() {
    let mut h = harness("no-journal", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION_COMMITTED"));
    std::fs::remove_file(h.dir.join("journal.json")).unwrap();
    let mut resumed = restart(&h.chain, &h.dir, Sim::new(ascending));
    let error = resumed.advance().unwrap_err();
    assert!(matches!(error, CoordinatorError::CommitmentWithoutJournal("qualification")), "{error:?}");
    assert_eq!(resumed.executor.calls.len(), 0);
}

#[test]
fn finalization_waits_for_the_challenge_window_and_confirmation_depth() {
    let mut h = harness("windows", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION_COMMITTED"));
    assert_eq!(h.coordinator.advance().unwrap(), Step::Waiting(Wait::Confirmations));
    drive(&mut h.coordinator, &h.chain, Some("RESULTS_COMMITTED"));
    assert_eq!(h.coordinator.advance().unwrap(), Step::Waiting(Wait::ChallengeWindow));
    assert!(h.chain.0.borrow().refused.is_empty());
}

#[test]
fn stage_published_after_its_deadline_is_cancelled_by_timeout_never_committed() {
    let mut h = harness("late", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION"));
    // The Match executor stalls long enough to pass the Qualification deadline.
    let mut sim = Sim::new(ascending);
    sim.stall = Some((h.chain.clone(), 200_000));
    let mut late = restart(&h.chain, &h.dir, sim);
    assert_eq!(late.advance().unwrap(), Step::Finished(Finish::Cancelled));
    let state = h.chain.0.borrow();
    assert_eq!(state.cancellation.as_ref().map(|c| (c.0, c.1)), Some((Reason::StageTimeout, Role::Anyone)));
    assert!(state.qualification.is_none());
    assert_eq!(state.state, State::Cancelled);
}

#[test]
fn infrastructure_retry_exhaustion_cancels_with_retrievable_attempt_evidence() {
    let mut h = harness("exhaust", ascending);
    h.coordinator.executor.void_script.insert((0, 5), 3);
    assert_eq!(drive(&mut h.coordinator, &h.chain, None), Some(Finish::Cancelled));
    let state = h.chain.0.borrow();
    let (reason, caller, evidence) = state.cancellation.clone().unwrap();
    assert_eq!((reason, caller), (Reason::InfraRetryExhausted, Role::Admin));
    let evidence = evidence.expect("cancellation evidence");
    let files = h.coordinator.store.retrieve_bundle(&evidence).unwrap();
    let ledger: Value = serde_json::from_slice(&files["ledger/exhausted-attempts.json"]).unwrap();
    assert_eq!(ledger["exhaustedMatchIndex"], 5);
    let void_attempts = ledger["attempts"].as_array().unwrap().iter().filter(|a| a["matchIndex"] == 5).count();
    assert_eq!(void_attempts, 3);
    assert!(state.qualification.is_none());
}

#[test]
fn invalidity_in_the_challenge_window_cancels_and_keeps_the_result_commitment() {
    let mut h = harness("invalid", ascending);
    drive(&mut h.coordinator, &h.chain, Some("RESULTS_COMMITTED"));
    let committed = h.chain.0.borrow().results.clone().unwrap();
    h.chain.call(Role::Admin, Call::RecordInvalidity { evidence_present: true }, None).unwrap();
    assert_eq!(h.coordinator.advance().unwrap(), Step::Finished(Finish::Cancelled));
    let state = h.chain.0.borrow();
    assert_eq!(state.results.clone().unwrap(), committed);
    assert!(state.invalidity_recorded);
}

#[test]
fn wrong_callers_are_refused_by_the_model_in_every_stage_call() {
    let mut h = harness("callers", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION"));
    let payload = Payload::Qualification { digests: std::array::from_fn(|i| digest(i as u64 + 1)), uri: "u".into() };
    assert!(h.chain.call(Role::Admin, Call::CommitQualification, Some(payload)).is_err());
    assert!(h.chain.call(Role::Anyone, Call::StartFinal, None).is_err());
    assert!(h.chain.call(Role::Publisher, Call::Freeze, None).is_err());
}

// Digest parity with the frozen golden scheduler fixture (guards over existing primitives).
#[test]
fn assembled_final_commitments_equal_the_frozen_fixture_digests() {
    let fixture = preferred();
    let baseline_set = json!({"schemaVersion": "0.8", "baselines": fixture["input"]["baselines"]});
    let keccak = hex::encode(keccak256(encode_final_roster(&fixture["finalRoster"], &baseline_set).unwrap()));
    assert_eq!(keccak, fixture["digests"]["finalRosterKeccak256"]);
    let input = json!({"policy": fixture["input"]["policy"], "masterSeed": fixture["input"]["masterSeed"],
        "roster": fixture["finalRoster"], "finalists": fixture["finalists"]});
    let rows = final_schedule(&input).unwrap()["matches"].as_array().unwrap().clone();
    let matrix = json!({"schemaVersion": "0.8", "seasonId": fixture["finalRoster"]["seasonId"],
        "matches": tournament_runner::coordinator::wire_rows(&rows)});
    assert_eq!(matrix, fixture["finalMatrix"]);
    let digest = hex::encode(sha256_json("SCHEDULE_MANIFEST", "final-matrix", matrix.to_string().as_bytes()).unwrap());
    assert_eq!(digest, fixture["digests"]["finalMatrixSha256"]);
}

#[test]
fn qualification_result_ranks_every_submission_and_agrees_with_finalist_selection() {
    let fixture = preferred();
    let mut input = json!({"seasonId": fixture["input"]["seasonId"], "policy": fixture["input"]["policy"],
        "submissions": fixture["input"]["submissions"], "results": fixture["qualificationResults"]});
    let result = qualification_result(&input).unwrap();
    let rankings = result["rankings"].as_array().unwrap();
    assert_eq!(rankings.len(), 9);
    // Competition ranking over the key (stage score, worst Tier, fewer attempts): first is rank 1, ranks never fall,
    // a shared key shares its rank and the next distinct key skips the tied positions.
    let key = |r: &Value| (r["stageScore"].clone(), r["worstTier"].clone(), r["toolAttempts"].clone());
    let mut first_of_key = 0;
    for (position, row) in rankings.iter().enumerate() {
        if position > 0 && key(row) != key(&rankings[position - 1]) {
            first_of_key = position;
        }
        assert_eq!(row["rank"], json!((first_of_key + 1).to_string()), "position {position}");
    }
    let stage_scores: Vec<i128> = rankings.iter().map(|r| r["stageScore"].as_str().unwrap().parse().unwrap()).collect();
    assert!(stage_scores.windows(2).all(|w| w[0] >= w[1]), "descending by stage score");
    assert!(sha256_json("STAGE_RESULT", "stage-result", result.to_string().as_bytes()).is_ok());
    assert_eq!(select_finalists(&input).unwrap()["finalists"], fixture["finalists"]);
    // A shifted score changes the ranking order.
    input["results"][0]["profitMgc"] = json!("5000");
    let shifted = qualification_result(&input).unwrap();
    assert_ne!(shifted, result);
}

#[test]
fn qualification_and_finalization_wait_for_verifier_confirmation_depth() {
    let mut h = harness("depth", ascending);
    h.chain.0.borrow_mut().confirm_depth = 4;
    drive(&mut h.coordinator, &h.chain, Some("SEEDED"));
    assert_eq!(h.coordinator.advance().unwrap(), Step::Waiting(Wait::Confirmations));
    drive(&mut h.coordinator, &h.chain, Some("RESULTS_COMMITTED"));
    h.chain.advance_time(60);
    assert_eq!(h.coordinator.advance().unwrap(), Step::Waiting(Wait::Confirmations));
    h.chain.mine(3);
    assert_eq!(h.coordinator.advance().unwrap(), Step::Sent("finalize"));
}

#[test]
fn missing_committed_final_blob_blocks_finalization() {
    let mut h = harness("missing-final", ascending);
    drive(&mut h.coordinator, &h.chain, Some("RESULTS_COMMITTED"));
    let commitment = h.chain.0.borrow().results.clone().unwrap();
    let store = &h.coordinator.store;
    let files = store.retrieve_bundle(&commitment.digests[1]).unwrap();
    let raw = raw_sha256_hex(&files["stages/final-result.json"]);
    std::fs::remove_file(store.root().join("sha256").join(raw)).unwrap();
    h.chain.mine(40);
    assert!(matches!(h.coordinator.advance(), Err(CoordinatorError::Evidence(EvidenceError::Missing(_)))));
    assert_eq!(h.chain.state(), State::ResultsCommitted);
}

#[test]
fn tampered_committed_final_blob_blocks_finalization() {
    let mut h = harness("tampered-final", ascending);
    drive(&mut h.coordinator, &h.chain, Some("RESULTS_COMMITTED"));
    let commitment = h.chain.0.borrow().results.clone().unwrap();
    let store = &h.coordinator.store;
    let files = store.retrieve_bundle(&commitment.digests[1]).unwrap();
    let raw = raw_sha256_hex(&files["stages/final-result.json"]);
    std::fs::write(store.root().join("sha256").join(raw), b"edited").unwrap();
    h.chain.mine(40);
    assert!(matches!(h.coordinator.advance(), Err(CoordinatorError::Evidence(EvidenceError::Tampered { .. }))));
    assert_eq!(h.chain.state(), State::ResultsCommitted);
}

#[test]
fn alternate_qualification_uri_blocks_restart() {
    let mut h = harness("wrong-uri", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION_COMMITTED"));
    h.chain.0.borrow_mut().qualification.as_mut().unwrap().uri = "file:sha256/alternate".into();
    h.chain.mine(10);
    assert!(matches!(h.coordinator.advance(), Err(CoordinatorError::ReplacementRejected("qualification"))));
}

#[test]
fn journaled_qualification_cannot_be_resent_after_seed_changes() {
    let mut h = harness("seed-changed", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION_COMMITTED"));
    {
        let mut fork = h.chain.0.borrow_mut();
        fork.state = State::Qualification;
        fork.qualification = None;
        fork.master_seed = Some(digest(777));
    }
    let mut resumed = restart(&h.chain, &h.dir, Sim::new(ascending));
    assert!(matches!(resumed.advance(), Err(CoordinatorError::ReplacementRejected(_))));
    assert_eq!(resumed.executor.calls.len(), 0);
    assert!(h.chain.0.borrow().qualification.is_none());
}

#[test]
fn completed_attempt_checkpoints_are_reused_before_a_stage_commit_is_prepared() {
    let mut h = harness("checkpoint-restart", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION_COMMITTED"));
    let original = h.chain.0.borrow_mut().qualification.take().unwrap();
    h.chain.0.borrow_mut().state = State::Qualification;
    h.coordinator.journal.value.as_object_mut().unwrap().remove("qualification");
    h.coordinator.journal.save().unwrap();

    let mut resumed = restart(&h.chain, &h.dir, Sim::new(|id| -ascending(id)));
    assert_eq!(resumed.advance().unwrap(), Step::Sent("commitQualification"));
    assert!(resumed.executor.calls.is_empty());
    assert_eq!(h.chain.0.borrow().qualification.as_ref().unwrap().digests, original.digests);
}

#[test]
fn uncertain_attempt_reservation_is_never_relaunched() {
    let mut h = harness("uncertain-attempt", ascending);
    drive(&mut h.coordinator, &h.chain, Some("QUALIFICATION"));
    let directory = h.dir.join("journal.attempts");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("0-0-1.started"), b"unknown outcome").unwrap();
    assert!(matches!(h.coordinator.advance(), Err(CoordinatorError::Journal(message))
        if message.contains("started without a checkpoint")));
    assert!(h.coordinator.executor.calls.is_empty());
    assert!(h.chain.0.borrow().qualification.is_none());
}

#[test]
fn administrative_invalidity_publishes_retrievable_evidence() {
    let mut h = harness("invalidity-evidence", ascending);
    drive(&mut h.coordinator, &h.chain, Some("RESULTS_COMMITTED"));
    let files = std::collections::BTreeMap::from([("review.txt".into(), b"synthetic review".to_vec())]);
    assert_eq!(h.coordinator.record_invalidity(&files).unwrap(), Step::Sent("recordInvalidity"));
    let state = h.chain.0.borrow();
    assert_eq!(state.state, State::Cancelled);
    let digest = state.invalidity_evidence.as_ref().unwrap();
    assert_eq!(h.coordinator.store.retrieve_bundle(digest).unwrap(), files);
}
