//! Wave 3 policy slice A: Idle, BuyAndHold, Producer (RAW) and Manufacturer (PART).
//! Quote values are hand-worked with Python integers (see comments); no policy is claimed to win.
#[path = "../src/wave3/mod.rs"]
#[allow(dead_code)]
mod wave3;
mod support;

use serde_json::{Value, json};
use support::{Sim, types};
use wave3::agent::{Agent, Policy};
use wave3::config;
use wave3::policies::{BuyAndHold, Idle, Seller};

fn swap(pool: &str, direction: &str, amount_in: &str, min_out: &str) -> Value {
    json!({"type": "swap", "pool": pool, "direction": direction, "amountIn": amount_in, "minOut": min_out})
}

// ---- Idle ----------------------------------------------------------------------------------

#[test]
fn idle_emits_exactly_one_legal_wait_every_turn_even_when_everything_is_attractive() {
    let init = wave3::obs::parse_init(&support::init_frame(2, 2)).unwrap();
    let mut agent = Agent::new(init, Box::new(Idle));
    for turn in 1..=60u16 {
        let sim = Sim::new(turn).cash(9_000_000).active("Producer", 1).inv(80, 40, 10)
            .pools((4_000, 40_000_000), (1_500, 43_200_000));
        let frames = agent.reply(&turn.to_string(), &sim.o);
        assert_eq!(frames.len(), 1, "turn {turn}");
        assert_eq!(frames[0], json!({"schemaVersion": "0.9", "type": "WAIT", "id": (16 * u64::from(turn) + 1).to_string(),
            "turn": turn.to_string()}));
    }
}

#[test]
fn a_malformed_observation_is_answered_with_wait_alone_by_every_policy() {
    let init = wave3::obs::parse_init(&support::init_frame(0, 2)).unwrap();
    let mut agent = Agent::new(init, Box::new(Seller::new(config::producer())));
    let mut bad = Sim::new(2).cash(5_000_000).active("Producer", 1).o;
    bad["cashMgc"] = json!(5_000_000);
    let frames = agent.reply("2", &bad);
    assert_eq!(types(&frames), vec!["WAIT"]);
}

// ---- BuyAndHold ----------------------------------------------------------------------------

#[test]
fn buy_and_hold_buys_one_cap_sized_raw_lot_on_turn_one_and_nothing_else() {
    let mut policy = BuyAndHold::new(config::buy_and_hold());
    let intents = policy.decide(&Sim::new(1).obs());
    assert_eq!(intents.len(), 1);
    // 80 RAW at genesis needs at least 818,783 mGC (inverse ceiling); padding that overshoots the 80-unit cap
    // falls back to the exact ceiling.
    assert_eq!(intents[0], swap("RAW", "buy", "818783", "80"));
}

#[test]
fn buy_and_hold_holds_for_ever_whatever_the_prices_do() {
    let mut policy = BuyAndHold::new(config::buy_and_hold());
    for turn in 2..=60u16 {
        // RAW has been held; the pool now pays 20x the genesis price and PART is cheap: a trading policy would act.
        let sim = Sim::new(turn).inv(80, 0, 0).pools((1_500, 90_000_000), (3_000, 20_000_000));
        assert!(policy.decide(&sim.obs()).is_empty(), "turn {turn}: BuyAndHold must never sell, build or produce");
    }
}

#[test]
fn buy_and_hold_retries_an_unfilled_purchase_a_bounded_number_of_times() {
    let mut policy = BuyAndHold::new(config::buy_and_hold());
    let mut counts = Vec::new();
    for turn in 1..=6u16 {
        counts.push(policy.decide(&Sim::new(turn).obs()).len());
    }
    assert_eq!(counts, vec![1, 1, 1, 0, 0, 0], "three tries, then it stops spending attempts");
}

#[test]
fn buy_and_hold_never_spends_below_its_charge_envelope() {
    // 80 RAW cost 818,783 + 1,000 fee. With 820,000 mGC the envelope (80 x 100 holding x 2 Turns = 16,000) is not met.
    let mut policy = BuyAndHold::new(config::buy_and_hold());
    assert!(policy.decide(&Sim::new(1).cash(820_000).obs()).is_empty());
}

// ---- Producer ------------------------------------------------------------------------------

