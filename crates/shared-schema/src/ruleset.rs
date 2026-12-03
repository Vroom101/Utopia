use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{Result, error, unsigned};

const REGIMES: [&str; 3] = ["LOW", "NORMAL", "HIGH"];
const FULL_PERCENT: u128 = 100;

pub(crate) fn validate(ruleset: &Value, retail: bool) -> Result<String> {
    if !retail && ruleset["schemaVersion"] != "0.8" {
        return Err(error("SCHEMA", "ruleset.schemaVersion must be 0.8"));
    }
    let npc = &ruleset["npc"];
    distribution(&npc["initialRegimeWeights"], "npc.initialRegimeWeights")?;
    for regime in REGIMES {
        distribution(&npc["transitionWeights"][regime], &format!("npc.transitionWeights.{regime}"))?;
        let demand = &npc["demand"][regime];
        let path = format!("npc.demand.{regime}");
        ordered(demand, &path, "minQty", "maxQty")?;
        if !retail {
            ordered(demand, &path, "minCapMgc", "maxCapMgc")?;
        }
    }
    if retail {
        validate_retail(ruleset)?;
    } else {
        let offers = &npc["offers"];
        ordered(offers, "npc.offers", "minQty", "maxQty")?;
        ordered(offers, "npc.offers", "minAskMgc", "maxAskMgc")?;
    }

    let shock = &ruleset["shock"];
    // Each binary draw's unencoded outcome has probability 100 minus the encoded outcome.
    for name in ["occurrencePct", "drainPct", "minMagnitudePct", "maxMagnitudePct"] {
        percentage(&shock[name], &format!("shock.{name}"))?;
    }
    ordered(shock, "shock", "minMagnitudePct", "maxMagnitudePct")?;
    percentage(&ruleset["forecast"]["accuracyPct"], "forecast.accuracyPct")?;

    let pools = &ruleset["amm"]["pools"];
    let genesis = &ruleset["genesis"]["pools"];
    for resource in ["RAW", "PART"] {
        let path = format!("amm.pools.{resource}");
        let pool = &pools[resource];
        for (min, max, field) in [
            ("minReserveQty", "maxReserveQty", "reserveQty"),
            ("minReserveMgc", "maxReserveMgc", "reserveMgc"),
        ] {
            let (low, high) = ordered(pool, &path, min, max)?;
            let field_path = format!("genesis.pools.{resource}.{field}");
            let reserve = unsigned(&genesis[resource][field], &field_path)?;
            in_bounds(reserve, low, high, &field_path, &path)?;
            if retail && (reserve == 0 || reserve % 4 != 0 || low != reserve / 4 || Some(high) != reserve.checked_mul(4)) {
                return Err(error("RESERVE_BOUNDS", format!("{path} bounds for {field} must be 25% and 400% of genesis")));
            }
        }
    }
    let floor = "shock.minDrainReserveQty";
    let raw = &pools["RAW"];
    in_bounds(
        unsigned(&shock["minDrainReserveQty"], floor)?,
        unsigned(&raw["minReserveQty"], "amm.pools.RAW.minReserveQty")?,
        unsigned(&raw["maxReserveQty"], "amm.pools.RAW.maxReserveQty")?,
        floor,
        "amm.pools.RAW",
    )?;

    digest(ruleset)
}

