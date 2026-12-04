use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};

// Compile the shared Wave 3 source files directly, as the native policy binary does.
#[allow(dead_code)]
#[path = "../../../../crates/native-agent/src/wave3/amm.rs"]
mod amm;
#[allow(dead_code)]
#[path = "../../../../crates/native-agent/src/wave3/rules.rs"]
mod rules;
mod coverage;
mod settlement;
mod targets;
mod sequences;

use amm::{Reject, Reserves};
use rules::{POOL_RULES, PoolRules};
use settlement::{Seat, Settlement, Trace};

const SEED: u64 = 0x55_31_5f_50_32_30_5f_44;
const GENERATOR: &str = "uniswap-v4-oracle/splitmix64-v2";

#[derive(Clone, Copy)]
enum Pool {
    Raw,
    Part,
}

impl Pool {
    const ALL: [Self; 2] = [Self::Raw, Self::Part];

    fn name(self) -> &'static str {
        match self {
            Self::Raw => "RAW",
            Self::Part => "PART",
        }
    }

    fn rules(self) -> &'static PoolRules {
        &POOL_RULES[self as usize]
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Buy,
    Sell,
}

impl Direction {
    const ALL: [Self; 2] = [Self::Buy, Self::Sell];

    fn name(self) -> &'static str {
        match self {
            Self::Buy => "BUY",
            Self::Sell => "SELL",
        }
    }

    fn intent_name(self) -> &'static str {
        match self {
            Self::Buy => "buy",
            Self::Sell => "sell",
        }
    }

    fn input_cap(self, rules: &PoolRules) -> u128 {
        match self {
            Self::Buy => rules.max_buy_input,
            Self::Sell => rules.swap_qty_cap,
        }
    }
}

#[derive(Clone, Copy)]
struct Trade {
    pool: Pool,
    direction: Direction,
    reserves: Reserves,
}

impl Trade {
    fn at(self, reserves: Reserves) -> Self {
        Self { reserves, ..self }
    }

    fn id(self, label: &str) -> String {
        format!("{}-{}-{label}", self.pool.name(), self.direction.name())
    }

    fn exact_in(self, engine: &Settlement, label: &str, amount: u128, min_out: u128) -> Value {
        let id = self.id(label);
        let action = Action { direction: self.direction, amount, min_out };
        let trace = engine.isolated(&id, self, action, engine.default_seat());
        // Cross-check only. The output always retains the engine's observed settlement.
        let quote = self.quote_check(amount, min_out);
        let mismatch = (trace.expect != quote).then(|| format!("{quote:?}"));
        let mut vector = self.vector(&id, "EXACT_IN", 0, action, trace);
        if let Some(quote) = mismatch {
            vector["crossCheckMismatch"] = json!(quote);
        }
        vector
    }

    fn quote_check(self, amount: u128, min_out: u128) -> Expect {
        let limits = self.pool.rules();
        let quote = match self.direction {
            Direction::Buy => amm::buy(limits, self.reserves, amount),
            Direction::Sell => amm::sell(limits, self.reserves, amount),
        };
        match quote {
            Err(reject) => Expect::rejected(reject_code(reject), self.reserves),
            Ok(fill) if fill.amount_out < min_out => Expect::rejected("SLIPPAGE", self.reserves),
            Ok(fill) => Expect::accepted(fill.amount_in, fill.amount_out, fill.next),
        }
    }

    fn vector(self, id: &str, mode: &str, target: u128, action: Action, trace: Trace) -> Value {
        let expect = trace.expect;
        json!({
            "id":id,"seed":wire(u128::from(case_seed(id))),
            "pool":self.pool.name(),"direction":action.direction.name(),"mode":mode,
            "reserveQty":wire(self.reserves.qty),"reserveMgc":wire(self.reserves.cash),
            "request":"swap","amountIn":wire(action.amount),"targetOut":wire(target),
            "minOut":wire(action.min_out),
            "expect":{
                "status": if expect.code.is_none() { "ACCEPTED" } else { "REJECTED" },
                "code":expect.code,"amountIn":wire(expect.amount_in),"amountOut":wire(expect.amount_out),
                "newQty":wire(expect.next.qty),"newMgc":wire(expect.next.cash)
            },
            "feeMgc":wire(trace.fee),"feeOnReject":expect.code.is_some() && trace.fee != 0,
            "seats":[trace.initial_seat.json(), trace.final_seat.json(), trace.record_seat.json()],
            "events":trace.events
        })
    }
}

#[derive(Clone, Copy)]
struct Action {
    direction: Direction,
    amount: u128,
    min_out: u128,
}

impl Action {
    fn intent(self, pool: Pool) -> Value {
        json!({
            "type":"swap","pool":pool.name(),"direction":self.direction.intent_name(),
            "amountIn":wire(self.amount),"minOut":wire(self.min_out)
        })
    }
}

fn reserve_json(reserves: Reserves) -> Value {
    json!({"reserveQty":wire(reserves.qty),"reserveMgc":wire(reserves.cash)})
}

#[derive(Debug, PartialEq, Eq)]
struct Expect {
    code: Option<String>,
    amount_in: u128,
    amount_out: u128,
    next: Reserves,
}

