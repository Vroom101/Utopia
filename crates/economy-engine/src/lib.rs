pub mod instrumentation;
mod actions;
mod charges;
mod collection;
mod market;
mod production;
mod retail;
mod shock;

use std::collections::BTreeSet;

use canonical_codec::sha256_json;
use serde_json::{Value, json};

const ROLES: [&str; 3] = ["Producer", "Manufacturer", "Trader"];
const RESOURCES: [&str; 3] = ["RAW", "PART", "GOODS"];
const MAX_BALANCE: u128 = i64::MAX as u128;
const MAX_INVENTORY: u128 = 1_000_000;

#[derive(Debug)]
pub struct EngineError {
    pub code: &'static str,
    pub reason: String,
}

impl EngineError {
    pub fn invalid(reason: impl Into<String>) -> Self {
        Self { code: "SCHEMA", reason: reason.into() }
    }

    fn overflow() -> Self {
        Self { code: "ARITHMETIC_OVERFLOW", reason: "engine arithmetic exceeds its bounds".into() }
    }
}

impl From<canonical_codec::CodecError> for EngineError {
    fn from(error: canonical_codec::CodecError) -> Self {
        Self { code: error.code, reason: error.reason }
    }
}

type Result<T> = std::result::Result<T, EngineError>;

fn number(value: &Value) -> Result<u128> {
    let digits = string(value)?;
    canonical_codec::parse_unsigned(digits).map_err(|error| {
        if error.code == "INTEGER_RANGE" && !digits.starts_with('-') {
            EngineError::overflow()
        } else {
            EngineError::invalid("expected a canonical unsigned decimal string")
        }
    })
}

fn string(value: &Value) -> Result<&str> {
    value.as_str().ok_or_else(|| EngineError::invalid("expected a string"))
}

fn wire(value: impl ToString) -> Value {
    Value::String(value.to_string())
}

fn add(left: u128, right: u128) -> Result<u128> {
    left.checked_add(right).ok_or_else(EngineError::overflow)
}

fn sub(left: u128, right: u128) -> Result<u128> {
    left.checked_sub(right).ok_or_else(EngineError::overflow)
}

fn mul(left: u128, right: u128) -> Result<u128> {
    left.checked_mul(right).ok_or_else(EngineError::overflow)
}

fn increment(value: &mut Value, amount: u128) -> Result<()> {
    *value = wire(add(number(value)?, amount)?);
    Ok(())
}

fn digest(domain: &str, schema: &str, value: &Value) -> Result<String> {
    Ok(hex::encode(sha256_json(domain, schema, value.to_string().as_bytes())?))
}

fn zero_roles() -> Value {
    json!({"Producer": "0", "Manufacturer": "0", "Trader": "0"})
}

#[derive(Clone, Copy)]
enum Account<'a> {
    Seat(usize),
    Pool(&'a str),
    Npc,
    Customer(usize),
    Sink(&'static str),
}

impl Account<'_> {
    fn balance(self, state: &mut Value) -> &mut Value {
        match self {
            Self::Seat(seat) => &mut state["seats"][seat]["cashMgc"],
            Self::Pool(pool) => &mut state["pools"][pool]["reserveMgc"],
            Self::Npc => &mut state["npcTreasuryMgc"],
            Self::Customer(customer) => &mut state["customers"][customer]["walletMgc"],
            Self::Sink(sink) => &mut state["sinks"][sink],
        }
    }

    fn reference(self) -> Value {
        match self {
            Self::Seat(seat) => json!({"kind": "AGENT", "seat": wire(seat)}),
            Self::Pool(pool) => json!({"kind": "POOL", "pool": pool}),
            Self::Npc => json!({"kind": "NPC"}),
            Self::Customer(customer) => json!({"kind": "NPC_WALLET", "customerId": wire(customer)}),
            Self::Sink(sink) => json!({"kind": sink}),
        }
    }
}

struct Engine<'a> {
    state: Value,
    retail: bool,
    rules: &'a Value,
    context: &'a Value,
    turn: u16,
    sequence: u64,
    events: Vec<Value>,
    accounting: Vec<Value>,
    pending: Vec<Vec<Value>>,
    seen_requests: Vec<BTreeSet<(String, String)>>,
    offers: Vec<market::Offer>,
    seats: usize,
    budget: u128,
    priority: usize,
}

