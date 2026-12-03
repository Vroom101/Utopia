use serde_json::{Value, json};
use tournament_runner::schedule::{RetailSchedule, final_schedule, qualification_schedule};

#[test]
fn retail_schedule_same_stream19_base_in_each_tier_rotation_retry() {
    let rules = include_bytes!("../../../fixtures/golden/retail/ruleset-0.9.p20.json");
    let digest = "be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb";
    let schedule = RetailSchedule::new(rules, digest).unwrap();
    let fixture: Value = serde_json::from_str(include_str!("../../../fixtures/scheduler/preferred.json")).unwrap();
    let mut qualification = fixture["input"].clone();
    let master_seed = "161aa6df3e11b877aa5025dc5173e3dbfeb48a65d17cd50995be42944778d050";
    qualification["masterSeed"] = json!(master_seed);
    let final_input = json!({
        "policy": qualification["policy"], "masterSeed": master_seed,
        "roster": fixture["finalRoster"], "finalists": fixture["finalists"],
    });
    for (legacy, retail, expected) in [
        (qualification_schedule(&qualification).unwrap(), schedule.qualification(&qualification).unwrap(), "3"),
        (final_schedule(&final_input).unwrap(), schedule.final_stage(&final_input).unwrap(), "4"),
    ] {
        let rows = retail["matches"].as_array().unwrap();
        let legacy_rows = legacy["matches"].as_array().unwrap();
        assert_eq!(rows.len(), legacy_rows.len());
        assert_eq!(rows[0]["priorityBaseSeat"], expected);
        let mut bases = std::collections::BTreeMap::new();
        for (old, new) in legacy_rows.iter().zip(rows) {
            let mut normalized = new.clone();
            normalized["priorityBaseSeat"] = json!("0");
            assert_eq!(old, &normalized);
            let seed = new["scenarioSeed"].as_str().unwrap();
            let base = new["priorityBaseSeat"].as_str().unwrap();
            if let Some(prior) = bases.insert(seed, base) {
                assert_eq!(prior, base);
            }
        }
    }
    assert_eq!(schedule.qualification(&qualification).unwrap(), schedule.qualification(&qualification).unwrap());
}
