//! PLANNING-PATH PARITY with REAL Engine states.
//!
//! These tests prove that the orchestrator's planning and commit plumbing (plan, derive operations,
//! settle every one against a mirroring TEST DOUBLE chain, verify, commit once) produces state and
//! events byte-identical to running `economy_engine::step` natively. They do NOT prove Uniswap
//! execution: the TestChain's numbers come from the plan itself, and its receipts carry
//! `Provenance::TestDouble`. Execution parity against the real hook is Checkpoint 4.
mod common;
use common::*;
use market_settlement::core::*;
use market_settlement::fixtures::*;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
struct Turn {
    intents: Vec<Vec<Value>>,
    ids: Option<Vec<Vec<(u128, Value)>>>,
    shock: Option<(&'static str, u128)>,
}

fn turn(intents: Vec<Vec<Value>>) -> Turn {
    Turn { intents, ..Default::default() }
}

fn with_shock(mut t: Turn, direction: &'static str, magnitude: u128) -> Turn {
    t.shock = Some((direction, magnitude));
    t
}

#[derive(Default, Debug)]
struct Summary {
    swaps: usize,
    shocks: usize,
    fees: usize,
    rejections: BTreeMap<String, usize>,
    events: BTreeMap<String, usize>,
}

fn run_parity(name: &str, start: World, turns: Vec<Turn>) -> Summary {
    let first = start.turn() + 1;
    let entries: Vec<(u32, bool, u64)> = turns.iter().enumerate()
        .filter_map(|(i, t)| t.shock.map(|(d, m)| (first + i as u32, d == "inject", m as u64))).collect();
    let tmp = TempDir::new(name);
    let chain = chain_for(&start);
    let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&entries));
    cfg.identity = market_settlement::fixtures::test_identity(&cfg.schedule, first, start.pools());
    let mut orch = Orchestrator::new_for_tests(cfg, chain.clone()).unwrap();
    let (mut nw, mut ow) = (start.clone(), start);
    let mut summary = Summary::default();
    let mut total_ops = 0;
    for (i, t) in turns.iter().enumerate() {
        let build = |w: &World| match &t.ids {
            Some(ids) => w.request_with_ids(ids, t.shock),
            None => w.request(&t.intents, t.shock),
        };
        let (req_n, req_o) = (build(&nw), build(&ow));
        assert_eq!(req_n, req_o);
        let native_out = native(&req_n);
        nw.commit(&native_out);
        let committed = orch.run_turn(&req_o).unwrap_or_else(|e| panic!("{name} turn {}: {e:?}", first + i as u32));
        ow.commit(&committed.output);
        assert_eq!(committed.output.to_string(), native_out.to_string(), "{name} turn {}: byte-identical", first + i as u32);
        assert_eq!(committed.state_digest, native_out["stateDigest"].as_str().unwrap());
        let swaps = count_events(&native_out, "SWAP_EXECUTED");
        let shocks = count_events(&native_out, "SHOCK_APPLIED");
        assert_eq!(committed.op_ids.len(), swaps + shocks, "{name}: ops equal accepted swaps plus scheduled shocks");
        assert!(matches!(committed.evidence, ExecutionEvidence::TestDouble));
        assert!(!committed.evidence.claims_uniswap_execution());
        let [raw, part] = ow.pools();
        assert_eq!((chain.reserves_of(Pool::Raw), chain.reserves_of(Pool::Part)), (raw, part), "{name}: chain mirrors pools");
        summary.swaps += swaps;
        summary.shocks += shocks;
        summary.fees += fee_transfers(&native_out);
        total_ops += swaps + shocks;
        for e in native_out["events"].as_array().unwrap() {
            *summary.events.entry(e["type"].as_str().unwrap().to_string()).or_default() += 1;
            if e["type"] == "ACTION_REJECTED" {
                *summary.rejections.entry(e["payload"]["code"].as_str().unwrap().to_string()).or_default() += 1;
            }
        }
    }
    assert_eq!(nw.state().to_string(), ow.state().to_string());
    assert_eq!(chain.tx_count(), total_ops, "{name}: exactly one chain tx per planned operation");
    orch.finish().unwrap_or_else(|e| panic!("{name} finish: {e:?}"));
    verify_journal_dir(orch.journal().unwrap().dir()).unwrap();
    summary
}

