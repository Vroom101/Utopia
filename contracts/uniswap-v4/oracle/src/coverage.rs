use crate::{Direction, Pool, Settlement, SplitMix64, Trade, amm, case_seed, rules};
use amm::Reserves;
use serde_json::Value;

const ARITHMETIC_PER_LANE: usize = 2_500;
const ACCEPTED_PER_LANE: usize = 250;
const WORKERS_PER_LANE: usize = 3;

pub fn generate(engine: &Settlement) -> (Vec<Value>, Vec<Value>) {
    std::thread::scope(|scope| {
        let lanes: Vec<_> = Pool::ALL.into_iter().flat_map(|pool| {
            Direction::ALL.map(move |direction| Trade {
                pool, direction, reserves: engine.genesis(pool),
            })
        }).collect();
        let handles: Vec<_> = lanes.into_iter().flat_map(|trade| {
            (0..WORKERS_PER_LANE).map(move |worker| scope.spawn(move || generate_lane(engine, trade, worker)))
        }).collect();
        let mut primary = Vec::new();
        let mut arithmetic = Vec::new();
        for handle in handles {
            let (mut first, mut second) = handle.join().unwrap();
            primary.append(&mut first);
            arithmetic.append(&mut second);
        }
        (primary, arithmetic)
    })
}

fn generate_lane(engine: &Settlement, trade: Trade, worker: usize) -> (Vec<Value>, Vec<Value>) {
    let mut primary = if worker == 0 { boundaries(engine, trade) } else { Vec::new() };
    let mut arithmetic = Vec::new();
    for index in (worker..ARITHMETIC_PER_LANE).step_by(WORKERS_PER_LANE) {
        let label = format!("arith-{index:04}");
        let mut rng = SplitMix64(case_seed(&trade.id(&label)));
        let (candidate, amount, min_out) = sample(trade, &mut rng);
        arithmetic.push(candidate.exact_in(engine, &label, amount, min_out));
    }
    for index in (worker..ACCEPTED_PER_LANE).step_by(WORKERS_PER_LANE) {
        let label = format!("settled-{index:04}");
        let mut rng = SplitMix64(case_seed(&trade.id(&label)));
        // Cross-check only: use the quote to select a candidate. Its reported
        // outcome still comes from the production engine and must be accepted.
        let (candidate, amount) = (0..10_000).find_map(|_| {
            let (candidate, amount, _) = sample(trade, &mut rng);
            candidate.quote_check(amount, 0).code.is_none().then_some((candidate, amount))
        }).expect("could not sample an accepted candidate");
        let case = candidate.exact_in(engine, &label, amount, 0);
        assert_eq!(case["expect"]["status"], "ACCEPTED", "{}", case["id"]);
        primary.push(case);
    }
    (primary, arithmetic)
}

pub fn sample_reserves(trade: Trade, rng: &mut SplitMix64) -> Reserves {
    let limits = trade.pool.rules();
    let qty = match rng.between(0, 7) {
        0 => limits.min_qty + rng.between(0, limits.swap_qty_cap),
        1 => limits.max_qty - rng.between(0, limits.swap_qty_cap),
        _ => rng.between(limits.min_qty, limits.max_qty),
    };
    let cash = match rng.between(0, 7) {
        0 => limits.min_cash + rng.between(0, limits.max_buy_input),
        1 => limits.max_cash - rng.between(0, limits.max_buy_input),
        _ => rng.between(limits.min_cash, limits.max_cash),
    };
    Reserves { qty, cash }
}

fn sample(trade: Trade, rng: &mut SplitMix64) -> (Trade, u128, u128) {
    let limits = trade.pool.rules();
    let candidate = trade.at(sample_reserves(trade, rng));
    let cap = trade.direction.input_cap(limits);
    let amount = match rng.between(0, 11) {
        0 => 0,
        1 => cap + rng.between(1, cap),
        2 => rng.between(1, cap / 20 + 1),
        3 => cap - rng.between(0, cap / 20),
        _ => rng.between(1, cap),
    };
    let min_out = if rng.between(0, 7) == 0 {
        match trade.direction {
            Direction::Buy => rng.between(1, limits.swap_qty_cap + 1),
            Direction::Sell => rng.between(1, limits.max_cash / 10),
        }
    } else {
        0
    };
    (candidate, amount, min_out)
}

