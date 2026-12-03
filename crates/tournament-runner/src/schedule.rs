use std::{cmp::Reverse, collections::BTreeMap};

use canonical_codec::{
    B256, CodecError, Result, derive_agent_seed, derive_match_seed, derive_scenario_seed,
    derive_baseline_seed, parse_decimal_integer, parse_unsigned, validate_json,
};
use serde_json::{Value, json};

const SEAT_COUNT: usize = 6;
const TIERS: [u8; 3] = [0, 1, 2];
const PREFERRED_SEATS: [usize; 6] = [0, 1, 2, 3, 4, 5];
const FALLBACK_SEATS: [usize; 4] = [0, 3, 1, 4];
const FINAL_SCENARIOS: u32 = 12;
const BASELINE_ORDER: [&str; 5] = ["Producer", "Manufacturer", "Trader", "Adaptive", "BuyAndHold"];

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MatchIdentity {
    pub season_id: u64,
    pub stage: u8,
    pub match_index: u32,
}

fn error(code: &'static str, reason: impl Into<String>) -> CodecError {
    CodecError {
        code,
        reason: reason.into(),
    }
}

fn validate(schema: &str, value: &Value) -> Result<()> {
    validate_json(schema, value.to_string().as_bytes()).map(|_| ())
}

fn field<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    value[name]
        .as_str()
        .ok_or_else(|| error("SCHEMA", format!("expected string field {name}")))
}

fn unsigned<T: std::str::FromStr>(value: &Value, name: &str) -> Result<T> {
    parse_unsigned(field(value, name)?)
}

fn digest(value: &Value, name: &str) -> Result<B256> {
    let text = field(value, name)?;
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(error("SCHEMA", format!("expected a lowercase digest for {name}")));
    }
    text.parse().map_err(|_| error("SCHEMA", format!("invalid {name} digest")))
}

fn qualification_seats(policy: &Value) -> Result<&'static [usize]> {
    validate("schedule-policy", policy)?;
    let (evaluated, final_scenarios): (&[usize], u32) = match field(policy, "qualificationScenarios")? {
        "6" => (&PREFERRED_SEATS, FINAL_SCENARIOS),
        "4" => (&FALLBACK_SEATS, FINAL_SCENARIOS),
        "1" => (&[0], 1),
        _ => return Err(error("SCHEDULE_POLICY", "unsupported Qualification Scenario count")),
    };
    let seat_ids: Vec<_> = evaluated.iter().map(usize::to_string).collect();
    if policy["qualificationEvaluatedSeats"] != json!(seat_ids)
        || unsigned::<u32>(policy, "finalScenarios")? != final_scenarios
    {
        return Err(error("SCHEDULE_POLICY", "invalid ranked-stage Seat cycle or Final Scenario count"));
    }
    Ok(evaluated)
}

struct Submission<'a> {
    row: &'a Value,
    participant_id: u32,
    slot: u8,
}

fn ordered_submissions<'a>(input: &'a Value, name: &str) -> Result<Vec<Submission<'a>>> {
    validate("roster", &json!({"schemaVersion": "0.8", "entries": input[name]}))?;
    let mut submissions = Vec::new();
    for row in input[name].as_array().expect("validated roster entries") {
        submissions.push(Submission {
            row,
            participant_id: unsigned(row, "participantId")?,
            slot: unsigned(row, "slot")?,
        });
    }
    submissions.sort_unstable_by_key(|sub| (sub.participant_id, sub.slot));
    if submissions.windows(2).any(|pair| {
        (pair[0].participant_id, pair[0].slot) == (pair[1].participant_id, pair[1].slot)
    }) {
        return Err(error("ROSTER_DUPLICATE_SLOT", "duplicate Participant and Slot"));
    }
    Ok(submissions)
}

fn baselines(input: &Value) -> Result<&[Value]> {
    let entries = &input["baselines"];
    validate("baseline-set", &json!({"schemaVersion": "0.8", "baselines": entries}))?;
    let entries = entries.as_array().expect("validated Baseline Set");
    if entries.len() != SEAT_COUNT - 1 {
        return Err(error("SCHEMA", "the schedule requires all five ranked Baselines"));
    }
    Ok(entries)
}

