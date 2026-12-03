//! Resolved inputs for the approved P20 Ruleset. Each group of draws owns the
//! cursors for exactly one Turn, including Turn zero for genesis.

use alloy_primitives::U256;
use canonical_codec::{B256, derive_rng_draw, sha256_json, validate_json};
use serde_json::{Value, json};

use crate::util::{Result, RunnerError, dec, num};

const VERSION: &str = "0.9";
const REGIMES: [&str; 3] = ["LOW", "NORMAL", "HIGH"];
const P20: &str = "be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb";

#[derive(Default)]
struct Cursor {
    next: u64,
}

impl Cursor {
    fn uniform(&mut self, min: u128, max: u128, mut word_at: impl FnMut(u32) -> U256) -> Result<u128> {
        let span = max.checked_sub(min)
            .ok_or_else(|| RunnerError::new("RULESET_RANGE", "reversed RNG range"))?;
        let width = U256::from(span) + U256::from(1);
        let rejected = ((U256::MAX % width) + U256::from(1)) % width;
        loop {
            let index = u32::try_from(self.next)
                .map_err(|_| RunnerError::new("RNG_DRAW_EXHAUSTED", "no remaining RNG word"))?;
            let word = word_at(index);
            self.next += 1;
            if word <= U256::MAX - rejected {
                return Ok(min + (word % width).to::<u128>());
            }
        }
    }
}

struct TurnRng {
    seed: B256,
    turn: u16,
    cursors: [Cursor; 20],
}

impl TurnRng {
    fn new(seed: B256, turn: u16) -> Self {
        Self { seed, turn, cursors: std::array::from_fn(|_| Cursor::default()) }
    }

    fn uniform(&mut self, stream: u8, min: u128, max: u128) -> Result<u128> {
        let (seed, turn) = (self.seed, self.turn);
        self.cursors[usize::from(stream)].uniform(min, max, |index| {
            U256::from_be_bytes::<32>(derive_rng_draw(seed, stream, turn, index).into())
        })
    }

    fn index(&mut self, stream: u8, len: usize) -> Result<usize> {
        let max = len.checked_sub(1)
            .ok_or_else(|| RunnerError::new("RULESET_RANGE", "empty RNG candidate list"))?;
        Ok(self.uniform(stream, 0, max as u128)? as usize)
    }
}

pub struct RetailScenario {
    seed: B256,
    rules: Value,
    genesis: Value,
    next_turn: u16,
    regime: Option<usize>,
}

impl RetailScenario {
    /// Select the approved Ruleset by its typed digest before deriving any input.
    pub fn new(seed: B256, ruleset_bytes: &[u8]) -> Result<Self> {
        let digest = hex::encode(sha256_json::retail("RULESET", "ruleset", ruleset_bytes, VERSION)?);
        if digest != P20 {
            return Err(RunnerError::new("WRONG_COMMITMENT", "retail adapter requires the approved P20 Ruleset"));
        }
        let rules = validate_json::retail_anchored("ruleset", ruleset_bytes, VERSION)?;
        let mut rng = TurnRng::new(seed, 0);
        let town = generate_town(&rules["npc"]["retail"]["town"], &mut rng)?;
        let customers = generate_customers(&rules, &town, &mut rng)?;
        let priority = rng.uniform(19, 0, 5)?;
        let genesis = json!({
            "schemaVersion": VERSION, "scenarioSeed": hex::encode(seed), "rulesetSha256": digest,
            "priorityBaseSeat": dec(priority), "town": town, "customers": customers,
        });
        let genesis = validate_json::retail_anchored("scenario-genesis", genesis.to_string().as_bytes(), VERSION)?;
        Ok(Self { seed, rules, genesis, next_turn: 1, regime: None })
    }

    pub fn town(&self) -> &Value {
        &self.genesis["town"]
    }

    /// The Stream 19 priority base Seat of this Scenario.
    pub fn priority_base(&self) -> Result<u8> {
        Ok(num(&self.genesis["priorityBaseSeat"])? as u8)
    }

    pub fn genesis(&self) -> &Value {
        &self.genesis
    }

    /// Build the state that is committed by this Scenario's Match manifest.
    pub fn initial_state(&self, tier: u8) -> Result<Value> {
        let priority = num(&self.genesis["priorityBaseSeat"])? as u8;
        let mut state = crate::state::genesis_body(&self.rules, tier, priority)?;
        let sink = &self.rules["genesis"]["sinks"]["GENESIS_PART"];
        state["expectedSupplyMgc"] = dec(checked(num(&state["expectedSupplyMgc"])?.checked_add(num(sink)?))?);
        let fields = state.as_object_mut().expect("genesis object");
        for name in ["npcTreasuryMgc", "demand", "reservations", "previousNpcResult"] {
            fields.remove(name);
        }
        for field in ["schemaVersion", "scenarioSeed", "rulesetSha256", "town", "customers"] {
            state[field] = self.genesis[field].clone();
        }
        state["sinks"]["GENESIS_PART"] = sink.clone();
        state["retailDemandQty"] = Value::Null;
        state["outletReservations"] = json!([]);
        state["previousChannelSales"] = Value::Null;

        for seat in state["seats"].as_array_mut().expect("genesis Seats") {
            seat["warehouseGoodsQty"] = dec(0);
            seat["outlets"] = json!([]);
        }
        for customer in state["customers"].as_array_mut().expect("resolved customers") {
            customer["turnDemand"] = Value::Null;
            customer["purchaseSequences"] = json!([]);
        }
        Ok(validate_json::retail_anchored("game-state", state.to_string().as_bytes(), VERSION)?)
    }

