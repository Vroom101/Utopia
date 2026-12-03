//! Wave 3 policy slice B: the Retailer family (Trader, online, physical, mixed, vertically integrated).
//! Quote values are hand-worked with Python integers; no policy is claimed to win. Expected intents are
//! derived from the rules, not from the implementation's output.
#[path = "../src/wave3/mod.rs"]
#[allow(dead_code)]
mod wave3;
mod support;

use serde_json::{Value, json};
use support::{Sim, types};
use wave3::agent::{Agent, Policy};
use wave3::config;
use wave3::policies::Retailer;

fn run(cfg: config::RetailCfg, sim: &Sim) -> Vec<Value> {
    Retailer::new(cfg).decide(&sim.obs())
}

fn swap(pool: &str, direction: &str, amount_in: &str, min_out: &str) -> Value {
    json!({"type": "swap", "pool": pool, "direction": direction, "amountIn": amount_in, "minOut": min_out})
}
fn build(role: &str) -> Value {
    json!({"type": "build", "role": role})
}
fn produce(role: &str, qty: &str) -> Value {
    json!({"type": "produce", "role": role, "qty": qty})
}
fn online(ask: &str, target: &str) -> Value {
    json!({"type": "configure_sales", "outlet": {"channel": "ONLINE"}, "askMgc": ask, "stockTargetQty": target})
}
fn store(site: &str, ask: &str, target: &str) -> Value {
    json!({"type": "open_retail_store", "siteId": site, "askMgc": ask, "stockTargetQty": target})
}

/// A Seat with a working Trader facility and a standing, stocked-empty ONLINE listing.
fn trader_seat(turn: u16) -> Sim {
    Sim::new(turn).active("Trader", 1).online("ACTIVE", 115_000, 0, 6)
}

/// An identical lawful state for every retailer: all three facilities exist, ten GOODS are in the warehouse,
/// no outlet exists yet.
fn goods_seat(turn: u16) -> Sim {
    Sim::new(turn).active("Producer", 1).active("Manufacturer", 1).active("Trader", 1).inv(0, 0, 10).warehouse(10)
}

// ---- Trader: facility, funding, margin ---------------------------------------------------------

#[test]
fn trader_builds_one_trader_facility_when_the_projected_gain_covers_the_fixed_cost() {
    assert_eq!(run(config::trader(), &Sim::new(1)), vec![build("Trader")]);
}

#[test]
fn trader_does_not_build_a_facility_it_cannot_fund_a_first_lot_for() {
    // 530,000 - 1,000 fee - 500,000 facility leaves 29,000; the first lot of 6 PART alone costs 177,498.
    assert!(run(config::trader(), &Sim::new(1).cash(530_000)).is_empty());
    // 700,000 does not also cover production, the online setup and the pre-sale charges.
    assert!(run(config::trader(), &Sim::new(1).cash(700_000)).is_empty());
    assert_eq!(run(config::trader(), &Sim::new(1).cash(850_000)), vec![build("Trader")]);
}

#[test]
fn trader_builds_nothing_when_the_input_price_makes_the_unit_margin_negative() {
    // PART at 150,000 mGC each: two per GOODS costs 300,000 against an ask of 115,000.
    let sim = Sim::new(1).pools((4_000, 40_000_000), (400, 60_000_000));
    assert!(run(config::trader(), &sim).is_empty());
    assert!(run(config::trader(), &Sim::new(2).active("Trader", 1).pools((4_000, 40_000_000), (400, 60_000_000)))
        .is_empty());
}

#[test]
fn trader_starts_no_facility_after_its_cutoff() {
    let cheap = |turn| Sim::new(turn).pools((4_000, 40_000_000), (6_000, 43_200_000));
    assert_eq!(run(config::trader(), &cheap(45)), vec![build("Trader")]);
    assert!(run(config::trader(), &cheap(46)).is_empty());
}

// ---- Trader: unconfirmed fills --------------------------------------------------------------------

