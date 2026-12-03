//! Schedule enumeration only: no Match is executed. These are guards over the existing frozen scheduler.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use tournament_runner::schedule::{final_schedule, qualification_schedule};

fn fixture(name: &str) -> Value {
    let text = match name {
        "preferred" => include_str!("../../../fixtures/scheduler/preferred.json"),
        _ => include_str!("../../../fixtures/scheduler/fallback.json"),
    };
    serde_json::from_str(text).unwrap()
}

fn final_input(fixture: &Value) -> Value {
    json!({
        "policy": fixture["input"]["policy"], "masterSeed": fixture["input"]["masterSeed"],
        "roster": fixture["finalRoster"], "finalists": fixture["finalists"],
    })
}

fn check_stage(name: &str, qualification_matches: usize, evaluated: &[&str]) {
    let fixture = fixture(name);
    let qualification = qualification_schedule(&fixture["input"]).unwrap();
    let rows = qualification["matches"].as_array().unwrap();
    assert_eq!(rows.len(), qualification_matches, "{name} Qualification Matches");
    assert_eq!(qualification["evaluatedSeats"], json!(evaluated));
    assert_eq!(qualification["reducedSeatExposure"], json!(name == "fallback"));
    let submissions = fixture["input"]["submissions"].as_array().unwrap().len();
    assert_eq!(submissions, 9);
    assert_eq!(rows.len(), submissions * evaluated.len() * 3);

    let finals = final_schedule(&final_input(&fixture)).unwrap();
    let final_rows = finals["matches"].as_array().unwrap();
    assert_eq!(final_rows.len(), 36, "{name} Final Matches");
    assert_eq!(rows.len() + final_rows.len(), fixture["totalMatches"].as_u64().unwrap() as usize);
    assert_eq!(rows.len() + final_rows.len(), if name == "preferred" { 198 } else { 144 });

    // Match indices are contiguous per stage; stage ids are 0 and 1.
    for (stage, set) in [(0, rows), (1, final_rows)] {
        for (index, row) in set.iter().enumerate() {
            assert_eq!(row["matchIndex"], json!(index.to_string()));
            assert_eq!(row["stage"], json!(stage.to_string()));
            assert_eq!(row["seats"].as_array().unwrap().len(), 6);
        }
    }
    // Every Qualification Match has exactly one Participant Seat and five Baselines.
    for row in rows {
        let kinds: Vec<_> = row["seats"].as_array().unwrap().iter().map(|s| s["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds.iter().filter(|k| **k == "0").count(), 1);
    }
    // Each Submission is evaluated once per Tier in each declared Seat.
    let mut per_seat: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for row in rows {
        for seat in row["seats"].as_array().unwrap().iter().filter(|s| s["kind"] == "0") {
            *per_seat
                .entry((seat["participantId"].to_string() + &seat["slot"].to_string(), seat["seatId"].to_string(), row["tierId"].to_string()))
                .or_default() += 1;
        }
    }
    assert_eq!(per_seat.len(), submissions * evaluated.len() * 3);
    assert!(per_seat.values().all(|n| *n == 1));
    // Final: 12 Scenarios x 3 Tiers; every entrant occupies every Seat twice per Tier.
    let mut exposure: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for row in final_rows {
        for seat in row["seats"].as_array().unwrap() {
            let who = format!("{}/{}/{}", seat["kind"], seat["participantId"], seat["artifactSha256"]);
            *exposure.entry((who, seat["seatId"].to_string(), row["tierId"].to_string())).or_default() += 1;
        }
    }
    assert_eq!(exposure.len(), 6 * 6 * 3);
    assert!(exposure.values().all(|n| *n == 2), "two rotations through each Seat per entrant per Tier");
    // The three Tiers of one Scenario share a Scenario seed; Scenarios have distinct seeds.
    let scenario_seeds: BTreeSet<_> = final_rows.iter().map(|r| r["scenarioSeed"].as_str().unwrap()).collect();
    assert_eq!(scenario_seeds.len(), 12);
}

#[test]
fn preferred_policy_enumerates_162_plus_36_equals_198() {
    check_stage("preferred", 162, &["0", "1", "2", "3", "4", "5"]);
}

#[test]
fn fallback_policy_enumerates_108_plus_36_equals_144() {
    check_stage("fallback", 108, &["0", "3", "1", "4"]);
}

#[test]
fn policy_that_mixes_the_preferred_count_with_fallback_seats_is_rejected() {
    let mut input = fixture("preferred")["input"].clone();
    input["policy"]["qualificationEvaluatedSeats"] = json!(["0", "3", "1", "4"]);
    assert!(qualification_schedule(&input).is_err());
    let mut input = fixture("fallback")["input"].clone();
    input["policy"]["finalScenarios"] = json!("11");
    assert!(qualification_schedule(&input).is_err());
}

#[test]
fn enumeration_is_deterministic_and_seed_sensitive() {
    let fixture = fixture("fallback");
    assert_eq!(qualification_schedule(&fixture["input"]).unwrap(), qualification_schedule(&fixture["input"]).unwrap());
    let mut other = fixture["input"].clone();
    other["masterSeed"] = json!("00000000000000000000000000000000000000000000000000000000000000ab");
    assert_ne!(qualification_schedule(&fixture["input"]).unwrap(), qualification_schedule(&other).unwrap());
}