fn producer() -> Seller {
    Seller::new(config::producer())
}

#[test]
fn producer_builds_first_when_the_projected_gain_covers_the_fixed_cost() {
    // 40 RAW sell for 394,863; at an 85% haircut less 220,000 recipe fees, 2,000 fees and 4,000 holding = 109,633 per cycle.
    // 58 cycles x 109,633 is far above 1.5 x (500,000 + 58 x 5,000).
    let mut policy = producer();
    assert_eq!(policy.decide(&Sim::new(1).obs()), vec![json!({"type": "build", "role": "Producer"})]);
    // A second facility is not wanted: one pending facility already meets the target.
    assert!(policy.decide(&Sim::new(2).pending("Producer", 1).obs()).is_empty());
}

#[test]
fn producer_starts_no_facility_after_its_cutoff_or_when_gain_cannot_cover_fixed_costs() {
    assert!(producer().decide(&Sim::new(41).obs()).is_empty(), "after Turn 40 a new facility cannot pay back");
    // RAW at 1,250 mGC per unit cannot cover the 5,500 recipe fee at all.
    let cheap = Sim::new(1).pools((10_000, 12_500_000), (1_500, 43_200_000));
    assert!(producer().decide(&cheap.obs()).is_empty());
}

#[test]
fn producer_produces_the_best_lot_and_defers_the_sale_until_the_output_is_observed() {
    let sim = Sim::new(2).active("Producer", 1);
    assert_eq!(producer().decide(&sim.obs()), vec![json!({"type": "produce", "role": "Producer", "qty": "40"})]);
}

#[test]
fn producer_sells_completed_output_then_starts_the_next_batch_against_the_post_sale_quote() {
    let sim = Sim::new(3).active("Producer", 1).inv(40, 0, 0);
    let intents = producer().decide(&sim.obs());
    // 394,863 mGC x 98% minOut; next batch is quoted after the sale depresses the pool.
    assert_eq!(intents.len(), 2);
    assert_eq!(intents[0], swap("RAW", "sell", "40", "386965"));
    assert_eq!(intents[1], json!({"type": "produce", "role": "Producer", "qty": "40"}));
}

#[test]
fn producer_keeps_output_that_the_pool_would_buy_below_the_final_mark() {
    // Pool pays about 1,240 per RAW; the final mark is 4,000, so selling is a loss: hold, do not produce.
    let sim = Sim::new(10).active("Producer", 1).inv(40, 0, 0).pools((10_000, 12_500_000), (1_500, 43_200_000));
    assert!(producer().decide(&sim.obs()).is_empty());
}

#[test]
fn producer_respects_the_turn_60_completion_boundary_and_liquidates_at_the_end() {
    let at_59 = Sim::new(59).active("Producer", 1);
    assert_eq!(types(&producer().decide(&at_59.obs())), vec!["produce"], "59 + 1 = 60 completes");
    let at_60 = Sim::new(60).active("Producer", 1).inv(40, 0, 0);
    let intents = producer().decide(&at_60.obs());
    assert_eq!(types(&intents), vec!["swap"], "Turn 60: sell what is held, start nothing, build nothing");
}

#[test]
fn producer_cadence_follows_the_attempt_budget() {
    // 50 attempts: 48 spendable / 2 per cycle = 24 cycles over 58 start Turns => one cycle every 3 Turns.
    let mut policy = producer();
    let facility = |turn: u16| Sim::new(turn).attempts(50).active("Producer", 1);
    assert_eq!(types(&policy.decide(&facility(2).obs())), vec!["produce"]);
    assert_eq!(types(&policy.decide(&facility(3).inv(40, 0, 0).obs())), vec!["swap"], "sells, no new batch yet");
    assert!(policy.decide(&facility(4).obs()).is_empty());
    assert_eq!(types(&policy.decide(&facility(5).obs())), vec!["produce"]);
    // With 180 attempts the same policy starts a batch every Turn.
    let mut rich = producer();
    let rich_facility = |turn: u16| Sim::new(turn).attempts(180).active("Producer", 1);
    assert_eq!(types(&rich.decide(&rich_facility(2).obs())), vec!["produce"]);
    assert_eq!(types(&rich.decide(&rich_facility(3).obs())), vec!["produce"]);
}

