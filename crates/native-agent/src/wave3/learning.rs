//! Reconcile depletion between adjacent SNAPSHOTs and track eligible demand samples.
use std::collections::{BTreeMap, VecDeque};

use super::config::AdaptCfg;
use super::obs::{Obs, OutletKey, OutletStatus};
use super::rules::Role;

#[derive(Clone, Copy)]
struct Sample {
    sold: u128,
    available: u128,
}

#[derive(Default)]
pub struct Learning {
    previous: Option<Obs>,
    edited_listing: bool,
    samples: BTreeMap<OutletKey, VecDeque<Sample>>,
}

impl Learning {
    pub fn observe(&mut self, obs: &Obs, cfg: &AdaptCfg) {
        let samples = self.previous.as_ref().and_then(|prev| {
            if self.edited_listing {
                return None;
            }
            reconcile(prev, obs)
        });
        self.samples.retain(|key, _| samples.as_ref().is_some_and(|rows| rows.contains_key(key)));
        for (key, sample) in samples.into_iter().flatten() {
            let history = self.samples.entry(key).or_default();
            history.push_back(sample);
            if history.len() > cfg.window {
                history.pop_front();
            }
        }
        self.previous = Some(obs.clone());
    }

    pub fn record_actions(&mut self, intents: &[serde_json::Value]) {
        self.edited_listing = intents.iter().any(|a| {
            matches!(a["type"].as_str(), Some("configure_sales" | "open_retail_store"))
        });
    }

    pub fn demand_milli(&self, key: OutletKey, cfg: &AdaptCfg) -> u128 {
        let samples = self.samples.get(&key);
        let volume: u128 = samples.into_iter().flatten().map(|s| s.sold).sum();
        let count = samples.map_or(0, VecDeque::len) as u128;
        (cfg.prior_milli * cfg.prior_weight + volume * 1_000) / (cfg.prior_weight + count)
    }

    pub fn sell_through_milli(&self, key: OutletKey, cfg: &AdaptCfg) -> Option<u128> {
        let samples = self.samples.get(&key)?;
        if samples.len() < cfg.window {
            return None;
        }
        let stock: u128 = samples.iter().map(|s| s.available).sum();
        let sold: u128 = samples.iter().map(|s| s.sold).sum();
        Some(sold * 1_000 / stock)
    }
}

pub fn channel(key: OutletKey) -> usize {
    usize::from(key == OutletKey::Online)
}

/// Replay only the stock allocation step. START adds completed jobs to the warehouse.
/// Missing, edited, activated, partially stocked and sold-out listings cannot yield demand samples.
fn reconcile(prev: &Obs, now: &Obs) -> Option<BTreeMap<OutletKey, Sample>> {
    if prev.turn + 1 != now.turn || prev.outlets.len() != now.outlets.len() {
        return None;
    }
    let market = now.previous_sales?;
    let mut before: Vec<_> = prev.outlets.iter().collect();
    before.sort_by_key(|o| o.key);
    let mut next: Vec<_> = now.outlets.iter().collect();
    next.sort_by_key(|o| o.key);
    if prev.warehouse + before.iter().map(|o| o.stock).sum::<u128>() != prev.inv[2]
        || now.warehouse + next.iter().map(|o| o.stock).sum::<u128>() != now.inv[2]
    {
        return None;
    }

    let target = |o: &super::obs::Outlet| {
        if o.status == OutletStatus::Active { o.target } else { 0 }
    };
    let mut warehouse = prev.warehouse + before.iter()
        .map(|o| o.stock.saturating_sub(target(o))).sum::<u128>();
    let completed: u128 = prev.jobs.iter()
        .filter(|j| j.role == Role::Trader && j.completion == now.turn)
        .map(|j| j.quantity).sum();
    let mut sales = [0, 0];
    let mut result = BTreeMap::new();
    for (a, b) in before.into_iter().zip(next) {
        if a.key != b.key || a.ask != b.ask || a.target != b.target || a.status != b.status
            || a.status == OutletStatus::Pending
        {
            return None;
        }
        let retained = a.stock.min(target(a));
        let refill = (target(a) - retained).min(warehouse);
        warehouse -= refill;
        let available = retained + refill;
        let sold = available.checked_sub(b.stock)?;
        let c = channel(a.key);
        if sold > 0 && !(market[c].lowest? <= a.ask && a.ask <= market[c].highest?) {
            return None;
        }
        sales[c] += sold;
        if b.stock > 0 && available == a.target {
            result.insert(a.key, Sample { sold, available });
        }
    }
    if warehouse + completed != now.warehouse
        || prev.inv[2] + completed != now.inv[2] + sales.iter().sum::<u128>()
        || sales.iter().zip(market).any(|(&own, total)| own > total.filled)
    {
        return None;
    }
    Some(result)
}
