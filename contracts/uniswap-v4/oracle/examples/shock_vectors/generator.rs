use economy_engine::{EngineError, step};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const P20: &str = include_str!("../../../../../fixtures/golden/retail/ruleset-0.9.p20.json");
const GENESIS: &str = include_str!(
    "../../../../../tests/schema/fixtures/retail/valid/game-state--genesis.json"
);
const CONTEXT: &str = include_str!(
    "../../../../../tests/schema/fixtures/retail/valid/retail-scenario-context--dev-seed-1.json"
);
const SEED: u64 = 0x55_31_5f_50_32_30_5f_44;
const BOUNDARY_QTY: [u128; 12] = [
    1000, 1998, 1999, 2000, 2001, 2007, 2500, 4000, 15000, 15993, 15999, 16000,
];

#[derive(Clone, Copy)]
enum Direction {
    Drain,
    Inject,
}

impl Direction {
    const ALL: [Self; 2] = [Self::Drain, Self::Inject];

    fn wire(self) -> &'static str {
        match self {
            Self::Drain => "drain",
            Self::Inject => "inject",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Drain => "DRAIN",
            Self::Inject => "INJECT",
        }
    }
}

#[derive(Clone, Copy)]
struct Shock {
    direction: Direction,
    magnitude: u128,
}

impl Shock {
    fn context(self) -> Value {
        json!({"direction": self.direction.wire(), "magnitudePercent": decimal(self.magnitude)})
    }
}

struct Engine {
    rules: Value,
    context: Value,
    record: Value,
    sequence: Value,
}

impl Engine {
    fn new() -> Self {
        let mut engine = Self {
            rules: serde_json::from_str(P20).unwrap(),
            context: serde_json::from_str(CONTEXT).unwrap(),
            record: serde_json::from_str(GENESIS).unwrap(),
            sequence: decimal(0),
        };
        let result = engine.play(&engine.record, &engine.sequence, None, &[])
            .expect("bootstrap a production RECORD with WAIT from all Seats");
        engine.sequence = last_sequence(&result);
        engine.record = result["state"].clone();
        for seat in &mut engine.record["seats"].as_array_mut().unwrap()[2..] {
            seat["status"] = json!("INACTIVE");
        }
        engine
    }

    fn play(&self, state: &Value, last: &Value, shock: Option<Shock>, orders: &[Value])
        -> Result<Value, EngineError>
    {
        let turn = decimal(number(&state["turn"]) + 1);
        let count = number(&self.rules["turnCaps"]["economicIntents"]) as usize;
        assert!(count > 0 && orders.len() <= count * 2);
        let mut frames: Vec<Value> = orders.iter().enumerate().map(|(index, order)| json!({
            "seatId": decimal((index / count) as u128),
            "message": {
                "schemaVersion": "0.9", "type": "INTENT", "id": decimal((index % count + 1) as u128),
                "turn": turn, "intent": order
            }
        })).collect();
        for (seat, state) in state["seats"].as_array().unwrap().iter().enumerate() {
            if state["status"] == "ACTIVE" {
                frames.push(json!({
                    "seatId": decimal(seat as u128),
                    "message": {"schemaVersion":"0.9", "type":"WAIT", "id":"0", "turn":turn}
                }));
            }
        }
        let sizes: Vec<_> = frames.iter()
            .map(|frame| decimal(frame["message"].to_string().len() as u128)).collect();
        let mut context = self.context.clone();
        context["turn"] = turn;
        context["rawShock"] = shock.map_or(Value::Null, Shock::context);
        step(&json!({
            "prevState":state, "ruleset":self.rules, "scenarioContext":context,
            "lastEventSequence":last, "agentInputs":frames, "agentInputPayloadBytes":sizes,
            "runtimeFailureObservations":[]
        }))
    }

    fn state(&self, raw: u128) -> Value {
        let mut state = self.record.clone();
        state["pools"]["RAW"]["reserveQty"] = decimal(raw);
        state
    }

    fn magnitude(&self, rng: &mut SplitMix64) -> u128 {
        let rule = &self.rules["shock"];
        rng.between(number(&rule["minMagnitudePct"]), number(&rule["maxMagnitudePct"]))
    }
}

fn decimal(number: u128) -> Value {
    json!(number.to_string())
}

fn number(value: &Value) -> u128 {
    value.as_str().unwrap().parse().unwrap()
}

fn last_sequence(result: &Value) -> Value {
    result["events"].as_array().unwrap().last().unwrap()["sequence"].clone()
}

