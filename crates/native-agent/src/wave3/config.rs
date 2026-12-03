//! Exact, versioned development configurations (`CONFIG_VERSION`). These are development candidates, not
//! frozen settings: every number a policy uses that is not a P20 constant lives here, and the canonical
//! JSON of this table is the recorded configuration whose digest is part of the policy identity.
use super::rules::Role;

pub const CONFIG_VERSION: &str = "w3-dev-2";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuyHoldCfg {
    /// RAW units bought once, then held to the end (the retained Baseline: buy RAW once, never produce).
    pub hold_qty: u128,
    /// Total swap attempts spent trying to obtain the first fill.
    pub max_tries: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SellerCfg {
    pub role: Role,
    pub facilities: u128,
    pub build_cutoff_turn: u16,
    /// Conservative haircut applied to own-simulated AMM sale proceeds, in basis points of the quote.
    pub haircut_bps: u128,
    /// Required net gain per unit (mGC) over not producing, after recipe fee, action fees and holding.
    pub min_unit_net_mgc: u128,
    /// Fixed costs (facility + upkeep) must be recovered by this multiple of projected net gain, in bps.
    pub fixed_cover_bps: u128,
    /// Attempts never spent on starting new production cycles; kept for selling and liquidation.
    pub reserve_attempts: u128,
    /// From this Turn on, leftovers are liquidated when the net AMM proceeds beat the final mark.
    pub terminal_turn: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Supply {
    /// Buy PART from the AMM; produce GOODS only.
    Amm,
    /// Own Producer, Manufacturer and Trader facilities; no AMM buys.
    Integrated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdaptCfg {
    /// Review cadence in Turns; a review also needs a full window of uncensored samples.
    pub review_every: u16,
    pub step_ticks: u128,
    /// Minimum uncensored sell-through for a price increase.
    pub raise_above_milli: u128,
    /// Sell-through below this ratio (per mille of pre-sale stock) over the window lowers the ask.
    pub lower_below_milli: u128,
    /// Unconstrained samples required in the window before a price cut.
    pub window: usize,
    /// Prior sales per outlet per Turn (x1000) and its pseudo-sample weight in the rolling mean.
    pub prior_milli: u128,
    pub prior_weight: u128,
    /// The ask never falls below unit cost plus this margin.
    pub min_margin_mgc: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetailCfg {
    pub online: Option<(u128, u128)>,
    pub stores: u8,
    pub store_ask: u128,
    pub store_target: u128,
    pub facilities: u128,
    pub supply: Supply,
    /// Compare funded upstream, purchased-input and integrated plans.
    pub flexible_supply: bool,
    pub min_unit_margin_mgc: u128,
    pub min_lot: u128,
    /// Expected unit sales per outlet per Turn, per mille (a fixed prior; forecast is disabled in P20).
    pub sales_prior_milli: u128,
    pub fixed_cover_bps: u128,
    pub build_cutoff_turn: u16,
    pub reserve_attempts: u128,
    /// Turns of holding charges included in unit cost.
    pub holding_turns: u128,
    pub adapt: Option<AdaptCfg>,
}

pub fn buy_and_hold() -> BuyHoldCfg {
    BuyHoldCfg { hold_qty: 80, max_tries: 3 }
}

pub fn producer() -> SellerCfg {
    SellerCfg { role: Role::Producer, facilities: 1, build_cutoff_turn: 40, haircut_bps: 8_500,
        min_unit_net_mgc: 500, fixed_cover_bps: 15_000, reserve_attempts: 2, terminal_turn: 58 }
}

pub fn manufacturer() -> SellerCfg {
    SellerCfg { role: Role::Manufacturer, facilities: 1, build_cutoff_turn: 40, haircut_bps: 8_500,
        min_unit_net_mgc: 1_000, fixed_cover_bps: 15_000, reserve_attempts: 3, terminal_turn: 58 }
}

fn retail_base() -> RetailCfg {
    RetailCfg { online: None, stores: 0, store_ask: 120_000, store_target: 6, facilities: 1, supply: Supply::Amm,
        flexible_supply: false, min_unit_margin_mgc: 15_000, min_lot: 3, sales_prior_milli: 1_000, fixed_cover_bps: 15_000,
        build_cutoff_turn: 45, reserve_attempts: 3, holding_turns: 3, adapt: None }
}

/// The ordinary Trader: one standing ONLINE listing at the retained V7 lineage values (ask 115,000, target 6).
pub fn trader() -> RetailCfg {
    RetailCfg { online: Some((115_000, 6)), ..retail_base() }
}

pub fn online_retailer() -> RetailCfg {
    RetailCfg { online: Some((120_000, 8)), min_lot: 2, ..retail_base() }
}

pub fn physical_retailer() -> RetailCfg {
    RetailCfg { stores: 1, store_ask: 120_000, store_target: 8, min_lot: 2, ..retail_base() }
}

pub fn mixed_channel_merchant() -> RetailCfg {
    RetailCfg { online: Some((120_000, 6)), stores: 1, store_ask: 120_000, store_target: 6, min_lot: 2,
        ..retail_base() }
}

pub fn vertically_integrated() -> RetailCfg {
    RetailCfg { stores: 1, store_ask: 120_000, store_target: 8, supply: Supply::Integrated, min_lot: 2,
        reserve_attempts: 4, fixed_cover_bps: 12_500, ..retail_base() }
}

pub fn adaptive() -> RetailCfg {
    RetailCfg {
        flexible_supply: true,
        adapt: Some(AdaptCfg { review_every: 3, step_ticks: 2, raise_above_milli: 650, lower_below_milli: 250,
            window: 2, prior_milli: 1_000, prior_weight: 2, min_margin_mgc: 8_000 }),
        ..mixed_channel_merchant()
    }
}

pub fn mixed_retailer() -> RetailCfg {
    RetailCfg { flexible_supply: false, ..adaptive() }
}
