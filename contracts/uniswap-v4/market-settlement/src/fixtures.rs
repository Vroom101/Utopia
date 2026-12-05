//! Bounded REAL Engine states for the planning-path parity tests, built the way
//! `contracts/uniswap-v4/oracle/src/settlement.rs` builds them: the P20 Ruleset, the retail genesis
//! state and the dev-seed Scenario context, with the Seat balances and pool reserves under test.
//!
//! This is test support. A `World` only produces and tracks Engine step requests; it never runs a
//! market operation.
use serde_json::{json, Value};

use crate::core::{typehashes, Address, BindingV2, DeploymentIdentity, Pool, Reserves};
use crate::shocks::ShockSchedule;

/// A complete Turn 1 request from the pinned P20 Ruleset and its dev-seed genesis fixture.
pub fn p20_genesis_request() -> Result<Value, serde_json::Error> {
    let rules = serde_json::from_str::<Value>(P20)?;
    let state = serde_json::from_str::<Value>(GENESIS)?;
    let context = serde_json::from_str::<Value>(CONTEXT)?;
    let frames: Vec<_> = (0..state["seats"].as_array().expect("fixture seats").len()).map(|seat| {
        json!({"seatId": seat.to_string(), "message": {
            "schemaVersion": "0.9", "type": "WAIT", "id": "0", "turn": "1"
        }})
    }).collect();
    let lengths: Vec<_> = frames.iter().map(|frame| frame["message"].to_string().len().to_string()).collect();
    Ok(json!({"ruleset": rules, "prevState": state, "scenarioContext": context,
        "lastEventSequence": "1", "agentInputs": frames, "agentInputPayloadBytes": lengths,
        "runtimeFailureObservations": []}))
}

/// The binding fields for a synthetic deployment. Rebuild the identity after changing any field.
pub fn test_binding(seats: usize) -> (BindingV2, Vec<Address>) {
    let w = |byte| [byte; 32];
    let seat_accounts: Vec<_> = (0..seats).map(|i| [0x50 + i as u8; 20]).collect();
    let binding = BindingV2 {
        logical_match_id: w(0x71), attempt: 0, attempt_id: w(0x72), scenario_id: w(0x74),
        ruleset_sha256: w(0x75), chain_id: 31337,
        match_domain: agent_capital_identity::match_domain(&typehashes(), 31337, &w(0x72), &w(0x74), &w(0x75)),
        first_turn: 2, pool_manager: [0x24; 20], hook: [0x11; 20], router: [0x22; 20],
        gc: [0x40; 20], raw: [0x44; 20], part: [0x39; 20], vault: [0x26; 20], controller: [0x27; 20],
        authority: [0x28; 20], swap_operator: [0x33; 20], shock_operator: [0x34; 20],
        shock_schedule_root: agent_capital_identity::keccak256(b"U2 empty shock schedule"), seats_hash: agent_capital_identity::binding::seats_hash(&seat_accounts),
        routes_hash: w(0x79), raw_genesis_qty: 4_000, raw_genesis_mgc: 40_000_000,
        part_genesis_qty: 1_500, part_genesis_mgc: 43_200_000, gc_supply: 229_000_000,
    };
    (binding, seat_accounts)
}

pub fn test_identity(schedule: &ShockSchedule, first_turn: u32, [raw, part]: [Reserves; 2]) -> DeploymentIdentity {
    let (mut binding, seats) = test_binding(6);
    binding.first_turn = first_turn;
    (binding.raw_genesis_qty, binding.raw_genesis_mgc) = (raw.qty, raw.mgc);
    (binding.part_genesis_qty, binding.part_genesis_mgc) = (part.qty, part.mgc);
    let provisional = DeploymentIdentity::new(binding.clone(), seats.clone()).unwrap();
    binding.shock_schedule_root = schedule.commitment(&provisional);
    DeploymentIdentity::new(binding, seats).unwrap()
}