    /// Resolve exactly one next Turn. Retry an entire Match by constructing a new Scenario.
    pub fn draw(&mut self, turn: u16) -> Result<Value> {
        if turn != self.next_turn || u128::from(turn) > num(&self.rules["match"]["turns"])? {
            return Err(RunnerError::new("RULESET_RANGE", "Scenario Turns must be drawn in order from 1"));
        }
        let mut rng = TurnRng::new(self.seed, turn);
        let npc = &self.rules["npc"];
        let (stream, weights) = match self.regime {
            None => (0, &npc["initialRegimeWeights"]),
            Some(previous) => (1, &npc["transitionWeights"][REGIMES[previous]]),
        };
        let [low, normal, high] = REGIMES.map(|regime| num(&weights[regime]));
        let regime = weighted(&mut rng, stream, &[low?, normal?, high?])?;
        let demand = &npc["demand"][REGIMES[regime]];
        let quantity = rng.uniform(2, num(&demand["minQty"])?, num(&demand["maxQty"])?)?;
        let shock = raw_shock(&mut rng, &self.rules["shock"])?;
        let forecast = forecast(&mut rng, regime, num(&self.rules["forecast"]["accuracyPct"])?)?;

        let count = self.genesis["customers"].as_array().expect("resolved customers").len();
        let mut assigned = vec![0_u128; count];
        for _ in 0..quantity {
            let customer = rng.index(18, count)?;
            assigned[customer] = checked(assigned[customer].checked_add(1))?;
        }
        let allocations: Vec<_> = assigned.into_iter().enumerate().map(|(id, qty)| json!({
            "customerId": dec(id), "assignedQty": dec(qty),
        })).collect();
        let draw = json!({
            "schemaVersion": VERSION, "scenarioSeed": self.genesis["scenarioSeed"],
            "rulesetSha256": self.genesis["rulesetSha256"], "turn": dec(turn),
            "regime": REGIMES[regime], "retailDemandQty": dec(quantity),
            "allocations": allocations, "rawShock": shock, "forecastSignal": forecast,
        });
        let draw = validate_json::retail_anchored("scenario-turn", draw.to_string().as_bytes(), VERSION)?;
        self.next_turn += 1;
        self.regime = Some(regime);
        Ok(draw)
    }
}

fn raw_shock(rng: &mut TurnRng, shock: &Value) -> Result<Value> {
    if rng.uniform(4, 0, 99)? >= num(&shock["occurrencePct"])? {
        return Ok(Value::Null);
    }
    let direction = if rng.uniform(5, 0, 99)? < num(&shock["drainPct"])? { "drain" } else { "inject" };
    let magnitude = rng.uniform(6, num(&shock["minMagnitudePct"])?, num(&shock["maxMagnitudePct"])?)?;
    Ok(json!({"direction": direction, "magnitudePercent": dec(magnitude)}))
}

fn forecast(rng: &mut TurnRng, regime: usize, accuracy: u128) -> Result<&'static str> {
    let roll = rng.uniform(7, 0, 99)?;
    if roll < accuracy {
        return Ok(REGIMES[regime]);
    }
    let wrong = usize::from(roll - accuracy >= (100 - accuracy) / 2);
    Ok(REGIMES.into_iter().enumerate().filter(|(index, _)| *index != regime)
        .nth(wrong).expect("two wrong regimes").1)
}

fn generate_town(config: &Value, rng: &mut TurnRng) -> Result<Value> {
    let areas = config["neighbourhoods"].as_array().expect("approved neighbourhood list");
    let homes = sample_sites(areas, "home", 8, rng)?;
    let sites = sample_sites(areas, "site", 9, rng)?;
    let candidates = config["hubCandidateCells"].as_array().expect("approved hub list");
    let hub = &candidates[rng.index(10, candidates.len())?];
    let neighbourhoods: Vec<_> = areas.iter().map(|area| json!({
        "neighbourhoodId": area["neighbourhoodId"],
        "xMin": area["xMin"], "xMaxExclusive": area["xMaxExclusive"],
        "yMin": area["yMin"], "yMaxExclusive": area["yMaxExclusive"],
    })).collect();
    Ok(json!({
        "width": config["width"], "height": config["height"],
        "neighbourhoods": neighbourhoods, "homes": homes, "retailSites": sites, "onlineHub": hub,
    }))
}