fn validate_retail(ruleset: &Value) -> Result<()> {
    let npc = &ruleset["npc"];
    let retail = &npc["retail"];
    require_range(ruleset["match"]["seats"] == "6" && ruleset["match"]["turns"] == "60", "retail Match requires six Seats and 60 Turns")?;
    validate_town(&retail["town"])?;
    let runtime = &ruleset["runtime"];
    if runtime["schemaVersion"] != "0.9" {
        return Err(error("SCHEMA", "retail Ruleset requires a 0.9 runtime"));
    }
    if ruleset["priority"] != serde_json::json!({"rule":"SCENARIO_SEEDED_V1","streamId":"19","turn":"0"})
        || npc.get("offers").is_some()
        || REGIMES.iter().any(|regime| ["minCapMgc", "maxCapMgc"].iter().any(|key| npc["demand"][regime].get(key).is_some()))
    {
        return Err(error("SCHEMA", "retail Ruleset requires its priority rule and quantity-only demand"));
    }
    let limits = &runtime["byteLimits"];
    let message = unsigned(&limits["maxMessageBytes"], "maxMessageBytes")?;
    let turn = unsigned(&limits["maxTurnBytes"], "maxTurnBytes")?;
    let total = unsigned(&limits["maxMatchBytes"], "maxMatchBytes")?;
    require_range(4678 <= message && message <= turn && turn <= total && total <= u128::from(u32::MAX),
        "retail byte limits must accommodate the P20 envelope and be nondecreasing")?;
    for key in ["initTimeoutMs", "messageTimeoutMs", "turnTimeoutMs", "matchCpuMs", "memoryBytes"] {
        require_range(unsigned(&runtime[key], key)? > 0, "runtime limits must be positive")?;
    }
    for (tier, attempts) in [("Constrained", "50"), ("Standard", "100"), ("Expanded", "180")] {
        require_range(ruleset["attemptBudgets"][tier] == attempts, "retail Tier attempt budgets are fixed")?;
    }

    let customers = &retail["customers"];
    let count = unsigned(&customers["count"], "customers.count")?;
    require_range((1..=96).contains(&count), "customers.count is outside measured bounds")?;
    for (key, minimum) in [("budgetWeight", 1), ("baseWtpMgc", 0), ("priceSensitivity", 1), ("convenienceSensitivity", 1)] {
        let (low, high) = ordered(&customers[key], key, "min", "max")?;
        require_range(low >= minimum && high <= i128::MAX as u128, key)?;
    }
    let mut weight_sum = 0_u128;
    for channel in ["NEUTRAL", "STORE", "ONLINE"] {
        let weight = unsigned(&customers["channelPreferenceWeights"][channel], "channelPreferenceWeights")?;
        weight_sum = checked(weight_sum.checked_add(weight), "channelPreferenceWeights")?;
    }
    require_range(weight_sum > 0, "channelPreferenceWeights must have a positive sum")?;

    let fulfilment = unsigned(&retail["onlineFulfilmentMgc"], "onlineFulfilmentMgc")?;
    require_range((1..=2).contains(&unsigned(&retail["storeLimitPerSeat"], "storeLimitPerSeat")?),
        "storeLimitPerSeat is outside measured bounds")?;
    for channel in ["STORE", "ONLINE"] {
        let listing = &retail["listing"][channel];
        let (min, max) = ordered(listing, channel, "minAskMgc", "maxAskMgc")?;
        let tick = unsigned(&listing["askTickMgc"], "askTickMgc")?;
        let target = unsigned(&listing["maxStockTargetQty"], "maxStockTargetQty")?;
        require_range(min > 0 && max <= 999_999 && tick > 0 && min.div_ceil(tick) <= max / tick && target <= 30,
            "listing requires a permitted ask tick and stock target within measured bounds")?;
        require_range(channel != "ONLINE" || fulfilment <= min, "online fulfilment exceeds minimum ask")?;
    }
    for regime in REGIMES {
        require_range(unsigned(&npc["demand"][regime]["maxQty"], "maxQty")? <= 20,
            "demand exceeds the measured Turn bound")?;
    }

    let genesis = &ruleset["genesis"];
    let start = unsigned(&ruleset["match"]["startingCashMgc"], "match.startingCashMgc")?;
    let mut supply = checked(start.checked_mul(6), "genesis supply")?;
    for balance in [&genesis["npcTreasuryMgc"], &genesis["pools"]["RAW"]["reserveMgc"],
        &genesis["pools"]["PART"]["reserveMgc"], &genesis["sinks"]["GENESIS_PART"]]
    {
        supply = checked(supply.checked_add(unsigned(balance, "genesis balance")?), "genesis supply")?;
    }
    require_range(supply <= 999_999_999, "genesis supply exceeds measured balance width")?;
    let wallet_weight = unsigned(&customers["budgetWeight"]["max"], "budgetWeight.max")?;
    checked(wallet_weight.checked_mul(count), "wallet weight sum")?;
    checked(wallet_weight.checked_mul(unsigned(&genesis["npcTreasuryMgc"], "npcTreasuryMgc")?), "wallet numerator")?;
    validate_measured_envelope(ruleset)?;
    validate_utility(retail)
}