impl Expect {
    fn accepted(amount_in: u128, amount_out: u128, next: Reserves) -> Self {
        Self { code: None, amount_in, amount_out, next }
    }

    fn rejected(code: &str, next: Reserves) -> Self {
        Self { code: Some(code.to_owned()), amount_in: 0, amount_out: 0, next }
    }
}

fn reject_code(reason: Reject) -> &'static str {
    match reason {
        Reject::Params => "PARAMS",
        Reject::QtyCap => "QTY_CAP",
        Reject::InputCap => "INPUT_CAP",
        Reject::ZeroOutput => "ZERO_OUTPUT",
        Reject::OutputQtyCap => "OUTPUT_QTY_CAP",
        Reject::ReserveBound => "RESERVE_BOUND",
        Reject::Overflow => "OVERFLOW",
    }
}

fn wire(number: u128) -> Value {
    json!(number.to_string())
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

fn case_seed(id: &str) -> u64 {
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    SplitMix64(SEED ^ hash).next()
}

fn encode(cases: &[Value], unreachable: &[Value]) -> Vec<u8> {
    let mut doc = json!({
        "seed":wire(u128::from(SEED)), "generator":GENERATOR, "cases":cases
    });
    if !unreachable.is_empty() {
        doc["unreachable"] = json!(unreachable);
    }
    let mut blob = serde_json::to_vec(&doc).unwrap();
    blob.push(b'\n');
    blob
}

fn count<'a>(cases: impl Iterator<Item = &'a Value>) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for case in cases {
        let result = case["expect"]["code"].as_str().unwrap_or("ACCEPTED");
        *counts.entry(result.to_owned()).or_insert(0) += 1;
    }
    counts
}

fn main() -> std::io::Result<()> {
    let engine = Settlement::new();
    let (target_cases, mut unreachable) = targets::generate(&engine);
    println!("target buys {:?}", count(target_cases.iter()));
    println!("target overshoots {}", target_cases.iter()
        .filter(|case| case["expect"]["status"] == "ACCEPTED" && case["overshoot"] != "0").count());
    let (precedence, masked) = targets::precedence(&engine);
    unreachable.extend(masked);
    let sequences = sequences::generate(&engine);
    let (mut primary, arithmetic) = coverage::generate(&engine);
    primary.extend(target_cases);
    primary.extend(precedence);
    let sequence_actions = sequences.iter()
        .flat_map(|case| case["turns"].as_array().unwrap())
        .flat_map(|turn| turn["actions"].as_array().unwrap());
    let isolated = || primary.iter().chain(&arithmetic);
    let mut ids = std::collections::BTreeSet::new();
    let mut seeds = std::collections::BTreeSet::new();
    for case in isolated().chain(unreachable.iter()).chain(sequences.iter()).chain(sequence_actions.clone()) {
        assert!(ids.insert(case["id"].as_str().unwrap()), "duplicate id");
        assert!(seeds.insert(case["seed"].as_str().unwrap()), "duplicate seed");
    }
    let mismatches: Vec<_> = isolated().filter(|row| !row["crossCheckMismatch"].is_null())
        .map(|row| &row["id"]).collect();
    println!("quote mismatches {mismatches:?}");
    println!("isolated {:?}, unreachable {}", count(isolated()), unreachable.len());
    println!("sequence actions {}, {:?}", sequence_actions.clone().count(), count(sequence_actions));

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test/vectors");
    for (filename, cases, unavailable) in [
        ("swap_vectors.json", &primary[..], &unreachable[..]),
        ("arithmetic_vectors.json", &arithmetic[..], &[][..]),
        ("sequence_vectors.json", &sequences[..], &[][..]),
    ] {
        let blob = encode(cases, unavailable);
        fs::write(dir.join(filename), &blob)?;
        println!("{filename} {} bytes", blob.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genesis_sells_settle_at_the_golden_amounts() {
        let engine = Settlement::new();
        for (pool, input, output) in [(Pool::Raw, 80, 782_006), (Pool::Part, 40, 1_118_798)] {
            let trade = Trade { pool, direction: Direction::Sell, reserves: engine.genesis(pool) };
            let action = Action { direction: trade.direction, amount: input, min_out: 0 };
            let result = engine.isolated("golden sell", trade, action, engine.default_seat());
            assert_eq!(result.expect, Expect::accepted(input, output, Reserves {
                qty: trade.reserves.qty + input, cash: trade.reserves.cash - output,
            }));
        }
    }

    #[test]
    fn genesis_inverse_charges_the_golden_amounts() {
        let engine = Settlement::new();
        for (pool, target, debit) in [(Pool::Raw, 80, 818_783), (Pool::Part, 40, 1_187_124),
                                      (Pool::Raw, 1, 10_033)] {
            let reserves = engine.genesis(pool);
            let trade = Trade { pool, direction: Direction::Buy, reserves };
            assert_eq!(amm::buy_input_ceiling(pool.rules(), reserves, target), Ok(debit));
            let action = Action { direction: trade.direction, amount: debit, min_out: target };
            let result = engine.isolated("golden buy", trade, action, engine.default_seat());
            assert_eq!(result.expect, Expect::accepted(debit, target, Reserves {
                qty: reserves.qty - target, cash: reserves.cash + debit,
            }));
        }
    }
}