fn one(intent: Value) -> Vec<Turn> {
    vec![turn(vec![vec![intent]])]
}

#[test]
fn planning_parity_raw_buy() {
    let s = run_parity("raw-buy", world(10_000_000), one(swap("RAW", "buy", 100_400, 1)));
    assert_eq!(s.swaps, 1);
}

#[test]
fn planning_parity_raw_sell() {
    assert_eq!(run_parity("raw-sell", world(10_000_000), one(swap("RAW", "sell", 5, 0))).swaps, 1);
}

#[test]
fn planning_parity_part_buy() {
    assert_eq!(run_parity("part-buy", world(10_000_000), one(swap("PART", "buy", 200_000, 1))).swaps, 1);
}

#[test]
fn planning_parity_part_sell() {
    assert_eq!(run_parity("part-sell", world(10_000_000), one(swap("PART", "sell", 7, 0))).swaps, 1);
}

#[test]
fn planning_parity_no_fee_cash() {
    let s = run_parity("no-fee", world(999), one(swap("RAW", "buy", 10, 0)));
    assert_eq!((s.swaps, s.rejections.get("NO_FEE_CASH").copied()), (0, Some(1)));
}

#[test]
fn planning_parity_insufficient_balance_buy_and_sell() {
    let s = run_parity("insufficient", world(5_000), vec![turn(vec![vec![swap("RAW", "buy", 10_000, 0), swap("RAW", "sell", 70, 0)]])]);
    assert_eq!((s.swaps, s.rejections.get("INSUFFICIENT_BALANCE").copied()), (0, Some(2)));
}

#[test]
fn planning_parity_rejected_swaps_retain_the_fee_and_never_become_operations() {
    let t1 = turn(vec![vec![swap("RAW", "buy", 100_400, u128::MAX / 8), swap("RAW", "buy", 1, 0), swap("RAW", "buy", 0, 0)]]);
    let t2 = turn(vec![vec![swap("RAW", "sell", 81, 0), swap("RAW", "buy", 1_000_001, 0), swap("RAW", "buy", 100_400, 1)]]);
    let s = run_parity("rejected", world(10_000_000), vec![t1, t2]);
    assert_eq!(s.swaps, 1, "only the final buy is accepted");
    for code in ["SLIPPAGE", "ZERO_OUTPUT", "PARAMS", "QTY_CAP", "INPUT_CAP"] {
        assert_eq!(s.rejections.get(code).copied(), Some(1), "{code}: {:?}", s.rejections);
    }
}

#[test]
fn planning_parity_repeated_accepted_swaps_are_order_dependent_and_exact() {
    let t = |a: u128| turn(vec![vec![swap("RAW", "buy", a, 1), swap("RAW", "sell", 5, 0), swap("PART", "buy", 200_000, 1)]]);
    let s = run_parity("repeated", world(10_000_000), vec![t(100_400), t(150_000), t(120_000)]);
    assert_eq!(s.swaps, 9);
}

fn raw_buy_out(amount: u128) -> u128 {
    amount * 997 * 4000 / (40_000_000 * 1000 + amount * 997)
}

#[test]
fn planning_parity_padded_target_buy_is_exact_input_with_min_out() {
    let target = 10;
    let (mut lo, mut hi) = (1u128, 1_000_000u128);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if raw_buy_out(mid) >= target { hi = mid } else { lo = mid + 1 }
    }
    let minimal = lo;
    assert!(raw_buy_out(minimal) >= target && raw_buy_out(minimal - 1) < target);
    let padded = minimal + minimal / 20;
    let t = turn(vec![vec![swap("RAW", "buy", padded, target), swap("RAW", "buy", minimal - 1, target)]]);
    let s = run_parity("padded", world(10_000_000), vec![t]);
    assert_eq!(s.swaps, 1);
    assert_eq!(s.rejections.get("SLIPPAGE").copied(), Some(1), "one unit short of the target is a retained-fee SLIPPAGE");
}

#[test]
fn planning_parity_raw_inject_and_raw_drain() {
    let inject = with_shock(turn(vec![vec![swap("RAW", "buy", 100_400, 1)]]), "inject", 10);
    let s = run_parity("inject", world(10_000_000), vec![inject]);
    assert_eq!((s.shocks, s.swaps), (1, 1));
    let drain = with_shock(turn(vec![vec![swap("RAW", "sell", 5, 0)]]), "drain", 10);
    let s = run_parity("drain", world(10_000_000), vec![drain]);
    assert_eq!((s.shocks, s.swaps), (1, 1));
}