fn validate_measured_envelope(ruleset: &Value) -> Result<()> {
    // These limits preserve the B03 cardinality and width proof for all accepted
    // candidate parameters. A broader envelope requires a fresh measurement.
    let caps = &ruleset["turnCaps"];
    require_range(caps["economicIntents"] == "3" && caps["infoRequests"] == "1" && caps["agentMessages"] == "8",
        "retail Turn caps are fixed")?;
    for (role, duration, max_capacity, max_fee, raw, part) in [
        ("Producer", 1, 40, 5_500, "0", "0"),
        ("Manufacturer", 2, 24, 9_500, "2", "0"),
        ("Trader", 2, 12, 6_500, "0", "2"),
    ] {
        let recipe = &ruleset["production"][role];
        let capacity = unsigned(&recipe["capacityPerTurn"], "capacityPerTurn")?;
        require_range(capacity <= max_capacity && unsigned(&recipe["feePerUnitMgc"], "feePerUnitMgc")? <= max_fee,
            "production capacity or fee exceeds the measured Observation envelope")?;
        require_range(unsigned(&recipe["durationTurns"], "durationTurns")? == duration
            && recipe["maxFacilities"] == "3"
            && recipe["inputsPerUnit"]["RAW"] == raw && recipe["inputsPerUnit"]["PART"] == part
            && unsigned(&recipe["maxInFlight"], "maxInFlight")? == capacity * duration,
            "recipe inputs, duration, facilities or in-flight capacity differ from supported bounds")?;
    }
    let pools = &ruleset["amm"]["pools"];
    for (resource, qty, swap) in [("RAW", 16_000, 80), ("PART", 6_000, 40)] {
        let pool = &pools[resource];
        require_range(unsigned(&pool["maxReserveQty"], "maxReserveQty")? <= qty
            && unsigned(&pool["swapQtyCap"], "swapQtyCap")? <= swap,
            "pool quantities exceed the measured Observation envelope")?;
    }
    let raw_ceiling = unsigned(&pools["RAW"]["maxReserveQty"], "maxReserveQty")?;
    let magnitude = percentage(&ruleset["shock"]["maxMagnitudePct"], "maxMagnitudePct")?;
    require_range(raw_ceiling * magnitude / 100 <= 9_999, "RAW shock notice exceeds the measured Observation width")
}

fn validate_utility(retail: &Value) -> Result<()> {
    let customers = &retail["customers"];
    let (_, wtp) = ordered(&customers["baseWtpMgc"], "baseWtpMgc", "min", "max")?;
    let (_, price) = ordered(&customers["priceSensitivity"], "priceSensitivity", "min", "max")?;
    let (_, distance) = ordered(&customers["convenienceSensitivity"], "convenienceSensitivity", "min", "max")?;
    let mut wtp_max = wtp as i128;
    for regime in REGIMES {
        let delta = &retail["wtpDeltaMgc"][regime];
        let delta = delta.as_str().and_then(|text| text.parse::<i128>().ok().filter(|value| value.to_string() == text))
            .ok_or_else(|| error("SCHEMA", "WTP shift must be a canonical i128 decimal string"))?;
        wtp_max = wtp_max.max((wtp as i128).checked_add(delta)
            .ok_or_else(|| error("RULESET_RANGE", "WTP shift overflows"))?);
    }
    let price_term = checked((wtp_max as u128).max(999_999).checked_mul(price), "utility price term")?;
    let inconvenience = unsigned(&retail["onlineInconvenience"], "onlineInconvenience")?;
    let distance_term = checked(inconvenience.max(22).checked_mul(distance), "utility distance term")?;
    let preference = unsigned(&retail["preferenceWeight"], "preferenceWeight")?;
    let bound = checked(price_term.checked_add(distance_term).and_then(|value| value.checked_add(preference)), "utility bound")?;
    require_range(bound <= i128::MAX as u128, "utility bound exceeds i128")
}

fn checked(value: Option<u128>, field: &str) -> Result<u128> {
    value.ok_or_else(|| error("RULESET_RANGE", format!("{field} overflows")))
}