#[test]
fn trader_buys_part_for_one_lot_and_does_not_produce_from_that_unconfirmed_purchase() {
    // Target 5 GOODS (prior 1.0/Turn, window 3 holding Turns + 2 production Turns) needs 10 PART:
    // inverse ceiling 290,806 padded by 200 bps = 296,623.
    let intents = run(config::trader(), &Sim::new(2).active("Trader", 1));
    assert_eq!(intents, vec![swap("PART", "buy", "296623", "10")]);
}

#[test]
fn trader_never_produces_when_last_turns_purchase_was_not_observed() {
    // The Turn 2 purchase did not fill: no PART is held. A policy that assumed the fill would produce.
    let mut policy = Retailer::new(config::trader());
    let first = policy.decide(&Sim::new(2).active("Trader", 1).obs());
    assert_eq!(types(&first), vec!["swap"]);
    let second = policy.decide(&Sim::new(3).active("Trader", 1).obs());
    assert!(!types(&second).contains(&"produce".to_owned()), "{second:?}");
}

#[test]
fn trader_produces_only_what_the_observed_part_inventory_supports() {
    let sim = trader_seat(3).inv(0, 10, 0);
    assert_eq!(run(config::trader(), &sim), vec![produce("Trader", "5")]);
    // 5 PART make 2 GOODS (2 PART each); the 1 PART left over counts towards the next lot of 3 (6 PART).
    let odd = trader_seat(3).inv(0, 5, 0);
    assert_eq!(run(config::trader(), &odd), vec![produce("Trader", "2"), swap("PART", "buy", "147816", "5")]);
}

// ---- Trader: outlets and demand ---------------------------------------------------------------------

#[test]
fn trader_sets_up_the_online_listing_only_once_goods_exist() {
    // No goods yet: the 80,000 setup is not paid.
    assert_eq!(types(&run(config::trader(), &Sim::new(3).active("Trader", 1))), vec!["swap"]);
    // Goods in the warehouse: configure ONLINE at the retained V7-lineage ask 115,000, target 6.
    let sim = Sim::new(5).active("Trader", 1).inv(0, 0, 5).warehouse(5);
    assert_eq!(run(config::trader(), &sim), vec![online("115000", "6")]);
    // Already configured: nothing to do.
    let done = Sim::new(5).active("Trader", 1).inv(0, 0, 5).warehouse(5).online("ACTIVE", 115_000, 0, 6);
    assert!(run(config::trader(), &done).is_empty());
}

#[test]
fn trader_stops_producing_once_the_pipeline_covers_the_demand_prior() {
    // Six GOODS on hand against a target of five: nothing to buy, nothing to produce.
    let sim = Sim::new(10).active("Trader", 1).inv(0, 0, 6).online("ACTIVE", 115_000, 6, 6);
    assert!(run(config::trader(), &sim).is_empty());
}

#[test]
fn trader_pays_for_a_late_online_listing_only_when_the_remaining_sales_cover_the_setup() {
    let goods = |turn| Sim::new(turn).active("Trader", 1).inv(0, 0, 5).warehouse(5);
    assert_eq!(run(config::trader(), &goods(56)), vec![online("115000", "6")]);
    assert_eq!(run(config::trader(), &goods(59)), vec![online("115000", "6")]);
    // Turn 60: one Turn of sales (91,000 over the 20,000 mark) does not cover 1.5 x the 80,000 setup.
    assert!(run(config::trader(), &goods(60)).is_empty());
}

// ---- Trader: timing and salvage ----------------------------------------------------------------------

#[test]
fn trader_input_purchases_stop_when_the_batch_could_sell_fewer_than_the_minimum_lot() {
    // A buy at Turn t is observed at t+1, produced at t+1, completes t+3: it sells over Turns t+3..60.
    assert_eq!(run(config::trader(), &trader_seat(55)), vec![swap("PART", "buy", "177498", "6")]);
    assert!(run(config::trader(), &trader_seat(56)).is_empty());
}

