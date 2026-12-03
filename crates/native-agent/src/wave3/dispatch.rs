use serde_json::{Value, json};

use super::agent::Policy;
use super::config::{self, RetailCfg, SellerCfg, Supply};
use super::policies::{BuyAndHold, Idle, Retailer, Seller};
use super::rules;

pub const SELECTOR_ENV: &str = "AGENTCAPITAL_CAL_POLICY";
pub const DISPATCH: &str = "NATIVE_EXECUTABLE_ENV_SELECT_V1";

#[derive(Clone, Copy)]
enum Strategy {
    Idle,
    BuyAndHold,
    Seller(fn() -> SellerCfg),
    Retailer(fn() -> RetailCfg),
}

pub struct Spec {
    pub selector: &'static str,
    pub role: &'static str,
    strategy: Strategy,
}

use Strategy::{Retailer as Retail, Seller as Upstream};

const SPECS: [Spec; 13] = [
    Spec::new("adaptive", "ADAPTIVE", Retail(config::adaptive)),
    Spec::new("buy_and_hold", "BUY_AND_HOLD", Strategy::BuyAndHold),
    Spec::new("idle", "IDLE", Strategy::Idle),
    Spec::new("manufacturer", "MANUFACTURER", Upstream(config::manufacturer)),
    Spec::new("mixed_channel_merchant", "MIXED_CHANNEL_MERCHANT", Retail(config::mixed_channel_merchant)),
    Spec::new("mixed_retailer", "MIXED_RETAILER", Retail(config::mixed_retailer)),
    Spec::new("online_retailer", "ONLINE_RETAILER", Retail(config::online_retailer)),
    Spec::new("part_producer", "PART_PRODUCER", Upstream(config::manufacturer)),
    Spec::new("physical_retailer", "PHYSICAL_RETAILER", Retail(config::physical_retailer)),
    Spec::new("producer", "PRODUCER", Upstream(config::producer)),
    Spec::new("raw_producer", "RAW_PRODUCER", Upstream(config::producer)),
    Spec::new("trader", "TRADER", Retail(config::trader)),
    Spec::new("vertically_integrated", "VERTICALLY_INTEGRATED", Retail(config::vertically_integrated)),
];

const ORDINARY: [&str; 6] = ["idle", "buy_and_hold", "producer", "manufacturer", "trader", "adaptive"];
const HETEROGENEOUS: [&str; 6] = [
    "idle", "raw_producer", "part_producer", "physical_retailer", "online_retailer", "mixed_channel_merchant",
];
const REPLICAS: [&str; 6] = ["mixed_retailer"; 6];

impl Spec {
    const fn new(selector: &'static str, role: &'static str, strategy: Strategy) -> Self {
        Self { selector, role, strategy }
    }

    pub fn policy(&self) -> Box<dyn Policy> {
        match self.strategy {
            Strategy::Idle => Box::new(Idle),
            Strategy::BuyAndHold => Box::new(BuyAndHold::new(config::buy_and_hold())),
            Upstream(cfg) => Box::new(Seller::new(cfg())),
            Retail(cfg) => Box::new(Retailer::new(cfg())),
        }
    }

    pub fn configuration(&self) -> Value {
        let strategy = match self.strategy {
            Strategy::Idle => json!({"kind":"idle"}),
            Strategy::BuyAndHold => {
                let c = config::buy_and_hold();
                json!({"kind":"buy_and_hold", "holdQty":c.hold_qty.to_string(), "maxTries":c.max_tries,
                    "cashHorizon":"match_end", "stopAfterObservedRaw":true})
            }
            Upstream(cfg) => seller_config(cfg()),
            Retail(cfg) => retail_config(cfg()),
        };
        json!({
            "configVersion":config::CONFIG_VERSION,
            "rulesetSha256":rules::RULESET_SHA256,
            "protocol":"0.9",
            "policyId":self.selector,
            "calibrationRole":self.role,
            "dispatchMechanism":DISPATCH,
            "selectorEnvironment":SELECTOR_ENV,
            "selectorValue":self.selector,
            "planningEndTurn":rules::TURNS,
            "baseChargeHorizonTurns":2,
            "swapToleranceBps":200,
            "forecastEnabled":false,
            "strategy":strategy,
        })
    }
}

