//! Wave 3 planner slice: the funded, attempt-aware, simulated order book shared by every policy.
#[path = "../src/wave3/mod.rs"]
#[allow(dead_code)]
mod wave3;
mod support;

use serde_json::json;
use support::Sim;
use wave3::amm::Reject;
use wave3::book::{Book, Refuse};
use wave3::obs::OutletKey;
use wave3::rules::Role;

fn book(sim: &Sim) -> Book {
    Book::from_obs(&sim.obs())
}

#[test]
fn build_charges_fee_and_cost_and_reserves_the_upkeep_envelope_to_the_mgc() {
    // Envelope after building: Turn-end due 0 (no active facility), next Turn due 5,000 (the pending upkeep).
    let mut ok = book(&Sim::new(1).cash(506_000));
    assert_eq!(ok.build(Role::Producer), Ok(()));
    assert_eq!(ok.cash, 5_000);
    assert_eq!(ok.pending[0], 1);
    assert_eq!(ok.intents, vec![json!({"type": "build", "role": "Producer"})]);
    assert_eq!(ok.envelope(), 5_000);
    let mut short = book(&Sim::new(1).cash(505_999));
    assert_eq!(short.build(Role::Producer), Err(Refuse::Unfunded));
    assert!(short.intents.is_empty() && short.cash == 505_999 && short.pending[0] == 0, "a refusal changes nothing");
}

#[test]
fn facility_limit_counts_active_and_pending() {
    let mut b = book(&Sim::new(5).active("Producer", 2).pending("Producer", 1));
    assert_eq!(b.build(Role::Producer), Err(Refuse::Limit));
    assert_eq!(b.build(Role::Trader), Ok(()));
}

#[test]
fn slots_and_attempts_are_reserved_before_anything_is_spent() {
    let mut b = book(&Sim::new(1).attempts(3));
    b.attempt_reserve = 3;
    assert_eq!(b.build(Role::Producer), Err(Refuse::NoAttempts));
    b.attempt_reserve = 2;
    assert_eq!(b.build(Role::Producer), Ok(()));
    assert_eq!(b.attempts_left, 2);
    assert_eq!(b.build(Role::Manufacturer), Err(Refuse::NoAttempts), "the reserve must stay unspent");

    let mut three = book(&Sim::new(1));
    assert_eq!(three.build(Role::Producer), Ok(()));
    assert_eq!(three.build(Role::Manufacturer), Ok(()));
    assert_eq!(three.build(Role::Trader), Ok(()));
    assert_eq!(three.slots_left, 0);
    assert_eq!(three.configure(OutletKey::Online, 120_000, 6), Err(Refuse::NoSlot), "three economic intents per Turn");
    assert_eq!(three.intents.len(), 3);
}

#[test]
fn produce_follows_the_engine_validation_chain() {
    let ready = || Sim::new(10).cash(5_000_000).active("Trader", 1).inv(0, 24, 0);
    let mut b = book(&ready());
    assert_eq!(b.produce(Role::Trader, 13), Err(Refuse::Capacity));
    assert_eq!(b.produce(Role::Trader, 12), Ok(()));
    assert_eq!(b.intents, vec![json!({"type": "produce", "role": "Trader", "qty": "12"})]);
    assert_eq!(b.cash, 5_000_000 - 1_000 - 78_000, "fee plus 12 x 6,500");
    assert_eq!((b.inv[1], b.cap_left[2], b.in_flight[2]), (0, 0, 12), "inputs consumed, capacity and in-flight used");
    assert_eq!(b.jobs.last(), Some(&(12, Role::Trader, 12)), "completes at START of Turn 12");
    assert_eq!(b.produce(Role::Trader, 1), Err(Refuse::Capacity));

    let mut b = book(&ready().job("Trader", 12, 9, 11).job("Trader", 12, 9, 11).capacity_left("Trader", 12));
    assert_eq!(b.produce(Role::Trader, 1), Err(Refuse::InFlight), "24 already in flight");

    assert_eq!(book(&Sim::new(10).pending("Producer", 1)).produce(Role::Producer, 1), Err(Refuse::NoFacility));
    assert_eq!(book(&ready().inv(0, 23, 0)).produce(Role::Trader, 12), Err(Refuse::InsufficientInput));
    // Cost must be affordable with the envelope reserved.
    let poor = Sim::new(10).cash(80_000).active("Trader", 1).inv(0, 24, 0);
    assert_eq!(book(&poor).produce(Role::Trader, 12), Err(Refuse::Unfunded));
}