#[test]
fn producer_never_plans_more_than_the_attempts_left() {
    let sim = Sim::new(3).attempts(2).active("Producer", 1).inv(40, 0, 0);
    let intents = producer().decide(&sim.obs());
    assert_eq!(types(&intents), vec!["swap"], "two attempts: the reserve of two stays unspent for the sale");
}

// ---- Manufacturer --------------------------------------------------------------------------

fn manufacturer() -> Seller {
    Seller::new(config::manufacturer())
}

#[test]
fn manufacturer_waits_when_the_integer_quotes_lose_money_even_before_any_haircut() {
    // Genesis: 24 PART sell for 678,306; 48 RAW cost at least 487,292 and the recipe fee is 228,000 => -37,000 before
    // action fees. The policy has nothing to do on any Turn, which is a finding about P20 genesis quotes.
    let mut policy = manufacturer();
    for turn in [1u16, 2, 10, 30] {
        assert!(policy.decide(&Sim::new(turn).obs()).is_empty(), "turn {turn}");
        let active = Sim::new(turn).active("Manufacturer", 1);
        assert!(policy.decide(&active.obs()).is_empty(), "turn {turn} with a facility");
    }
}

#[test]
fn manufacturer_commits_only_when_a_higher_raw_input_cost_does_not_remove_the_margin() {
    // Cheap RAW (12,000 units at 40,000,000 mGC): 48 RAW cost 161,126, so the PART lot nets a positive margin.
    let cheap = |turn: u16| Sim::new(turn).pools((12_000, 40_000_000), (1_500, 43_200_000));
    assert_eq!(manufacturer().decide(&cheap(1).obs()), vec![json!({"type": "build", "role": "Manufacturer"})]);
    // The same Observation with RAW at genesis price removes the margin and with it the build.
    assert!(manufacturer().decide(&Sim::new(1).obs()).is_empty());
}

#[test]
fn manufacturer_buys_inputs_but_produces_only_from_observed_stock() {
    let cheap = |turn: u16| Sim::new(turn).pools((12_000, 40_000_000), (1_500, 43_200_000)).active("Manufacturer", 1);
    // No RAW held: one RAW buy for the 48 units a full 24-unit lot needs, and no produce backed by unconfirmed units.
    let intents = manufacturer().decide(&cheap(5).obs());
    assert_eq!(types(&intents), vec!["swap"], "{intents:?}");
    assert_eq!(intents[0]["pool"], "RAW");
    assert_eq!(intents[0]["direction"], "buy");
    assert_eq!(intents[0]["minOut"], "48");
    // RAW observed in inventory: produce the PART lot.
    let held = cheap(6).inv(48, 0, 0);
    let produced = manufacturer().decide(&held.obs());
    assert_eq!(produced[0], json!({"type": "produce", "role": "Manufacturer", "qty": "24"}));
    assert!(produced[1..].iter().all(|i| i["type"] == "swap" && i["pool"] == "RAW" && i["direction"] == "buy"),
        "the only other intent allowed is the RAW purchase for the next batch: {produced:?}");
    // Finished PART is sold (678,306 > 24 x 10,000 mark + fee).
    let done = cheap(8).inv(0, 24, 0);
    let sold = manufacturer().decide(&done.obs());
    assert_eq!(sold[0]["pool"], "PART");
    assert_eq!(sold[0]["direction"], "sell");
    assert_eq!(sold[0]["amountIn"], "24");
}

#[test]
fn manufacturer_job_boundaries_turn_58_may_finish_at_60_and_turn_59_starts_nothing() {
    let cheap = |turn: u16| Sim::new(turn).pools((12_000, 40_000_000), (1_500, 43_200_000)).active("Manufacturer", 1);
    assert_eq!(types(&manufacturer().decide(&cheap(58).inv(48, 0, 0).obs())), vec!["produce"]);
    assert!(!types(&manufacturer().decide(&cheap(59).inv(48, 0, 0).obs())).contains(&"produce".to_owned()));
    // A RAW purchase at Turn 58 could only be produced at Turn 59, which is too late: buy by Turn 57 only.
    assert_eq!(types(&manufacturer().decide(&cheap(57).obs())), vec!["swap"]);
    assert!(manufacturer().decide(&cheap(58).obs()).is_empty());
}
