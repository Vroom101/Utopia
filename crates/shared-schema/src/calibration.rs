use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use serde_json::Value;

use crate::{Result, error, unsigned};

mod evidence;

pub const PASSED: &str = "CALIBRATION_PASSED";
const FAILED: &str = "CALIBRATION_FAILED";
const INCOMPLETE: &str = "CALIBRATION_INCOMPLETE";
const NOT_CALIBRATED: &str = "NOT_CALIBRATED";
const RETAIL_VERIFICATION: &str = "retail independent verification";

// docs/CALIBRATION_SPECIFICATION.md, "Required calibration gates (authoritative identifiers)".
const SPECIFICATION: &str = include_str!("../../../docs/CALIBRATION_SPECIFICATION.md");

static GATES: LazyLock<BTreeMap<&str, bool>> = LazyLock::new(|| {
    let mut definitions = BTreeMap::new();
    for line in SPECIFICATION
        .lines()
        .skip_while(|line| *line != "## Required calibration gates (authoritative identifiers)")
        .skip(1)
        .take_while(|line| !line.starts_with('#'))
        .filter_map(|line| line.strip_prefix("| `"))
    {
        let (name, columns) = line.split_once("` | ").expect("calibration gate identifier");
        let (requirement, _) = columns.split_once(" | ").expect("calibration gate requirement");
        let forecast_only = match requirement {
            "Ranked" => false,
            "Forecast" => true,
            _ => panic!("unknown requirement for calibration gate {name}"),
        };
        assert!(definitions.insert(name, forecast_only).is_none(), "duplicate gate in calibration specification");
    }
    assert!(!definitions.is_empty(), "missing calibration gate definitions");
    definitions
});

pub fn validate(report: &Value, ruleset: &Value, digest: &str) -> Result<&'static str> {
    if report["schemaVersion"] != "0.8" {
        return Err(error("SCHEMA", "report.schemaVersion must be 0.8"));
    }
    validate_bound_report(report, ruleset, digest, false)
}

/// Validate a report bound to a 0.9 Ruleset and its digest.
pub fn validate_retail(report: &Value, ruleset: &Value, digest: &str) -> Result<&'static str> {
    crate::wire::require_version(ruleset, "0.9")?;
    crate::wire::require_version(report, "0.9")?;
    if report["runtimeConfiguration"]["schemaVersion"] != "0.9" {
        return Err(error("SCHEMA", "retail calibration report requires a 0.9 runtime configuration"));
    }
    validate_bound_report(report, ruleset, digest, true)
}

fn validate_bound_report(report: &Value, ruleset: &Value, digest: &str, retail: bool) -> Result<&'static str> {
    let binding = if retail { "CALIBRATION_BINDING_MISMATCH" } else { "RULESET_BINDING" };
    if report["rulesetSha256"] != digest {
        return Err(error(binding, "report.rulesetSha256 must equal the computed Ruleset digest"));
    }
    if report.get("runtimeConfiguration") != ruleset.get("runtime") {
        return Err(error(binding, "report.runtimeConfiguration must equal the bound Ruleset configuration"));
    }
    let claimed = report["overallResult"].as_str()
        .filter(|result| matches!(*result, PASSED | FAILED | INCOMPLETE | NOT_CALIBRATED))
        .ok_or_else(|| error("SCHEMA", "report.overallResult must be a calibration result"))?;
    let runs = unsigned(&report["heldoutRunCount"], "report.heldoutRunCount")?;
    let returns = array(report, "perMatchReturns")?;
    let suites = array(report, "suites")?;
    let violations = array(report, "invariantViolations")?;
    let gates = read_gates(report, retail)?;
    if retail {
        validate_retail_evidence(report, ruleset, returns, &gates, claimed)?;
    }
    let forecast = ruleset["forecastEnabled"].as_bool()
        .ok_or_else(|| error("SCHEMA", "ruleset.forecastEnabled must be a boolean"))?;

    let required = GATES.iter()
        .filter_map(|(&name, &forecast_only)| (!forecast_only || forecast).then_some(name))
        .chain(retail.then_some(RETAIL_VERIFICATION));
    let matches = if claimed == PASSED {
        if gates.is_empty() {
            return Err(error("CALIBRATION_GATES", "report.gates is empty"));
        }
        let matches = validate_run(runs, suites, returns, report)?;
        for name in required.clone() {
            if !gates.contains_key(name) {
                return Err(error("CALIBRATION_GATES", format!("report.gates is missing {name:?}")));
            }
        }
        Some(matches)
    } else {
        None
    };
    if !violations.is_empty() && gates.get("accounting and resource invariants") == Some(&"PASSED") {
        return Err(error("CALIBRATION_STATUS", "report.invariantViolations contradict the passing accounting and resource invariants gate"));
    }

    let computed = if !violations.is_empty() || required.clone().any(|name| gates.get(name) == Some(&"FAILED")) {
        FAILED
    } else if required.clone().all(|name| gates.get(name) == Some(&"PASSED")) {
        let matches = match matches {
            Some(matches) => matches,
            None => validate_run(runs, suites, returns, report)?,
        };
        if retail {
            // The frozen validator uses treasuryDepletion only to check Match key
            // coverage. Reuse its remaining gates with the successor wallet rows.
            let mut evidence_report = report.clone();
            evidence_report["treasuryDepletion"] = report["npcWalletMetrics"].clone();
            evidence::validate(&evidence_report, ruleset, &matches)?;
        } else {
            evidence::validate(report, ruleset, &matches)?;
        }
        PASSED
    } else if claimed == NOT_CALIBRATED && runs == 0 && suites.is_empty()
        && returns.is_empty() && gates.values().all(|status| *status == "NOT_RUN")
    {
        NOT_CALIBRATED
    } else {
        INCOMPLETE
    };

    if claimed != computed {
        return Err(error("CALIBRATION_STATUS", format!("gates and evidence imply {computed}, but report.overallResult is {claimed}")));
    }
    validate_seed_bindings(report, matches!(computed, PASSED | FAILED))?;
    Ok(computed)
}

