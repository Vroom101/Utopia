mod collection;
mod settlement;
mod retail;
#[cfg(test)]
#[path = "../../../tests/verifier/retail_replay.rs"]
mod retail_tests;
#[cfg(test)]
#[path = "../../../tests/verifier/retail_tamper.rs"]
mod retail_tamper_tests;

use std::array;

use alloy_primitives::U256;
use crate::{*, schedule::{Score, tier_name}, trace::Trace};

const SEATS: usize = 6;
const ROLES: [&str; 3] = ["Producer", "Manufacturer", "Trader"];
const RESOURCES: [&str; 3] = ["RAW", "PART", "GOODS"];
const REGIMES: [&str; 3] = ["LOW", "NORMAL", "HIGH"];
const MAX_INVENTORY: u128 = 1_000_000;

#[derive(Default)]
struct Seat {
    cash: u128,
    inventory: [u128; 3],
    facilities: [u128; 3],
    pending: [u128; 3],
    jobs: Vec<Job>,
    status: Status,
    attempts: u128,
    violations: u8,
    match_bytes: usize,
    seen_requests: std::collections::HashSet<(String, String)>,
    counters: Counters,
    intents: Vec<Value>,
    waited: bool,
    outlets: std::collections::BTreeMap<retail::OutletKey, retail::Outlet>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Status {
    #[default]
    Active,
    Inactive,
    Bankrupt,
}

impl Status {
    fn name(self) -> &'static str {
        match self { Self::Active => "ACTIVE", Self::Inactive => "INACTIVE", Self::Bankrupt => "BANKRUPT" }
    }
}

#[derive(Default)]
struct Counters {
    capacity: [u128; 3],
    economic: usize,
    info: usize,
    messages: usize,
    bytes: usize,
}

#[derive(Clone)]
struct Job {
    id: u64,
    role: usize,
    qty: u128,
    inputs: [u128; 2],
    fee: u128,
    start: u16,
    finish: u16,
}

impl Job {
    fn wire(&self, seat: usize) -> Value {
        json!({"id": decimal(self.id), "owner": decimal(seat), "role": ROLES[self.role],
            "quantity": decimal(self.qty), "inputsConsumed": {"RAW": decimal(self.inputs[0]), "PART": decimal(self.inputs[1])},
            "gcSpentMgc": decimal(self.fee), "startTurn": decimal(self.start), "completionTurn": decimal(self.finish)})
    }
}

#[derive(Clone, Copy)]
struct Pool {
    qty: u128,
    cash: u128,
}

impl Pool {
    fn wire(self) -> Value {
        json!({"reserveQty": decimal(self.qty), "reserveMgc": decimal(self.cash)})
    }
}

#[derive(Clone, Copy)]
struct Offer {
    seat: usize,
    intent: usize,
    qty: u128,
    ask: u128,
}

struct Match<'a> {
    rules: &'a Value,
    trace: Trace,
    seed: codec::B256,
    turn: u16,
    turns: u16,
    tier: usize,
    budget: u128,
    base: usize,
    starting_cash: u128,
    supply: u128,
    seats: [Seat; SEATS],
    pools: [Pool; 2],
    treasury: u128,
    sinks: [u128; 4],
    regime: Option<usize>,
    demand: u128,
    cap: u128,
    notice: Vec<Value>,
    previous_sale: Value,
    offers: Vec<Offer>,
    next_job: u64,
    retail: Option<retail::Retail>,
}

pub(crate) fn run(rules: &Value, manifest: &Value, trace: Trace, inputs: &Value, observations: &Value,
    frames: &Value) -> Result<[Score; SEATS]> {
    let mut replay = Match::new(rules, manifest, trace)?;
    let mut protocol = collection::Protocol::new(inputs, observations, frames, replay.retail.is_some())?;
    let initial = replay.state_digest()?;
    if replay.retail.is_none() {
        check(initial == manifest["genesisStateSha256"], "WRONG_GENESIS")?;
    }
    replay.trace.coverage(replay.turns)?;
    replay.turn = 1;
    if replay.retail.is_some() {
        replay.retail_genesis(&initial, manifest)?;
    } else {
        replay.emit("MATCH_START", json!({"genesisStateSha256": initial}), "EVENT_ORDER")?;
    }
    for turn in 1..=replay.turns {
        replay.turn = turn;
        replay.trace.begin_turn();
        replay.start()?;
        replay.observe(&mut protocol)?;
        replay.collect(&mut protocol)?;
        replay.resolve()?;
        replay.clear()?;
        replay.charge()?;
        replay.retail_record()?;
        if turn == replay.turns {
            replay.destroy_unfinished()?;
        }
        let state = replay.state_digest()?;
        replay.emit("TURN_STATE_DIGEST", json!({"stateSha256": state}), "WRONG_STATE_DIGEST")?;
    }
    protocol.finish()?;
    replay.finish()
}

