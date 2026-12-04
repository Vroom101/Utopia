use crate::{
    Action, Direction, Pool, Seat, Settlement, SplitMix64, Trade, amm, case_seed, coverage,
    reject_code, rules, wire,
};
use amm::Reserves;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
enum Quote {
    Ceiling,
    Padded(u128),
}

impl Quote {
    fn label(self) -> &'static str {
        match self {
            Self::Ceiling => "ceiling",
            Self::Padded(0) => "padded-0",
            Self::Padded(200) => "padded-200",
            Self::Padded(_) => unreachable!(),
        }
    }
}

pub fn generate(engine: &Settlement) -> (Vec<Value>, Vec<Value>) {
    let mut cases = Vec::new();
    let mut unreachable = Vec::new();
    for pool in Pool::ALL {
        let rules = pool.rules();
        let genesis = engine.genesis(pool);
        let base = Trade { pool, direction: Direction::Buy, reserves: genesis };
        let mut targets = vec![
            ("genesis-one".to_owned(), genesis, 1),
            ("genesis-cap".to_owned(), genesis, rules.swap_qty_cap),
            ("genesis-cap-minus-one".to_owned(), genesis, rules.swap_qty_cap - 1),
            ("zero-target".to_owned(), genesis, 0),
            ("reserve-target".to_owned(), genesis, genesis.qty),
            ("above-reserve-target".to_owned(), genesis, genesis.qty + 1),
            ("cap-plus-one".to_owned(), genesis, rules.swap_qty_cap + 1),
            ("input-cap".to_owned(), Reserves { cash: rules.max_cash, ..genesis }, rules.swap_qty_cap),
            ("cash-bound".to_owned(), Reserves { cash: rules.max_cash, ..genesis }, 1),
            ("qty-bound".to_owned(), Reserves { qty: rules.min_qty, ..genesis }, 1),
            ("qty-floor-exact".to_owned(), Reserves { qty: rules.min_qty + 1, ..genesis }, 1),
            ("ceiling-overshoot-reserve-bound".to_owned(), Reserves { qty: rules.min_qty + 2, cash: rules.min_qty / 3 }, 1),
        ];
        for index in 0..34 {
            let label = format!("random-{index:02}");
            let mut rng = SplitMix64(case_seed(&base.id(&format!("target-{label}"))));
            let reserves = coverage::sample_reserves(base, &mut rng);
            targets.push((label, reserves, rng.between(1, rules.swap_qty_cap)));
        }
        for (label, reserves, target) in targets {
            for quote in [Quote::Ceiling, Quote::Padded(0), Quote::Padded(200)] {
                match target_buy(engine, base.at(reserves), &label, target, quote) {
                    Ok(vector) => cases.push(vector),
                    Err(probe) => unreachable.push(probe),
                }
            }
        }
    }
    (cases, unreachable)
}

fn target_buy(engine: &Settlement, trade: Trade, label: &str, target: u128, quote: Quote)
    -> Result<Value, Value>
{
    let id = trade.id(&format!("target-{label}-{}", quote.label()));
    let limits = trade.pool.rules();
    let reserves = trade.reserves;
    let ceiling = amm::buy_input_ceiling(limits, reserves, target);
    let required_input = ceiling.ok().map(wire);
    let input = match quote {
        Quote::Ceiling => ceiling,
        Quote::Padded(tolerance) => amm::buy_exact_units(limits, reserves, target, tolerance)
            .map(|fill| fill.amount_in),
    };
    let amount = input.map_err(|reason| json!({
        "id":id,"seed":wire(u128::from(case_seed(&id))),
        "status":"UNREACHABLE","pool":trade.pool.name(),"direction":"BUY","mode":"EXACT_OUT",
        "quote":quote.label(),"requestedOut":wire(target),"requiredInput":required_input,
        "reserveQty":wire(reserves.qty),"reserveMgc":wire(reserves.cash),
        "code":reject_code(reason),"reason":"Native quote returned an error before a swap could be submitted"
    }))?;

    // Candidate output is a quote diagnostic only. The engine can reject before computing it.
    let candidate = amm::out_for(reserves.cash, reserves.qty, amount).unwrap();
    let action = Action { direction: Direction::Buy, amount, min_out: target };
    let trace = engine.isolated(&id, trade, action, engine.default_seat());
    let actual_input = trace.expect.amount_in;
    let actual_out = trace.expect.amount_out;
    let overshoot = trace.expect.code.is_none().then(|| actual_out - target);
    if label == "ceiling-overshoot-reserve-bound" {
        assert!(candidate > target);
        assert_eq!(trace.expect.code.as_deref(), Some("RESERVE_BOUND"), "{id}");
    }
    let mut case = trade.vector(&id, "EXACT_OUT", target, action, trace);
    for (key, value) in [
        ("quote", json!(quote.label())),
        ("toleranceBps", match quote { Quote::Ceiling => Value::Null, Quote::Padded(bps) => wire(bps) }),
        ("requestedOut", wire(target)),
        ("requiredInput", json!(required_input)),
        ("actualInput", wire(actual_input)),
        ("actualOut", wire(actual_out)),
        ("candidateOut", wire(candidate)),
        ("overshoot", json!(overshoot.map(wire))),
    ] {
        case[key] = value;
    }
    Ok(case)
}