fn array<'a>(report: &'a Value, field: &str) -> Result<&'a [Value]> {
    report[field].as_array().map(Vec::as_slice)
        .ok_or_else(|| error("SCHEMA", format!("report.{field} must be an array")))
}

fn read_gates(report: &Value, retail: bool) -> Result<BTreeMap<&str, &str>> {
    let mut gates = BTreeMap::new();
    for gate in array(report, "gates")? {
        let name = gate["name"].as_str().filter(|name| !name.is_empty())
            .ok_or_else(|| error("SCHEMA", "each report gate requires a name"))?;
        if !(GATES.contains_key(name) || retail && name == RETAIL_VERIFICATION) {
            return Err(error("CALIBRATION_GATES", format!("unknown report gate {name:?}")));
        }
        let status = gate["status"].as_str()
            .filter(|status| matches!(*status, "PASSED" | "FAILED" | "INCOMPLETE" | "NOT_RUN"))
            .ok_or_else(|| error("SCHEMA", format!("gate {name:?} requires a valid status")))?;
        if gates.insert(name, status).is_some() {
            return Err(error("CALIBRATION_GATES", format!("duplicate report gate {name:?}")));
        }
    }
    Ok(gates)
}

fn validate_retail_evidence(
    report: &Value,
    ruleset: &Value,
    returns: &[Value],
    gates: &BTreeMap<&str, &str>,
    claimed: &str,
) -> Result<()> {
    if report.get("treasuryDepletion").is_some() {
        return Err(error("SCHEMA", "retail reports use npcWalletMetrics"));
    }
    let wallet_rows = array(report, "npcWalletMetrics")?;
    let channel_rows = array(report, "retailChannelMetrics")?;
    let evidence_rows = array(report, "retailCheckEvidence")?;
    let gate = gates.get(RETAIL_VERIFICATION).copied();
    let failure = |reason| error("CALIBRATION_EVIDENCE", reason);
    if (matches!(gate, Some("PASSED" | "FAILED")) && evidence_rows.is_empty()) || evidence_rows.len() > 1 {
        return Err(failure("retail independent verification must bind exactly one evidence digest when evaluated"));
    }
    for row in evidence_rows {
        let digest = field(row, "evidenceSha256")?;
        if row["name"] != RETAIL_VERIFICATION || matches!(gate, None | Some("NOT_RUN"))
            || digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(failure("invalid retail verification evidence row"));
        }
    }
    if claimed == NOT_CALIBRATED && (!wallet_rows.is_empty() || !channel_rows.is_empty() || !evidence_rows.is_empty()) {
        return Err(failure("an unevaluated report requires empty retail evidence and metrics"));
    }
    let key = |row: &Value| -> Result<[String; 4]> {
        Ok([field(row, "stage")?, field(row, "scenarioIndex")?, field(row, "tierId")?, field(row, "matchIndex")?]
            .map(str::to_owned))
    };
    let matches = returns.iter().map(key).collect::<Result<BTreeSet<_>>>()?;
    let customers = unsigned(&ruleset["npc"]["retail"]["customers"]["count"], "customers.count")?;
    let treasury = unsigned(&ruleset["genesis"]["npcTreasuryMgc"], "npcTreasuryMgc")?;
    let mut demand = BTreeMap::new();
    for row in wallet_rows {
        let id = key(row)?;
        let assigned = unsigned(&row["demandQty"], "demandQty")?;
        let filled = unsigned(&row["filledQty"], "filledQty")?;
        let blocked = unsigned(&row["walletBlockedDemandQty"], "walletBlockedDemandQty")?;
        if !matches.contains(&id) || demand.insert(id, filled).is_some()
            || assigned.checked_sub(filled).is_none_or(|unfilled| blocked > unfilled)
            || unsigned(&row["terminalWalletSumMgc"], "terminalWalletSumMgc")? > treasury
            || unsigned(&row["zeroBalanceCustomerCount"], "zeroBalanceCustomerCount")? > customers
        {
            return Err(failure("invalid retail wallet metric or Match key"));
        }
    }
    for row in channel_rows {
        let filled = demand.remove(&key(row)?).ok_or_else(|| failure("retail channel metric requires a unique wallet metric"))?;
        let stores = &row["channels"]["STORE"];
        let online = &row["channels"]["ONLINE"];
        let store_sold = unsigned(&stores["soldQty"], "STORE.soldQty")?;
        let online_sold = unsigned(&online["soldQty"], "ONLINE.soldQty")?;
        if store_sold.checked_add(online_sold) != Some(filled)
            || unsigned(&row["residentCount"], "residentCount")? != customers
            || unsigned(&row["reachableResidentCount"], "reachableResidentCount")? > customers
            || stores["setupMgc"] != "0" || stores["fulfilmentMgc"] != "0"
            || online["constructionMgc"] != "0" || online["upkeepMgc"] != "0"
        {
            return Err(failure("retail channel totals, population, or charge attribution disagree"));
        }
        let sites = array(row, "storeSalesBySite")?;
        let mut sold = Some(0_u128);
        for (id, site) in sites.iter().enumerate() {
            if site["siteId"] != id.to_string() {
                return Err(failure("storeSalesBySite must list canonical sites in order"));
            }
            let quantity = unsigned(&site["soldQty"], "soldQty")?;
            sold = sold.and_then(|total| total.checked_add(quantity));
        }
        if sites.len() != 12 || sold != Some(store_sold) {
            return Err(failure("storeSalesBySite coverage or total differs from STORE"));
        }
    }
    if !demand.is_empty() || matches.len() != wallet_rows.len() {
        return Err(failure("retail metrics must cover every evaluated Match exactly once"));
    }
    Ok(())
}