fn require_range(valid: bool, reason: &str) -> Result<()> {
    if valid { Ok(()) } else { Err(error("RULESET_RANGE", reason)) }
}

fn validate_town(town: &Value) -> Result<()> {
    require_range(town["width"] == "12" && town["height"] == "12", "town must use the B02 grid")?;
    let rows = town["neighbourhoods"].as_array()
        .ok_or_else(|| error("SCHEMA", "town.neighbourhoods must be an array"))?;
    require_range(rows.len() == 4, "town must have four neighbourhoods")?;
    for (id, row) in rows.iter().enumerate() {
        require_range(row["homeCount"] == "6", "town neighbourhood homeCount must be 6")?;
        require_range(row["siteCount"] == "3", "town neighbourhood siteCount must be 3")?;
        let (x, y) = ((id % 2) * 6, (id / 2) * 6);
        for (field, expected) in [("neighbourhoodId", id), ("xMin", x), ("yMin", y),
            ("xMaxExclusive", x + 6), ("yMaxExclusive", y + 6), ("residentWeight", 1)]
        {
            require_range(row[field] == expected.to_string(), "invalid B02 neighbourhood rectangle, ID or weight")?;
        }
        check_cells(&row["homeCandidateCells"], x..x + 6, y..y + 6, 0)?;
        check_cells(&row["siteCandidateCells"], x..x + 6, y..y + 6, 1)?;
    }
    check_cells(&town["hubCandidateCells"], 0..12, 0..12, 2)
}

fn check_cells(cells: &Value, xs: std::ops::Range<usize>, ys: std::ops::Range<usize>, class: usize) -> Result<()> {
    let cells = cells.as_array().ok_or_else(|| error("SCHEMA", "town candidates must be an array"))?;
    let expected = ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
        .filter(|(x, y)| (x + y) % 3 == class);
    let mut actual = cells.iter();
    for (x, y) in expected {
        let cell = actual.next().ok_or_else(|| error("RULESET_RANGE", "missing B02 candidate cell"))?;
        require_range(cell["x"] == x.to_string() && cell["y"] == y.to_string(), "incorrect B02 candidate cell or order")?;
    }
    require_range(actual.next().is_none(), "unexpected B02 candidate cell")
}

