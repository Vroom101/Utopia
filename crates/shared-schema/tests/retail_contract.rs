use serde_json::{Value, json};
use shared_schema::{respond, respond_retail};

const P20: &str = include_str!("../../../fixtures/golden/retail/ruleset-0.9.p20.json");

fn p20() -> Value {
    serde_json::from_str(P20).unwrap()
}

#[test]
fn legacy_semantic_seams_keep_v6_ruleset_and_scenario_dispatch() {
    let request = json!({
        "schemaVersion": "0.8",
        "op": "validateRulesetSemantics",
        "input": {"ruleset": p20()}
    });
    let error = shared_schema::execute(request.clone()).err().unwrap();
    assert_eq!(
        (error.code, error.reason.as_str()),
        ("SCHEMA", "ruleset.schemaVersion must be 0.8"),
    );
    assert_eq!(respond(&request.to_string())["error"], json!({
        "code": "SCHEMA", "reason": "ruleset.schemaVersion must be 0.8"
    }));

    let mut scenario = request;
    scenario["op"] = json!("validateRetailScenario");
    assert_eq!(respond(&scenario.to_string())["error"], json!({
        "code": "UNKNOWN_OPERATION", "reason": "op must name a supported semantic validation operation"
    }));
    scenario["schemaVersion"] = json!("0.9");
    assert_eq!(respond(&scenario.to_string())["error"], json!({
        "code": "SCHEMA", "reason": "schemaVersion must be 0.8"
    }));
}

fn validate_ruleset(ruleset: Value) -> Value {
    respond_retail(&json!({
        "schemaVersion": "0.9",
        "op": "validateRulesetSemantics",
        "input": {"ruleset": ruleset}
    }).to_string())
}

#[test]
fn retail_ruleset_rejects_wrong_local_site_quota_with_correct_total() {
    let mut ruleset = p20();
    let valid = validate_ruleset(ruleset.clone());
    assert_eq!(valid["ok"], true, "{valid}");
    let rows = ruleset["npc"]["retail"]["town"]["neighbourhoods"].as_array_mut().unwrap();
    rows[0]["siteCount"] = json!("2");
    rows[1]["siteCount"] = json!("4");
    let invalid = validate_ruleset(ruleset);
    assert_eq!(invalid["error"]["code"], "RULESET_RANGE", "{invalid}");
    assert!(invalid["error"]["reason"].as_str().unwrap().contains("siteCount"), "{invalid}");
}

fn validate_report(report: Value) -> Value {
    respond_retail(&json!({
        "schemaVersion": "0.9",
        "op": "validateCalibrationReport",
        "input": {"ruleset": p20(), "report": report}
    }).to_string())
}

#[test]
fn legacy_calibration_validate_keeps_v6_report_gate_and_binding() {
    let ruleset = p20();
    let retail = fixture("calibration-report--not-run.json");
    let digest = retail["rulesetSha256"].as_str().unwrap();
    let result = shared_schema::calibration::validate(&retail, &ruleset, digest)
        .map_err(|error| (error.code, error.reason));
    assert_eq!(result, Err(("SCHEMA", "report.schemaVersion must be 0.8".into())));

    // V6 validates the report tag here. Structural Ruleset validation belongs to the caller.
    let mut legacy: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/valid/calibration-report--not-run.json"
    )).unwrap();
    legacy["runtimeConfiguration"] = ruleset["runtime"].clone();
    let digest = legacy["rulesetSha256"].as_str().unwrap();
    let result = shared_schema::calibration::validate(&legacy, &ruleset, digest)
        .map_err(|error| (error.code, error.reason));
    assert_eq!(result, Ok("CALIBRATION_INCOMPLETE"));
}

#[test]
fn retail_report_rejects_same_version_but_different_runtime_configuration() {
    let mut report: Value = serde_json::from_str(include_str!(
        "../../../tests/schema/fixtures/retail/valid/calibration-report--not-run.json"
    )).unwrap();
    let valid = validate_report(report.clone());
    assert_eq!(valid["output"]["overallResult"], "NOT_CALIBRATED", "{valid}");
    report["runtimeConfiguration"]["messageTimeoutMs"] = json!("1001");
    let wrong = validate_report(report);
    assert_eq!(wrong["error"]["code"], "CALIBRATION_BINDING_MISMATCH", "{wrong}");
}

fn fixture(name: &str) -> Value {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/schema/fixtures/retail/valid");
    serde_json::from_slice(&std::fs::read(root.join(name)).unwrap()).unwrap()
}

#[test]
fn retail_scenario_context_checks_allocations_and_anchored_bindings() {
    let mut request = json!({
        "schemaVersion": "0.9",
        "op": "validateRetailScenario",
        "input": {
            "ruleset": p20(),
            "matchManifest": fixture("match-manifest--retail.json"),
            "scenarioGenesis": fixture("scenario-genesis--dev-seed-1.json"),
            "context": fixture("retail-scenario-context--dev-seed-1.json")
        }
    });
    let run = |request: &Value| respond_retail(&request.to_string());
    let ok = run(&request);
    assert_eq!(ok["ok"], true, "{ok}");
    request["input"]["context"]["priorityBaseSeat"] = json!("5");
    assert_eq!(run(&request)["error"]["code"], "PRIORITY_BASE_MISMATCH");
    request["input"]["context"]["priorityBaseSeat"] = request["input"]["matchManifest"]["priorityBaseSeat"].clone();
    request["input"]["context"]["allocations"][0]["assignedQty"] = json!("21");
    assert_eq!(run(&request)["error"]["code"], "RULESET_RANGE");
    request["input"]["context"]["scenarioSeed"] = json!("1".repeat(64));
    assert_eq!(run(&request)["error"]["code"], "SCENARIO_BINDING_MISMATCH");
}

