use super::*;

mod observation;
mod outlets;
mod clearing;
pub(super) use observation::project;
pub(super) use outlets::validate_stock;

pub(super) fn validate(name: &str, value: &Value) -> Result<Value> {
    Ok(canonical_codec::validate_json::retail_anchored(
        name, value.to_string().as_bytes(), "0.9",
    )?)
}

pub(super) fn digest(domain: &str, schema: &str, value: &Value) -> Result<String> {
    Ok(hex::encode(sha256_json::retail(domain, schema, value.to_string().as_bytes(), "0.9")?))
}

// The frozen context uses the Scenario Turn fields plus its Match Tier and priority.
// Keep this private to the step seam. The producer owns Scenario generation.
struct ScenarioContext(Value);

impl ScenarioContext {
    fn validate(input: &Value) -> Result<Self> {
        Ok(Self(validate("retail-scenario-context", input)?))
    }

    fn check(&self, state: &Value, rules: &Value, digest: &str) -> Result<()> {
        let context = &self.0;
        if state["rulesetSha256"] != digest || context["rulesetSha256"] != digest
            || context["scenarioSeed"] != state["scenarioSeed"] || context["tierId"] != state["tierId"]
            || number(&context["turn"])? != add(number(&state["turn"])?, 1)?
        {
            return Err(EngineError {
                code: "SCENARIO_BINDING_MISMATCH",
                reason: "resolved Scenario seed, Ruleset, Tier or live Turn differs from its state anchor".into(),
            });
        }
        if context["priorityBaseSeat"] != state["priorityBaseSeat"] {
            return Err(EngineError {
                code: "PRIORITY_BASE_MISMATCH",
                reason: "resolved Scenario priority differs from its state anchor".into(),
            });
        }
        let allocations = rows(&context["allocations"]);
        range(allocations.len() == rows(&state["customers"]).len(), "incorrect allocation count")?;
        let mut total = 0;
        for (id, allocation) in allocations.iter().enumerate() {
            range(allocation["customerId"] == wire(id), "allocations must cover each customer in ID order")?;
            total = add(total, number(&allocation["assignedQty"])?)?;
        }
        let demand = &rules["npc"]["demand"][string(&context["regime"])?];
        range(total == number(&context["retailDemandQty"])?
            && (number(&demand["minQty"])?..=number(&demand["maxQty"])?).contains(&total),
            "allocations must sum to a permitted demand quantity")?;
        let shock = &context["rawShock"];
        if !shock.is_null() {
            let bounds = &rules["shock"];
            range((number(&bounds["minMagnitudePct"])?..=number(&bounds["maxMagnitudePct"])?)
                .contains(&number(&shock["magnitudePercent"])?), "RAW shock magnitude is outside the Ruleset")?;
        }
        Ok(())
    }
}

pub(super) fn validate_input(input: &Value) -> Result<Value> {
    let state = validate("game-state", &input["prevState"])?;
    let rules = &input["ruleset"];
    ScenarioContext::validate(&input["scenarioContext"])?
        .check(&state, rules, &digest("RULESET", "ruleset", rules)?)?;
    let retail = &rules["npc"]["retail"];
    validate_town(&state["town"], &retail["town"])?;
    validate_customers(&state, &retail["customers"], number(&input["lastEventSequence"])?)?;
    outlets::validate_stock(&state, rules)?;
    range(state["phase"] != "RECORD" || state["turn"] != "0", "RECORD must follow a live Turn")?;

    let genesis = &rules["genesis"];
    let sink = &genesis["sinks"]["GENESIS_PART"];
    range(state["sinks"]["GENESIS_PART"] == *sink, "GENESIS_PART must retain its Ruleset balance")?;
    let wallet_budget = number(&genesis["npcTreasuryMgc"])?;
    let seat_cash = mul(number(&rules["match"]["seats"])?, number(&rules["match"]["startingCashMgc"])?)?;
    let pool_cash = add(number(&genesis["pools"]["RAW"]["reserveMgc"])?, number(&genesis["pools"]["PART"]["reserveMgc"])?)?;
    let supply = add(add(seat_cash, pool_cash)?, add(wallet_budget, number(sink)?)?)?;
    range(number(&state["expectedSupplyMgc"])? == supply, "expected supply differs from Ruleset genesis")?;
    let wallets = wallet_total(&state)?;
    range(wallets <= wallet_budget, "customer wallets exceed the Ruleset allocation")?;
    if state["phase"] == "GENESIS" {
        range(wallets == wallet_budget, "genesis wallets must sum to the Ruleset allocation")?;
        validate_genesis(&state, rules)?;
    }
    Ok(state)
}