/// Check resolved inputs against the Match anchor before a consumer applies them.
/// The Scenario producer and independent verifier each regenerate draws separately.
pub(crate) fn validate_scenario(input: &Value, digest: &str) -> Result<()> {
    let manifest = &input["matchManifest"];
    let genesis = &input["scenarioGenesis"];
    let context = &input["context"];
    for document in [manifest, genesis, context] {
        crate::wire::require_version(document, "0.9")?;
    }
    let seed = manifest["scenarioSeed"].as_str().unwrap_or_default();
    if seed.len() != 64 || !seed.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(error("SCHEMA", "Match manifest scenarioSeed must be a lowercase digest"));
    }
    if [manifest, genesis, context].iter().any(|doc| doc["rulesetSha256"] != digest)
        || genesis["scenarioSeed"] != seed || context["scenarioSeed"] != seed
        || context["tierId"] != manifest["tierId"] || !matches!(context["tierId"].as_str(), Some("0" | "1" | "2"))
    {
        return Err(error("SCENARIO_BINDING_MISMATCH", "resolved Scenario seed, Ruleset or Tier differs from its Match anchor"));
    }
    let priority = &manifest["priorityBaseSeat"];
    if unsigned(priority, "priorityBaseSeat")? >= 6
        || genesis["priorityBaseSeat"] != *priority || context["priorityBaseSeat"] != *priority
    {
        return Err(error("PRIORITY_BASE_MISMATCH", "resolved Scenario priority differs from its Match anchor"));
    }
    if !(1..=60).contains(&unsigned(&context["turn"], "turn")?) {
        return Err(error("RULESET_RANGE", "context Turn is outside this Ruleset"));
    }
    let ruleset = &input["ruleset"];
    let npc = &ruleset["npc"];
    let retail = &npc["retail"];
    let town = &genesis["town"];
    validate_resolved_town(town, &retail["town"])?;
    let traits = &retail["customers"];
    let count = unsigned(&traits["count"], "customers.count")?;
    let customers = scenario_rows(&genesis["customers"], count, "customers")?;
    let allocations = scenario_rows(&context["allocations"], count, "allocations")?;
    let mut wallets = 0_u128;
    let mut demand = 0_u128;
    for (id, (customer, allocation)) in customers.iter().zip(allocations).enumerate() {
        require_range(customer["customerId"] == id.to_string() && allocation["customerId"] == id.to_string(),
            "customers and allocations must have contiguous numeric IDs")?;
        require_range(unsigned(&customer["homeId"], "homeId")? < 24, "customer homeId is absent from the town")?;
        for field in ["baseWtpMgc", "priceSensitivity", "convenienceSensitivity"] {
            let (min, max) = ordered(&traits[field], field, "min", "max")?;
            require_range((min..=max).contains(&unsigned(&customer[field], field)?), field)?;
        }
        let preference = customer["channelPreference"].as_str().unwrap_or_default();
        require_range(matches!(preference, "NEUTRAL" | "STORE" | "ONLINE")
            && unsigned(&traits["channelPreferenceWeights"][preference], "channelPreferenceWeights")? > 0,
            "customer channel preference is outside the Ruleset distribution")?;
        wallets = checked(wallets.checked_add(unsigned(&customer["walletMgc"], "walletMgc")?), "wallet sum")?;
        demand = checked(demand.checked_add(unsigned(&allocation["assignedQty"], "assignedQty")?), "allocation sum")?;
    }
    require_range(wallets == unsigned(&ruleset["genesis"]["npcTreasuryMgc"], "npcTreasuryMgc")?,
        "genesis wallets must sum to the Ruleset allocation")?;
    let regime = context["regime"].as_str().filter(|value| REGIMES.contains(value))
        .ok_or_else(|| error("SCHEMA", "context.regime must be a demand regime"))?;
    let (low, high) = ordered(&npc["demand"][regime], "demand", "minQty", "maxQty")?;
    require_range((low..=high).contains(&demand) && demand == unsigned(&context["retailDemandQty"], "retailDemandQty")?,
        "allocations must sum to a permitted demand quantity")?;
    let shock = &context["rawShock"];
    if !shock.is_null() {
        let (min, max) = ordered(&ruleset["shock"], "shock", "minMagnitudePct", "maxMagnitudePct")?;
        require_range(matches!(shock["direction"].as_str(), Some("drain" | "inject"))
            && (min..=max).contains(&unsigned(&shock["magnitudePercent"], "magnitudePercent")?),
            "context contains an out-of-range RAW shock")?;
    }
    require_range(REGIMES.contains(&context["forecastSignal"].as_str().unwrap_or_default()),
        "context.forecastSignal must be a demand regime")
}

fn scenario_rows<'a>(value: &'a Value, count: u128, name: &str) -> Result<&'a [Value]> {
    let rows = value.as_array().ok_or_else(|| error("SCHEMA", format!("{name} must be an array")))?;
    if rows.len() as u128 != count {
        return Err(error("RULESET_RANGE", format!("{name} has the wrong number of rows")));
    }
    Ok(rows)
}

fn xy(value: &Value) -> Result<(u128, u128)> {
    Ok((unsigned(&value["y"], "y")?, unsigned(&value["x"], "x")?))
}