fn cash_supply(state: &Value) -> u128 {
    state["seats"].as_array().unwrap().iter().map(|seat| number(&seat["cashMgc"]))
        .chain(state["customers"].as_array().unwrap().iter().map(|row| number(&row["walletMgc"])))
        .chain(state["sinks"].as_object().unwrap().values().map(number))
        .chain(state["pools"].as_object().unwrap().values().map(|row| number(&row["reserveMgc"])))
        .sum()
}

fn seat_balances(state: &Value) -> Vec<Value> {
    state["seats"].as_array().unwrap().iter().enumerate().map(|(index, seat)| json!({
        "seat": decimal(index as u128), "cashMgc": seat["cashMgc"],
        "inventory": seat["inventory"],
    })).collect()
}

fn identity(payload: &Value) -> (u128, u128) {
    (number(&payload["seat"]), number(&payload["intentIndex"]))
}

// Copy the production event payloads and fold settled swaps in actual resolution order.
fn trace(id: &str, shock: Shock, before: &Value, result: &Value, order_count: usize) -> Value {
    let rows = result["events"].as_array().unwrap();
    let mut shocks = rows.iter().enumerate().filter(|(_, row)| row["type"] == "SHOCK_APPLIED");
    let (position, event) = shocks.next().expect("resolved shock must be emitted");
    let payload = &event["payload"];
    assert!(shocks.next().is_none(), "{id}: duplicate shock");
    assert_eq!(payload["direction"], shock.direction.name(), "{id}");
    let observation = rows.iter().position(|row| row["type"] == "OBSERVATION_ISSUED").unwrap();
    assert!(position < observation, "{id}");
    assert!(rows[..observation].iter().all(|row| {
        !matches!(row["type"].as_str().unwrap(), "LEDGER_TRANSFER" | "SWAP_EXECUTED" |
            "INTENT_COLLECTED" | "RESOURCE_DESTROYED" | "JOB_COMPLETED")
    }), "{id}: economic event before first observation");
    let initial_pools = &before["pools"];
    assert_eq!(payload["previousReserveQty"], initial_pools["RAW"]["reserveQty"], "{id}");
    let mut after_shock = initial_pools.clone();
    after_shock["RAW"]["reserveQty"] = payload["newReserveQty"].clone();
    let mut pools = after_shock.clone();
    let mut requests = BTreeMap::new();
    let mut fills = BTreeMap::new();
    let mut swaps = Vec::new();
    let (mut fee, mut swap_transfer) = (0, false);
    for row in &rows[observation..] {
        let data = &row["payload"];
        match row["type"].as_str().unwrap() {
            "INTENT_COLLECTED" => assert!(requests.insert(identity(data), &data["intent"]).is_none()),
            "LEDGER_TRANSFER" => match data["reason"].as_str().unwrap() {
                "ACTION_FEE" => {
                    assert_eq!(fee, 0, "{id}");
                    fee = number(&data["amountMgc"]);
                }
                "SWAP" => {
                    assert!(!swap_transfer, "{id}");
                    swap_transfer = true;
                }
                _ => {}
            },
            "SWAP_EXECUTED" => {
                let pool = data["pool"].as_str().unwrap();
                assert_eq!(pools[pool], data["previousReserves"], "{id}");
                assert!(fills.insert(identity(data), data).is_none(), "{id}");
            }
            kind @ ("ACTION_ACCEPTED" | "ACTION_REJECTED") => {
                let key = identity(data);
                let request = requests.remove(&key).expect("collected swap");
                let prior = pools.clone();
                let fill = fills.remove(&key);
                let accepted = kind == "ACTION_ACCEPTED";
                assert_eq!(accepted, fill.is_some(), "{id}");
                assert_eq!(accepted, swap_transfer, "{id}");
                if let Some(fill) = fill {
                    let pool = fill["pool"].as_str().unwrap();
                    assert_eq!(request["pool"], pool, "{id}");
                    assert_eq!(request["direction"], fill["direction"], "{id}");
                    assert_eq!(request["amountIn"], fill["amountIn"], "{id}");
                    pools[pool] = fill["newReserves"].clone();
                }
                swaps.push(json!({
                    "seat":data["seat"], "intentIndex":data["intentIndex"], "request":request,
                    "status":if accepted {"ACCEPTED"} else {"REJECTED"}, "code":data["code"],
                    "amountIn":fill.map_or_else(|| decimal(0), |row| row["amountIn"].clone()),
                    "amountOut":fill.map_or_else(|| decimal(0), |row| row["amountOut"].clone()),
                    "feeMgc":decimal(fee), "initialReserves":prior, "finalReserves":pools
                }));
                (fee, swap_transfer) = (0, false);
            }
            _ => {}
        }
    }
    assert_eq!(swaps.len(), order_count, "{id}");
    assert!(requests.is_empty() && fills.is_empty() && fee == 0 && !swap_transfer, "{id}");
    let after = &result["state"];
    assert_eq!(pools, after["pools"], "{id}: pool replay");
    let initial_seats = seat_balances(before);
    let final_seats = seat_balances(after);
    if order_count == 0 {
        assert_eq!(initial_seats, final_seats, "{id}: shock-only Seat balances");
        assert_eq!(initial_pools["RAW"]["reserveMgc"], pools["RAW"]["reserveMgc"], "{id}");
        assert_eq!(initial_pools["PART"], pools["PART"], "{id}");
        assert!(rows.iter().all(|event| event["type"] != "LEDGER_TRANSFER"), "{id}");
    }
    let initial_cash = cash_supply(before);
    let final_cash = cash_supply(after);
    assert_eq!(decimal(initial_cash), before["expectedSupplyMgc"], "{id}");
    assert_eq!(decimal(final_cash), after["expectedSupplyMgc"], "{id}");
    assert_eq!(initial_cash, final_cash, "{id}");
    let events: Vec<_> = rows.iter().map(|row| match row["type"].as_str().unwrap() {
        "SHOCK_APPLIED" | "SWAP_EXECUTED" | "LEDGER_TRANSFER" | "ACTION_ACCEPTED" | "ACTION_REJECTED" =>
            json!({"type":row["type"], "payload":row["payload"]}),
        _ => json!({"type":row["type"]}),
    }).collect();
    json!({
        "id":id, "seed":decimal(u128::from(case_seed(id))), "turn":after["turn"],
        "direction":payload["direction"], "magnitudePercent":decimal(shock.magnitude),
        "initialReserves":initial_pools, "requestedQty":payload["requestedQty"],
        "realizedQty":payload["realizedQty"], "previousReserveQty":payload["previousReserveQty"],
        "newReserveQty":payload["newReserveQty"], "postShockReserves":after_shock,
        "finalReserves":pools, "initialSeatBalances":initial_seats,
        "postShockSeatBalances":initial_seats, "finalSeatBalances":final_seats,
        "initialCashSupplyMgc":decimal(initial_cash), "finalCashSupplyMgc":decimal(final_cash),
        "events":events, "swaps":swaps
    })
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bits ^ (bits >> 31)
    }

    fn between(&mut self, low: u128, high: u128) -> u128 {
        low + u128::from(self.next()) % (high - low + 1)
    }
}