fn range(condition: bool, reason: &str) -> Result<()> {
    if condition { Ok(()) } else { Err(EngineError { code: "RULESET_RANGE", reason: reason.into() }) }
}

fn validate_genesis(state: &Value, rules: &Value) -> Result<()> {
    range(state["pools"] == rules["genesis"]["pools"] && state["regime"].is_null()
        && rows(&state["shockNotices"]).is_empty()
        && ["FEE", "FACILITY", "RECIPE", "SEIZURE"].iter().all(|key| state["sinks"][key] == "0"),
        "genesis pools, sinks or public state differ from Ruleset")?;
    let seat = json!({
        "status":"ACTIVE", "cashMgc":rules["match"]["startingCashMgc"],
        "inventory":{"RAW":"0","PART":"0","GOODS":"0"},
        "activeFacilities":zero_roles(), "pendingFacilities":zero_roles(),
        "jobs":[], "attemptsUsed":"0", "protocolViolations":"0",
        "turnCounters":{"capacityUsed":zero_roles(), "economicIntents":"0", "infoRequests":"0",
            "agentMessages":"0", "agentBytes":"0"},
        "matchAgentBytes":"0", "pendingIntents":[], "waitReceived":false,
        "warehouseGoodsQty":"0", "outlets":[],
    });
    range(rows(&state["seats"]).iter().all(|row| *row == seat), "genesis Seat must be fresh")
}

fn validate_town(town: &Value, config: &Value) -> Result<()> {
    range(town["width"] == config["width"] && town["height"] == config["height"], "town dimensions differ from Ruleset")?;
    let areas = rows(&town["neighbourhoods"]);
    let geometry = rows(&config["neighbourhoods"]);
    range(areas.len() == geometry.len(), "incorrect neighbourhood count")?;
    for (area, expected) in areas.iter().zip(geometry) {
        range(["neighbourhoodId", "xMin", "yMin", "xMaxExclusive", "yMaxExclusive"].iter()
            .all(|field| area[field] == expected[field]), "resolved neighbourhood differs from Ruleset")?;
    }
    for (name, id_key, candidates, quota) in [
        ("homes", "homeId", "homeCandidateCells", "homeCount"),
        ("retailSites", "siteId", "siteCandidateCells", "siteCount"),
    ] {
        let mut counts = vec![0; areas.len()];
        let mut previous = None;
        for (id, cell) in rows(&town[name]).iter().enumerate() {
            let point = (number(&cell["y"])?, number(&cell["x"])?);
            range(cell[id_key] == wire(id) && previous.is_none_or(|last| last < point),
                "resolved town IDs and coordinates must be unique and row-major")?;
            previous = Some(point);
            let location = location(cell);
            let area = geometry.iter().position(|area| rows(&area[candidates]).contains(&location))
                .ok_or_else(|| EngineError { code: "RULESET_RANGE", reason: "town cell is outside candidate set".into() })?;
            range(name != "homes" || cell["neighbourhoodId"] == wire(area), "home is outside declared neighbourhood")?;
            counts[area] += 1;
        }
        for (count, area) in counts.into_iter().zip(geometry) {
            range(count == number(&area[quota])?, "incorrect local home or site quota")?;
        }
    }
    range(rows(&config["hubCandidateCells"]).contains(&town["onlineHub"]), "hub is outside candidate set")
}

