//! Deterministic native Agent for the AgentCapital Runtime protocol (Schema Revision 4).
//!
//! The executable (`native-agent`) reads newline-delimited Runtime frames on stdin and writes
//! Agent frames on stdout. It is a pure function of the INIT frame (seat, seed, Turn caps) and
//! the current OBSERVATION: no clock, no randomness, no network, no state kept between Turns.
//!
//! Policy. The Seat's role is `seatId mod 3` (0 Producer, 1 Manufacturer, 2 Trader). Each Turn it
//! builds its facility (a second one when cash allows, before Turn 40), then runs its pipeline
//! only while the AMM spot prices make it profitable after the 3% slippage margin:
//! * Producer: `produce` RAW and `swap` all RAW into the RAW pool (sell).
//! * Manufacturer: `swap` GC into RAW (buy), `produce` PART from 2 RAW, `swap` PART out (sell).
//! * Trader: `offer_goods` unsold GOODS, `swap` GC into PART (buy), `produce` GOODS from 2 PART.
//!   The ask follows the previous Turn's highest accepted NPC ask, else a default, clamped to the
//!   Ruleset range [20, 200] GC, with a small seed-derived discount so Seats differ.
//!
//! All inventory is liquidated from Turn 57, nothing is started that cannot complete by Turn 60,
//! and 1,000 GC is kept back for fees and upkeep. Intents are truncated to the INIT economic
//! intent cap and the observed remaining attempts, followed by exactly one WAIT.
//! Test faults (`AGENTCAPITAL_TEST_FAULT`) are handled by the binary only.

use serde_json::{Value, json};

const GC: u128 = 1_000;
const RESERVE_MGC: u128 = 1_000 * GC;
const FACILITY_COST_MGC: u128 = 500 * GC;
const VERSION: &str = "0.8";

mod retail;
pub use retail::RetailContext;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Producer,
    Manufacturer,
    Trader,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Producer => "Producer",
            Self::Manufacturer => "Manufacturer",
            Self::Trader => "Trader",
        }
    }
    fn fee_mgc(self) -> u128 {
        match self {
            Self::Producer => 8 * GC,
            Self::Manufacturer => 12 * GC,
            Self::Trader => 15 * GC,
        }
    }
    fn duration(self) -> u16 {
        if self == Self::Producer { 1 } else { 2 }
    }
    fn in_flight_per_facility(self) -> u128 {
        if self == Self::Trader { 20 } else { 40 }
    }
}

/// Per-Match data from the INIT frame.
#[derive(Clone, Debug)]
pub struct Context {
    pub seat: u8,
    /// First byte of `agentSeed`, used only for tie-breaking.
    pub seed_byte: u8,
    pub max_intents: usize,
}

impl Context {
    pub fn from_init(init: &Value) -> Option<Self> {
        let seat = init["seatId"].as_str()?.parse().ok()?;
        let seed = init["agentSeed"].as_str()?;
        let seed_byte = u8::from_str_radix(seed.get(..2)?, 16).ok()?;
        let max_intents = init["limits"]["turnCaps"]["economicIntents"].as_str()?.parse().ok()?;
        Some(Self { seat, seed_byte, max_intents })
    }

    fn role(&self) -> Role {
        match self.seat % 3 {
            0 => Role::Producer,
            1 => Role::Manufacturer,
            _ => Role::Trader,
        }
    }
}

fn num(value: &Value) -> u128 {
    value.as_str().and_then(|s| s.parse().ok()).unwrap_or(0)
}

#[derive(Clone, Copy)]
struct Pool {
    qty: u128,
    mgc: u128,
}

impl Pool {
    fn of(observation: &Value, key: &str) -> Self {
        Self { qty: num(&observation["pools"][key]["reserveQty"]), mgc: num(&observation["pools"][key]["reserveMgc"]) }
    }
    fn spot(self) -> u128 {
        if self.qty == 0 { 0 } else { self.mgc / self.qty }
    }
    /// mGC received for selling `units`.
    fn sell_out(self, units: u128) -> u128 {
        (997 * units * self.mgc) / (1000 * self.qty + 997 * units).max(1)
    }
    /// mGC needed to buy `units`, or None when the pool cannot supply them.
    fn buy_in(self, units: u128) -> Option<u128> {
        (units < self.qty).then(|| (1000 * self.mgc * units).div_ceil(997 * (self.qty - units)))
    }
}

fn swap(pool: &str, direction: &str, amount_in: u128, min_out: u128) -> Value {
    json!({"type": "swap", "pool": pool, "direction": direction,
           "amountIn": amount_in.to_string(), "minOut": min_out.to_string()})
}

fn sell(observation: &Value, key: &str, held: u128, cap: u128) -> Option<Value> {
    let units = held.min(cap);
    let out = Pool::of(observation, key).sell_out(units);
    (units > 0 && out >= GC).then(|| swap(key, "sell", units, out * 97 / 100))
}

/// Buy `units` of `key`, paying 2% over the exact-input price. None when over the input cap.
fn buy(observation: &Value, key: &str, units: u128, max_input: u128) -> Option<Value> {
    let input = Pool::of(observation, key).buy_in(units)? * 102 / 100 + 1;
    (units > 0 && input <= max_input).then(|| swap(key, "buy", input, units))
}

