use crate::amm::Reserves;
use crate::{Action, Direction, Expect, Pool, Trade, reserve_json, wire};
use serde_json::{Value, json};

const P20: &str = include_str!("../../../../fixtures/golden/retail/ruleset-0.9.p20.json");
const GENESIS: &str =
    include_str!("../../../../tests/schema/fixtures/retail/valid/game-state--genesis.json");
const CONTEXT: &str = include_str!(
    "../../../../tests/schema/fixtures/retail/valid/retail-scenario-context--dev-seed-1.json"
);

pub fn number(value: &Value) -> u128 {
    value.as_str().unwrap().parse().unwrap()
}

fn pool_reserves(value: &Value) -> Reserves {
    Reserves {
        qty: number(&value["reserveQty"]),
        cash: number(&value["reserveMgc"]),
    }
}

pub struct Settlement {
    template: Value,
}

impl Settlement {
    pub fn new() -> Self {
        let rules: Value = serde_json::from_str(P20).unwrap();
        let mut state: Value = serde_json::from_str(GENESIS).unwrap();
        let mut context: Value = serde_json::from_str(CONTEXT).unwrap();
        state["phase"] = json!("RECORD");
        state["turn"] = wire(1);
        state["regime"] = context["regime"].clone();
        state["retailDemandQty"] = context["retailDemandQty"].clone();
        let none = json!({
            "filledQty":"0", "lowestAcceptedAskMgc":null, "highestAcceptedAskMgc":null
        });
        state["previousChannelSales"] = json!({"STORE":none,"ONLINE":none});
        for customer in state["customers"].as_array_mut().unwrap() {
            customer["turnDemand"] =
                json!({"assignedQty":"0","remainingQty":"0","wtpMgc":customer["baseWtpMgc"]});
            customer["walletMgc"] = wire(0);
        }

        context["turn"] = wire(2);
        context["rawShock"] = Value::Null;
        let amm = &rules["amm"];
        assert_eq!(number(&amm["feeMultiplier"]), crate::rules::FEE_MULTIPLIER);
        assert_eq!(number(&amm["feeDenominator"]), crate::rules::FEE_DENOMINATOR);
        assert_eq!(number(&rules["actionFeeMgc"]), crate::rules::ACTION_FEE);
        for pool in Pool::ALL {
            let limits = pool.rules();
            let p20 = &amm["pools"][pool.name()];
            for (key, expected) in [
                ("swapQtyCap", limits.swap_qty_cap),
                ("maxBuyInputMgc", limits.max_buy_input),
                ("minReserveQty", limits.min_qty),
                ("maxReserveQty", limits.max_qty),
                ("minReserveMgc", limits.min_cash),
                ("maxReserveMgc", limits.max_cash),
            ] {
                assert_eq!(number(&p20[key]), expected, "{} {key}", pool.name());
            }
            state["pools"][pool.name()]["reserveMgc"] = wire(limits.min_cash);
            state["seats"][0]["inventory"][pool.name()] = wire(limits.swap_qty_cap);
        }
        for seat in &mut state["seats"].as_array_mut().unwrap()[1..] {
            seat["status"] = json!("INACTIVE");
            seat["cashMgc"] = wire(0);
        }

        Self {
            template: json!({
                "prevState":state,"ruleset":rules,"scenarioContext":context,
                "lastEventSequence":"1",
                "agentInputs":[],
                "agentInputPayloadBytes":[],
                "runtimeFailureObservations":[]
            }),
        }
    }

    pub fn genesis(&self, pool: Pool) -> Reserves {
        pool_reserves(&self.template["ruleset"]["genesis"]["pools"][pool.name()])
    }

    pub fn intent_cap(&self) -> usize {
        number(&self.template["ruleset"]["turnCaps"]["economicIntents"]) as usize
    }

    pub fn default_seat(&self) -> Seat {
        Seat::read(&self.template["prevState"])
    }

    pub fn session(&self, pool: Pool, reserves: Reserves, seat: Seat) -> Session {
        let mut input = self.template.clone();
        let state = &mut input["prevState"];
        state["pools"][pool.name()] = reserve_json(reserves);
        state["seats"][0]["cashMgc"] = wire(seat.cash);
        for (key, units) in RESOURCES.into_iter().zip(seat.inventory) {
            state["seats"][0]["inventory"][key] = wire(units);
        }
        let allocated: u128 = state["seats"].as_array().unwrap().iter()
            .map(|seat| number(&seat["cashMgc"]))
            .chain(Pool::ALL.map(|p| number(&state["pools"][p.name()]["reserveMgc"])))
            .chain([number(&state["sinks"]["GENESIS_PART"])])
            .sum();
        state["sinks"]["FEE"] = wire(number(&state["expectedSupplyMgc"]) - allocated);
        Session { input, pool }
    }