fn participant_entrant(submission: &Value) -> Value {
    json!({
        "kind": "0",
        "participantId": submission["participantId"],
        "slot": submission["slot"],
        "artifactSha256": submission["artifactSha256"],
    })
}

fn seeded_match(
    identity: MatchIdentity,
    scenario: u32,
    tier: u8,
    master_seed: B256,
    entrants: [&Value; SEAT_COUNT],
    baseline_set: &Value,
) -> Result<Value> {
    let stage = identity.stage.to_string();
    let index = identity.match_index.to_string();
    let scenario_seed = derive_scenario_seed(master_seed, identity.stage, scenario);
    let match_seed = derive_match_seed(scenario_seed, tier, identity.match_index);
    let tier_id = tier.to_string();
    let mut seats = Vec::with_capacity(SEAT_COUNT);
    let mut agent_inputs = Vec::with_capacity(SEAT_COUNT);
    let mut baseline_inputs = Vec::new();
    for (seat_id, entrant) in (0u8..).zip(entrants) {
        let mut seat = entrant.clone();
        let seat_number = seat_id.to_string();
        seat["seatId"] = json!(seat_number);
        seat["agentSeed"] = json!(hex::encode(derive_agent_seed(match_seed, seat_id)));
        agent_inputs.push(json!(["matchSeed", seat_number]));
        if entrant["kind"] == "1" {
            let artifact = digest(entrant, "artifactSha256")?;
            let baseline_seed = derive_baseline_seed(
                scenario_seed, tier, seat_id, field(entrant, "baselineId")?, artifact, baseline_set,
            )?;
            seat["baselineSeed"] = json!(hex::encode(baseline_seed));
            baseline_inputs.push(json!(["scenarioSeed", tier_id, seat_number, entrant["artifactSha256"]]));
        }
        seats.push(seat);
    }
    Ok(json!({
        "stage": stage,
        "matchIndex": index,
        "scenarioIndex": scenario.to_string(),
        "tierId": tier_id,
        "priorityBaseSeat": "0",
        "scenarioSeed": hex::encode(scenario_seed),
        "matchSeed": hex::encode(match_seed),
        "seats": seats,
        "seedInputs": {
            "SCENARIO": [hex::encode(master_seed), stage, scenario.to_string()],
            "MATCH": ["scenarioSeed", tier_id, index],
            "AGENT_SEED": agent_inputs,
            "BASELINE_SEED": baseline_inputs,
        }
    }))
}

pub fn qualification_schedule(input: &Value) -> Result<Value> {
    let evaluated_seats = qualification_seats(&input["policy"])?;
    let season_id = unsigned(input, "seasonId")?;
    let seed = digest(input, "masterSeed")?;
    let submissions = ordered_submissions(input, "submissions")?;
    let baselines = baselines(input)?;
    let baseline_set = json!({"schemaVersion": "0.8", "baselines": baselines});
    let mut matches = Vec::new();
    for submission in submissions {
        let mut participant = participant_entrant(submission.row);
        participant["submissionSeq"] = submission.row["submissionSeq"].clone();
        for (scenario, &evaluated_seat) in (0u32..).zip(evaluated_seats) {
            let mut seats = [&participant; SEAT_COUNT];
            for (j, baseline) in baselines.iter().enumerate() {
                seats[(evaluated_seat + 1 + j) % SEAT_COUNT] = baseline;
            }
            for tier in TIERS {
                // Iteration order is submissionOrdinal * (Scenarios * 3) + scenario * 3 + tier.
                let match_index = u32::try_from(matches.len())
                    .map_err(|_| error("INTEGER_RANGE", "Qualification Match index exceeds uint32"))?;
                let identity = MatchIdentity {
                    season_id,
                    stage: 0,
                    match_index,
                };
                matches.push(seeded_match(identity, scenario, tier, seed, seats, &baseline_set)?);
            }
        }
    }
    Ok(json!({
        "evaluatedSeats": input["policy"]["qualificationEvaluatedSeats"],
        "reducedSeatExposure": evaluated_seats == FALLBACK_SEATS,
        "matches": matches,
    }))
}