#[test]
fn trader_production_follows_the_completion_boundary_and_salvages_leftover_part() {
    // Turn 57: completes at 59 and sells over 2 Turns; the 2 PART left over are still usable at 58.
    assert_eq!(run(config::trader(), &trader_seat(57).inv(0, 6, 0)), vec![produce("Trader", "2")]);
    // Turn 58: completes at 60, 1 Turn of sales; the 4 PART that can no longer be used are sold above their mark.
    assert_eq!(run(config::trader(), &trader_seat(58).inv(0, 6, 0)),
        vec![produce("Trader", "1"), swap("PART", "sell", "4", "112258")]);
    // Turn 59: a 2-Turn job cannot finish; everything is sold.
    assert_eq!(run(config::trader(), &trader_seat(59).inv(0, 6, 0)), vec![swap("PART", "sell", "6", "168165")]);
}

#[test]
fn trader_does_not_make_goods_for_an_outlet_that_could_not_pay_for_itself() {
    // Turn 58, no outlet: the ONLINE setup at Turn 60 would not pay, so PART is liquidated rather than produced.
    let sim = Sim::new(58).active("Trader", 1).inv(0, 10, 0);
    assert_eq!(run(config::trader(), &sim), vec![swap("PART", "sell", "10", "279535")]);
}

// ---- Funding, attempts, cadence -----------------------------------------------------------------------

#[test]
fn trader_sizes_the_lot_to_the_cash_that_is_certain() {
    // With a standing listing, 296,000 funds lot 4 (236,980 for PART) and its follow-up.
    assert_eq!(run(config::trader(), &trader_seat(2).cash(296_000)),
        vec![swap("PART", "buy", "236980", "8")]);
    // 150,000 cannot pay even the minimum lot (6 PART = 177,498).
    assert!(run(config::trader(), &Sim::new(2).active("Trader", 1).cash(150_000)).is_empty());
}

#[test]
fn trader_keeps_its_attempt_reserve_for_selling() {
    let seat = |attempts| Sim::new(2).active("Trader", 1).attempts(attempts);
    assert!(run(config::trader(), &seat(3)).is_empty(), "reserve is 3 attempts");
    assert_eq!(types(&run(config::trader(), &seat(4))), vec!["swap"]);
}

#[test]
fn trader_cadence_follows_the_attempt_budget() {
    // 50 attempts: (50 - 3) / 2 = 23 cycles over 54 start Turns -> a gap of 3 Turns.
    let mut thrifty = Retailer::new(config::trader());
    assert_eq!(types(&thrifty.decide(&Sim::new(2).active("Trader", 1).attempts(50).obs())), vec!["swap"]);
    assert!(thrifty.decide(&Sim::new(3).active("Trader", 1).attempts(50).obs()).is_empty());
    assert!(thrifty.decide(&Sim::new(4).active("Trader", 1).attempts(50).obs()).is_empty());
    assert_eq!(types(&thrifty.decide(&Sim::new(5).active("Trader", 1).attempts(50).obs())), vec!["swap"]);
    // 180 attempts: every Turn is affordable.
    let mut rich = Retailer::new(config::trader());
    assert_eq!(types(&rich.decide(&Sim::new(2).active("Trader", 1).obs())), vec!["swap"]);
    assert_eq!(types(&rich.decide(&Sim::new(3).active("Trader", 1).obs())), vec!["swap"]);
}

#[test]
fn a_single_remaining_attempt_buys_one_channel_not_two() {
    let intents = run(config::mixed_channel_merchant(), &goods_seat(6).attempts(1));
    assert_eq!(intents, vec![store("8", "120000", "6")]);
}

// ---- Diagnostic family: identical lawful input, different behaviour ----------------------------------------