struct Match<'a> {
    scenario: &'a str,
    tier: &'a str,
    seats: BTreeMap<&'a str, &'a Value>,
}

type Matches<'a> = BTreeMap<(&'a str, &'a str), Match<'a>>;

fn field<'a>(row: &'a Value, key: &str) -> Result<&'a str> {
    row[key].as_str().ok_or_else(|| error("SCHEMA", format!("{key} must be a string")))
}

fn validate_run<'a>(runs: u128, suites: &'a [Value], returns: &'a [Value], report: &'a Value) -> Result<Matches<'a>> {
    if returns.is_empty() {
        return Err(error("CALIBRATION_RETURNS", "report.perMatchReturns is empty"));
    }
    if runs == 0 {
        return Err(error("CALIBRATION_HELDOUT", "report.heldoutRunCount must be positive"));
    }
    let mut declared = BTreeMap::new();
    for (stage, label, count) in [("3", "held-out", 60), ("2", "development", 24)] {
        let mut entries = suites.iter().filter(|suite| suite["stage"] == stage);
        let suite = entries.next().ok_or_else(|| {
            error("CALIBRATION_HELDOUT", format!("report.suites must contain the {label} suite (stage {stage})"))
        })?;
        let scenarios: BTreeSet<_> = array(suite, "scenarioIndices")?.iter()
            .map(|value| value.as_str().ok_or_else(|| error("SCHEMA", "scenarioIndex must be a string")))
            .collect::<Result<_>>()?;
        let tiers = array(suite, "tierIds")?;
        if entries.next().is_some() || scenarios.len() != count
            || array(suite, "scenarioIndices")?.len() != count
            || tiers.len() != 3 || !["0", "1", "2"].iter().all(|tier| tiers.contains(&Value::from(*tier)))
        {
            return Err(error("CALIBRATION_HELDOUT", format!("{label} suite must declare {count} distinct Scenarios and all three Tiers")));
        }
        if !returns.iter().any(|row| row["stage"] == stage) {
            return Err(error("CALIBRATION_HELDOUT", format!("{label} suite requires Match return evidence")));
        }
        declared.insert(stage, scenarios);
    }

    let idle = baseline(report, "IDLE").ok_or_else(|| error("CALIBRATION_RETURNS", "IDLE Artifact is required"))?;
    let ordinary = array(report, "baselineArtifactSha256")?;
    let mut roster: BTreeSet<_> = ordinary.iter().filter_map(Value::as_str).collect();
    if ordinary.len() != 5 || roster.len() != 5 || !roster.insert(idle) {
        return Err(error("CALIBRATION_RETURNS", "calibration requires six distinct Baseline Artifacts including IDLE"));
    }
    let forecast = baseline(report, "ADAPTIVE_F");
    if forecast.is_some_and(|artifact| roster.contains(artifact)) {
        return Err(error("CALIBRATION_RETURNS", "AdaptiveF must have a distinct Artifact"));
    }
    let mut matches = Matches::new();
    for row in returns {
        let (stage, scenario, tier) = (field(row, "stage")?, field(row, "scenarioIndex")?, field(row, "tierId")?);
        if !declared.get(stage).is_some_and(|indices| indices.contains(scenario)) || !["0", "1", "2"].contains(&tier) {
            return Err(error("CALIBRATION_HELDOUT", "development and held-out Match return rows must belong to their declared suite"));
        }
        let entry = matches.entry((stage, field(row, "matchIndex")?)).or_insert_with(|| Match {
            scenario, tier, seats: BTreeMap::new(),
        });
        if entry.scenario != scenario || entry.tier != tier {
            return Err(error("CALIBRATION_HELDOUT", "development and held-out Match return rows must agree on Scenario and Tier"));
        }
        let seat = field(row, "seat")?;
        if entry.seats.insert(seat, row).is_some() {
            return Err(error("CALIBRATION_RETURNS", "duplicate Match return Seat"));
        }
    }

    let mut rotations = BTreeMap::<_, BTreeSet<_>>::new();
    for ((stage, _), calibration_match) in &matches {
        let order = ["0", "1", "2", "3", "4", "5"].map(|seat| {
            calibration_match.seats.get(seat).and_then(|row| row["artifactSha256"].as_str()).unwrap_or("")
        });
        if calibration_match.seats.len() != 6 || order.contains(&"") {
            return Err(error("CALIBRATION_RETURNS", "each Match rotation requires all six Seat returns"));
        }
        let artifacts: BTreeSet<_> = order.into_iter().collect();
        if *stage == "2" && forecast.is_some_and(|artifact| artifacts.contains(artifact)) {
            if artifacts.len() != 6 || artifacts.iter().filter(|artifact| roster.contains(*artifact)).count() != 5 {
                return Err(error("CALIBRATION_RETURNS", "AdaptiveF Match requires five ordinary-suite Baselines"));
            }
            continue;
        }
        if artifacts != roster {
            return Err(error("CALIBRATION_RETURNS", "Match rotation must include each of the six suite Baselines"));
        }
        let orders = rotations.entry((*stage, calibration_match.tier, calibration_match.scenario)).or_default();
        if !orders.insert(order) {
            return Err(error("CALIBRATION_RETURNS", "duplicate Seat rotation"));
        }
    }
    for orders in rotations.values() {
        let first = orders.first().expect("nonempty rotations");
        if orders.len() != 6 || !(0..6).all(|shift| {
            orders.contains(&std::array::from_fn(|seat| first[(seat + shift) % 6]))
        }) {
            return Err(error("CALIBRATION_RETURNS", "each Scenario and Tier requires six cyclic Seat rotations"));
        }
    }
    if rotations.len() != (60 + 24) * 3 {
        return Err(error("CALIBRATION_RETURNS", "Match return coverage is incomplete across both suites"));
    }
    Ok(matches)
}