const P20: &str = include_str!("../../../../fixtures/golden/retail/ruleset-0.9.p20.json");
const GENESIS: &str = include_str!("../../../../tests/schema/fixtures/retail/valid/game-state--genesis.json");
const CONTEXT: &str =
    include_str!("../../../../tests/schema/fixtures/retail/valid/retail-scenario-context--dev-seed-1.json");

pub fn wire(value: u128) -> Value {
    Value::String(value.to_string())
}

fn num(value: &Value) -> u128 {
    value.as_str().expect("decimal string").parse().expect("decimal")
}

#[derive(Clone, Copy, Debug)]
pub struct SeatSetup {
    pub cash: u128,
    pub raw: u128,
    pub part: u128,
    pub goods: u128,
}

impl SeatSetup {
    pub fn cash(cash: u128) -> SeatSetup {
        SeatSetup { cash, raw: 0, part: 0, goods: 0 }
    }
}

pub fn swap(pool: &str, direction: &str, amount_in: u128, min_out: u128) -> Value {
    json!({"type":"swap","pool":pool,"direction":direction,"amountIn":wire(amount_in),"minOut":wire(min_out)})
}

pub fn build(role: &str) -> Value {
    json!({"type":"build","role":role})
}

pub fn produce(role: &str, qty: u128) -> Value {
    json!({"type":"produce","role":role,"qty":wire(qty)})
}

pub fn configure_online(ask_mgc: u128, stock_target: u128) -> Value {
    json!({"type":"configure_sales","outlet":{"channel":"ONLINE"},"askMgc":wire(ask_mgc),"stockTargetQty":wire(stock_target)})
}

/// An Engine step request plus the bookkeeping to chain Turns.
#[derive(Clone)]
pub struct World {
    request: Value,
}

impl World {
    pub fn new(seats: &[SeatSetup]) -> World {
        let rules: Value = serde_json::from_str(P20).expect("ruleset");
        let mut state: Value = serde_json::from_str(GENESIS).expect("genesis");
        let mut context: Value = serde_json::from_str(CONTEXT).expect("context");
        state["phase"] = json!("RECORD");
        state["turn"] = wire(1);
        state["regime"] = context["regime"].clone();
        state["retailDemandQty"] = context["retailDemandQty"].clone();
        let none = json!({"filledQty":"0","lowestAcceptedAskMgc":null,"highestAcceptedAskMgc":null});
        state["previousChannelSales"] = json!({"STORE":none,"ONLINE":none});
        for customer in state["customers"].as_array_mut().expect("customers") {
            customer["turnDemand"] = json!({"assignedQty":"0","remainingQty":"0","wtpMgc":customer["baseWtpMgc"]});
            customer["walletMgc"] = wire(0);
        }
        context["turn"] = wire(2);
        context["rawShock"] = Value::Null;
        for (index, seat) in state["seats"].as_array_mut().expect("seats").iter_mut().enumerate() {
            match seats.get(index) {
                Some(setup) => {
                    seat["cashMgc"] = wire(setup.cash);
                    seat["inventory"]["RAW"] = wire(setup.raw);
                    seat["inventory"]["PART"] = wire(setup.part);
                    seat["inventory"]["GOODS"] = wire(setup.goods);
                    seat["warehouseGoodsQty"] = wire(setup.goods);
                }
                None => {
                    seat["status"] = json!("INACTIVE");
                    seat["cashMgc"] = wire(0);
                }
            }
        }
        let mut world = World {
            request: json!({
                "prevState": state, "ruleset": rules, "scenarioContext": context, "lastEventSequence": "1",
                "agentInputs": [], "agentInputPayloadBytes": [], "runtimeFailureObservations": [],
            }),
        };
        world.rebalance();
        world
    }

    /// Put exact reserves in a pool (cash conservation is restored through the `FEE` sink).
    pub fn with_pool(mut self, pool: Pool, reserves: Reserves) -> World {
        self.request["prevState"]["pools"][pool.name()] =
            json!({"reserveQty": wire(reserves.qty), "reserveMgc": wire(reserves.mgc)});
        self.rebalance();
        self
    }