#[test]
fn retailers_diverge_on_the_same_lawful_state() {
    let sim = goods_seat(6);
    let trader = run(config::trader(), &sim);
    let online_only = run(config::online_retailer(), &sim);
    let physical = run(config::physical_retailer(), &sim);
    let mixed = run(config::mixed_channel_merchant(), &sim);
    let vertical = run(config::vertically_integrated(), &sim);
    assert_eq!(trader, vec![online("115000", "6")]);
    assert_eq!(online_only, vec![online("120000", "8")]);
    assert_eq!(physical, vec![store("8", "120000", "8")]);
    assert_eq!(mixed, vec![store("8", "120000", "6"), online("120000", "6")]);
    assert_eq!(vertical, vec![store("8", "120000", "8")]);
    let all = [&trader, &online_only, &physical, &mixed];
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            assert_ne!(a, b);
        }
    }
    let sourcing = Sim::new(2).active("Producer", 1).active("Manufacturer", 1).active("Trader", 1);
    assert_eq!(types(&run(config::physical_retailer(), &sourcing)), vec!["swap"]);
    assert_eq!(run(config::vertically_integrated(), &sourcing), vec![produce("Producer", "32")]);
}

#[test]
fn a_store_is_opened_when_goods_are_in_flight_so_it_is_active_when_they_land() {
    // Stores activate at the next START: a job completing at Turn 5 means opening at Turn 4.
    let sim = Sim::new(4).active("Trader", 1).job("Trader", 5, 3, 5);
    assert_eq!(run(config::physical_retailer(), &sim), vec![store("8", "120000", "8")]);
    // The online listing is only paid for once goods exist, so the mixed merchant opens the store alone.
    let mixed = run(config::mixed_channel_merchant(), &sim);
    assert_eq!(mixed[0], store("8", "120000", "6"));
    assert!(!types(&mixed).contains(&"configure_sales".to_owned()));
    // No goods and nothing in flight: no store yet.
    assert_eq!(types(&run(config::physical_retailer(), &Sim::new(2).active("Trader", 1))), vec!["swap"]);
}

#[test]
fn store_sites_are_ranked_by_catchment_then_by_numeric_site_id() {
    let sim = goods_seat(6);
    let without = |gone: &'static str| {
        sim.clone().edit(move |o| {
            let sites = o["eligibleSites"].as_array().unwrap().iter().filter(|s| s["siteId"] != gone).cloned().collect::<Vec<_>>();
            o["eligibleSites"] = Value::Array(sites);
        })
    };
    // Site 8 has the largest catchment (16). Without it, sites 4 and 7 tie at 15 and the lower id wins.
    assert_eq!(run(config::physical_retailer(), &without("8")), vec![store("4", "120000", "8")]);
    let boosted = sim.clone().edit(|o| {
        for site in o["eligibleSites"].as_array_mut().unwrap() {
            if site["siteId"] == "11" {
                site["householdCatchmentCount"] = json!("20");
            }
        }
    });
    assert_eq!(run(config::physical_retailer(), &boosted), vec![store("11", "120000", "8")]);
}

#[test]
fn a_late_store_is_not_opened_when_the_remaining_sales_cannot_cover_it() {
    assert_eq!(run(config::physical_retailer(), &goods_seat(40)), vec![store("8", "120000", "8")]);
    assert_eq!(run(config::physical_retailer(), &goods_seat(56)), vec![store("8", "120000", "8")]);
    assert!(run(config::physical_retailer(), &goods_seat(57)).is_empty());
}

// ---- Vertically integrated -------------------------------------------------------------------------------

#[test]
fn the_vertically_integrated_firm_builds_all_three_facilities_first() {
    assert_eq!(run(config::vertically_integrated(), &Sim::new(1)),
        vec![build("Producer"), build("Manufacturer"), build("Trader")]);
}

#[test]
fn the_vertically_integrated_firm_runs_the_chain_stage_by_stage_from_observed_inventory() {
    let seat = |turn| Sim::new(turn).active("Producer", 1).active("Manufacturer", 1).active("Trader", 1);
    // Target 8 GOODS (window 3 holding + 5 chain Turns) needs 32 RAW.
    assert_eq!(run(config::vertically_integrated(), &seat(2)), vec![produce("Producer", "32")]);
    // 32 observed RAW -> 16 PART at 2 RAW each; the pipeline is already full so the Producer idles.
    assert_eq!(run(config::vertically_integrated(), &seat(3).inv(32, 0, 0)), vec![produce("Manufacturer", "16")]);
    // 16 observed PART -> 8 GOODS at 2 PART each.
    assert_eq!(run(config::vertically_integrated(), &seat(5).inv(0, 16, 0)), vec![produce("Trader", "8")]);
}

