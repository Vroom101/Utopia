// Integration closure, T31 (stage score reconstruction, shared ranks, finalist selection) and T37 (legacy
// schedule with invalid nonzero priority), plus the contextual 0.9 Ruleset and schedule bindings.
//
// Every expectation below is hand-authored from `docs/RULESET.md` section 12 and the stage-result schema
// comment ("Competition ranks start at 1 and ties produce gaps (1,1,3,4)"), never read back from the code
// under test. Each tamper case is a schema-valid document whose typed digest is recomputed with the
// verifier's own `digest`, so `anchored_hash` accepts it and the semantic comparison is the first check
// that can fail.
use super::*;
use crate::schedule::{Schedule, Score, final_result, qualification_result, roster_row};

const QUALIFICATION_RESULT: &str = "stages/qualification-result.json";
const FINAL_RESULT: &str = "stages/final-result.json";

fn season() -> Value {
    json!({"seasonId": "1", "masterSeed": hex::encode([7u8; 32])})
}

fn entrant(participant: &str, slot: &str, sequence: &str, artifact: &str) -> Value {
    json!({"kind": "0", "participantId": participant, "slot": slot, "submissionSeq": sequence,
        "artifactSha256": artifact.repeat(32)})
}

fn baselines() -> Value {
    let rosters: Value = serde_json::from_str(include_str!("../../fixtures/golden/final-roster.json")).unwrap();
    rosters["valid"][0]["baselineSet"].clone()
}

fn tier_row(tier: usize, seat: usize) -> Value {
    json!({"tierId": tier.to_string(), "seats": (0..6).map(|index| json!({"kind": if index == seat { "0" } else { "1" }}))
        .collect::<Vec<_>>()})
}

fn tier_scores(profits: [i128; 3], attempts: [u128; 3]) -> [Score; 3] {
    [0, 1, 2].map(|tier| Score { profit: profits[tier], attempts: attempts[tier] })
}

// Four submissions. Participant 1 holds Slots 0 and 1 with identical results; the lower submission sequence
// of the two must be the finalist. Hand-computed stage scores (Constrained, Standard, Expanded):
//   A  p1 slot0 seq7: 100, 50, 10  -> stage 160, worst 10, attempts 5
//   A2 p1 slot1 seq4: 100, 50, 10  -> stage 160, worst 10, attempts 5 (same key as A: shared rank 1)
//   B  p2 slot0 seq5: -20, 90, 90  -> stage 160, worst -20, attempts 9 (same total, worse minimum: rank 3)
//   C  p3 slot0 seq6:  40, 40, 40  -> stage 120, worst 40, attempts 4 (rank 4)
fn qualification() -> (Vec<Value>, Vec<Value>, Vec<[Score; 6]>) {
    let entrants = vec![entrant("1", "0", "7", "aa"), entrant("1", "1", "4", "ab"),
        entrant("2", "0", "5", "ac"), entrant("3", "0", "6", "ad")];
    let table = [tier_scores([100, 50, 10], [2, 2, 1]), tier_scores([100, 50, 10], [2, 2, 1]),
        tier_scores([-20, 90, 90], [3, 3, 3]), tier_scores([40, 40, 40], [1, 1, 2])];
    let mut plan = Vec::new();
    let mut results = Vec::new();
    for (index, rows) in table.iter().enumerate() {
        for (tier, score) in rows.iter().enumerate() {
            // Seat positions vary so a wrong Seat lookup could not pass by accident.
            let seat = (index + tier) % 6;
            plan.push(tier_row(tier, seat));
            let mut seats = [Score { profit: 9_999, attempts: 77 }; 6];
            seats[seat] = *score;
            results.push(seats);
        }
    }
    (entrants, plan, results)
}

