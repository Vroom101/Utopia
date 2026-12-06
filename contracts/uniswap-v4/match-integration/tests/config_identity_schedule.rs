//! Targeted U4 tests: configuration refusals, identity derivation against `agent-capital-identity`, and the shock
//! schedule derivation (at most one shock per Turn). No process is started by these tests.
use std::path::{Path, PathBuf};

use agent_capital_identity as identity;
use market_settlement::canon::hex32;
use market_settlement::core::typehashes;
use match_integration::config::{parse, Mode};
use match_integration::fixture;
use serde_json::{json, Value};

const SEED: &str = "b66f297a8127989795d04bb733e7c42b3d99a93369aae307d76c7b946bfc76ae";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn config() -> Value {
    json!({
        "mode": "uniswap-v4-local",
        "rpc": {"host": "127.0.0.1", "port": "8601", "chainId": "31337"},
        "ruleset": repo().join("fixtures/golden/retail/ruleset-0.9.p20.json").display().to_string(),
        "match": {"seasonId": "1", "stage": "0", "scenarioIndex": "0", "matchIndex": "0", "attempt": "1"},
        "scenarioSeed": SEED, "tierId": "1",
        "seats": (["idle", "buy_and_hold", "producer", "manufacturer", "trader", "adaptive"].map(|p| json!({"policy": p}))),
        "agentExecutable": "native-policy.exe", "foundryBin": ".", "solc": "solc", "contractsDir": ".",
    })
}

fn refusal(mut edit: impl FnMut(&mut Value)) -> &'static str {
    let mut value = config();
    edit(&mut value);
    parse(&value, Path::new(".")).err().expect("configuration must be refused").code
}

#[test]
fn accepts_the_acceptance_fixture() {
    let cfg = parse(&config(), Path::new(".")).unwrap();
    assert_eq!(cfg.mode, Mode::UniswapV4Local);
    assert_eq!((cfg.chain_id, cfg.rpc_port, cfg.tier, cfg.manifest_attempt), (31337, 8601, 1, 1));
    assert_eq!(cfg.seat_policies, ["idle", "buy_and_hold", "producer", "manufacturer", "trader", "adaptive"]);
    let mut native = config();
    native["mode"] = json!("native-reference");
    assert_eq!(parse(&native, Path::new(".")).unwrap().mode, Mode::NativeReference);
}

#[test]
fn refuses_unknown_mode() {
    for mode in ["uniswap-v4", "testchain", "sepolia", "", "UNISWAP-V4-LOCAL"] {
        assert_eq!(refusal(|c| c["mode"] = json!(mode)), "UNSUPPORTED_MODE", "{mode}");
    }
}

#[test]
fn refuses_wrong_chain_id() {
    for chain in ["1", "11155111", "31338", "0"] {
        assert_eq!(refusal(|c| c["rpc"]["chainId"] = json!(chain)), "WRONG_CHAIN", "{chain}");
    }
}

#[test]
fn refuses_non_loopback_rpc() {
    for host in ["0.0.0.0", "192.168.1.10", "10.0.0.1", "example.org", "localhost", "127.0.0.2", "::1"] {
        assert_eq!(refusal(|c| c["rpc"]["host"] = json!(host)), "NON_LOOPBACK_RPC", "{host}");
    }
}

#[test]
fn refuses_other_than_six_seats() {
    for count in [0usize, 1, 5, 7] {
        assert_eq!(refusal(|c| c["seats"] = json!(vec![json!({"policy": "idle"}); count])), "SEAT_COUNT", "{count}");
    }
    assert_eq!(refusal(|c| c["seats"] = json!("idle")), "SEAT_COUNT");
}