pub(crate) fn verify_void_genesis(rules: &Value, projection: &Value, trace: Trace) -> Result<()> {
    let replay = Match::new(rules, projection, trace)?;
    check(replay.state_digest()? == projection["genesisStateSha256"], "WRONG_GENESIS")
}

impl<'a> Match<'a> {
    fn new(rules: &'a Value, manifest: &Value, trace: Trace) -> Result<Self> {
        let tier = number(&manifest["tierId"])?;
        let starting_cash = n(&rules["match"]["startingCashMgc"])?;
        let pool = |name: &str| -> Result<Pool> {
            let rule = &rules["genesis"]["pools"][name];
            Ok(Pool { qty: n(&rule["reserveQty"])?, cash: n(&rule["reserveMgc"])? })
        };
        let pools = [pool("RAW")?, pool("PART")?];
        let treasury = n(&rules["genesis"]["npcTreasuryMgc"])?;
        let seed = parsed(&manifest["scenarioSeed"])?;
        let base = number(&manifest["priorityBaseSeat"])?;
        let retail = if rules["schemaVersion"] == "0.9" {
            Some(retail::Retail::new(rules, manifest, seed, base)?)
        } else { None };
        let mut supply = add(add(mul(SEATS as u128, starting_cash)?, treasury)?, add(pools[0].cash, pools[1].cash)?)?;
        if let Some(retail) = &retail {
            supply = add(supply, retail.genesis_sink)?;
        }
        Ok(Self {
            rules, trace, seed,
            turn: 0, turns: number(&rules["match"]["turns"])?, tier, budget: n(&rules["attemptBudgets"][tier_name(tier)?])?,
            base, starting_cash, supply,
            seats: array::from_fn(|_| Seat { cash: starting_cash, ..Seat::default() }), pools, treasury,
            sinks: [0; 4], regime: None, demand: 0, cap: 0, notice: Vec::new(), previous_sale: Value::Null,
            offers: Vec::new(), next_job: 1, retail,
        })
    }

    fn state_digest(&self) -> Result<String> {
        let seats = self.seats.iter().enumerate().map(|(index, seat)| -> Result<Value> {
            let mut value = json!({"status": seat.status.name(), "cashMgc": decimal(seat.cash), "inventory": map(RESOURCES, seat.inventory),
                "activeFacilities": map(ROLES, seat.facilities), "pendingFacilities": map(ROLES, seat.pending),
                "jobs": seat.jobs.iter().map(|job| job.wire(index)).collect::<Vec<_>>(), "attemptsUsed": decimal(seat.attempts),
                "protocolViolations": decimal(seat.violations), "matchAgentBytes": decimal(seat.match_bytes),
                "pendingIntents": seat.intents, "waitReceived": seat.waited, "turnCounters": {
                    "capacityUsed": map(ROLES, seat.counters.capacity), "economicIntents": decimal(seat.counters.economic),
                    "infoRequests": decimal(seat.counters.info), "agentMessages": decimal(seat.counters.messages),
                    "agentBytes": decimal(seat.counters.bytes)
                }});
            if self.retail.is_some() {
                value["warehouseGoodsQty"] = decimal(seat.warehouse()?);
                value["outlets"] = seat.retail_outlet_rows();
            }
            Ok(value)
        }).collect::<Result<Vec<_>>>()?;
        let mut state = json!({"schemaVersion": "0.8", "turn": decimal(self.turn), "tierId": decimal(self.tier),
            "priorityBaseSeat": decimal(self.base), "expectedSupplyMgc": decimal(self.supply), "pools": self.pool_view(),
            "npcTreasuryMgc": decimal(self.treasury), "phase": if self.turn == 0 { "GENESIS" } else { "RECORD" },
            "seats": seats, "sinks": map(settlement::SINKS, self.sinks),
            "regime": self.regime.map(|index| REGIMES[index]), "demand": self.regime.map(|_| json!({
                "qty": decimal(self.demand), "capMgc": decimal(self.cap)})), "reservations": [],
            "shockNotices": self.notice, "previousNpcResult": self.previous_sale, "nextJobId": decimal(self.next_job)});
        let hash = if let Some(retail) = &self.retail {
            retail.state(&mut state, self.seed);
            retail_digest(&state, "STATE", "game-state")?
        } else {
            digest(&state, "STATE", "game-state")?
        };
        Ok(hex::encode(hash))
    }