#[test]
fn retail_ruleset_rejects_capacity_above_the_measured_observation_envelope() {
    let mut ruleset = p20();
    ruleset["production"]["Manufacturer"]["capacityPerTurn"] = json!("60");
    ruleset["production"]["Manufacturer"]["maxInFlight"] = json!("120");
    let result = validate_ruleset(ruleset);
    assert_eq!(result["error"]["code"], "RULESET_RANGE", "{result}");
}

#[test]
fn retail_observation_projection_rejects_coherent_current_turn_price_leakage() {
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/observation-visibility.json"
    )).unwrap();
    let expected = &vectors["cases"][1]["frame"]["observation"];
    let mut request = json!({
        "schemaVersion": "0.9",
        "op": "validateRetailObservation",
        "input": {"expectedObservation": expected, "observation": expected}
    });
    let valid = respond_retail(&request.to_string());
    assert_eq!(valid["ok"], true, "{valid}");
    request["input"]["observation"]["previousCompetitorOutlets"][1]["askMgc"] = json!("121000");
    let wrong = respond_retail(&request.to_string());
    assert_eq!(wrong["error"]["code"], "OBSERVATION_MISMATCH", "{wrong}");
}

#[test]
fn p20_commits_exact_genesis_and_reserve_bounds() {
    let p20 = p20();
    let genesis = &p20["genesis"];
    let integer = |value: &Value| value.as_str().unwrap().parse::<u128>().unwrap();
    let cash = integer(&p20["match"]["seats"]) * integer(&p20["match"]["startingCashMgc"]);
    let wallets = integer(&genesis["npcTreasuryMgc"]);
    let raw = integer(&genesis["pools"]["RAW"]["reserveMgc"]);
    let part = integer(&genesis["pools"]["PART"]["reserveMgc"]);
    let sink = integer(&genesis["sinks"]["GENESIS_PART"]);
    assert_eq!((cash, wallets, raw, part, sink), (60_000_000, 75_000_000, 40_000_000, 43_200_000, 10_800_000));
    let circulating = cash + wallets + raw + part;
    assert_eq!((circulating, circulating + sink), (218_200_000, 229_000_000));
    for (pool, qty_min, qty_max, cash_min, cash_max) in [
        ("RAW", "1000", "16000", "10000000", "160000000"),
        ("PART", "375", "6000", "10800000", "172800000"),
    ] {
        let bounds = &p20["amm"]["pools"][pool];
        assert_eq!(bounds["minReserveQty"], qty_min);
        assert_eq!(bounds["maxReserveQty"], qty_max);
        assert_eq!(bounds["minReserveMgc"], cash_min);
        assert_eq!(bounds["maxReserveMgc"], cash_max);
    }
    let mut wrong = p20.clone();
    wrong["amm"]["pools"]["PART"]["minReserveMgc"] = json!("13500000");
    wrong["amm"]["pools"]["PART"]["maxReserveMgc"] = json!("216000000");
    assert_eq!(validate_ruleset(wrong)["error"]["code"], "RESERVE_BOUNDS");
    let state = fixture("game-state--genesis.json");
    assert_eq!(state["sinks"]["GENESIS_PART"], genesis["sinks"]["GENESIS_PART"]);
    assert_eq!(state["customers"].as_array().unwrap().iter().map(|row| integer(&row["walletMgc"])).sum::<u128>(), wallets);
    assert!(p20["npc"]["retail"].get("acceptance").is_none());
}

#[test]
fn retail_calibration_separates_anchor_shape_and_evidence_errors() {
    let report = fixture("calibration-report--not-run.json");
    let mut wrong = report.clone();
    wrong["rulesetSha256"] = json!("1".repeat(64));
    assert_eq!(validate_report(wrong)["error"]["code"], "CALIBRATION_BINDING_MISMATCH");
    let mut wrong = report.clone();
    wrong["schemaVersion"] = json!("0.8");
    assert_eq!(validate_report(wrong)["error"]["code"], "ECONOMY_VERSION_MISMATCH");
    let mut wrong = report.clone();
    wrong["gates"][1]["status"] = json!("PASSED");
    assert_eq!(validate_report(wrong)["error"]["code"], "CALIBRATION_EVIDENCE");
    let mut wrong = report.clone();
    wrong["gates"][1]["name"] = json!("retail channel viability");
    assert_eq!(validate_report(wrong)["error"]["code"], "CALIBRATION_GATES");
    let mut wrong = report;
    wrong["runtimeConfiguration"]["schemaVersion"] = json!("0.8");
    assert_eq!(validate_report(wrong)["error"]["code"], "SCHEMA");
}