fn ordered_results(results: &Value, stage: u8, match_count: usize) -> Result<Vec<&Value>> {
    let results = results
        .as_array()
        .ok_or_else(|| error("SCHEMA", "expected a Match results array"))?;
    let mut by_index = vec![None; match_count];
    for row in results {
        let index = unsigned::<u32>(row, "matchIndex")? as usize;
        if unsigned::<u8>(row, "stage")? != stage || index >= match_count {
            return Err(error("UNEXPECTED_MATCH_RESULT", "result is outside the stage schedule"));
        }
        if by_index[index].replace(row).is_some() {
            return Err(error("DUPLICATE_MATCH_RESULT", format!("duplicate result for Match {index}")));
        }
    }
    by_index
        .into_iter()
        .enumerate()
        .map(|(index, row)| {
            row.ok_or_else(|| error("MISSING_MATCH_RESULT", format!("missing result for Match {index}")))
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
struct Score {
    tier_scores: [i128; TIERS.len()],
    attempts: u128,
}

type RankingKey = (i128, i128, Reverse<u128>);

fn score_overflow() -> CodecError {
    error("INTEGER_RANGE", "stage score or attempt count exceeds its integer width")
}

impl Score {
    fn add(&mut self, tier: usize, row: &Value) -> Result<()> {
        let profit = parse_decimal_integer(
            field(row, "profitMgc")?,
            &i128::MIN.to_string(),
            &i128::MAX.to_string(),
        )?
        .parse::<i128>()
        .expect("validated i128");
        self.tier_scores[tier] = self.tier_scores[tier]
            .checked_add(profit)
            .ok_or_else(score_overflow)?;
        self.attempts = self.attempts
            .checked_add(unsigned(row, "attempts")?)
            .ok_or_else(score_overflow)?;
        Ok(())
    }

    fn ranking_key(self) -> Result<RankingKey> {
        let stage_score = self.tier_scores
            .into_iter()
            .try_fold(0i128, i128::checked_add)
            .ok_or_else(score_overflow)?;
        let worst_tier = self.tier_scores.into_iter().min().expect("three Tiers");
        Ok((stage_score, worst_tier, Reverse(self.attempts)))
    }
}

pub fn select_finalists(input: &Value) -> Result<Value> {
    let evaluated_seats = qualification_seats(&input["policy"])?;
    let _: u64 = unsigned(input, "seasonId")?;
    let submissions = ordered_submissions(input, "submissions")?;
    let matches_per_submission = evaluated_seats.len() * TIERS.len();
    let match_count = submissions.len()
        .checked_mul(matches_per_submission)
        .ok_or_else(|| error("INTEGER_RANGE", "Qualification Match count exceeds platform width"))?;
    let results = ordered_results(&input["results"], 0, match_count)?;
    let mut best_by_participant = BTreeMap::new();
    for (submission, rows) in submissions.into_iter().zip(results.chunks_exact(matches_per_submission)) {
        let mut score = Score::default();
        for (index, row) in rows.iter().enumerate() {
            let scenario = index / TIERS.len();
            let tier = index % TIERS.len();
            if unsigned::<usize>(row, "seatId")? != evaluated_seats[scenario] {
                return Err(error("UNEXPECTED_MATCH_RESULT", "result does not belong to the evaluated Seat"));
            }
            score.add(tier, row)?;
        }
        let submission_seq = unsigned::<u64>(submission.row, "submissionSeq")?;
        let key = (score.ranking_key()?, Reverse(submission_seq));
        let best = best_by_participant
            .entry(submission.participant_id)
            .or_insert((key, submission.row));
        if key > best.0 {
            *best = (key, submission.row);
        }
    }
    let finalists: Vec<_> = best_by_participant.into_values().map(|(_, row)| row).collect();
    Ok(json!({"finalists": finalists}))
}

/// Qualification StageResult: every Submission ranked by the stage score, worst Tier and fewer attempts.
/// Equal keys share a competition rank; equal Submissions keep Participant and Slot order.
pub fn qualification_result(input: &Value) -> Result<Value> {
    let evaluated_seats = qualification_seats(&input["policy"])?;
    let season_id: u64 = unsigned(input, "seasonId")?;
    let submissions = ordered_submissions(input, "submissions")?;
    let per_submission = evaluated_seats.len() * TIERS.len();
    let match_count = submissions.len()
        .checked_mul(per_submission)
        .ok_or_else(|| error("INTEGER_RANGE", "Qualification Match count exceeds platform width"))?;
    let results = ordered_results(&input["results"], 0, match_count)?;
    let mut standings = Vec::with_capacity(submissions.len());
    for (submission, rows) in submissions.into_iter().zip(results.chunks_exact(per_submission)) {
        let mut score = Score::default();
        for (index, row) in rows.iter().enumerate() {
            if unsigned::<usize>(row, "seatId")? != evaluated_seats[index / TIERS.len()] {
                return Err(error("UNEXPECTED_MATCH_RESULT", "result does not belong to the evaluated Seat"));
            }
            score.add(index % TIERS.len(), row)?;
        }
        let mut entrant = participant_entrant(submission.row);
        entrant["submissionSeq"] = submission.row["submissionSeq"].clone();
        standings.push((score.ranking_key()?, score, entrant));
    }
    standings.sort_by_key(|(key, _, _)| Reverse(*key));
    let mut rankings = Vec::with_capacity(standings.len());
    let mut previous = None;
    let mut rank = 0;
    for (index, (key, score, mut entrant)) in standings.into_iter().enumerate() {
        if previous != Some(key) {
            rank = index + 1;
            previous = Some(key);
        }
        entrant["tierScores"] = json!({
            "Constrained": score.tier_scores[0].to_string(),
            "Standard": score.tier_scores[1].to_string(),
            "Expanded": score.tier_scores[2].to_string(),
        });
        entrant["stageScore"] = json!(key.0.to_string());
        entrant["worstTier"] = json!(key.1.to_string());
        entrant["toolAttempts"] = json!(score.attempts.to_string());
        entrant["rank"] = json!(rank.to_string());
        rankings.push(entrant);
    }
    Ok(json!({"schemaVersion": "0.8", "seasonId": season_id.to_string(), "stage": "0", "rankings": rankings}))
}

pub fn final_roster(input: &Value) -> Result<Value> {
    let _: u64 = unsigned(input, "seasonId")?;
    let finalists = ordered_submissions(input, "finalists")?;
    if finalists.len() > SEAT_COUNT || finalists.windows(2).any(|pair| {
        pair[0].participant_id == pair[1].participant_id
    }) {
        return Err(error("FINAL_ROSTER", "expected at most six finalists from distinct Participants"));
    }
    let baselines = baselines(input)?;
    let mut entrants: Vec<_> = finalists.iter().map(|sub| participant_entrant(sub.row)).collect();
    entrants.extend_from_slice(&baselines[..SEAT_COUNT - entrants.len()]);
    Ok(json!({"schemaVersion": "0.8", "seasonId": input["seasonId"], "entrants": entrants}))
}

fn final_entrants(roster: &Value, submissions: &[Submission<'_>]) -> Result<Vec<Value>> {
    validate("final-roster", roster)?;
    let entrants = roster["entrants"].as_array().expect("validated Final Roster");
    let participant_count = entrants.iter().take_while(|row| row["kind"] == "0").count();
    if participant_count == 0 {
        return Err(error("FINAL_ROSTER", "the Final requires at least one finalist"));
    }
    let baselines = &entrants[participant_count..];
    if !baselines.is_empty() {
        validate("baseline-set", &json!({"schemaVersion": "0.8", "baselines": baselines}))?;
        if baselines.iter().zip(BASELINE_ORDER).any(|(row, name)| row["baselineId"] != name) {
            return Err(error("FINAL_ROSTER_ORDER", "Final Baselines must follow the fixed fill order"));
        }
    }

    let mut previous_participant = 0;
    let mut seats = entrants.clone();
    for entrant in &mut seats[..participant_count] {
        let participant_id = unsigned::<u32>(entrant, "participantId")?;
        let slot = unsigned::<u8>(entrant, "slot")?;
        if participant_id <= previous_participant {
            return Err(error("FINAL_ROSTER_ORDER", "Finalists must appear in ascending Participant order"));
        }
        previous_participant = participant_id;
        // SPEC-GAP: The Final Roster omits submissionSeq. The seam supplies Submission metadata.
        let index = submissions
            .binary_search_by_key(&(participant_id, slot), |sub| (sub.participant_id, sub.slot))
            .map_err(|_| {
                error("FINAL_SUBMISSION_MISMATCH", "Finalist is missing from the supplied Submissions")
            })?;
        let submission = submissions[index].row;
        if entrant["artifactSha256"] != submission["artifactSha256"] {
            return Err(error(
                "FINAL_SUBMISSION_MISMATCH",
                "Finalist Artifact differs from the supplied Submission",
            ));
        }
        entrant["submissionSeq"] = submission["submissionSeq"].clone();
    }
    Ok(seats)
}

fn final_entrant_index(seat: usize, scenario: usize) -> usize {
    (seat + SEAT_COUNT - scenario % SEAT_COUNT) % SEAT_COUNT
}

/// Generate the Final from the authenticated Final Roster and selected Submissions.
/// Baseline IDs and Artifacts are carried together from that roster into each Seat.
pub fn final_schedule(input: &Value) -> Result<Value> {
    qualification_seats(&input["policy"])?;
    let roster = &input["roster"];
    let season_id = unsigned(roster, "seasonId")?;
    let seed = digest(input, "masterSeed")?;
    let finalists = ordered_submissions(input, "finalists")?;
    let entrants = final_entrants(roster, &finalists)?;
    // SPEC-GAP: the Final input carries no separate frozen Baseline Set, so the set is the roster's Baseline rows.
    let baseline_set = json!({
        "schemaVersion": "0.8",
        "baselines": entrants.iter().filter(|row| row["kind"] == "1").collect::<Vec<_>>(),
    });
    let mut matches = Vec::new();
    for scenario in 0..unsigned::<u32>(&input["policy"], "finalScenarios")? {
        let seats = std::array::from_fn(|seat| &entrants[final_entrant_index(seat, scenario as usize)]);
        for tier in TIERS {
            let match_index = scenario * TIERS.len() as u32 + u32::from(tier);
            let identity = MatchIdentity {
                season_id,
                stage: 1,
                match_index,
            };
            matches.push(seeded_match(identity, scenario, tier, seed, seats, &baseline_set)?);
        }
    }
    Ok(json!({"matches": matches}))
}

/// Rank accepted Final results against the authenticated Final Roster.
pub fn rank_final(input: &Value) -> Result<Value> {
    qualification_seats(&input["policy"])?;
    let roster = &input["roster"];
    let submissions = ordered_submissions(input, "submissions")?;
    let entrants = final_entrants(roster, &submissions)?;
    let scenarios = unsigned::<usize>(&input["policy"], "finalScenarios")?;
    let matches = ordered_results(&input["results"], 1, scenarios * TIERS.len())?;
    let mut scores = [Score::default(); SEAT_COUNT];
    for (index, row) in matches.into_iter().enumerate() {
        let seats = row["seats"]
            .as_array()
            .filter(|seats| seats.len() == SEAT_COUNT)
            .ok_or_else(|| error("SCHEMA", "each Final result requires six ordered Seat results"))?;
        let scenario = index / TIERS.len();
        let tier = index % TIERS.len();
        for (seat, result) in seats.iter().enumerate() {
            scores[final_entrant_index(seat, scenario)].add(tier, result)?;
        }
    }

    let mut participants = Vec::new();
    let mut baselines = Vec::new();
    for (mut entrant, score) in entrants.into_iter().zip(scores) {
        let key = score.ranking_key()?;
        entrant["tierScores"] = json!({
            "Constrained": score.tier_scores[0].to_string(),
            "Standard": score.tier_scores[1].to_string(),
            "Expanded": score.tier_scores[2].to_string(),
        });
        entrant["stageScore"] = json!(key.0.to_string());
        entrant["worstTier"] = json!(key.1.to_string());
        entrant["toolAttempts"] = json!(score.attempts.to_string());
        if entrant["kind"] == "1" {
            // SPEC-GAP: The seam emits unranked Baselines in Final Roster order.
            baselines.push(entrant);
        } else {
            participants.push((key, entrant));
        }
    }
    participants.sort_by_key(|(key, _)| Reverse(*key));
    let mut rankings = Vec::with_capacity(SEAT_COUNT);
    let mut previous = None;
    let mut rank = 0;
    for (index, (key, mut entrant)) in participants.into_iter().enumerate() {
        if previous != Some(key) {
            rank = index + 1;
            previous = Some(key);
        }
        entrant["rank"] = json!(rank.to_string());
        rankings.push(entrant);
    }
    rankings.extend(baselines);
    Ok(json!({
        "schemaVersion": "0.8",
        "seasonId": roster["seasonId"],
        "stage": "1",
        "rankings": rankings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frozen_set() -> Value {
        let rosters: Value =
            serde_json::from_str(include_str!("../../../fixtures/golden/final-roster.json")).unwrap();
        rosters["valid"][0]["baselineSet"].clone()
    }

    fn seed_with(entrants: &[Value; SEAT_COUNT], set: &Value) -> Result<Value> {
        let identity = MatchIdentity { season_id: 1, stage: 0, match_index: 0 };
        let seats = std::array::from_fn(|seat| &entrants[seat]);
        seeded_match(identity, 0, 0, B256::repeat_byte(7), seats, set)
    }

    fn entrants_from(set: &Value) -> [Value; SEAT_COUNT] {
        let participant = json!({"kind": "0", "participantId": "1", "slot": "0",
            "artifactSha256": "00000000000000000000000000000000000000000000000000000000000000aa"});
        let baselines = set["baselines"].as_array().unwrap();
        std::array::from_fn(|seat| if seat == 0 { participant.clone() } else { baselines[seat - 1].clone() })
    }

    #[test]
    fn seeded_match_accepts_frozen_baselines() {
        let set = frozen_set();
        let row = seed_with(&entrants_from(&set), &set).unwrap();
        assert!(row["seats"][1]["baselineSeed"].is_string());
    }

    #[test]
    fn seeded_match_rejects_baseline_artifact_outside_frozen_set() {
        let set = frozen_set();
        let mut entrants = entrants_from(&set);
        entrants[2]["artifactSha256"] =
            json!("00000000000000000000000000000000000000000000000000000000000000ff");
        let err = seed_with(&entrants, &set).unwrap_err();
        assert_eq!(err.code, "BASELINE_ARTIFACT_UNKNOWN");
    }
}

/// Retail schedule reconstruction, authorized by the committed Ruleset digest.
/// The planned rows still use the frozen version-neutral schedule format.
pub struct RetailSchedule(());

impl RetailSchedule {
    pub fn new(ruleset: &[u8], expected_ruleset_sha256: &str) -> Result<Self> {
        let digest = canonical_codec::sha256_json::retail("RULESET", "ruleset", ruleset, "0.9")?;
        if hex::encode(digest) != expected_ruleset_sha256 {
            return Err(error("WRONG_COMMITMENT", "retail schedule Ruleset digest differs from its anchor"));
        }
        Ok(Self(()))
    }

    pub fn qualification(&self, input: &Value) -> Result<Value> {
        seed_priority(qualification_schedule(input)?)
    }

    pub fn final_stage(&self, input: &Value) -> Result<Value> {
        seed_priority(final_schedule(input)?)
    }
}

fn seed_priority(mut schedule: Value) -> Result<Value> {
    let mut bases = BTreeMap::new();
    for row in schedule["matches"].as_array_mut().expect("generated Match rows") {
        let seed = digest(row, "scenarioSeed")?;
        let base = match bases.entry(seed) {
            std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::btree_map::Entry::Vacant(entry) => *entry.insert(retail_priority_base(seed)?),
        };
        row["priorityBaseSeat"] = json!(base.to_string());
    }
    Ok(schedule)
}

fn retail_priority_base(seed: B256) -> Result<u16> {
    for index in 0..=u32::MAX {
        let word = canonical_codec::derive_rng_draw(seed, 19, 0, index);
        let (last, prefix) = word.as_slice().split_last().expect("32-byte RNG word");
        // 2^256 mod 6 = 4. The top four words are outside the uniform range.
        if *last >= 252 && prefix.iter().all(|byte| *byte == 255) {
            continue;
        }
        return Ok(word.as_slice().iter().fold(0_u16, |r, byte| (256 * r + u16::from(*byte)) % 6));
    }
    Err(error("RNG_DRAW_EXHAUSTED", "no accepted Stream 19 word"))
}