fn baseline<'a>(report: &'a Value, id: &str) -> Option<&'a str> {
    report["calibrationBaselines"].as_array()?.iter()
        .find(|entry| entry["baselineId"] == id)?["artifactSha256"].as_str()
}

fn validate_seed_bindings(report: &Value, completed: bool) -> Result<()> {
    let entries = match report.get("seedSetSha256") {
        Some(_) => array(report, "seedSetSha256")?,
        None => &[],
    };
    for (suite, epoch, digest) in [
        ("2", "devEpoch", "devSeedSetSha256"),
        ("3", "heldoutEpoch", "heldoutSeedSetSha256"),
    ] {
        let mut matches = entries.iter().filter(|entry| entry["calibrationSuiteId"] == suite);
        if let Some(entry) = matches.next() {
            if matches.next().is_some() {
                return Err(error("CALIBRATION_SEED_BINDING", format!("multiple seed-set entries for suite {suite}")));
            }
            if entry["calibrationEpoch"] != report[epoch] {
                return Err(error("CALIBRATION_SEED_BINDING", format!("suite {suite} calibrationEpoch must match report.{epoch}")));
            }
            if let Some(legacy) = report.get(digest) {
                if entry["seedSetSha256"] != *legacy {
                    return Err(error("CALIBRATION_SEED_BINDING", format!("suite {suite} seedSetSha256 must match report.{digest}")));
                }
            }
        } else if completed {
            return Err(error("CALIBRATION_SEED_BINDING", format!("completed report is missing the seed-set entry for suite {suite}")));
        }
    }
    Ok(())
}
