#[path = "../src/wave3/mod.rs"]
mod wave3;
mod support;

use serde_json::{Value, json};
use support::Sim;
use wave3::{agent::Policy, config, policies::Retailer};

fn stocked(turn: u16, quantity: u128) -> Sim {
    Sim::new(turn)
        .active("Trader", 1)
        .inv(0, 0, quantity)
        .store(8, "ACTIVE", 120_000, 0, 6)
        .online("ACTIVE", 120_000, quantity, 6)
}

fn price_edits(intents: &[Value]) -> Vec<&Value> {
    intents.iter().filter(|action| action["type"] == "configure_sales").collect()
}

#[test]
fn adaptive_reprices_on_reconciled_own_stagnation_and_supported_rival_ask() {
    let history = |rival: bool| {
        let mut agent = Retailer::new(config::adaptive());
        let mut fixed = Retailer::new(config::mixed_channel_merchant());
        let mut result = Vec::new();
        for turn in 1..=3 {
            let state = Sim::new(turn)
                .active("Trader", 1)
                .inv(0, 0, 6)
                .online("ACTIVE", 120_000, 6, 6);
            // No site is available for an adaptive expansion during the estimator fixture.
            let mut state = state.edit(|o| o["eligibleSites"] = json!([]));
            if turn > 1 {
                state = state.sales((0, None, None), (3, Some(116_000), Some(118_000)));
                if rival {
                    state = state.rival_online(3, 118_000);
                }
            }
            assert!(price_edits(&fixed.decide(&state.obs())).is_empty());
            result = agent.decide(&state.obs());
        }
        result
    };
    let pricing = history(true);
    assert!(price_edits(&pricing).iter().any(|a| a["outlet"]["channel"] == "ONLINE" && a["askMgc"] == "118000"), "{pricing:?}");
    assert!(price_edits(&history(false)).is_empty());
    assert_eq!(pricing, history(true));
}

#[test]
fn adaptive_skips_censored_and_unreconciled_samples() {
    for unresolved in [false, true] {
        let mut agent = Retailer::new(config::adaptive());
        for turn in 1..=3 {
            let stock = if turn == 1 { 6 } else { 0 };
            let mut state = stocked(turn, stock);
            if turn > 1 {
                state = state.sales((0, None, None), (6, Some(115_000), Some(120_000)))
                    .rival_online(3, 118_000);
            }
            if unresolved && turn == 2 {
                state = state.warehouse(5).inv(0, 0, 5);
            }
            assert!(price_edits(&agent.decide(&state.obs())).is_empty());
        }
    }
}

#[test]
fn adaptive_switches_capital_from_retail_to_part_when_part_becomes_expensive() {
    let initial = Sim::new(1);
    let expensive = Sim::new(1).pools((4_000, 40_000_000), (400, 60_000_000));
    let choose = |obs: &Sim| Retailer::new(config::adaptive()).decide(&obs.obs());
    assert!(choose(&initial).contains(&json!({"type":"build","role":"Trader"})));
    assert_eq!(choose(&expensive), vec![json!({"type":"build","role":"Manufacturer"})]);
}