/// The Intents for one Turn, in submission order (at most the Turn cap).
pub fn decide(context: &Context, turn: u16, observation: &Value) -> Vec<Value> {
    let role = context.role();
    let cash = num(&observation["cashMgc"]);
    let attempts = num(&observation["remainingAttempts"]) as usize;
    let key = role.name();
    let active = num(&observation["activeFacilities"][key]);
    let total = active + num(&observation["pendingFacilities"][key]);
    let held = |good: &str| num(&observation["inventory"][good]);
    let liquidate = turn >= 57;
    let mut plan: Vec<Value> = Vec::new();

    let raw = Pool::of(observation, "RAW");
    let part = Pool::of(observation, "PART");
    let spendable = cash.saturating_sub(RESERVE_MGC);
    let capacity = num(&observation["remainingCapacity"][key]);
    let in_flight: u128 = observation["jobs"]
        .as_array()
        .map(|jobs| {
            jobs.iter()
                .filter(|job| num(&job["owner"]) == u128::from(context.seat) && job["role"] == key)
                .map(|job| num(&job["quantity"]))
                .sum()
        })
        .unwrap_or(0);
    let room = (active * role.in_flight_per_facility()).saturating_sub(in_flight);
    let can_start = active > 0 && turn + role.duration() <= 60 && !liquidate;
    let start_limit = capacity.min(room);

    // Goods already held are offered to the NPC market by every role.
    let goods = held("GOODS");
    let ask = ask_mgc(context, observation, role, part);
    if goods > 0 {
        plan.push(json!({"type": "offer_goods", "qty": goods.min(30).to_string(), "askMgc": ask.to_string()}));
    }

    match role {
        Role::Producer => {
            plan.extend(sell(observation, "RAW", held("RAW"), 80));
            let unit_cost = role.fee_mgc();
            if can_start && raw.spot() * 95 / 100 > unit_cost + GC / 2 {
                let qty = start_limit.min(spendable / unit_cost);
                if qty > 0 {
                    plan.push(json!({"type": "produce", "role": key, "qty": qty.to_string()}));
                }
            }
        }
        Role::Manufacturer => {
            plan.extend(sell(observation, "PART", held("PART"), 40));
            let input_cost = 2 * raw.spot() * 104 / 100;
            let unit_cost = input_cost + role.fee_mgc();
            if can_start && part.spot() * 95 / 100 > unit_cost + GC / 2 {
                let have = held("RAW");
                let qty = start_limit.min(spendable / unit_cost).min((72 + have) / 2);
                let need = (2 * qty).saturating_sub(have);
                let bought = if need == 0 { None } else { buy(observation, "RAW", need, 1_000 * GC) };
                if qty > 0 && (need == 0 || bought.is_some()) {
                    plan.extend(bought);
                    plan.push(json!({"type": "produce", "role": key, "qty": qty.to_string()}));
                }
            }
        }
        Role::Trader => {
            let input_cost = 2 * part.spot() * 104 / 100;
            let unit_cost = input_cost + role.fee_mgc();
            if can_start && ask * 98 / 100 >= unit_cost + 3 * GC {
                let have = held("PART");
                let qty = start_limit.min(spendable / unit_cost).min((36 + have) / 2);
                let need = (2 * qty).saturating_sub(have);
                let bought = if need == 0 { None } else { buy(observation, "PART", need, 2_000 * GC) };
                if qty > 0 && (need == 0 || bought.is_some()) {
                    plan.extend(bought);
                    plan.push(json!({"type": "produce", "role": key, "qty": qty.to_string()}));
                }
            }
        }
    }

    // Anything left unsold at the end of the Match is worth little; push it through the AMM.
    if liquidate {
        for (good, pool, cap) in [("RAW", "RAW", 80), ("PART", "PART", 40)] {
            let already = plan.iter().any(|i| i["type"] == "swap" && i["pool"] == pool);
            if !already {
                plan.extend(sell(observation, pool, held(good), cap));
            }
        }
    }

    // Facilities come first in the pipeline but last in priority: only add them when slots remain.
    let target = if (4..=30).contains(&turn) && cash >= 3_000 * GC { 2 } else { 1 };
    if total < target && turn <= 40 && cash >= FACILITY_COST_MGC + RESERVE_MGC {
        let build = json!({"type": "build", "role": key});
        if plan.len() < context.max_intents {
            plan.insert(0, build);
        }
    }
    plan.truncate(context.max_intents.min(attempts));
    plan
}

fn ask_mgc(context: &Context, observation: &Value, role: Role, part: Pool) -> u128 {
    let previous = &observation["previousNpcResult"];
    let base = if previous.is_null() {
        110 * GC
    } else if num(&previous["filledQty"]) == 0 {
        90 * GC
    } else {
        num(&previous["highestAskMgc"])
    };
    let discount = u128::from(context.seed_byte % 4) * GC;
    let cost = if role == Role::Trader { 2 * part.spot() * 104 / 100 + role.fee_mgc() } else { 0 };
    let ask = base.saturating_sub(discount).max(cost + 3 * GC);
    (ask / GC * GC).clamp(20 * GC, 200 * GC)
}

/// A decided Turn as wire frames: one INTENT per Intent, then one WAIT. Ids increase strictly
/// across the whole Match (`16 * turn + position`, at most 8 frames per Turn), because the
/// verifier's protocol replay rejects an Agent id that does not exceed the Seat's previous id.
pub fn reply_frames(turn: &str, intents: Vec<Value>) -> Vec<Value> {
    frames_for(VERSION, turn, intents)
}

fn frames_for(version: &str, turn: &str, intents: Vec<Value>) -> Vec<Value> {
    let base = 16 * turn.parse::<u64>().unwrap_or(0);
    let count = intents.len() as u64;
    let mut frames: Vec<Value> = intents
        .into_iter()
        .enumerate()
        .map(|(index, intent)| {
            json!({"schemaVersion": version, "type": "INTENT", "id": (base + index as u64 + 1).to_string(),
                   "turn": turn, "intent": intent})
        })
        .collect();
    frames.push(json!({"schemaVersion": version, "type": "WAIT", "id": (base + count + 1).to_string(), "turn": turn}));
    frames
}