#[test]
fn refuses_schema_version_other_than_0_9() {
    let dir = std::env::temp_dir().join(format!("u4-ruleset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut rules: Value = serde_json::from_slice(&std::fs::read(repo().join("fixtures/golden/retail/ruleset-0.9.p20.json")).unwrap()).unwrap();
    for version in ["0.8", "1.0"] {
        rules["schemaVersion"] = json!(version);
        let path = dir.join(format!("ruleset-{version}.json"));
        std::fs::write(&path, serde_json::to_vec(&rules).unwrap()).unwrap();
        assert_eq!(refusal(|c| c["ruleset"] = json!(path.display().to_string())), "ECONOMY_VERSION_MISMATCH", "{version}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn identities_agree_with_agent_capital_identity() {
    let cfg = parse(&config(), Path::new(".")).unwrap();
    let manifest = fixture::manifest(&cfg, &"11".repeat(32)).unwrap();
    let ids = fixture::identities(&manifest, 31337).unwrap();
    let ty = typehashes();
    let season = identity::word_u64(1);
    let logical = identity::logical_match_id(&ty, &season, 0, 0);
    let attempt_id = identity::attempt_id(&ty, &logical, 0);
    let seed: [u8; 32] = hex::decode(SEED).unwrap().try_into().unwrap();
    let scenario_id = identity::scenario_id(&ty, &seed);
    let ruleset: [u8; 32] = hex::decode(manifest["rulesetSha256"].as_str().unwrap()).unwrap().try_into().unwrap();
    assert_eq!(ids.season_word, season);
    assert_eq!((ids.stage, ids.match_index, ids.attempt), (0, 0, 0), "manifest attempt 1 -> authority attempt 0");
    assert_eq!(ids.logical_match_id, logical);
    assert_eq!(ids.attempt_id, attempt_id);
    assert_eq!(ids.scenario_seed_commitment, seed, "scenarioSeedCommitment is the raw manifest seed");
    assert_eq!(ids.scenario_id, scenario_id);
    // The value the qualified U2 fixture (script/u2-attempt.local.json) and EngineStart::verify use for this seed.
    assert_eq!(hex32(&ids.scenario_id), "0x0f612c9df0ea1b7df0f9aacb84bd7e17a799ea932dec170724c07de6e0573e52");
    assert_eq!(hex32(&ids.ruleset_sha256), "0xbe40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb");
    assert_eq!(ids.match_domain, identity::match_domain(&ty, 31337, &attempt_id, &scenario_id, &ruleset));
    // The manifest itself is the frozen retail 0.9 schema with the canonical derivations.
    let seed_b256 = canonical_codec::B256::from(seed);
    let match_seed = canonical_codec::derive_match_seed(seed_b256, 1, 0);
    assert_eq!(manifest["matchSeed"], hex::encode(match_seed));
    for seat in 0..6u8 {
        assert_eq!(manifest["seats"][usize::from(seat)]["agentSeed"], hex::encode(canonical_codec::derive_agent_seed(match_seed, seat)));
    }
    assert_eq!(manifest["attempt"], "1");
}

#[test]
fn schedule_has_at_most_one_shock_per_turn_and_matches_the_engine_start_rule() {
    let cfg = parse(&config(), Path::new(".")).unwrap();
    let entries = fixture::shock_entries(&cfg.ruleset, cfg.scenario_seed).unwrap();
    let mut turns: Vec<u32> = entries.iter().map(|e| e.0).collect();
    turns.dedup();
    assert_eq!(turns.len(), entries.len(), "at most one shock per Turn");
    assert!(turns.windows(2).all(|w| w[0] < w[1]) && turns.iter().all(|t| (1..=60).contains(t)));
    // The U4 brief's pre-acceptance expectation for the golden seed: RAW injections on Turns 9, 34, 36 and 57.
    assert_eq!(entries, vec![(9, true, 6), (34, true, 5), (36, true, 8), (57, true, 10)]);
    let schedule = fixture::schedule(60, &entries).unwrap();
    assert_eq!(schedule.count(), entries.len());
    assert!(fixture::schedule(60, &[(9, true, 6), (9, false, 6)]).is_err(), "two shocks in one Turn are refused (R3)");
    // Every slot of the schedule is the Engine's own rawShock for that Turn (the rule EngineStart::verify enforces).
    let manifest = fixture::manifest(&cfg, &"11".repeat(32)).unwrap();
    let probe = fixture::turn_one_probe(&cfg.ruleset, &manifest).unwrap();
    assert_eq!(probe["scenarioContext"]["rawShock"], Value::Null, "Turn 1 has no scheduled shock");
    assert_eq!(probe["lastEventSequence"], "2");
    economy_engine::step(&probe).expect("the all-WAIT Turn-1 probe is a valid Engine request");
}