fn seller_config(c: SellerCfg) -> Value {
    json!({"kind":"seller", "role":c.role.name(), "facilities":c.facilities.to_string(),
        "buildCutoffTurn":c.build_cutoff_turn, "haircutBps":c.haircut_bps.to_string(),
        "minUnitNetMgc":c.min_unit_net_mgc.to_string(), "fixedCoverBps":c.fixed_cover_bps.to_string(),
        "reserveAttempts":c.reserve_attempts.to_string(), "terminalTurn":c.terminal_turn,
        "tieRules":["maximum_projected_lot_gain", "smaller_lot"]})
}

fn retail_config(c: RetailCfg) -> Value {
    let adapt = c.adapt.as_ref().map(|a| json!({
        "reviewEveryTurns":a.review_every, "stepTicks":a.step_ticks.to_string(),
        "raiseAtOrAboveSellThroughMilli":a.raise_above_milli.to_string(),
        "lowerBelowSellThroughMilli":a.lower_below_milli.to_string(),
        "window":a.window, "priorMilli":a.prior_milli.to_string(),
        "priorWeight":a.prior_weight.to_string(), "minMarginMgc":a.min_margin_mgc.to_string(),
    }));
    let upstream = c.flexible_supply.then(|| [seller_config(config::producer()), seller_config(config::manufacturer())]);
    json!({"kind":"retailer", "online":c.online.map(|(ask, target)| json!({
            "initialAskMgc":ask.to_string(),"initialTargetQty":target.to_string()})),
        "stores":c.stores, "storeInitialAskMgc":c.store_ask.to_string(),
        "storeInitialTargetQty":c.store_target.to_string(), "facilities":c.facilities.to_string(),
        "supply": if c.supply == Supply::Amm {"PART_AMM"} else {"INTEGRATED"},
        "flexibleSupply":c.flexible_supply, "upstreamAlternatives":upstream,
        "minUnitMarginMgc":c.min_unit_margin_mgc.to_string(), "minLot":c.min_lot.to_string(),
        "salesPriorMilli":c.sales_prior_milli.to_string(), "fixedCoverBps":c.fixed_cover_bps.to_string(),
        "buildCutoffTurn":c.build_cutoff_turn, "reserveAttempts":c.reserve_attempts.to_string(),
        "holdingTurns":c.holding_turns.to_string(), "adaptivePricing":adapt,
        "coverageWindowLeadTurns":{"partAmm":2,"integrated":5},
        "buildFirstSaleLeadTurns":{"partAmm":4,"integrated":6},
        "additionalChannelRateBps":5000,
        "priceCutProjectedIncrementalUnits":1,
        "physicalRivalMaxManhattanDistance":(2 * rules::TRAVEL_LIMIT).to_string(),
        "ties":{"site":["higher_catchment","lower_numeric_site_id"],
            "listing":["maximum_net_contribution","lower_setup_cost","store_then_online"],
            "lots":["largest_funded_profitable_lot"], "upstream":["greater_gain","raw_then_part"],
            "supply":["greater_gain","existing_integrated_then_part_amm"]}})
}

pub fn spec(selector: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.selector == selector)
}

/// Inspection mode exposes the exact settings of the compiled factories. It never opens a Match.
pub fn catalog() -> Value {
    json!({
        "configurations":SPECS.iter().map(Spec::configuration).collect::<Vec<_>>(),
        "lineups":[
            {"lineupId":"heterogeneous","slots":HETEROGENEOUS},
            {"lineupId":"ordinary","slots":ORDINARY},
            {"lineupId":"replicas","slots":REPLICAS},
        ],
    })
}
