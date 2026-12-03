#[test]
fn retail_independent_town_draws_match_dev_seed_1() {
    let seed = "b66f297a8127989795d04bb733e7c42b3d99a93369aae307d76c7b946bfc76ae";
    let rules = serde_json::from_str(include_str!("../../fixtures/golden/retail/ruleset-0.9.p20.json")).unwrap();
    let scenario = crate::retail_scenario::Scenario::new(&rules, seed.parse().unwrap()).unwrap();
    let town = fixture("town-dev-seed-1.json");
    assert_eq!(scenario.town, town);
    let homes: Vec<_> = town["homes"].as_array().unwrap().iter().map(|row| (row["x"].as_str().unwrap(), row["y"].as_str().unwrap())).collect();
    assert_eq!(homes, [
        ("0", "0"), ("3", "0"), ("6", "0"), ("11", "1"), ("1", "2"), ("4", "2"),
        ("0", "3"), ("6", "3"), ("5", "4"), ("8", "4"), ("7", "5"), ("10", "5"),
        ("3", "6"), ("6", "6"), ("2", "7"), ("5", "7"), ("4", "8"), ("7", "8"),
        ("10", "8"), ("3", "9"), ("9", "9"), ("2", "10"), ("8", "10"), ("11", "10"),
    ]);
}

fn fixture(name: &str) -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/golden/retail").join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn retail_regenerates_traits_wallets_and_turn_allocations() {
    let vector = fixture("scenario-rng.json");
    let rules = fixture("ruleset-0.9.p20.json");
    let seed = vector["scenarioSeed"].as_str().unwrap().parse().unwrap();
    let scenario = crate::retail_scenario::Scenario::new(&rules, seed).unwrap();
    assert_eq!(scenario.priority_base, 2);
    assert_eq!(scenario.customer_rows(), vector["customers"]);
    let mut previous = None;
    for (i, expected) in vector["turns"].as_array().unwrap().iter().enumerate() {
        let turn = scenario.advance(&rules, i as u16 + 1, previous).unwrap();
        assert_eq!(turn.demand_payload()["allocations"], expected["allocations"]);
        assert_eq!(turn.demand_payload()["qty"], expected["retailDemandQty"]);
        assert_eq!(crate::retail_scenario::REGIMES[turn.regime], expected["regime"]);
        assert_eq!(crate::retail_scenario::REGIMES[turn.signal], expected["forecastSignal"]);
        assert_eq!(turn.shock, None);
        previous = Some(turn.regime);
    }
}

#[test]
fn retail_rng_advances_past_rejections_singletons_and_last_word() {
    use alloy_primitives::{B256, U256};
    use crate::retail_scenario::{Draws, bounded, priority_base};
    let vector = fixture("scenario-rng.json");
    let sample = &vector["advancing"];
    let seed = sample["scenarioSeed"].as_str().unwrap().parse().unwrap();
    let mut draws = Draws::new(seed, 0);
    assert_eq!((0..5).map(|_| draws.range(11, 0, 9).unwrap()).collect::<Vec<_>>(), [0, 8, 3, 4, 3]);
    assert_eq!(priority_base(seed), Ok(3));
    assert_eq!(draws.range(11, 9, 9), Ok(9));
    let words = [U256::MAX, U256::MAX - U256::from(3), U256::from(7)];
    let mut cursor = 0;
    assert_eq!(bounded(&mut cursor, U256::from(6), |i| words[i as usize]), Ok(1));
    assert_eq!(cursor, 3);
    let mut cursor = u32::MAX as u64;
    assert_eq!(bounded(&mut cursor, U256::from(1), |_| U256::MAX), Ok(0));
    assert_eq!(cursor, u32::MAX as u64 + 1);
    assert_eq!(bounded(&mut cursor, U256::from(1), |_| panic!("exhausted")), Err("RNG_DRAW_EXHAUSTED"));
    let word: B256 = "820c9774bc9ef5f12f0117ea44b54ec1273a815bce40ac2a9934c160ba706cb0".parse().unwrap();
    assert_eq!(Draws::new(seed, 60).word(7, u32::MAX), word);
}
