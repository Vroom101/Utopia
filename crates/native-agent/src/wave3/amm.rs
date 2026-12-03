//! Integer constant-product AMM quotes with the exact engine semantics (`actions.rs::swap`).
//!
//! Validation order matches the Engine: PARAMS, QTY_CAP (sell) or INPUT_CAP (buy), ZERO_OUTPUT,
//! OUTPUT_QTY_CAP (buy), RESERVE_BOUND (both post-swap legs, inclusive). The Seat-balance and
//! `minOut` checks belong to the caller.
use super::rules::{FEE_DENOMINATOR, FEE_MULTIPLIER, PoolRules};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserves {
    pub qty: u128,
    pub cash: u128,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    Params,
    QtyCap,
    InputCap,
    ZeroOutput,
    OutputQtyCap,
    ReserveBound,
    Overflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fill {
    pub amount_in: u128,
    pub amount_out: u128,
    pub next: Reserves,
}

fn mul(a: u128, b: u128) -> Result<u128, Reject> {
    a.checked_mul(b).ok_or(Reject::Overflow)
}

/// `floor(997 * amountIn * reserveOut / (1000 * reserveIn + 997 * amountIn))`.
pub fn out_for(reserve_in: u128, reserve_out: u128, amount_in: u128) -> Result<u128, Reject> {
    let effective = mul(amount_in, FEE_MULTIPLIER)?;
    let denominator = mul(reserve_in, FEE_DENOMINATOR)?.checked_add(effective).ok_or(Reject::Overflow)?;
    Ok(mul(effective, reserve_out)? / denominator)
}

fn within(rules: &PoolRules, next: Reserves) -> bool {
    (rules.min_qty..=rules.max_qty).contains(&next.qty) && (rules.min_cash..=rules.max_cash).contains(&next.cash)
}

/// Sell `units` of the resource for mGC (exact input).
pub fn sell(rules: &PoolRules, reserves: Reserves, units: u128) -> Result<Fill, Reject> {
    if units == 0 {
        return Err(Reject::Params);
    }
    if units > rules.swap_qty_cap {
        return Err(Reject::QtyCap);
    }
    let out = out_for(reserves.qty, reserves.cash, units)?;
    if out == 0 {
        return Err(Reject::ZeroOutput);
    }
    let next = Reserves {
        qty: reserves.qty.checked_add(units).ok_or(Reject::Overflow)?,
        cash: reserves.cash.checked_sub(out).ok_or(Reject::Overflow)?,
    };
    if !within(rules, next) {
        return Err(Reject::ReserveBound);
    }
    Ok(Fill { amount_in: units, amount_out: out, next })
}

/// Spend `cash_in` mGC on the resource (exact input).
pub fn buy(rules: &PoolRules, reserves: Reserves, cash_in: u128) -> Result<Fill, Reject> {
    if cash_in == 0 {
        return Err(Reject::Params);
    }
    if cash_in > rules.max_buy_input {
        return Err(Reject::InputCap);
    }
    let out = out_for(reserves.cash, reserves.qty, cash_in)?;
    if out == 0 {
        return Err(Reject::ZeroOutput);
    }
    if out > rules.swap_qty_cap {
        return Err(Reject::OutputQtyCap);
    }
    let next = Reserves {
        qty: reserves.qty.checked_sub(out).ok_or(Reject::Overflow)?,
        cash: reserves.cash.checked_add(cash_in).ok_or(Reject::Overflow)?,
    };
    if !within(rules, next) {
        return Err(Reject::ReserveBound);
    }
    Ok(Fill { amount_in: cash_in, amount_out: out, next })
}

/// The smallest cash input whose exact-input output is at least `units`:
/// `ceil(1000 * reserveCash * units / (997 * (reserveQty - units)))`.
pub fn buy_input_ceiling(rules: &PoolRules, reserves: Reserves, units: u128) -> Result<u128, Reject> {
    if units == 0 || units >= reserves.qty {
        return Err(Reject::Params);
    }
    if units > rules.swap_qty_cap {
        return Err(Reject::OutputQtyCap);
    }
    let numerator = mul(mul(FEE_DENOMINATOR, reserves.cash)?, units)?;
    let denominator = mul(FEE_MULTIPLIER, reserves.qty - units)?;
    Ok(numerator.div_ceil(denominator))
}

/// Buy at least `units`: the inverse-ceiling input padded by `tolerance_bps` for earlier-Seat price
/// movement, validated forward through the full exact-input rules. If padding overshoots a cap or a
/// reserve bound, the unpadded ceiling is used; its failure is returned unchanged.
pub fn buy_exact_units(rules: &PoolRules, reserves: Reserves, units: u128, tolerance_bps: u128)
    -> Result<Fill, Reject> {
    let exact = buy_input_ceiling(rules, reserves, units)?;
    let padded = exact.checked_add(mul(exact, tolerance_bps)?.div_ceil(10_000)).ok_or(Reject::Overflow)?;
    for input in [padded.min(rules.max_buy_input), exact] {
        if let Ok(fill) = buy(rules, reserves, input) {
            if fill.amount_out >= units {
                return Ok(fill);
            }
        }
    }
    buy(rules, reserves, exact)
}