#[test]
fn planning_parity_zero_realized_shock_consumes_the_slot() {
    let start = World::new(&[SeatSetup { cash: 10_000_000, raw: 60, part: 30, goods: 0 }])
        .with_pool(Pool::Raw, Reserves { qty: 2000, mgc: 40_000_000 });
    let t = with_shock(turn(vec![vec![swap("RAW", "buy", 100_400, 1)]]), "drain", 5);
    let s = run_parity("zero-shock", start, vec![t]);
    assert_eq!((s.shocks, s.swaps), (1, 1));
}

#[test]
fn planning_parity_shock_followed_by_swap_in_the_same_turn() {
    let t = with_shock(turn(vec![vec![swap("RAW", "buy", 100_400, 1), swap("RAW", "sell", 3, 0)]]), "drain", 10);
    let s = run_parity("shock-swap", world(10_000_000), vec![t, turn(vec![vec![swap("RAW", "buy", 50_000, 1)]])]);
    assert_eq!((s.shocks, s.swaps), (1, 3));
}

#[test]
fn planning_parity_duplicate_logical_operation_is_a_protocol_violation_with_one_operation() {
    let buy = swap("RAW", "buy", 100_400, 1);
    let t = Turn { ids: Some(vec![vec![(1, buy.clone()), (1, buy)]]), ..Default::default() };
    let s = run_parity("duplicate", world(10_000_000), vec![t]);
    assert_eq!(s.swaps, 1);
    assert_eq!(s.events.get("PROTOCOL_VIOLATION").copied(), Some(1));
}

#[test]
fn planning_parity_multi_turn_stateful_fixture_with_production_and_retail_around_swaps() {
    let seats = [
        SeatSetup { cash: 10_000_000, raw: 60, part: 30, goods: 0 },
        SeatSetup { cash: 10_000_000, raw: 20, part: 10, goods: 0 },
    ];
    let t2 = turn(vec![
        vec![build("Producer"), build("Manufacturer"), swap("RAW", "buy", 120_000, 1)],
        vec![swap("PART", "buy", 180_000, 1)],
    ]);
    let t3 = turn(vec![
        vec![produce("Producer", 20), swap("RAW", "sell", 10, 0)],
        vec![swap("RAW", "buy", 90_000, 1), swap("PART", "sell", 3, 0)],
    ]);
    let t4 = with_shock(turn(vec![
        vec![configure_online(100_000, 5), produce("Manufacturer", 4), swap("PART", "buy", 150_000, 1)],
        vec![swap("RAW", "sell", 8, 0)],
    ]), "inject", 5);
    let t5 = turn(vec![vec![swap("RAW", "buy", 60_000, 1), swap("RAW", "sell", 4, 0)], vec![swap("PART", "buy", 100_000, 1)]]);
    let t6 = with_shock(turn(vec![vec![swap("PART", "sell", 2, 0)], vec![swap("RAW", "buy", 70_000, 1)]]), "drain", 7);
    let t7 = turn(vec![vec![swap("RAW", "buy", 40_000, 1)], vec![]]);
    let s = run_parity("multi-turn", World::new(&seats), vec![t2, t3, t4, t5, t6, t7]);
    assert!(s.swaps >= 8, "{s:?}");
    assert_eq!(s.shocks, 2);
    assert!(s.events.get("JOB_STARTED").copied().unwrap_or(0) >= 2, "{:?}", s.events);
    assert!(s.events.get("SALES_CONFIGURED").copied().unwrap_or(0) >= 1, "{:?}", s.events);
    assert!(s.events.get("FACILITY_BUILT").copied().unwrap_or(0) >= 2, "{:?}", s.events);
}

// ---- fee boundary rows M6, M7, M9, M11, M12, M14 (all decided by the Engine; 0 or 1 operation) ------

fn seat(cash: u128, raw: u128) -> World {
    World::new(&[SeatSetup { cash, raw, part: 30, goods: 0 }])
}