pub fn precedence(engine: &Settlement) -> (Vec<Value>, Vec<Value>) {
    let mut cases = Vec::new();
    let mut unavailable = Vec::new();
    for pool in Pool::ALL {
        let limits = pool.rules();
        let genesis = engine.genesis(pool);
        let buy = Trade { pool, direction: Direction::Buy, reserves: genesis };
        let sell = Trade { direction: Direction::Sell, ..buy };
        let seat = engine.default_seat();
        let cash = |cash| Seat { cash, ..seat };
        let mut inventory = seat;
        inventory.inventory[pool as usize] = 0;
        for (trade, probe, amount, minimum, funding, winner, masked) in [
            (buy, "insufficient-cash", 10_000, 0, cash(9_999), "INSUFFICIENT_BALANCE", &[][..]),
            (buy, "insufficient-cash-after-fee", 10_000, 0, cash(10_999), "INSUFFICIENT_BALANCE", &[][..]),
            (sell, "insufficient-inventory", 1, 0, inventory, "INSUFFICIENT_BALANCE", &[][..]),
            (buy, "fee-before-params", 0, 0, cash(rules::ACTION_FEE - 1), "NO_FEE_CASH", &["PARAMS"][..]),
            (sell, "fee-before-qty-cap", limits.swap_qty_cap + 1, 0, cash(0), "NO_FEE_CASH", &["QTY_CAP"][..]),
            (sell, "qty-cap-before-inventory", limits.swap_qty_cap + 1, 0, inventory, "QTY_CAP", &["INSUFFICIENT_BALANCE"][..]),
            (buy.at(Reserves { qty: limits.min_qty, cash: limits.max_cash }), "input-cap-before-reserves-and-min",
                limits.max_buy_input + 1, u128::MAX, seat, "INPUT_CAP", &["RESERVE_BOUND", "SLIPPAGE"][..]),
            (buy.at(Reserves { qty: limits.min_qty, cash: limits.min_cash }), "output-cap-before-reserves-and-min",
                limits.max_buy_input, u128::MAX, seat, "OUTPUT_QTY_CAP", &["RESERVE_BOUND", "SLIPPAGE"][..]),
            (buy.at(Reserves { cash: limits.max_cash, ..genesis }), "zero-output-before-reserves-and-min",
                1, 1, seat, "ZERO_OUTPUT", &["RESERVE_BOUND", "SLIPPAGE"][..]),
            (buy.at(Reserves { cash: limits.max_cash, ..genesis }), "reserves-before-min",
                200_000, u128::MAX, seat, "RESERVE_BOUND", &["SLIPPAGE"][..]),
            (buy, "min-after-valid-fill", 200_000, u128::MAX, seat, "SLIPPAGE", &[][..]),
        ] {
            let id = trade.id(probe);
            let action = Action { direction: trade.direction, amount, min_out: minimum };
            let trace = engine.isolated(&id, trade, action, funding);
            assert_eq!(trace.expect.code.as_deref(), Some(winner), "{id}");
            let mut vector = trade.vector(&id, "EXACT_IN", 0, action, trace);
            if !masked.is_empty() {
                vector["maskedCodes"] = json!(masked);
            }
            cases.push(vector);
            for code in masked {
                let probe_id = format!("{id}-masked-{code}");
                unavailable.push(json!({
                    "id":probe_id,"seed":wire(u128::from(case_seed(&probe_id))),
                    "status":"UNREACHABLE","pool":pool.name(),"direction":trade.direction.name(),
                    "mode":"EXACT_IN","code":code,"case":id,"observedCode":winner,
                    "reason":format!("{winner} returned before {code} could be reached")
                }));
            }
        }
    }
    (cases, unavailable)
}