    pub fn isolated(&self, id: &str, trade: Trade, action: Action, seat: Seat) -> Trace {
        self.session(trade.pool, trade.reserves, seat).turn(id, &[action]).actions.remove(0)
    }
}

const RESOURCES: [&str; 3] = ["RAW", "PART", "GOODS"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub cash: u128,
    pub inventory: [u128; 3],
}

impl Seat {
    fn read(state: &Value) -> Self {
        let seat = &state["seats"][0];
        Self {
            cash: number(&seat["cashMgc"]),
            inventory: RESOURCES.map(|key| number(&seat["inventory"][key])),
        }
    }

    pub fn json(self) -> Value {
        json!([wire(self.cash), wire(self.inventory[0]), wire(self.inventory[1]), wire(self.inventory[2])])
    }
}

pub struct Trace {
    pub expect: Expect,
    pub initial_seat: Seat,
    pub final_seat: Seat,
    pub record_seat: Seat,
    pub fee: u128,
    pub events: Vec<Value>,
}

pub struct Turn {
    pub number: u128,
    pub actions: Vec<Trace>,
    pub record_seat: Seat,
    pub charges: u128,
}

pub struct Session {
    input: Value,
    pool: Pool,
}

impl Session {
    pub fn reserves(&self) -> Reserves {
        pool_reserves(&self.input["prevState"]["pools"][self.pool.name()])
    }