// Same ID-based derivation as the swap vector generator in src/main.rs.
fn case_seed(id: &str) -> u64 {
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    SplitMix64(SEED ^ hash).next()
}

fn isolated(engine: &Engine, id: &str, qty: u128, shock: Shock) -> Value {
    let before = engine.state(qty);
    let output = engine.play(&before, &engine.sequence, Some(shock), &[])
        .unwrap_or_else(|error| panic!("{id}: {error:?}"));
    trace(id, shock, &before, &output, 0)
}

fn sequence(engine: &Engine, index: usize) -> Value {
    let id = format!("shock-sequence-{index:03}");
    let seed = case_seed(&id);
    let mut rng = SplitMix64(seed);
    let mut state = engine.state(rng.between(1000, 16000));
    state["pools"]["PART"]["reserveQty"] = decimal(rng.between(400, 5900));
    for seat in &mut state["seats"].as_array_mut().unwrap()[..2] {
        seat["inventory"]["RAW"] = decimal(12);
        seat["inventory"]["PART"] = decimal(12);
    }
    let mut last = engine.sequence.clone();
    let mut turns = Vec::new();
    for offset in 0..2 {
        let turn_id = format!("{id}-turn-{}", offset + 1);
        let mut rng = SplitMix64(case_seed(&turn_id));
        let direction = Direction::ALL[(index + offset) % 2];
        let shock = Shock { direction, magnitude: engine.magnitude(&mut rng) };
        let orders: Vec<Value> = (0..(index + offset) % 4 + 1).map(|order| {
            let pool = ["RAW", "PART"][(index + offset + order) % 2];
            let (direction, amount) = if rng.between(0, 1) == 0 {
                ("buy", rng.between(100_000, 250_000))
            } else {
                ("sell", rng.between(1, 4))
            };
            json!({
                "type":"swap", "pool":pool, "direction":direction,
                "amountIn":decimal(if order == 3 && index % 3 == 0 {0} else {amount}),
                "minOut":"0"
            })
        }).collect();
        let output = engine.play(&state, &last, Some(shock), &orders)
            .unwrap_or_else(|error| panic!("{turn_id}: {error:?}"));
        turns.push(trace(&turn_id, shock, &state, &output, orders.len()));
        last = last_sequence(&output);
        state = output["state"].clone();
    }
    json!({"id":id, "seed":decimal(u128::from(seed)), "turns":turns})
}

