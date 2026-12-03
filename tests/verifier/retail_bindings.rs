use super::*;

#[test]
fn retail_rebased_mixed_version_evidence_fails_before_replay() {
    let rules: Value = serde_json::from_str(include_str!("../../fixtures/golden/retail/ruleset-0.9.p20.json")).unwrap();
    let mut attempt: Value = serde_json::from_str(include_str!("../schema/fixtures/retail/valid/match-manifest--retail.json")).unwrap();
    let season = json!({"seasonId": attempt["seasonId"], "rulesetSha256": attempt["rulesetSha256"]});
    let runtime = attempt["runtimeConfigurationSha256"].as_str().unwrap().to_owned();
    let index = attempt["matchIndex"].as_str().unwrap().to_owned();
    let entry: Value = json!({"matchIndex": index, "seats": attempt["seats"], "priorityBaseSeat": attempt["priorityBaseSeat"]});
    attempt["schemaVersion"] = json!("0.8");
    let path = format!("matches/0-{index}/attempt-1/match-manifest.json");
    let bytes = serde_json::to_vec(&attempt).unwrap();
    let evidence = json!({"schemaVersion":"0.9", "files":[{"path":path,"sha256":hex::encode(codec::sha256_raw(&bytes))}]});
    let evidence_digest = retail_digest(&evidence, "EVIDENCE_MANIFEST", "evidence-manifest").unwrap();
    // The schedule seam consumes the manifest's verified file set. The mixed attempt is itself
    // structurally valid 0.8 and neither the exact-byte reference nor the typed root is stale.
    assert!(codec::validate_json("match-manifest", &bytes).is_ok());
    assert_ne!(evidence_digest, [0; 32]);
    let schedule = Schedule { season: &season, ruleset: &rules, runtime_hash: &runtime,
        policy: &Value::Null, baselines: &Value::Null };
    let bundle = EvidenceFiles::from([(path.clone(), bytes)]);
    assert_eq!(schedule.replay(&bundle, &BTreeSet::from([path]), &[entry], 0).err(),
        Some("ECONOMY_VERSION_MISMATCH"));
}

fn bound_attempt() -> (Schedule<'static>, Value, String, Vec<u8>) {
    let rules: &'static Value = Box::leak(Box::new(serde_json::from_str(
        include_str!("../../fixtures/golden/retail/ruleset-0.9.p20.json")).unwrap()));
    let attempt: Value = serde_json::from_str(include_str!("../schema/fixtures/retail/valid/match-manifest--retail.json")).unwrap();
    let season: &'static Value = Box::leak(Box::new(json!({"seasonId": attempt["seasonId"], "rulesetSha256": attempt["rulesetSha256"]})));
    let runtime: &'static str = Box::leak(attempt["runtimeConfigurationSha256"].as_str().unwrap().to_owned().into_boxed_str());
    let index = attempt["matchIndex"].as_str().unwrap().to_owned();
    let path = format!("matches/0-{index}/attempt-1/match-manifest.json");
    let entry = json!({"matchIndex": index, "scenarioSeed": attempt["scenarioSeed"],
        "priorityBaseSeat": attempt["priorityBaseSeat"], "seats": attempt["seats"]});
    let schedule = Schedule { season, ruleset: rules, runtime_hash: runtime,
        policy: Box::leak(Box::new(Value::Null)), baselines: Box::leak(Box::new(Value::Null)) };
    (schedule, entry, path, serde_json::to_vec(&attempt).unwrap())
}

fn replay_attempt(entry: &Value, path: &str, bytes: Vec<u8>) -> Option<&'static str> {
    let (schedule, ..) = bound_attempt();
    let bundle = EvidenceFiles::from([(path.to_owned(), bytes)]);
    schedule.replay(&bundle, &BTreeSet::from([path.to_owned()]), std::slice::from_ref(entry), 0).err()
}

// T36: a coherent Match manifest whose phase differs from the independently derived base.
#[test]
fn retail_rebased_wrong_priority_base_is_rejected_before_replay() {
    let (_, mut entry, path, bytes) = bound_attempt();
    let manifest_base: usize = entry["priorityBaseSeat"].as_str().unwrap().parse().unwrap();
    entry["priorityBaseSeat"] = json!(((manifest_base + 1) % 6).to_string());
    assert_eq!(replay_attempt(&entry, &path, bytes), Some("PRIORITY_BASE_MISMATCH"));
}

// T12: manifest evidence regenerated from another seed than the independently derived Scenario seed.
#[test]
fn retail_rebased_substituted_scenario_seed_is_rejected() {
    let (_, mut entry, path, bytes) = bound_attempt();
    entry["scenarioSeed"] = json!("ab".repeat(32));
    assert_eq!(replay_attempt(&entry, &path, bytes), Some("SCENARIO_BINDING_MISMATCH"));
}

// T33: a hidden earlier attempt is an unaccounted infrastructure retry.
#[test]
fn retail_rebased_hidden_first_attempt_is_unaccounted_retry() {
    let (_, entry, path, bytes) = bound_attempt();
    let second = path.replace("attempt-1", "attempt-2");
    assert_eq!(replay_attempt(&entry, &second, bytes), Some("UNACCOUNTED_INFRASTRUCTURE_RETRY"));
}

// T36/T37: the independent schedule derivation emits fixed zero under 0.8 and the Stream 19 base under 0.9.
#[test]
fn retail_schedule_priority_is_zero_for_08_and_stream_19_for_09() {
    let season = json!({"masterSeed": hex::encode([7u8; 32])});
    let policy = json!({"finalScenarios": "24", "tiers": ["0"]});
    let entrants = [json!({"kind": "0", "participantId": "1", "slot": "0", "artifactSha256": "aa".repeat(32)})];
    let bases = |version: &str| {
        let rules = json!({"schemaVersion": version});
        let schedule = Schedule { season: &season, ruleset: &rules, runtime_hash: "", policy: &policy, baselines: &Value::Null };
        schedule.finals(&entrants).unwrap().iter().map(|row| row["priorityBaseSeat"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert!(bases("0.8").iter().all(|base| base == "0"));
    let retail = bases("0.9");
    assert!(retail.iter().all(|base| base.parse::<usize>().unwrap() < 6));
    assert!(retail.iter().any(|base| base != "0"));
}