fn boundaries(engine: &Settlement, trade: Trade) -> Vec<Value> {
    let limits = trade.pool.rules();
    let genesis = trade.reserves;
    let input_cap = trade.direction.input_cap(limits);
    let mut cases = vec![
        trade.exact_in(engine, "zero-input", 0, 0),
        trade.exact_in(engine, "one-input", 1, 0),
        trade.exact_in(engine, "input-cap", input_cap, 0),
        trade.exact_in(engine, "input-cap-plus-one", input_cap + 1, 0),
        trade.exact_in(engine, "input-u128-max", u128::MAX, 0),
    ];
    let (golden_amount, division_reserves, division_amount) = match trade.direction {
        Direction::Buy => {
            for target in [1, limits.swap_qty_cap, limits.swap_qty_cap + 1] {
                // For cap+1, the inverse helper intentionally rejects. Find a test input
                // with the desired output by searching the native forward quote.
                let threshold = first_reaching(1, input_cap, target, |input| {
                    amm::out_for(genesis.cash, genesis.qty, input).unwrap()
                });
                if target == 1 {
                    cases.push(trade.exact_in(engine, "one-unit-threshold-minus-one", threshold - 1, 0));
                    cases.push(trade.exact_in(engine, "one-unit-threshold", threshold, 0));
                } else {
                    cases.push(trade.exact_in(engine, &format!("buy-output-{target}"), threshold, 0));
                }
            }
            let input_cap_reserves = Reserves { cash: genesis.cash * 2, ..genesis };
            let capped = trade.at(input_cap_reserves).exact_in(engine, "input-cap-accepted", input_cap, 0);
            assert_eq!(capped["expect"]["status"], "ACCEPTED");
            cases.push(capped);
            let step = 100 * rules::FEE_MULTIPLIER;
            let divisor = genesis.cash / step + 1;
            let reserves = Reserves {
                qty: (genesis.qty / divisor) * divisor,
                cash: (divisor - 1) * step,
            };
            (
                amm::buy_input_ceiling(limits, genesis, limits.swap_qty_cap).unwrap(),
                reserves,
                100 * rules::FEE_DENOMINATOR,
            )
        }
        Direction::Sell => {
            let qty = 2 * rules::FEE_MULTIPLIER;
            let divisor = (qty * rules::FEE_DENOMINATOR) / (20 * rules::FEE_MULTIPLIER) + 1;
            let reserves = Reserves { qty, cash: (genesis.cash / divisor) * divisor };
            (input_cap, reserves, 20)
        }
    };
    // Cross-check only: confirm that the deliberately selected division has no remainder.
    let (reserve_in, reserve_out) = match trade.direction {
        Direction::Buy => (division_reserves.cash, division_reserves.qty),
        Direction::Sell => (division_reserves.qty, division_reserves.cash),
    };
    let weighted = division_amount * rules::FEE_MULTIPLIER;
    assert_eq!(weighted * reserve_out % (rules::FEE_DENOMINATOR * reserve_in + weighted), 0);
    let exact_division = trade.at(division_reserves).exact_in(engine, "exact-division", division_amount, 0);
    assert_eq!(exact_division["expect"]["status"], "ACCEPTED");
    cases.push(exact_division);

    let golden = trade.exact_in(engine, "genesis", golden_amount, 0);
    assert_eq!(golden["expect"]["status"], "ACCEPTED");
    let out = golden["expect"]["amountOut"].as_str().unwrap().parse::<u128>().unwrap();
    cases.push(golden);
    cases.push(trade.exact_in(engine, "minout-equal", golden_amount, out));
    cases.push(trade.exact_in(engine, "minout-plus-one", golden_amount, out + 1));
    cases.extend(reserve_edges(engine, trade));
    cases
}

fn reserve_edges(engine: &Settlement, trade: Trade) -> Vec<Value> {
    let limits = trade.pool.rules();
    let genesis = trade.reserves;
    let mut cases = Vec::new();
    for (edge, qty, cash) in [
        ("floor", limits.min_qty, limits.min_cash),
        ("ceiling", limits.max_qty, limits.max_cash),
    ] {
        for (offset, shifted_qty, shifted_cash) in [
            ("minus-one", qty - 1, cash - 1),
            ("exact", qty, cash),
            ("plus-one", qty + 1, cash + 1),
        ] {
            // Some trades need to start outside the range to reach an inward-facing edge.
            let (start_qty, qty_input, start_cash, cash_input) = match trade.direction {
                Direction::Buy => {
                    let before = Reserves { qty: shifted_qty + 1, ..genesis };
                    let one = amm::buy_input_ceiling(limits, before, 1).unwrap();
                    let input = 200_000;
                    (before.qty, one, shifted_cash - input, input)
                }
                Direction::Sell => {
                    let before = first_reaching(shifted_cash, shifted_cash * 2, shifted_cash, |cash| {
                        cash - amm::out_for(genesis.qty, cash, 1).unwrap()
                    });
                    (shifted_qty - 1, 1, before, 1)
                }
            };
            let qty_case = trade.at(Reserves { qty: start_qty, ..genesis })
                .exact_in(engine, &format!("post-qty-{edge}-{offset}"), qty_input, 0);
            assert_edge(&qty_case, "newQty", shifted_qty, limits.min_qty, limits.max_qty);
            cases.push(qty_case);
            let cash_case = trade.at(Reserves { cash: start_cash, ..genesis })
                .exact_in(engine, &format!("post-cash-{edge}-{offset}"), cash_input, 0);
            assert_edge(&cash_case, "newMgc", shifted_cash, limits.min_cash, limits.max_cash);
            cases.push(cash_case);
        }
    }

    cases.push(trade.at(Reserves { qty: limits.max_qty - 1, cash: limits.max_cash - 1 })
        .exact_in(engine, "near-both-ceilings", 1, 0));
    cases
}

fn assert_edge(vector: &Value, field: &str, value: u128, low: u128, high: u128) {
    if (low..=high).contains(&value) {
        assert_eq!(vector["expect"]["status"], "ACCEPTED", "{}", vector["id"]);
        assert_eq!(vector["expect"][field], crate::wire(value), "{}", vector["id"]);
    } else {
        assert_eq!(vector["expect"]["code"], "RESERVE_BOUND", "{}", vector["id"]);
    }
}

fn first_reaching(mut low: u128, mut high: u128, target: u128, output: impl Fn(u128) -> u128) -> u128 {
    assert!(output(high) >= target);
    while low < high {
        let mid = low + (high - low) / 2;
        if output(mid) < target {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