fn unreachable(engine: &Engine) -> Vec<Value> {
    let state = engine.state(4000);
    Direction::ALL.into_iter().flat_map(|direction| [4, 11].map(|magnitude| {
        let shock = Shock { direction, magnitude };
        let id = format!("shock-{}-magnitude-{magnitude}", direction.wire());
        let error = engine.play(&state, &engine.sequence, Some(shock), &[]).unwrap_err();
        assert_eq!(error.code, "RULESET_RANGE", "{id}");
        json!({
            "id":id, "seed":decimal(u128::from(case_seed(&id))), "status":"UNREACHABLE",
            "direction":direction.name(), "magnitudePercent":decimal(magnitude),
            "initialReserves":state["pools"], "initialSeatBalances":seat_balances(&state),
            "error":{"code":error.code, "reason":error.reason}
        })
    })).collect()
}

fn coverage(engine: &Engine, cases: &[Value], sequences: &[Value], unreachable: usize) -> Value {
    let mut positive = 0;
    let mut zero = 0;
    let mut drains = 0;
    let mut injects = 0;
    let mut accepted = 0;
    let mut rejected = 0;
    let mut rounding = 0;
    let floor = number(&engine.rules["shock"]["minDrainReserveQty"]);
    let ceiling = number(&engine.rules["amm"]["pools"]["RAW"]["maxReserveQty"]);
    let turns = sequences.iter().flat_map(|row| row["turns"].as_array().unwrap());
    for case in cases.iter().chain(turns) {
        let id = &case["id"];
        let previous = number(&case["previousReserveQty"]);
        let product = previous * number(&case["magnitudePercent"]);
        let requested = number(&case["requestedQty"]);
        let realized = number(&case["realizedQty"]);
        let new = number(&case["newReserveQty"]);
        // The published quantities come from SHOCK_APPLIED. These checks compare them with B01.
        assert_eq!(requested, product / 100, "{id}: integer request");
        rounding += u128::from(product % 100 != 0);
        if case["direction"] == "DRAIN" {
            drains += 1;
            assert_eq!(realized, requested.min(previous.saturating_sub(floor)), "{id}");
            assert_eq!(new, previous - realized, "{id}");
        } else {
            injects += 1;
            assert_eq!(realized, requested.min(ceiling.saturating_sub(previous)), "{id}");
            assert_eq!(new, previous + realized, "{id}");
        }
        if realized > 0 {
            positive += 1;
        } else {
            zero += 1;
        }
        for outcome in case["swaps"].as_array().unwrap() {
            if outcome["status"] == "ACCEPTED" {
                accepted += 1;
            } else {
                rejected += 1;
            }
        }
    }
    json!({
        "isolated":decimal(cases.len() as u128), "sequences":decimal(sequences.len() as u128),
        "drain":decimal(drains), "inject":decimal(injects),
        "realizedPositive":decimal(positive), "realizedZero":decimal(zero),
        "roundedRequests":decimal(rounding), "unreachable":decimal(unreachable as u128),
        "swapsAccepted":decimal(accepted), "swapsRejected":decimal(rejected)
    })
}

pub fn generate() -> Value {
    let engine = Engine::new();
    let mut cases = Vec::new();
    for direction in Direction::ALL {
        for magnitude in 5..=10 {
            for qty in BOUNDARY_QTY {
                let id = format!("shock-{}-{magnitude}-{qty}", direction.wire());
                cases.push(isolated(&engine, &id, qty, Shock { direction, magnitude }));
            }
        }
    }
    for index in 0..100 {
        let id = format!("shock-random-{index:03}");
        let mut rng = SplitMix64(case_seed(&id));
        let direction = Direction::ALL[rng.between(0, 1) as usize];
        let qty = rng.between(1000, 16000);
        let magnitude = engine.magnitude(&mut rng);
        cases.push(isolated(&engine, &id, qty, Shock { direction, magnitude }));
    }
    let sequences: Vec<_> = (0..100).map(|index| sequence(&engine, index)).collect();
    let unreachable = unreachable(&engine);
    json!({
        "seed":decimal(u128::from(SEED)), "generator":"uniswap-v4-raw-shock/splitmix64-v1",
        "coverage":coverage(&engine, &cases, &sequences, unreachable.len()),
        "cases":cases, "sequences":sequences, "unreachable":unreachable
    })
}