    fn pool_view(&self) -> Value {
        json!({"RAW": self.pools[0].wire(), "PART": self.pools[1].wire()})
    }

    fn emit(&mut self, kind: &str, payload: Value, diagnostic: &'static str) -> Result<()> {
        self.trace.expect(self.turn, kind, payload, diagnostic)
    }

    fn start(&mut self) -> Result<()> {
        for seat in 0..SEATS {
            for (role, name) in ROLES.into_iter().enumerate() {
                let count = std::mem::take(&mut self.seats[seat].pending[role]);
                self.seats[seat].facilities[role] += count;
                for _ in 0..count {
                    self.emit("FACILITY_ACTIVATED", json!({"seat": decimal(seat), "role": name}), "WRONG_PRODUCTION_TRANSITION")?;
                }
            }
        }
        if self.retail.is_some() {
            self.retail_activate()?;
        }
        for seat in 0..SEATS {
            let mut completed = Vec::new();
            self.seats[seat].jobs.retain(|job| {
                if job.finish == self.turn {
                    completed.push(job.clone());
                    false
                } else { true }
            });
            for job in completed {
                self.seats[seat].inventory[job.role] = add(self.seats[seat].inventory[job.role], job.qty)?;
                check(self.seats[seat].inventory[job.role] <= MAX_INVENTORY, "INVENTORY_LIMIT")?;
                self.emit("JOB_COMPLETED", json!({"job": job.wire(seat)}), "WRONG_PRODUCTION_TRANSITION")?;
            }
        }
        if self.retail.is_some() {
            self.retail_start()?;
        } else {
            self.shock()?;
            self.draw_demand()?;
        }
        for seat in &mut self.seats {
            seat.counters = Counters::default();
            seat.waited = false;
            seat.seen_requests.clear();
        }
        Ok(())
    }

    fn uniform(&self, stream: u8, min: u128, max: u128) -> Result<u128> {
        let width = add(max.checked_sub(min).ok_or("RULESET_RANGE")?, 1)?;
        let width = U256::from(width);
        // 2^256 is unrepresentable. The last accepted word is MAX minus the rejection-tail length.
        let tail = ((U256::MAX % width) + U256::from(1)) % width;
        for index in 0..=u32::MAX {
            let word = U256::from_be_bytes::<32>(codec::derive_rng_draw(self.seed, stream, self.turn, index).into());
            if word <= U256::MAX - tail {
                return add(min, (word % width).to::<u128>());
            }
        }
        Err("RNG_DRAW_EXHAUSTED")
    }

    fn shock(&mut self) -> Result<()> {
        self.notice.clear();
        let rule = &self.rules["shock"];
        if self.uniform(4, 0, 99)? >= n(&rule["occurrencePct"])? {
            return Ok(());
        }
        let injection = self.uniform(5, 0, 1)? == 1;
        let magnitude = self.uniform(6, n(&rule["minMagnitudePct"])?, n(&rule["maxMagnitudePct"])?)?;
        let old = self.pools[0].qty;
        let requested = mul(old, magnitude)? / 100;
        let (direction, new, realized) = if injection {
            let max = n(&self.rules["amm"]["pools"]["RAW"]["maxReserveQty"])?;
            let realized = requested.min(max.saturating_sub(old));
            ("INJECT", add(old, realized)?, realized)
        } else {
            let floor = n(&rule["minDrainReserveQty"])?;
            let realized = requested.min(old.saturating_sub(floor));
            ("DRAIN", old - realized, realized)
        };
        self.pools[0].qty = new;
        self.notice.push(json!({"direction": direction.to_ascii_lowercase(), "realizedQty": decimal(realized)}));
        self.emit("SHOCK_APPLIED", json!({"direction": direction, "requestedQty": decimal(requested),
            "realizedQty": decimal(realized), "previousReserveQty": decimal(old), "newReserveQty": decimal(new)}),
            if injection { "WRONG_SHOCK_OUTCOME" } else { "WRONG_SHOCK_DRAIN_FLOOR" })
    }

    fn draw_demand(&mut self) -> Result<()> {
        let npc = &self.rules["npc"];
        let (stream, weights) = match self.regime {
            None => (0, &npc["initialRegimeWeights"]),
            Some(index) => (1, &npc["transitionWeights"][REGIMES[index]]),
        };
        let roll = self.uniform(stream, 0, 99)?;
        let low = n(&weights["LOW"])?;
        let normal = n(&weights["NORMAL"])?;
        let index = usize::from(roll >= low) + usize::from(roll >= add(low, normal)?);
        let regime = REGIMES[index];
        let range = &npc["demand"][regime];
        self.demand = self.uniform(2, n(&range["minQty"])?, n(&range["maxQty"])?)?;
        self.cap = mul(self.uniform(3, n(&range["minCapMgc"])? / 1000, n(&range["maxCapMgc"])? / 1000)?, 1000)?;
        self.regime = Some(index);
        self.emit("REGIME_UPDATED", json!({"regime": regime}), "WRONG_DEMAND_REGIME")?;
        self.emit("DEMAND_DRAWN", json!({"qty": decimal(self.demand), "capMgc": decimal(self.cap)}), "EVENT_ORDER")
    }