impl Engine<'_> {
    fn emit(&mut self, kind: &str, payload: Value) -> Result<()> {
        self.sequence = self.sequence.checked_add(1).ok_or_else(EngineError::overflow)?;
        self.events.push(json!({
            "schemaVersion": self.state["schemaVersion"], "turn": wire(self.turn), "sequence": wire(self.sequence),
            "type": kind, "payload": payload,
        }));
        Ok(())
    }

    fn transfer(&mut self, from: Account, to: Account, amount: u128, reason: &str) -> Result<()> {
        if amount == 0 {
            return Ok(());
        }
        let source = sub(number(from.balance(&mut self.state))?, amount)?;
        let target = add(number(to.balance(&mut self.state))?, amount)?;
        if target > MAX_BALANCE {
            return Err(EngineError::overflow());
        }
        *from.balance(&mut self.state) = wire(source);
        *to.balance(&mut self.state) = wire(target);
        self.emit("LEDGER_TRANSFER", json!({
            "from": from.reference(), "to": to.reference(), "amountMgc": wire(amount), "reason": reason,
        }))
    }

    fn start(&mut self, previous: &Value) -> Result<()> {
        self.state["phase"] = json!("START");
        self.state["shockNotices"] = json!([]);
        for seat in 0..self.seats {
            self.state["seats"][seat]["turnCounters"] = json!({
                "capacityUsed": zero_roles(), "economicIntents": "0", "infoRequests": "0",
                "agentMessages": "0", "agentBytes": "0",
            });
            self.state["seats"][seat]["waitReceived"] = json!(false);
            for role in ROLES {
                let row = &mut self.state["seats"][seat];
                let pending = number(&row["pendingFacilities"][role])?;
                increment(&mut row["activeFacilities"][role], pending)?;
                row["pendingFacilities"][role] = wire(0);
                for _ in 0..pending {
                    self.emit("FACILITY_ACTIVATED", json!({"seat": wire(seat), "role": role}))?;
                }
            }
        }
        if self.retail {
            self.activate_retail_stores()?;
        }
        self.complete_jobs()?;
        if self.retail {
            let shock = &self.context["rawShock"];
            if !shock.is_null() {
                self.apply_resolved_shock(string(&shock["direction"])?, number(&shock["magnitudePercent"])?)?;
            }
            self.start_retail_demand()?;
        } else {
            self.apply_shock()?;
            self.state["regime"] = self.context["regime"].clone();
            self.state["demand"] = json!({"qty": self.context["demandQty"], "capMgc": self.context["demandCapMgc"]});
            self.emit("REGIME_UPDATED", json!({"regime": self.state["regime"]}))?;
            self.emit("DEMAND_DRAWN", self.state["demand"].clone())?;
        }

        self.state["phase"] = json!("SNAPSHOT");
        let statuses: Vec<_> = (0..self.seats).map(|seat| self.state["seats"][seat]["status"].clone()).collect();
        for seat in 0..self.seats {
            let row = &self.state["seats"][seat];
            if row["status"] != "ACTIVE" {
                continue;
            }
            let mut capacity = zero_roles();
            for role in ROLES {
                capacity[role] = wire(mul(number(&row["activeFacilities"][role])?,
                    number(&self.rules["production"][role]["capacityPerTurn"])?)?);
            }
            let mut observation = json!({
                "cashMgc": row["cashMgc"], "inventory": row["inventory"],
                "activeFacilities": row["activeFacilities"], "pendingFacilities": row["pendingFacilities"],
                "remainingCapacity": capacity, "remainingAttempts": wire(sub(self.budget, number(&row["attemptsUsed"])?)?),
                "turnCaps": self.rules["turnCaps"], "pools": self.state["pools"], "jobs": row["jobs"],
                "seatStatuses": statuses, "shockNotices": self.state["shockNotices"],
            });
            let hash = if self.retail {
                retail::project(&mut observation, previous, &self.state, self.rules, seat, self.turn)?;
                retail::digest("OBSERVATION", "observation", &observation)?
            } else {
                observation["previousNpcResult"] = self.state["previousNpcResult"].clone();
                digest("OBSERVATION", "observation", &observation)?
            };
            self.emit("OBSERVATION_ISSUED", json!({"seat": wire(seat), "observationSha256": hash}))?;
        }
        Ok(())
    }

    fn verify_supply(&self) -> Result<()> {
        let mut balances = self.state["seats"].as_array().unwrap().iter().map(|seat| &seat["cashMgc"])
            .chain(self.state["pools"].as_object().unwrap().values().map(|pool| &pool["reserveMgc"]))
            .chain(self.state["sinks"].as_object().unwrap().values());
        let npc = if self.retail {
            retail::wallet_total(&self.state)?
        } else {
            number(&self.state["npcTreasuryMgc"])?
        };
        let supply = add(balances.try_fold(0, |sum, balance| add(sum, number(balance)?))?, npc)?;
        if supply != number(&self.state["expectedSupplyMgc"])? {
            return Err(EngineError::invalid("cash balances differ from expectedSupplyMgc"));
        }
        Ok(())
    }
}