fn validate_customers(state: &Value, traits: &Value, last_sequence: u128) -> Result<()> {
    let customers = rows(&state["customers"]);
    range(customers.len() as u128 == number(&traits["count"])?, "incorrect customer count")?;
    let mut purchases = BTreeSet::new();
    for (id, customer) in customers.iter().enumerate() {
        range(customer["customerId"] == wire(id) && number(&customer["homeId"])? < rows(&state["town"]["homes"]).len() as u128,
            "incorrect customer ID or missing home")?;
        for field in ["baseWtpMgc", "priceSensitivity", "convenienceSensitivity"] {
            let bounds = &traits[field];
            range((number(&bounds["min"])?..=number(&bounds["max"])?).contains(&number(&customer[field])?), field)?;
        }
        let preference = string(&customer["channelPreference"])?;
        range(number(&traits["channelPreferenceWeights"][preference])? > 0, "customer preference has no Ruleset weight")?;
        let mut prior = 0;
        for reference in rows(&customer["purchaseSequences"]) {
            let sequence = number(reference)?;
            range(sequence > prior && sequence <= last_sequence && purchases.insert(sequence),
                "purchase references must be unique, ordered and within the prior event chain")?;
            prior = sequence;
        }
    }
    Ok(())
}

pub(super) fn wallet_total(state: &Value) -> Result<u128> {
    rows(&state["customers"]).iter().try_fold(0, |sum, row| add(sum, number(&row["walletMgc"])?))
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().expect("validated retail array")
}

fn location(cell: &Value) -> Value {
    json!({"x": cell["x"], "y": cell["y"]})
}

fn distance(first: &Value, second: &Value) -> Result<u128> {
    add(number(&first["x"])?.abs_diff(number(&second["x"])?),
        number(&first["y"])?.abs_diff(number(&second["y"])?))
}

fn active(outlet: &Value, turn: u16) -> Result<bool> {
    Ok(activated(outlet, turn)? && outlet["stockTargetQty"] != "0")
}

fn activated(outlet: &Value, turn: u16) -> Result<bool> {
    Ok(number(&outlet["activationTurn"])? <= u128::from(turn))
}

fn empty_sales() -> Value {
    let row = json!({"filledQty":"0", "lowestAcceptedAskMgc":null, "highestAcceptedAskMgc":null});
    json!({"STORE":row, "ONLINE":row})
}

impl Engine<'_> {
    pub(super) fn start_retail_demand(&mut self) -> Result<()> {
        let regime = string(&self.context["regime"])?;
        let delta = canonical_codec::parse_decimal_integer(
            string(&self.rules["npc"]["retail"]["wtpDeltaMgc"][regime])?,
            &i128::MIN.to_string(), &i128::MAX.to_string(),
        )?.parse::<i128>().map_err(|_| EngineError::overflow())?;
        let allocations = &self.context["allocations"];
        for (customer, allocation) in self.state["customers"].as_array_mut().unwrap().iter_mut().zip(rows(allocations)) {
            let base = i128::try_from(number(&customer["baseWtpMgc"])?).map_err(|_| EngineError::overflow())?;
            let wtp = base.checked_add(delta).ok_or_else(EngineError::overflow)?.max(0);
            if wtp as u128 > MAX_BALANCE {
                return Err(EngineError::overflow());
            }
            customer["turnDemand"] = json!({
                "assignedQty":allocation["assignedQty"], "remainingQty":allocation["assignedQty"], "wtpMgc":wire(wtp),
            });
        }
        self.state["regime"] = json!(regime);
        self.state["retailDemandQty"] = self.context["retailDemandQty"].clone();
        self.emit("REGIME_UPDATED", json!({"regime":regime}))?;
        self.emit("NPC_DEMAND_DRAWN", json!({"qty":self.context["retailDemandQty"], "allocations":allocations}))
    }
}
