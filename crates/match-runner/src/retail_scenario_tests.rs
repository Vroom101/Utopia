use canonical_codec::{B256, canonicalize_json};
use crate::RetailScenario;
use serde_json::{Value, json};

const RULES: &[u8] = include_bytes!("../../../fixtures/golden/retail/ruleset-0.9.p20.json");

#[test]
fn retail_scenario_town_matches_dev_seed_1() {
    let measurements: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/frame-measurements.json"
    )).unwrap();
    for (label, expected) in [
        ("dev-seed-1", include_bytes!("../../../fixtures/golden/retail/town-dev-seed-1.json").as_slice()),
        ("dev-seed-2", include_bytes!("../../../fixtures/golden/retail/town-dev-seed-2.json").as_slice()),
        ("dev-seed-3", include_bytes!("../../../fixtures/golden/retail/town-dev-seed-3.json").as_slice()),
    ] {
        let seed: B256 = measurements["developmentScenarioSeeds"][label].as_str().unwrap().parse().unwrap();
        let scenario = RetailScenario::new(seed, RULES).unwrap();
        let actual = canonicalize_json(&serde_json::to_vec(scenario.town()).unwrap()).unwrap();
        assert_eq!(actual, expected.strip_suffix(b"\n").unwrap(), "{label}");
    }
}

fn golden() -> Value {
    serde_json::from_str(include_str!("../../../fixtures/golden/retail/scenario-rng.json")).unwrap()
}

fn scenario(golden: &Value) -> RetailScenario {
    RetailScenario::new(golden["scenarioSeed"].as_str().unwrap().parse().unwrap(), RULES).unwrap()
}

#[test]
fn retail_genesis_matches_all_customer_traits_wallets_and_priority() {
    let golden = golden();
    let scenario = scenario(&golden);
    let genesis = scenario.genesis();
    for field in ["customers", "priorityBaseSeat", "scenarioSeed", "rulesetSha256"] {
        assert_eq!(genesis[field], golden[field], "{field}");
    }
    let wallets: u128 = genesis["customers"].as_array().unwrap().iter()
        .map(|customer| customer["walletMgc"].as_str().unwrap().parse::<u128>().unwrap()).sum();
    assert_eq!(wallets, 75_000_000);
}

#[test]
fn retail_turns_match_demand_allocation_shock_and_sealed_forecast() {
    let golden = golden();
    let mut scenario = scenario(&golden);
    assert!(scenario.draw(2).is_err(), "must start at Turn one");
    for (index, expected) in golden["turns"].as_array().unwrap().iter().enumerate() {
        let turn = (index + 1) as u16;
        assert_eq!(scenario.draw(turn).unwrap(), *expected, "Turn {turn}");
        assert!(scenario.draw(turn).is_err(), "a repeated turn cannot reset its cursors");
    }
}


#[test]
fn retail_initial_state_matches_frozen_genesis_commitment() {
    let scenario = scenario(&golden());
    let expected: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/retail/valid/game-state--genesis.json"
    )).unwrap();
    let initial = scenario.initial_state(0).unwrap();
    assert_eq!(initial, expected);
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/typed-hashes.json"
    )).unwrap();
    let vector = vectors["typed"].as_array().unwrap().iter()
        .find(|vector| vector["schema"] == "game-state").unwrap();
    let digest = canonical_codec::sha256_json::retail("STATE", "game-state", initial.to_string().as_bytes(), "0.9").unwrap();
    assert_eq!(vector["sha256"], hex::encode(digest));
}

#[test]
fn retail_observation_projection_matches_all_b06_vectors() {
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/observation-visibility.json"
    )).unwrap();
    let rules: Value = serde_json::from_slice(RULES).unwrap();
    let scenario = scenario(&golden());
    for case in vectors["cases"].as_array().unwrap() {
        let expected = &case["frame"]["observation"];
        let turn = case["frame"]["turn"].as_str().unwrap().parse::<u16>().unwrap();
        let mut prior = scenario.initial_state(2).unwrap();
        if turn == 4 {
            prior["turn"] = json!("3");
            prior["phase"] = json!("RECORD");
            prior["previousChannelSales"] = json!({
                "STORE":{"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null},
                "ONLINE":{"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null},
            });
            prior["seats"][0]["cashMgc"] = json!("8238700");
            prior["seats"][0]["attemptsUsed"] = json!("8");
            prior["seats"][0]["inventory"]["RAW"] = json!("1");
            prior["pools"]["RAW"] = json!({"reserveQty":"3951","reserveMgc":"40500000"});
            prior["seats"][0]["activeFacilities"]["Manufacturer"] = json!("1");
            prior["seats"][0]["jobs"] = expected["jobs"].clone();
            let pending = case["name"] == "own-pending-projection-seam";
            prior["seats"][0]["outlets"] = json!([
                {"outlet":{"channel":"ONLINE"},"activationTurn":"2","askMgc":"120000","stockQty":"0","stockTargetQty":"0"},
                {"outlet":{"channel":"STORE","siteId":"0"},"activationTurn":if pending {"5"} else {"4"},
                   "askMgc":"119000","stockQty":"0","stockTargetQty":if pending {"0"} else {"12"}},
            ]);
            let record = if pending { &vectors["cases"][1]["priorRecord"] } else { &case["priorRecord"] };
            for row in record["outlets"].as_array().unwrap().iter().rev() {
                let seat = row["seat"].as_str().unwrap().parse::<usize>().unwrap();
                prior["seats"][seat]["status"] = row["status"].clone();
                let mut saved = row.clone();
                saved.as_object_mut().unwrap().remove("seat");
                saved.as_object_mut().unwrap().remove("status");
                prior["seats"][seat]["outlets"].as_array_mut().unwrap().push(saved);
            }
            prior["seats"][5]["status"] = json!("BANKRUPT");
        }
        let projected = crate::state::retail_observations(&prior, &rules, turn, 180, &[]).unwrap();
        assert_eq!(projected[0], (0, expected.clone()), "{}", case["name"]);
        if turn == 4 {
            assert_eq!(projected.iter().map(|(seat, _)| *seat).collect::<Vec<_>>(), [0, 1, 2, 3]);
        }
    }
}

#[test]
fn frozen_chain_evidence_rejects_a_retail_season_manifest() {
    let chain: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/chain-evidence--seeded-before-qualification.json"
    )).unwrap();
    canonical_codec::validate_json("chain-evidence", chain.to_string().as_bytes()).unwrap();
    let mut retail = chain;
    let season: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/retail/valid/season-manifest--retail.json"
    )).unwrap();
    canonical_codec::validate_json::retail_anchored("season-manifest", season.to_string().as_bytes(), "0.9").unwrap();
    retail["season"] = season;
    let error = canonical_codec::validate_json("chain-evidence", retail.to_string().as_bytes()).unwrap_err();
    assert_eq!(error.code, "SCHEMA");
    eprintln!("{error}");
}