/// Advance an immutable step request through a single Turn.
pub fn step(input: &Value) -> Result<Value> {
    let retail = ["ruleset", "prevState", "scenarioContext"]
        .iter()
        .any(|key| input[key]["schemaVersion"] == "0.9");
    let rules = &input["ruleset"];
    let context = &input["scenarioContext"];
    let mut state = if retail {
        retail::validate_input(input)?
    } else {
        let state = canonical_codec::validate_json("game-state", input["prevState"].to_string().as_bytes())?;
        canonical_codec::validate_json("ruleset", rules.to_string().as_bytes())?;
        state
    };
    if context["tierId"] != state["tierId"] || context["priorityBaseSeat"] != state["priorityBaseSeat"] {
        return Err(EngineError::invalid("Scenario Tier and priority must match the prior state"));
    }
    let turn = u16::try_from(add(number(&state["turn"])?, 1)?).map_err(|_| EngineError::overflow())?;
    if !matches!(state["phase"].as_str(), Some("GENESIS" | "RECORD")) || u128::from(turn) > number(&rules["match"]["turns"])? {
        return Err(EngineError::invalid("prior state must precede an unplayed Turn"));
    }
    if (!retail && state["reservations"] != json!([])) ||
        state["seats"].as_array().unwrap().iter().any(|seat| seat["pendingIntents"] != json!([]))
    {
        return Err(EngineError::invalid("prior state contains unresolved actions"));
    }
    let seats = state["seats"].as_array().unwrap().len();
    let tier = match string(&state["tierId"])? {
        "0" => "Constrained", "1" => "Standard", "2" => "Expanded",
        _ => return Err(EngineError::invalid("invalid Tier")),
    };
    let budget = number(&rules["attemptBudgets"][tier])?;
    let priority = (number(&state["priorityBaseSeat"])? as usize + usize::from(turn) - 1) % seats;
    let sequence = u64::try_from(number(&input["lastEventSequence"])?).map_err(|_| EngineError::overflow())?;
    let accounting = state["seats"].as_array().unwrap().iter().enumerate().map(|(seat, row)| json!({
        "seatId": wire(seat), "usedBefore": row["attemptsUsed"], "usedAfter": row["attemptsUsed"], "collectionRejections": [],
    })).collect();
    state["turn"] = wire(turn);

    let mut engine = Engine {
        state, retail, rules, context, turn, sequence, events: Vec::new(), accounting,
        pending: vec![Vec::new(); seats], seen_requests: vec![Default::default(); seats], offers: Vec::new(), seats, budget, priority,
    };
    engine.verify_supply()?;
    engine.start(&input["prevState"])?;
    engine.collect(input)?;
    engine.resolve()?;
    if retail {
        engine.clear_retail()?;
    } else {
        engine.clear_goods()?;
    }
    engine.charge()?;
    engine.verify_supply()?;
    if retail {
        retail::validate_stock(&engine.state, rules)?;
    }
    let final_marks = if u128::from(turn) == number(&rules["match"]["turns"])? {
        Some(engine.finish_match()?)
    } else {
        None
    };
    engine.state["phase"] = json!("RECORD");
    let state_digest = if retail {
        retail::digest("STATE", "game-state", &engine.state)?
    } else {
        digest("STATE", "game-state", &engine.state)?
    };
    engine.emit("TURN_STATE_DIGEST", json!({"stateSha256": state_digest}))?;
    if let Some(marks) = final_marks {
        engine.emit("MATCH_END", json!({"finalMarks": marks}))?;
    }
    Ok(json!({"state": engine.state, "events": engine.events,
        "toolAccounting": engine.accounting, "stateDigest": state_digest}))
}