#[test]
fn the_vertically_integrated_firm_never_buys_from_the_amm_and_starts_no_stage_that_cannot_finish() {
    let seat = |turn| Sim::new(turn).active("Producer", 1).active("Manufacturer", 1).active("Trader", 1);
    for turn in 1..=60u16 {
        for sim in [seat(turn), seat(turn).inv(32, 0, 0), seat(turn).inv(0, 16, 0), seat(turn).inv(8, 8, 8)] {
            for intent in run(config::vertically_integrated(), &sim) {
                assert!(!(intent["type"] == "swap" && intent["direction"] == "buy"), "turn {turn}: {intent}");
            }
        }
    }
    // Turn 57: a Manufacturer job would finish at 59 but the Trader needs 2 more Turns.
    assert!(run(config::vertically_integrated(), &seat(57).inv(32, 0, 0)).is_empty());
}

#[test]
fn a_vertical_raw_job_requires_both_downstream_facilities_to_be_confirmed() {
    let lone = Sim::new(46).active("Producer", 1);
    assert!(run(config::vertically_integrated(), &lone).is_empty());
    let built = lone.active("Manufacturer", 1).active("Trader", 1);
    assert_eq!(run(config::vertically_integrated(), &built), vec![produce("Producer", "32")]);
}

// ---- Determinism and the replica lineup ------------------------------------------------------------------------

fn script(turn: u16) -> Sim {
    let t = u128::from(turn);
    Sim::new(turn).cash(10_000_000 - 90_000 * t).active("Trader", u128::from(turn > 1))
        .inv(0, (t * 3) % 11, (t * 5) % 7)
        .warehouse((t * 5) % 7)
        .pools((4_000 + t, 40_000_000 + 1_000 * t), (1_500 + t, 43_200_000 + 2_000 * t))
}

fn trace(cfg: &config::RetailCfg) -> Vec<Vec<Value>> {
    let mut policy = Retailer::new(cfg.clone());
    (1..=60u16).map(|turn| policy.decide(&script(turn).obs())).collect()
}

#[test]
fn identical_policies_are_deterministic_and_replicas_are_interchangeable() {
    for cfg in [config::trader(), config::online_retailer(), config::physical_retailer(),
        config::mixed_channel_merchant(), config::vertically_integrated(), config::adaptive()] {
        assert_eq!(trace(&cfg), trace(&cfg));
    }
    let replicas: Vec<_> = (0..6).map(|_| trace(&config::mixed_channel_merchant())).collect();
    assert!(replicas.windows(2).all(|pair| pair[0] == pair[1]));
    assert!(replicas[0].iter().any(|turn| !turn.is_empty()), "the replica config must act");
    assert_ne!(trace(&config::trader()), trace(&config::physical_retailer()));
    assert_ne!(trace(&config::mixed_channel_merchant()), trace(&config::online_retailer()));
}

#[test]
fn the_agent_wraps_retail_decisions_in_legal_frames_within_the_limits() {
    let init = wave3::obs::parse_init(&support::init_frame(4, 2)).unwrap();
    let mut agent = Agent::new(init, Box::new(Retailer::new(config::mixed_channel_merchant())));
    let mut match_bytes = 0usize;
    for turn in 1..=60u16 {
        let frames = agent.reply(&turn.to_string(), &script(turn).o);
        assert!(frames.len() <= 4, "turn {turn}");
        assert_eq!(frames.last().unwrap()["type"], "WAIT");
        let bytes: usize = frames.iter().map(|f| serde_json::to_vec(f).unwrap().len()).sum();
        assert!(frames.iter().all(|f| serde_json::to_vec(f).unwrap().len() <= wave3::rules::MAX_MESSAGE_BYTES));
        assert!(bytes <= wave3::rules::MAX_TURN_BYTES);
        match_bytes += bytes;
    }
    assert!(match_bytes <= wave3::rules::MAX_MATCH_BYTES);
}