fn expected_rankings() -> Value {
    let row = |participant: &str, slot: &str, sequence: &str, artifact: &str, tiers: [&str; 3], stage: &str,
        worst: &str, attempts: &str, rank: &str| {
        json!({"kind": "0", "participantId": participant, "slot": slot, "submissionSeq": sequence,
            "artifactSha256": artifact.repeat(32), "tierScores": {"Constrained": tiers[0], "Standard": tiers[1],
            "Expanded": tiers[2]}, "stageScore": stage, "worstTier": worst, "toolAttempts": attempts, "rank": rank})
    };
    json!([
        row("1", "0", "7", "aa", ["100", "50", "10"], "160", "10", "5", "1"),
        row("1", "1", "4", "ab", ["100", "50", "10"], "160", "10", "5", "1"),
        row("2", "0", "5", "ac", ["-20", "90", "90"], "160", "-20", "9", "3"),
        row("3", "0", "6", "ad", ["40", "40", "40"], "120", "40", "4", "4"),
    ])
}

fn qualification_outcome() -> (Value, Vec<Value>) {
    let (entrants, plan, scores) = qualification();
    qualification_result(&entrants, &plan, &scores, &season()).unwrap()
}

#[test]
fn retail_stage_scores_shared_ranks_and_finalist_selection_match_hand_computation() {
    let (result, finalists) = qualification_outcome();
    assert_eq!(result["rankings"], expected_rankings());
    // The Slot 1 submission (sequence 4) wins the tie against Slot 0 (sequence 7) for participant 1.
    assert_eq!(finalists, vec![entrant("1", "1", "4", "ab"), entrant("2", "0", "5", "ac"), entrant("3", "0", "6", "ad")]);
    // B0 keeps the stage-result wire format at 0.8 (interfaces/RETAIL_0_9_CONTRACT.md); the 0.8 schema accepts
    // it and rejects the same document tagged 0.9, so the hardcoded tag is required and not a defect.
    assert_eq!(result["schemaVersion"], "0.8");
    assert!(codec::validate_json("stage-result", &serde_json::to_vec(&result).unwrap()).is_ok());
    let mut retagged = result.clone();
    retagged["schemaVersion"] = json!("0.9");
    assert!(codec::validate_json("stage-result", &serde_json::to_vec(&retagged).unwrap()).is_err());
}

fn bundle_with(path: &str, document: &Value) -> EvidenceFiles {
    EvidenceFiles::from([(path.to_owned(), serde_json::to_vec(document).unwrap())])
}

// Records `tampered` as a stage result with a RECOMPUTED typed digest and verifies it against `expected`.
fn judge(path: &str, retail: bool, expected: &Value, tampered: &Value) -> Result<()> {
    let bundle = bundle_with(path, tampered);
    let verification = Verification::new(&bundle, retail);
    let recomputed = hex::encode(digest(tampered, "STAGE_RESULT", "stage-result").unwrap());
    assert_eq!(verification.anchored_hash(tampered, "STAGE_RESULT", "stage-result", &decimal(recomputed)), Ok(()));
    verification.check_stage_result(path, expected)
}

#[test]
fn retail_stage_result_tamper_is_rejected_after_the_digest_is_recomputed() {
    let (expected, _) = qualification_outcome();
    assert_eq!(judge(QUALIFICATION_RESULT, true, &expected, &expected), Ok(()));
    let edits: [(&str, fn(&mut Value)); 5] = [
        ("recomputed stage score", |result| result["rankings"][2]["stageScore"] = json!("161")),
        ("recomputed tier score", |result| result["rankings"][3]["tierScores"]["Standard"] = json!("41")),
        ("shared rank split", |result| result["rankings"][1]["rank"] = json!("2")),
        ("gap removed", |result| result["rankings"][2]["rank"] = json!("2")),
        ("order swapped", |result| result["rankings"].as_array_mut().unwrap().swap(2, 3)),
    ];
    for (name, edit) in edits {
        let mut tampered = expected.clone();
        edit(&mut tampered);
        assert_eq!(judge(QUALIFICATION_RESULT, true, &expected, &tampered), Err("STAGE_SCORE_MISMATCH"), "{name}");
    }
    let mut omitted = expected.clone();
    omitted["rankings"].as_array_mut().unwrap().pop();
    assert_eq!(judge(QUALIFICATION_RESULT, true, &expected, &omitted), Err("STAGE_SCORE_MISMATCH"));
    // The frozen 0.8 behaviour keeps its original diagnostic.
    let mut legacy = expected.clone();
    legacy["rankings"][2]["stageScore"] = json!("161");
    assert_eq!(judge(QUALIFICATION_RESULT, false, &expected, &legacy), Err("WRONG_SCORE"));
    // A result tagged 0.9 is structurally invalid under the 0.8 stage-result contract.
    let mut retagged = expected.clone();
    retagged["schemaVersion"] = json!("0.9");
    let bundle = bundle_with(QUALIFICATION_RESULT, &retagged);
    let verification = Verification::new(&bundle, true);
    assert_eq!(verification.check_stage_result(QUALIFICATION_RESULT, &expected), Err("SCHEMA"));
}