    fn observe(&mut self, protocol: &mut collection::Protocol<'_>) -> Result<()> {
        let statuses = self.seats.each_ref().map(|seat| seat.status.name());
        for seat in 0..SEATS {
            let state = &self.seats[seat];
            if state.status != Status::Active {
                continue;
            }
            let mut capacity = [0; 3];
            for (role, name) in ROLES.into_iter().enumerate() {
                capacity[role] = mul(state.facilities[role], n(&self.rules["production"][name]["capacityPerTurn"])?)?;
            }
            let mut observation = json!({"cashMgc": decimal(state.cash), "inventory": map(RESOURCES, state.inventory),
                "jobs": state.jobs.iter().map(|job| job.wire(seat)).collect::<Vec<_>>(),
                "activeFacilities": map(ROLES, state.facilities), "pendingFacilities": map(ROLES, state.pending),
                "remainingCapacity": map(ROLES, capacity), "remainingAttempts": decimal(self.budget - state.attempts),
                "turnCaps": self.rules["turnCaps"], "pools": self.pool_view(), "seatStatuses": statuses,
                "shockNotices": self.notice, "previousNpcResult": self.previous_sale});
            let (hash, diagnostic) = if let Some(retail) = &self.retail {
                retail.observation(&mut observation, seat, state, self.turn)?;
                (retail_digest(&observation, "OBSERVATION", "observation")?, "OBSERVATION_MISMATCH")
            } else {
                (digest(&observation, "OBSERVATION", "observation")?, "WRONG_OBSERVATION")
            };
            protocol.observation(self.turn, seat, &observation)?;
            self.emit("OBSERVATION_ISSUED", json!({"seat": decimal(seat), "observationSha256": hex::encode(hash)}), diagnostic)?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<[Score; SEATS]> {
        let mut scores = [Score::default(); SEATS];
        let mut marks = Vec::new();
        for (index, score) in scores.iter_mut().enumerate() {
            let seat = &self.seats[index];
            let salvage = weighted(seat.inventory, RESOURCES, &self.rules["salvageMgc"])?;
            let total = add(seat.cash, salvage)?;
            let profit = i128::try_from(total).map_err(|_| "ARITHMETIC")?
                - i128::try_from(self.starting_cash).map_err(|_| "ARITHMETIC")?;
            *score = Score { profit, attempts: seat.attempts };
            marks.push(json!({"seat": decimal(index), "cashMgc": decimal(seat.cash), "salvageMgc": decimal(salvage),
                "finalMarkMgc": decimal(total), "profitMgc": decimal(profit)}));
        }
        self.emit("MATCH_END", json!({"finalMarks": marks}),
            if self.retail.is_some() { "FINAL_MARK_MISMATCH" } else { "WRONG_PROFIT" })?;
        let mut balances = map(settlement::SINKS, self.sinks);
        balances["agents"] = json!(self.seats.each_ref().map(|seat| decimal(seat.cash)));
        if let Some(retail) = &self.retail {
            retail.terminal_balances(&mut balances);
        } else {
            balances["npcTreasuryMgc"] = decimal(self.treasury);
        }
        balances["rawPoolMgc"] = decimal(self.pools[0].cash);
        balances["partPoolMgc"] = decimal(self.pools[1].cash);
        self.trace.finish(balances)?;
        Ok(scores)
    }
}

fn add(a: u128, b: u128) -> Result<u128> {
    a.checked_add(b).ok_or("ARITHMETIC")
}

fn mul(a: u128, b: u128) -> Result<u128> {
    a.checked_mul(b).ok_or("ARITHMETIC")
}

fn map<const N: usize>(keys: [&str; N], values: [u128; N]) -> Value {
    Value::Object(keys.into_iter().zip(values).map(|(key, value)| (key.to_owned(), decimal(value))).collect())
}

fn weighted<const N: usize>(values: [u128; N], keys: [&str; N], weights: &Value) -> Result<u128> {
    keys.into_iter().zip(values).try_fold(0, |sum, (key, value)| add(sum, mul(value, n(&weights[key])?)?))
}