fn sample_sites(areas: &[Value], kind: &str, stream: u8, rng: &mut TurnRng) -> Result<Vec<Value>> {
    let mut selected = Vec::new();
    for area in areas {
        let mut candidates = area[format!("{kind}CandidateCells")].as_array()
            .expect("approved candidate list").clone();
        for _ in 0..num(&area[format!("{kind}Count")])? {
            let index = rng.index(stream, candidates.len())?;
            let mut point = candidates.remove(index);
            if kind == "home" {
                point["neighbourhoodId"] = area["neighbourhoodId"].clone();
            }
            selected.push((num(&point["y"])?, num(&point["x"])?, point));
        }
    }
    selected.sort_unstable_by_key(|(y, x, _)| (*y, *x));
    Ok(selected.into_iter().enumerate().map(|(id, (_, _, mut point))| {
        point[format!("{kind}Id")] = dec(id);
        point
    }).collect())
}

fn generate_customers(rules: &Value, town: &Value, rng: &mut TurnRng) -> Result<Vec<Value>> {
    let retail = &rules["npc"]["retail"];
    let traits = &retail["customers"];
    let count = num(&traits["count"])? as usize;
    let mut homes: [Vec<&Value>; 4] = Default::default();
    for home in town["homes"].as_array().expect("generated homes") {
        homes[num(&home["neighbourhoodId"])? as usize].push(&home["homeId"]);
    }
    let areas = retail["town"]["neighbourhoods"].as_array().expect("approved neighbourhood list");
    let area_weights = areas.iter().map(|area| num(&area["residentWeight"])).collect::<Result<Vec<_>>>()?;
    let channels = ["NEUTRAL", "STORE", "ONLINE"];
    let channel_weights = channels.map(|channel| num(&traits["channelPreferenceWeights"][channel]));
    let [neutral, store, online] = channel_weights;
    let channel_weights = [neutral?, store?, online?];

    let mut customers = Vec::with_capacity(count);
    let mut weights = Vec::with_capacity(count);
    for id in 0..count {
        let area = weighted(rng, 11, &area_weights)?;
        let home = homes[area][rng.index(12, homes[area].len())?];
        weights.push(trait_draw(rng, 13, &traits["budgetWeight"])?);
        customers.push(json!({
            "customerId": dec(id), "homeId": home,
            "baseWtpMgc": dec(trait_draw(rng, 14, &traits["baseWtpMgc"])?),
            "priceSensitivity": dec(trait_draw(rng, 15, &traits["priceSensitivity"])?),
            "convenienceSensitivity": dec(trait_draw(rng, 16, &traits["convenienceSensitivity"])?),
            "channelPreference": channels[weighted(rng, 17, &channel_weights)?],
        }));
    }

    let wallets = apportion(num(&rules["genesis"]["npcTreasuryMgc"])?, &weights)?;
    for (customer, wallet) in customers.iter_mut().zip(wallets) {
        customer["walletMgc"] = dec(wallet);
    }
    Ok(customers)
}

fn trait_draw(rng: &mut TurnRng, stream: u8, range: &Value) -> Result<u128> {
    rng.uniform(stream, num(&range["min"])?, num(&range["max"])?)
}

fn sum_weights(weights: &[u128]) -> Result<u128> {
    weights.iter().try_fold(0_u128, |sum, weight| checked(sum.checked_add(*weight)))
}

fn checked(number: Option<u128>) -> Result<u128> {
    number.ok_or_else(|| RunnerError::new("RULESET_RANGE", "Scenario allocation arithmetic overflows"))
}

fn weighted(rng: &mut TurnRng, stream: u8, weights: &[u128]) -> Result<usize> {
    let max = sum_weights(weights)?.checked_sub(1)
        .ok_or_else(|| RunnerError::new("RULESET_RANGE", "empty weighted distribution"))?;
    let mut ticket = rng.uniform(stream, 0, max)?;
    for (index, weight) in weights.iter().enumerate() {
        if ticket < *weight {
            return Ok(index);
        }
        ticket -= weight;
    }
    unreachable!("bounded ticket lies in the distribution")
}

fn apportion(total: u128, weights: &[u128]) -> Result<Vec<u128>> {
    let sum = sum_weights(weights)?;
    let mut wallets = Vec::with_capacity(weights.len());
    let mut remainders = Vec::with_capacity(weights.len());
    let mut residual = total;
    for (id, weight) in weights.iter().enumerate() {
        let weighted_budget = checked(total.checked_mul(*weight))?;
        let share = weighted_budget / sum;
        wallets.push(share);
        remainders.push((std::cmp::Reverse(weighted_budget % sum), id));
        residual = checked(residual.checked_sub(share))?;
    }
    remainders.sort_unstable();
    for (_, id) in remainders.into_iter().take(residual as usize) {
        wallets[id] = checked(wallets[id].checked_add(1))?;
    }
    Ok(wallets)
}