fn validate_resolved_town(town: &Value, config: &Value) -> Result<()> {
    require_range(town["width"] == config["width"] && town["height"] == config["height"], "town dimensions differ from Ruleset")?;
    let rows = scenario_rows(&town["neighbourhoods"], 4, "neighbourhoods")?;
    let candidate_rows = scenario_rows(&config["neighbourhoods"], 4, "neighbourhoods")?;
    for (row, expected) in rows.iter().zip(candidate_rows) {
        for field in ["neighbourhoodId", "xMin", "yMin", "xMaxExclusive", "yMaxExclusive"] {
            require_range(row[field] == expected[field], "resolved neighbourhood differs from Ruleset")?;
        }
    }
    for (array, identifier, field, count) in [
        ("homes", "homeId", "homeCandidateCells", 6_u128),
        ("retailSites", "siteId", "siteCandidateCells", 3_u128),
    ] {
        let mut quotas = [0_u128; 4];
        let mut previous = None;
        for (id, cell) in scenario_rows(&town[array], count * 4, array)?.iter().enumerate() {
            let point @ (y, x) = xy(cell)?;
            require_range(y < 12 && x < 12 && cell[identifier] == id.to_string()
                && previous.is_none_or(|previous| previous < point),
                "resolved town IDs and coordinates must be globally row-major and unique")?;
            previous = Some(point);
            let area = (y / 6 * 2 + x / 6) as usize;
            quotas[area] += 1;
            require_range(array != "homes" || cell["neighbourhoodId"] == area.to_string(), "home is outside its declared neighbourhood")?;
            let candidates = scenario_rows(&candidate_rows[area][field], 12, field)?;
            require_range(candidates.iter().any(|candidate| candidate["x"] == cell["x"] && candidate["y"] == cell["y"]),
                "resolved town cell is absent from the neighbourhood candidates")?;
        }
        require_range(quotas == [count; 4], "resolved town has an incorrect local home or site quota")?;
    }
    require_range(scenario_rows(&config["hubCandidateCells"], 48, "hubCandidateCells")?.contains(&town["onlineHub"]),
        "resolved online hub is absent from the candidate cells")
}

fn percentage(value: &Value, field: &str) -> Result<u128> {
    let percent = unsigned(value, field)?;
    if percent > FULL_PERCENT {
        return Err(error("PROBABILITY_RANGE", format!("{field} must be in 0..={FULL_PERCENT}")));
    }
    Ok(percent)
}

fn distribution(weights: &Value, path: &str) -> Result<()> {
    let mut total = 0;
    for regime in REGIMES {
        total += percentage(&weights[regime], &format!("{path}.{regime}"))?;
    }
    if total != FULL_PERCENT {
        return Err(error("PROBABILITY_SUM", format!("{path} must total {FULL_PERCENT}, got {total}")));
    }
    Ok(())
}

fn ordered(object: &Value, path: &str, min: &str, max: &str) -> Result<(u128, u128)> {
    let low = unsigned(&object[min], &format!("{path}.{min}"))?;
    let high = unsigned(&object[max], &format!("{path}.{max}"))?;
    if low > high {
        return Err(error("PARAMETER_ORDER", format!("{path}.{min} ({low}) exceeds {path}.{max} ({high})")));
    }
    Ok((low, high))
}

fn in_bounds(value: u128, low: u128, high: u128, path: &str, pool: &str) -> Result<()> {
    if !(low..=high).contains(&value) {
        return Err(error("RESERVE_BOUNDS", format!("{path} ({value}) lies outside {pool} bounds [{low}, {high}]")));
    }
    Ok(())
}

fn digest(ruleset: &Value) -> Result<String> {
    let mut canonical = Vec::new();
    write_canonical(ruleset, &mut canonical)
        .map_err(|err| error("SCHEMA", format!("Ruleset serialization failed: {err}")))?;
    let mut hash = Sha256::new();
    hash.update(b"AGENTCAPITAL_RULESET_V1\0");
    hash.update(canonical);
    Ok(format!("{:x}", hash.finalize()))
}

// The Ruleset wire format encodes numbers as decimal strings. String escaping is
// provided by serde_json, while JCS member ordering is explicitly by UTF-16.
fn write_canonical(value: &Value, bytes: &mut Vec<u8>) -> serde_json::Result<()> {
    match value {
        Value::Object(object) => {
            let mut entries: Vec<_> = object.iter().collect();
            entries.sort_unstable_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            bytes.push(b'{');
            for (index, (key, value)) in entries.into_iter().enumerate() {
                if index != 0 {
                    bytes.push(b',');
                }
                serde_json::to_writer(&mut *bytes, key)?;
                bytes.push(b':');
                write_canonical(value, bytes)?;
            }
            bytes.push(b'}');
        }
        Value::Array(array) => {
            bytes.push(b'[');
            for (index, value) in array.iter().enumerate() {
                if index != 0 {
                    bytes.push(b',');
                }
                write_canonical(value, bytes)?;
            }
            bytes.push(b']');
        }
        _ => serde_json::to_writer(bytes, value)?,
    }
    Ok(())
}