#[test]
fn nothing_is_started_that_cannot_complete_by_turn_60() {
    let late = |turn: u16, role: &str, input: (u128, u128)| {
        let sim = Sim::new(turn).cash(5_000_000).active(role, 1).inv(input.0, input.1, 0);
        let mut b = book(&sim);
        b.produce(match role { "Producer" => Role::Producer, "Manufacturer" => Role::Manufacturer, _ => Role::Trader }, 1)
    };
    assert_eq!(late(59, "Producer", (0, 0)), Ok(()), "RAW lasts 1 Turn: 59 + 1 = 60");
    assert_eq!(late(60, "Producer", (0, 0)), Err(Refuse::TooLate));
    assert_eq!(late(58, "Manufacturer", (2, 0)), Ok(()), "PART lasts 2 Turns: 58 + 2 = 60");
    assert_eq!(late(59, "Manufacturer", (2, 0)), Err(Refuse::TooLate));
    assert_eq!(late(58, "Trader", (0, 2)), Ok(()));
    assert_eq!(late(59, "Trader", (0, 2)), Err(Refuse::TooLate));
}

#[test]
fn a_purchase_is_not_an_input_until_it_is_observed_unless_the_plan_opts_in() {
    let sim = Sim::new(10).cash(5_000_000).active("Trader", 1);
    let mut strict = book(&sim);
    let fill = strict.buy(1, 24).unwrap();
    assert_eq!(strict.unconfirmed[1], fill.amount_out);
    assert_eq!(strict.inv[1], 0, "unconfirmed fills never enter confirmed inventory");
    assert_eq!(strict.produce(Role::Trader, 12), Err(Refuse::InsufficientInput));

    let mut dependent = book(&sim);
    dependent.same_turn_dependent = true;
    dependent.buy(1, 24).unwrap();
    assert_eq!(dependent.produce(Role::Trader, 12), Ok(()), "deliberately planned, funded dependent chain");
}

#[test]
fn buy_pays_the_padded_inverse_ceiling_and_asks_for_at_least_the_planned_units() {
    let mut b = book(&Sim::new(10).cash(5_000_000));
    let fill = b.buy(1, 24).unwrap();
    assert!(fill.amount_in >= 704_553 && fill.amount_in <= 718_645, "{fill:?}");
    assert!(fill.amount_out >= 24 && fill.amount_out <= 40);
    assert_eq!(b.cash, 5_000_000 - 1_000 - fill.amount_in);
    assert_eq!(b.pools[1], fill.next);
    assert_eq!(b.intents, vec![json!({"type": "swap", "pool": "PART", "direction": "buy",
        "amountIn": fill.amount_in.to_string(), "minOut": "24"})]);
    // The 2,000 GC maximum buy input is enforced (40 PART is the output cap; 41 units exceed it).
    assert_eq!(book(&Sim::new(10)).buy(1, 41), Err(Refuse::Quote(Reject::OutputQtyCap)));
}

#[test]
fn sell_proceeds_are_conditional_and_never_fund_a_later_action() {
    let sim = Sim::new(10).cash(20_000).inv(80, 0, 0);
    let mut b = book(&sim);
    assert_eq!(b.sell(0, 80, 0), Ok(782_006));
    assert_eq!(b.intents, vec![json!({"type": "swap", "pool": "RAW", "direction": "sell", "amountIn": "80",
        "minOut": "766365"})]);
    assert_eq!(b.cash, 19_000, "only the Action fee is certain");
    assert_eq!(b.conditional_cash_in, 782_006);
    assert_eq!((b.inv[0], b.sold_pending[0]), (0, 80));
    assert_eq!(b.build(Role::Producer), Err(Refuse::Unfunded), "782,006 mGC of proceeds are not spendable");
}

#[test]
fn sell_checks_inventory_minimum_net_and_both_reserve_legs() {
    let mut b = book(&Sim::new(10).inv(5, 0, 0));
    assert_eq!(b.sell(0, 10, 0), Err(Refuse::Inventory));
    let mut b = book(&Sim::new(10).inv(100, 0, 0));
    assert_eq!(b.sell(0, 80, 800_000), Err(Refuse::Unprofitable), "782,006 is below the required net");
    assert_eq!(b.sell(0, 81, 0), Err(Refuse::Quote(Reject::QtyCap)));
    let mut edge = book(&Sim::new(10).inv(10, 0, 0).pools((16_000, 160_000_000), (1_500, 43_200_000)));
    assert_eq!(edge.sell(0, 10, 0), Err(Refuse::Quote(Reject::ReserveBound)), "RAW quantity above 16,000");
    let mut part = book(&Sim::new(10).inv(0, 40, 0).pools((4_000, 40_000_000), (1_000, 11_000_000)));
    assert_eq!(part.sell(1, 40, 0), Err(Refuse::Quote(Reject::ReserveBound)), "PART cash below 10,800,000");
    assert!(part.intents.is_empty());
}