    pub fn turn(&mut self, id: &str, actions: &[Action]) -> Turn {
        let mut reserves = self.reserves();
        let mut seat = Seat::read(&self.input["prevState"]);
        let turn = number(&self.input["prevState"]["turn"]) + 1;
        let mut frames: Vec<_> = actions.iter().enumerate().map(|(i, action)| json!({
            "seatId":"0", "message":{
                "schemaVersion":"0.9","type":"INTENT","id":wire(i as u128 + 1),
                "turn":wire(turn),"intent":action.intent(self.pool)
            }
        })).collect();
        frames.push(json!({
            "seatId":"0","message":{"schemaVersion":"0.9","type":"WAIT","id":"0","turn":wire(turn)}
        }));
        self.input["scenarioContext"]["turn"] = wire(turn);
        self.input["agentInputPayloadBytes"] = json!(frames.iter().map(|entry| {
            wire(entry["message"].to_string().len() as u128)
        }).collect::<Vec<_>>());
        self.input["agentInputs"] = json!(frames);

        let result = economy_engine::step(&self.input)
            .unwrap_or_else(|err| panic!("{id}, turn {turn}: {err:?}"));
        let rows = result["events"].as_array().unwrap();
        let mut traces = Vec::with_capacity(actions.len());
        let mut action_events = Vec::new();
        let mut fee = 0;
        let mut trade_transfer = None;
        let mut swap = None;
        let mut charges = 0;
        let record_seat = Seat::read(&result["state"]);
        let mut collections = 0;

        for event in rows {
            let kind = event["type"].as_str().unwrap();
            let payload = &event["payload"];
            match kind {
                "INTENT_COLLECTED" => {
                    assert_eq!(payload["seat"], "0", "{id}");
                    assert_eq!(payload["intentIndex"], wire(collections as u128), "{id}");
                    assert_eq!(payload["intent"], actions[collections].intent(self.pool), "{id}");
                    collections += 1;
                }
                "LEDGER_TRANSFER" => match payload["reason"].as_str().unwrap() {
                    "ACTION_FEE" => {
                        assert_eq!(fee, 0, "{id}");
                        assert_eq!(payload["from"], json!({"kind":"AGENT","seat":"0"}), "{id}");
                        fee = number(&payload["amountMgc"]);
                        assert_eq!(fee, crate::rules::ACTION_FEE, "{id}");
                        action_events.push(json!(kind));
                    }
                    "SWAP" => {
                        assert!(trade_transfer.replace(payload).is_none(), "{id}");
                        action_events.push(json!(kind));
                    }
                    "MANDATORY_CHARGES" if payload["from"] == json!({"kind":"AGENT","seat":"0"}) => {
                        charges += number(&payload["amountMgc"]);
                    }
                    _ => {}
                },
                "SWAP_EXECUTED" => {
                    assert!(swap.replace(payload).is_none(), "{id}");
                    action_events.push(swap_event(payload));
                }
                "ACTION_ACCEPTED" | "ACTION_REJECTED" => {
                    let index = traces.len();
                    let action = actions[index];
                    assert_eq!(payload["seat"], "0", "{id}");
                    assert_eq!(payload["intentIndex"], wire(index as u128), "{id}");
                    let initial_seat = seat;
                    seat.cash -= fee;
                    let before = reserves;
                    let expect = if kind == "ACTION_ACCEPTED" {
                        let fill = swap.take().expect("accepted swap payload");
                        let transfer = trade_transfer.take().expect("accepted swap cash transfer");
                        assert_eq!(fill["seat"], "0", "{id}");
                        assert_eq!(fill["intentIndex"], wire(index as u128), "{id}");
                        assert_eq!(fill["pool"], self.pool.name(), "{id}");
                        assert_eq!(fill["direction"], action.direction.intent_name(), "{id}");
                        assert_eq!(pool_reserves(&fill["previousReserves"]), before, "{id}");
                        let input = number(&fill["amountIn"]);
                        let output = number(&fill["amountOut"]);
                        assert_eq!(input, action.amount, "{id}");
                        let inventory = &mut seat.inventory[self.pool as usize];
                        let cash = number(&transfer["amountMgc"]);
                        let account = json!({"kind":"AGENT","seat":"0"});
                        let market = json!({"kind":"POOL","pool":self.pool.name()});
                        match action.direction {
                            Direction::Buy => {
                                assert_eq!(transfer["from"], account, "{id}");
                                assert_eq!(transfer["to"], market, "{id}");
                                assert_eq!(cash, input, "{id}");
                                seat.cash -= cash;
                                *inventory += output;
                            }
                            Direction::Sell => {
                                assert_eq!(transfer["from"], market, "{id}");
                                assert_eq!(transfer["to"], account, "{id}");
                                assert_eq!(cash, output, "{id}");
                                seat.cash += cash;
                                *inventory -= input;
                            }
                        }
                        reserves = pool_reserves(&fill["newReserves"]);
                        assert!(reserves.qty * reserves.cash >= before.qty * before.cash, "{id}");
                        Expect::accepted(input, output, reserves)
                    } else {
                        assert!(swap.is_none() && trade_transfer.is_none(), "{id}");
                        let code = payload["code"].as_str().unwrap();
                        assert_eq!(fee == 0, code == "NO_FEE_CASH", "{id}");
                        Expect::rejected(code, reserves)
                    };
                    let mut events = vec![json!("INTENT_COLLECTED")];
                    events.append(&mut action_events);
                    events.push(json!(kind));
                    traces.push(Trace {
                        expect, initial_seat, final_seat: seat, record_seat, fee, events,
                    });
                    fee = 0;
                }
                _ => {}
            }
        }
        assert_eq!(collections, actions.len(), "{id}");
        assert_eq!(traces.len(), actions.len(), "{id}");
        assert_eq!(reserves, pool_reserves(&result["state"]["pools"][self.pool.name()]), "{id}");
        let record = &result["state"]["seats"][0];
        if record["status"] == "BANKRUPT" {
            assert_eq!(record_seat, Seat { cash: 0, inventory: [0; 3] }, "{id}");
        } else {
            seat.cash -= charges;
            assert_eq!(seat, record_seat, "{id}");
        }
        self.input["prevState"] = result["state"].clone();
        self.input["lastEventSequence"] = rows.last().unwrap()["sequence"].clone();
        Turn { number: turn, actions: traces, record_seat, charges }
    }
}

fn swap_event(payload: &Value) -> Value {
    let before = &payload["previousReserves"];
    let after = &payload["newReserves"];
    json!([
        "SWAP_EXECUTED", payload["seat"], payload["intentIndex"], payload["pool"],
        payload["direction"], payload["amountIn"], payload["amountOut"],
        before["reserveQty"], before["reserveMgc"], after["reserveQty"], after["reserveMgc"],
    ])
}