#[test]
fn planning_parity_rejection_precedence_fee_exactly_cash_and_no_fee_cash_after_fees() {
    // M14 then M6 then NO_FEE_CASH, at most 3 economic intents per Turn.
    let t1 = turn(vec![vec![
        swap("RAW", "sell", 81, u128::MAX / 8),  // QTY_CAP before INSUFFICIENT_BALANCE and SLIPPAGE
        swap("RAW", "buy", 1_000_001, 0),        // INPUT_CAP before INSUFFICIENT_BALANCE
        swap("RAW", "buy", 0, 0),                // PARAMS first of all
    ]]);
    let t2 = turn(vec![vec![
        swap("RAW", "sell", 70, u128::MAX / 8),  // INSUFFICIENT_BALANCE before SLIPPAGE
        swap("RAW", "buy", 1, 0),                // cash == fee: fee charged, then INSUFFICIENT_BALANCE (M6)
        swap("RAW", "buy", 1, 0),                // cash 0 < fee: NO_FEE_CASH, no fee
    ]]);
    // Separate fixtures: between Turns the Engine's holding charges would drain the low-cash Seat.
    let codes = |pairs: &[(&str, usize)]| -> BTreeMap<String, usize> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    };
    let s = run_parity("precedence", seat(5_000, 60), vec![t1]);
    assert_eq!((s.swaps, s.fees), (0, 3));
    assert_eq!(s.rejections, codes(&[("QTY_CAP", 1), ("INPUT_CAP", 1), ("PARAMS", 1)]));
    let s = run_parity("fee-exact", seat(2_000, 60), vec![t2]);
    assert_eq!((s.swaps, s.fees), (0, 2), "two ACTION_FEE transfers, none for NO_FEE_CASH");
    assert_eq!(s.rejections, codes(&[("INSUFFICIENT_BALANCE", 2), ("NO_FEE_CASH", 1)]));
}

#[test]
fn planning_parity_cash_equal_to_fee_plus_input_is_accepted_with_zero_cash_left() {
    // M7: no off-by-one between the Rust fee and the funded input.
    let start = seat(101_400, 60);
    let req = start.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    assert_eq!(native(&req)["state"]["seats"][0]["cashMgc"], "0");
    let s = run_parity("fee-plus-input", start, one(swap("RAW", "buy", 100_400, 1)));
    assert_eq!((s.swaps, s.rejections.len()), (1, 0));
}

#[test]
fn planning_parity_quantity_and_input_caps_at_and_above_the_limit() {
    // M9: sell exactly swapQtyCap (80) and buy exactly maxBuyInputMgc (1 GC m) are accepted; one more is not.
    let start = seat(10_000_000, 100).with_pool(Pool::Raw, Reserves { qty: 6000, mgc: 100_000_000 });
    let t1 = turn(vec![vec![swap("RAW", "sell", 80, 0), swap("RAW", "buy", 1_000_000, 1), swap("RAW", "sell", 81, 0)]]);
    let t2 = turn(vec![vec![swap("RAW", "buy", 1_000_001, 1)]]);
    let s = run_parity("caps", start, vec![t1, t2]);
    assert_eq!(s.swaps, 2);
    assert_eq!((s.rejections.get("QTY_CAP").copied(), s.rejections.get("INPUT_CAP").copied()), (Some(1), Some(1)));
}

#[test]
fn planning_parity_output_qty_cap_and_reserve_bounds() {
    // M11: a 1 GC buy on the genesis RAW pool would output 99 > 80.
    let s = run_parity("output-cap", world(10_000_000), one(swap("RAW", "buy", 1_000_000, 1)));
    assert_eq!((s.swaps, s.rejections.get("OUTPUT_QTY_CAP").copied()), (0, Some(1)));
    // M12: a buy that leaves reserveQty below 1000, and a sell that leaves reserveMgc below 10 GC.
    let low_qty = seat(10_000_000, 60).with_pool(Pool::Raw, Reserves { qty: 1010, mgc: 40_000_000 });
    let s = run_parity("bound-qty", low_qty, one(swap("RAW", "buy", 1_000_000, 1)));
    assert_eq!((s.swaps, s.rejections.get("RESERVE_BOUND").copied()), (0, Some(1)));
    let low_mgc = seat(10_000_000, 100).with_pool(Pool::Raw, Reserves { qty: 4000, mgc: 10_100_000 });
    let s = run_parity("bound-mgc", low_mgc, one(swap("RAW", "sell", 80, 0)));
    assert_eq!((s.swaps, s.rejections.get("RESERVE_BOUND").copied()), (0, Some(1)));
}