    fn rebalance(&mut self) {
        let state = &mut self.request["prevState"];
        let allocated: u128 = state["seats"].as_array().expect("seats").iter().map(|s| num(&s["cashMgc"]))
            .chain(["RAW", "PART"].map(|p| num(&state["pools"][p]["reserveMgc"])))
            .chain([num(&state["sinks"]["GENESIS_PART"])]).sum();
        let supply = num(&state["expectedSupplyMgc"]);
        assert!(supply >= allocated, "fixture allocates more cash than the supply");
        state["sinks"]["FEE"] = wire(supply - allocated);
    }

    pub fn state(&self) -> &Value {
        &self.request["prevState"]
    }

    pub fn ruleset(&self) -> &Value {
        &self.request["ruleset"]
    }

    /// The last committed Turn number.
    pub fn turn(&self) -> u32 {
        num(&self.state()["turn"]) as u32
    }

    pub fn pools(&self) -> [Reserves; 2] {
        [Pool::Raw, Pool::Part].map(|p| Reserves::from_json(&self.state()["pools"][p.name()]).expect("pool"))
    }

    pub fn cash(&self, seat: usize) -> u128 {
        num(&self.state()["seats"][seat]["cashMgc"])
    }

    pub fn inventory(&self, seat: usize, resource: &str) -> u128 {
        num(&self.state()["seats"][seat]["inventory"][resource])
    }

    pub fn active_seats(&self) -> Vec<usize> {
        self.state()["seats"].as_array().expect("seats").iter().enumerate()
            .filter(|(_, s)| s["status"] == "ACTIVE").map(|(i, _)| i).collect()
    }

    /// Step request for the next Turn. `intents[seat]` lists that Seat's intents in order; every
    /// ACTIVE Seat then sends WAIT. `raw_shock` is the resolved START shock `(direction, magnitude)`.
    pub fn request(&self, intents: &[Vec<Value>], raw_shock: Option<(&str, u128)>) -> Value {
        let numbered: Vec<Vec<(u128, Value)>> = intents.iter()
            .map(|list| list.iter().enumerate().map(|(i, v)| (i as u128 + 1, v.clone())).collect()).collect();
        self.request_with_ids(&numbered, raw_shock)
    }

    /// As `request`, with explicit request ids (a repeated id is an Engine protocol violation).
    pub fn request_with_ids(&self, intents: &[Vec<(u128, Value)>], raw_shock: Option<(&str, u128)>) -> Value {
        let mut input = self.request.clone();
        let turn = u128::from(self.turn()) + 1;
        input["scenarioContext"]["turn"] = wire(turn);
        input["scenarioContext"]["rawShock"] = match raw_shock {
            Some((direction, magnitude)) => json!({"direction": direction, "magnitudePercent": wire(magnitude)}),
            None => Value::Null,
        };
        let mut frames = Vec::new();
        for seat in self.active_seats() {
            for (id, intent) in intents.get(seat).map(Vec::as_slice).unwrap_or(&[]) {
                frames.push(json!({"seatId": wire(seat as u128), "message": {
                    "schemaVersion":"0.9","type":"INTENT","id":wire(*id),"turn":wire(turn),"intent":intent}}));
            }
            frames.push(json!({"seatId": wire(seat as u128), "message": {
                "schemaVersion":"0.9","type":"WAIT","id":"0","turn":wire(turn)}}));
        }
        input["agentInputPayloadBytes"] =
            json!(frames.iter().map(|f| wire(f["message"].to_string().len() as u128)).collect::<Vec<_>>());
        input["agentInputs"] = json!(frames);
        input
    }

    /// Adopt an Engine output as the new committed state.
    pub fn commit(&mut self, output: &Value) {
        self.request["prevState"] = output["state"].clone();
        let events = output["events"].as_array().expect("events");
        self.request["lastEventSequence"] = events.last().expect("events")["sequence"].clone();
    }
}