#[test]
fn two_swaps_in_one_pool_are_quoted_against_the_first_swaps_post_state() {
    let mut b = book(&Sim::new(10).cash(5_000_000).inv(80, 0, 0));
    let first = b.sell(0, 40, 0).unwrap();
    let second = b.sell(0, 40, 0).unwrap();
    assert_eq!(first, 394_863);
    assert!(second < first, "the second sale sees the depressed RAW price: {second}");
}

#[test]
fn envelope_counts_upkeep_store_upkeep_and_holding_for_this_turn_and_the_next() {
    // Active Trader and an activated store, holding RAW 10 / PART 20 / GOODS 8: 1,000 + 2,500 + 1,800 holding.
    let sim = Sim::new(10).cash(25_200).active("Trader", 1).inv(10, 20, 8).warehouse(3).store(4, "ACTIVE", 120_000, 5, 5);
    let b = book(&sim);
    assert_eq!(b.envelope(), 2 * (5_000 + 1_800 + 5_300));
    // A completing job adds next Turn's holding: 6 GOODS x 225.
    let with_job = book(&sim.clone().job("Trader", 6, 9, 11));
    assert_eq!(with_job.envelope(), 2 * (5_000 + 1_800 + 5_300) + 6 * 225);
    // Boundary: a bare reconfiguration costs only the 1,000 mGC fee and must leave cash >= envelope.
    let mut exact = book(&sim);
    assert_eq!(exact.configure(OutletKey::Store(4), 119_000, 5), Ok(()));
    assert_eq!(exact.cash, 24_200);
    let mut one_short = book(&sim.clone().cash(25_199));
    assert_eq!(one_short.configure(OutletKey::Store(4), 119_000, 5), Err(Refuse::Unfunded));
}

#[test]
fn a_pending_store_is_due_upkeep_only_from_the_next_turn() {
    let mut b = book(&Sim::new(5).cash(1_000_000));
    assert_eq!(b.open_store(4, 120_000, 6), Ok(()));
    assert_eq!(b.cash, 1_000_000 - 1_000 - 210_000);
    assert_eq!(b.envelope(), 1_800, "Turn-end due 0; next Turn due 1,800");
    assert_eq!(b.intents, vec![json!({"type": "open_retail_store", "siteId": "4", "askMgc": "120000",
        "stockTargetQty": "6"})]);
}

#[test]
fn listings_follow_the_engine_rules() {
    let mut b = book(&Sim::new(5).cash(1_000_000));
    // First online configuration costs 80,000 even at target zero; later ones only the fee.
    assert_eq!(b.configure(OutletKey::Online, 120_000, 0), Ok(()));
    assert_eq!(b.cash, 1_000_000 - 1_000 - 80_000);
    assert_eq!(b.intents[0], json!({"type": "configure_sales", "outlet": {"channel": "ONLINE"},
        "askMgc": "120000", "stockTargetQty": "0"}));
    assert_eq!(b.configure(OutletKey::Online, 121_000, 6), Ok(()));
    assert_eq!(b.cash, 1_000_000 - 2_000 - 80_000, "no second setup charge");
    // Illegal listings are refused before any attempt is planned.
    let mut c = book(&Sim::new(5).cash(1_000_000));
    assert_eq!(c.configure(OutletKey::Online, 120_500, 6), Err(Refuse::Params), "tick");
    assert_eq!(c.configure(OutletKey::Online, 19_000, 6), Err(Refuse::Params), "below minimum");
    assert_eq!(c.configure(OutletKey::Online, 201_000, 6), Err(Refuse::Params), "above maximum");
    assert_eq!(c.configure(OutletKey::Online, 120_000, 31), Err(Refuse::Params), "target above 30");
    assert_eq!(c.configure(OutletKey::Store(3), 120_000, 6), Err(Refuse::Params), "no such own store");
    assert!(c.intents.is_empty());
    // Two stores at most, never the same site twice.
    let mut d = book(&Sim::new(5).cash(2_000_000).store(1, "ACTIVE", 120_000, 0, 6));
    assert_eq!(d.open_store(1, 120_000, 6), Err(Refuse::Limit));
    assert_eq!(d.open_store(2, 120_000, 6), Ok(()));
    assert_eq!(d.open_store(3, 120_000, 6), Err(Refuse::Limit));
}