// Participants 1 to 3 and three Baselines rotate through six Seats over two Scenarios and three Tiers.
// Seat profits are constant: seat 0 to 5 earn 30, 20, 20, 20, 5, 0 in every Match. Entrant i sits in Seat i in
// Scenario 0 and Seat i+1 in Scenario 1, so each Tier score is p[i] + p[i+1]: 50, 40, 40, 25, 5, 30.
fn final_outcome() -> (Vec<Value>, Value) {
    let set = baselines();
    let finalists = vec![entrant("1", "1", "4", "ab"), entrant("2", "0", "5", "ac"), entrant("3", "0", "6", "ad")]
        .into_iter().chain(set["baselines"].as_array().unwrap().iter().take(3).cloned()).collect::<Vec<_>>();
    let mut plan = Vec::new();
    let mut scores = Vec::new();
    for scenario in 0..2 {
        for tier in 0..3 {
            plan.push(json!({"scenarioIndex": scenario.to_string(), "tierId": tier.to_string()}));
            scores.push([30, 20, 20, 20, 5, 0].map(|profit| Score { profit, attempts: 0 }));
        }
    }
    let result = final_result(&finalists, &plan, &scores, &season()).unwrap();
    (finalists, result)
}

#[test]
fn retail_final_stage_result_has_shared_ranks_and_unranked_baselines() {
    let (finalists, result) = final_outcome();
    let rows = result["rankings"].as_array().unwrap();
    let ranks = rows.iter().map(|row| row.get("rank").and_then(Value::as_str)).collect::<Vec<_>>();
    // 50 beats the shared 40s (competition ranks 2, 2) and Baselines carry no rank and consume no position.
    assert_eq!(ranks, [Some("1"), Some("2"), Some("2"), None, None, None]);
    let stages = rows.iter().map(|row| row["stageScore"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(stages, ["150", "120", "120", "75", "15", "90"]);
    assert_eq!(rows[0]["participantId"], finalists[0]["participantId"]);
    assert_eq!((rows[0]["slot"].as_str(), rows[0]["worstTier"].as_str()), (Some("1"), Some("50")));
    assert_eq!(result["stage"], "1");
    assert_eq!(result["schemaVersion"], "0.8");
    assert!(codec::validate_json("stage-result", &serde_json::to_vec(&result).unwrap()).is_ok());
    let mut tampered = result.clone();
    tampered["rankings"][2]["rank"] = json!("3");
    assert_eq!(judge(FINAL_RESULT, true, &result, &result), Ok(()));
    assert_eq!(judge(FINAL_RESULT, true, &result, &tampered), Err("STAGE_SCORE_MISMATCH"));
    let mut reordered = result.clone();
    reordered["rankings"].as_array_mut().unwrap().swap(0, 5);
    assert_eq!(judge(FINAL_RESULT, true, &result, &reordered), Err("STAGE_SCORE_MISMATCH"));
}

fn roster_for(finalists: &[Value], set: &Value) -> Value {
    let extended = finalists.iter().cloned().chain(set["baselines"].as_array().unwrap().iter().take(6 - finalists.len()).cloned());
    json!({"schemaVersion": "0.8", "seasonId": "1", "entrants": extended.map(|row| roster_row(&row)).collect::<Vec<_>>()})
}

#[test]
fn retail_finalist_selection_tamper_is_rejected_with_a_recomputable_commitment() {
    let (_, finalists) = qualification_outcome();
    let set = baselines();
    let expected = roster_for(&finalists, &set);
    assert_eq!(check_final_roster(&expected, &expected), Ok(()));
    let genuine_commitment = codec::keccak256(codec::encode_final_roster(&expected, &set).unwrap());

    // Participant 1 submits the tied Slot 0 entry (sequence 7) instead of the lower sequence 4.
    let mut wrong_slot = finalists.clone();
    wrong_slot[0] = entrant("1", "0", "7", "aa");
    let tampered = roster_for(&wrong_slot, &set);
    assert!(codec::validate_json("final-roster", &serde_json::to_vec(&tampered).unwrap()).is_ok());
    // The tampered roster has its own ABI commitment, so a commitment recomputed over it cannot catch the fault.
    assert_ne!(codec::keccak256(codec::encode_final_roster(&tampered, &set).unwrap()), genuine_commitment);
    assert_eq!(check_final_roster(&tampered, &expected), Err("WRONG_FINALIST"));

    // A finalist missing from the ranking, replaced by a Baseline, changes the reference Baselines.
    let mut dropped = tampered_without_last(&finalists);
    assert!(codec::validate_json("final-roster", &serde_json::to_vec(&dropped).unwrap()).is_ok());
    assert_eq!(check_final_roster(&dropped, &expected), Err("WRONG_FINAL_ROSTER"));
    dropped["entrants"].as_array_mut().unwrap().reverse();
    assert_eq!(check_final_roster(&dropped, &expected), Err("WRONG_FINAL_ROSTER"));
}

fn tampered_without_last(finalists: &[Value]) -> Value {
    roster_for(&finalists[..finalists.len() - 1], &baselines())
}

// T37 and the contextual bindings: the same plan under Ruleset 0.8 and 0.9.
const SCENARIOS: u32 = 24;

fn policy() -> Value {
    json!({"finalScenarios": SCENARIOS.to_string(), "tiers": ["0", "1", "2"]})
}

fn six_entrants() -> Vec<Value> {
    let set = baselines();
    std::iter::once(entrant("1", "0", "1", "aa")).chain(set["baselines"].as_array().unwrap().iter().cloned()).collect()
}

fn plan_under(version: &str) -> Value {
    let season = season();
    let ruleset = json!({"schemaVersion": version});
    let policy = policy();
    let set = baselines();
    let schedule = Schedule { season: &season, ruleset: &ruleset, runtime_hash: "", policy: &policy, baselines: &set };
    let plan = schedule.finals(&six_entrants()).unwrap();
    json!({"schemaVersion": "0.8", "seasonId": "1", "matches": plan})
}

#[test]
fn retail_t37_legacy_08_schedule_with_nonzero_priority_is_rejected_after_digest_recompute() {
    let expected = plan_under("0.8");
    let rows = expected["matches"].as_array().unwrap();
    assert_eq!(rows.len(), 72);
    // Hand-authored expectation: Ruleset 0.8 has no Stream 19, so every row carries fixed priority zero.
    assert!(rows.iter().all(|row| row["priorityBaseSeat"] == "0"));
    assert!(codec::validate_json("final-matrix", &serde_json::to_vec(&expected).unwrap()).is_ok());
    assert_eq!(check_final_matrix(false, &expected, &expected), Ok(()));

    let mut one_row = expected.clone();
    one_row["matches"][41]["priorityBaseSeat"] = json!("3");
    let encoded = serde_json::to_vec(&one_row).unwrap();
    // Schema-valid, with its own typed digest: only the schedule reconstruction can reject it.
    assert!(codec::validate_json("final-matrix", &encoded).is_ok());
    assert_ne!(digest(&one_row, "SCHEDULE_MANIFEST", "final-matrix").unwrap(),
        digest(&expected, "SCHEDULE_MANIFEST", "final-matrix").unwrap());
    assert_eq!(check_final_matrix(false, &one_row, &expected), Err("WRONG_FINAL_SCHEDULE"));

    // A complete, internally consistent schedule using the 0.9 Stream 19 phases is also not a 0.8 schedule.
    let phased = plan_under("0.9");
    assert!(phased["matches"].as_array().unwrap().iter().any(|row| row["priorityBaseSeat"] != "0"));
    assert!(codec::validate_json("final-matrix", &serde_json::to_vec(&phased).unwrap()).is_ok());
    assert_eq!(check_final_matrix(false, &phased, &expected), Err("WRONG_FINAL_SCHEDULE"));
}

#[test]
fn retail_t37_legacy_08_qualification_schedule_manifest_rejects_nonzero_priority() {
    let expected: Vec<Value> = plan_under("0.8")["matches"].as_array().unwrap().clone();
    let season = json!({"seasonId": "1", "schedulePolicySha256": "ab".repeat(32)});
    let manifest = |matches: &[Value]| json!({"schemaVersion": "0.8", "seasonId": "1",
        "schedulePolicySha256": "ab".repeat(32), "schedulePolicyHashDomain": "AGENTCAPITAL_SCHEDULE_POLICY_V1",
        "matches": matches});
    let verify = |recorded: &Value| {
        let bundle = bundle_with("schedule-manifest.json", recorded);
        Verification::new(&bundle, false).verify_schedule("schedule-manifest.json", &season, &expected)
    };
    assert_eq!(verify(&manifest(&expected)), Ok(()));
    let mut tampered = expected.clone();
    tampered[0]["priorityBaseSeat"] = json!("5");
    let recorded = manifest(&tampered);
    assert!(codec::validate_json("schedule-manifest", &serde_json::to_vec(&recorded).unwrap()).is_ok());
    assert_eq!(verify(&recorded), Err("WRONG_SCHEDULE"));
}

// Contextual binding: the identical plan is a different, individually valid schedule under each Ruleset
// version, while the wire document stays at the 0.8 format required by B0.
#[test]
fn retail_09_ruleset_context_binds_schedule_scenario_seed_and_priority() {
    let retail = plan_under("0.9");
    let legacy = plan_under("0.8");
    assert_eq!(retail["schemaVersion"], "0.8");
    assert_ne!(retail, legacy);
    for (row, old) in retail["matches"].as_array().unwrap().iter().zip(legacy["matches"].as_array().unwrap()) {
        assert_eq!((&row["scenarioSeed"], &row["matchSeed"], &row["seats"]), (&old["scenarioSeed"], &old["matchSeed"], &old["seats"]));
    }
    assert_eq!(check_final_matrix(true, &retail, &retail), Ok(()));

    let mut phase = retail.clone();
    let base: u32 = phase["matches"][5]["priorityBaseSeat"].as_str().unwrap().parse().unwrap();
    phase["matches"][5]["priorityBaseSeat"] = decimal((base + 1) % 6);
    assert_eq!(check_final_matrix(true, &phase, &retail), Err("PRIORITY_BASE_MISMATCH"));

    let mut seed = retail.clone();
    seed["matches"][5]["scenarioSeed"] = json!("cd".repeat(32));
    assert_eq!(check_final_matrix(true, &seed, &retail), Err("SCENARIO_BINDING_MISMATCH"));

    // A 0.9 schedule judged in a 0.8 context fails, and the fixed-zero schedule fails a 0.9 context.
    assert_eq!(check_final_matrix(false, &retail, &legacy), Err("WRONG_FINAL_SCHEDULE"));
    assert_eq!(check_final_matrix(true, &legacy, &retail), Err("PRIORITY_BASE_MISMATCH"));
}
