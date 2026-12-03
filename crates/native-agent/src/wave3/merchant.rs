//! Funded retail supply and standing sales. Only completed, observed inputs can start a job.
use serde_json::Value;

use super::agent::Policy;
use super::book::Book;
use super::config::{self, RetailCfg, Supply};
use super::learning::{Learning, channel};
use super::obs::{Obs, OutletKey, OutletStatus, Status};
use super::policies::Seller;
use super::rules::{
    ACTION_FEE, ASK_MAX, ASK_MIN, ASK_TICK, HOLDING, ONLINE_FULFILMENT, ONLINE_SETUP, POOL_RULES,
    Role, SALVAGE, STORE_COST, STORE_UPKEEP, TRAVEL_LIMIT, TURNS,
};

pub struct Retailer {
    cfg: RetailCfg,
    last_buy: Option<u16>,
    learning: Learning,
    raw: Seller,
    part: Seller,
}

#[derive(Clone, Copy)]
struct Channel {
    key: OutletKey,
    ask: u128,
    stock_target: u128,
    rate_milli: u128,
    existing: bool,
}

impl Channel {
    fn fee(self) -> u128 {
        if self.key == OutletKey::Online { ONLINE_FULFILMENT } else { 0 }
    }

    fn setup(self) -> u128 {
        if self.existing {
            return 0;
        }
        ACTION_FEE + if self.key == OutletKey::Online { ONLINE_SETUP } else { STORE_COST }
    }

    fn first_sale(self, goods_ready: u16, turn: u16) -> u16 {
        if !self.existing && self.key != OutletKey::Online {
            goods_ready.max(turn + 1)
        } else {
            goods_ready
        }
    }
}

impl Retailer {
    pub fn new(cfg: RetailCfg) -> Self {
        Self {
            cfg,
            last_buy: None,
            learning: Learning::default(),
            raw: Seller::new(config::producer()),
            part: Seller::new(config::manufacturer()),
        }
    }

    fn channels(&self, obs: &Obs, book: &Book) -> Vec<Channel> {
        let mut channels = Vec::new();
        let store = book.outlets.iter().find(|o| matches!(o.key, OutletKey::Store(_)));
        let best_site = obs.sites.iter().filter(|s| s.catchment > 0)
            .min_by_key(|s| (std::cmp::Reverse(s.catchment), s.id));
        let store_key = store.map(|o| o.key).or_else(|| best_site.map(|s| OutletKey::Store(s.id)));
        if self.cfg.stores > 0 {
            if let Some(key) = store_key {
                channels.push((key, self.cfg.store_ask, self.cfg.store_target));
            }
        }
        if let Some((ask, target)) = self.cfg.online {
            channels.push((OutletKey::Online, ask, target));
        }
        channels.into_iter().filter_map(|(key, ask, stock_target)| {
            let own = book.outlets.iter().find(|o| o.key == key);
            if own.is_some_and(|o| o.target == 0) {
                return None;
            }
            let rate_milli = self.cfg.adapt.as_ref().map_or(self.cfg.sales_prior_milli, |cfg| {
                self.learning.demand_milli(key, cfg)
            });
            Some(Channel {
                key, ask: own.map_or(ask, |o| o.ask), stock_target: own.map_or(stock_target, |o| o.target),
                rate_milli, existing: own.is_some(),
            })
        }).collect()
    }

    fn contribution(
        &self, channel: Channel, lot: u128, unit_cost: u128, ready: u16, turn: u16,
    ) -> i128 {
        let first = channel.first_sale(ready, turn);
        let sales_turns = u128::from((TURNS + 1).saturating_sub(first));
        let sales = lot.min(sales_turns * channel.rate_milli / 1_000);
        let net = channel.ask.saturating_sub(channel.fee() + unit_cost);
        let setup = channel.setup();
        let upkeep = if setup > 0 && channel.key != OutletKey::Online {
            u128::from(TURNS - turn) * STORE_UPKEEP
        } else {
            0
        };
        (sales * net) as i128 - ((setup + upkeep) * self.cfg.fixed_cover_bps / 10_000) as i128
    }

    fn unit_cost(&self, book: &Book, lot: u128, supply: Supply) -> Option<u128> {
        let part = match supply {
            Supply::Integrated => 4 * Role::Producer.rules().fee_per_unit
                + 2 * Role::Manufacturer.rules().fee_per_unit,
            Supply::Amm => {
                let bought = 2 * lot;
                book.quote_buy(1, bought).ok().map(|fill| fill.amount_in.div_ceil(lot))?
            }
        };
        let fees = if supply == Supply::Amm { 2 } else { 3 };
        Some(part + Role::Trader.rules().fee_per_unit + (fees * ACTION_FEE).div_ceil(lot)
            + self.cfg.holding_turns * HOLDING[2])
    }

    fn best_channel(
        &self, channels: &[Channel], cost: u128, ready: u16, turn: u16, lot: u128,
    ) -> Option<Channel> {
        channels.iter().copied()
            .filter(|c| c.ask >= cost + c.fee() + self.cfg.min_unit_margin_mgc)
            .map(|c| (self.contribution(c, lot, cost, ready, turn), c))
            .filter(|(net, _)| *net > 0)
            .max_by_key(|(net, c)| (*net, std::cmp::Reverse(c.setup()), std::cmp::Reverse(c.key)))
            .map(|(_, c)| c)
    }

    fn listing_for_batch(
        &self, book: &Book, channels: &[Channel], cost: u128, ready: u16, lot: u128,
    ) -> Option<Channel> {
        let cycles = (book.attempts_left.saturating_sub(1) / 2).max(1);
        channels.iter().copied()
            .filter(|c| c.ask >= cost + c.fee() + self.cfg.min_unit_margin_mgc)
            .map(|c| {
                let volume = if c.existing { lot } else { lot * cycles };
                (self.contribution(c, volume, cost, ready, book.turn), c)
            })
            .filter(|(net, _)| *net > 0)
            .max_by_key(|(net, c)| (*net, std::cmp::Reverse(c.setup()), std::cmp::Reverse(c.key)))
            .map(|(_, c)| c)
    }

    // The combined sales prior is discounted to account for a shared customer pool.
    fn desired(&self, channels: &[Channel], ready: u16, supply: Supply) -> u128 {
        let lead = if supply == Supply::Amm { 2 } else { 5 };
        let covered = u128::from((TURNS + 1).saturating_sub(ready)).min(self.cfg.holding_turns + lead);
        let mut rates: Vec<_> = channels.iter().map(|c| c.rate_milli).collect();
        rates.sort_unstable_by(|a, b| b.cmp(a));
        let rate = rates.first().copied().unwrap_or(0) + rates.get(1).copied().unwrap_or(0) / 2;
        (rate * covered / 1_000).min(channels.iter().map(|c| c.stock_target).sum())
    }

    fn supply_ready(&self, book: &Book, ready: u16) -> u128 {
        book.inv[2] + book.jobs.iter().filter(|(turn, role, _)| *role == Role::Trader && *turn <= ready)
            .map(|(_, _, qty)| qty).sum::<u128>()
    }

    fn funded_followup(&self, book: &Book, listing: Channel, cost: u128, ready: u16) -> bool {
        let reserve = book.envelope_through(ready);
        let store_due = if listing.key != OutletKey::Online && !listing.existing { STORE_UPKEEP } else { 0 };
        book.cash >= reserve + listing.setup() + cost + store_due
    }

    fn maybe_build(
        &self, book: &Book, channels: &[Channel], supply: Supply,
    ) -> Option<(i128, Book)> {
        if book.turn > self.cfg.build_cutoff_turn {
            return None;
        }
        let roles: &[_] = if supply == Supply::Integrated { &Role::ALL } else { &[Role::Trader] };
        let missing: Vec<_> = roles.iter().copied()
            .filter(|r| book.active[r.idx()] + book.pending[r.idx()] < self.cfg.facilities)
            .collect();
        if missing.is_empty() {
            return None;
        }
        let lead = if supply == Supply::Amm { 4 } else { 6 };
        let ready = book.turn + lead;
        let cycles_cost = if supply == Supply::Amm { 2 } else { 3 };
        let mut trial = book.clone();
        for role in missing {
            trial.build(role).ok()?;
        }
        let fixed = book.cash - trial.cash + roles.iter().filter(|r| book.active[r.idx()] + book.pending[r.idx()] == 0)
            .map(|r| r.rules().upkeep * u128::from(TURNS - book.turn)).sum::<u128>();
        let target = self.desired(channels, ready, supply).min(Role::Trader.rules().capacity);
        for lot in (self.cfg.min_lot..=target).rev() {
            let Some(cost) = self.unit_cost(&trial, lot, supply) else { continue };
            let horizon = u128::from((TURNS + 1).saturating_sub(ready));
            let sellable = lot * (trial.attempts_left.saturating_sub(1) / cycles_cost);
            let Some(listing) = self.best_channel(channels, cost, ready, book.turn, sellable) else { continue };
            let projection = self.contribution(listing, sellable, cost, ready, book.turn)
                - (fixed * self.cfg.fixed_cover_bps / 10_000) as i128;
            let volume = sellable.min(horizon * listing.rate_milli / 1_000);
            if projection > 0 && volume >= lot
                && trial.attempts_left >= cycles_cost + u128::from(!listing.existing)
                && self.funded_followup(&trial, listing, cost * lot + lot * HOLDING[2], ready)
            {
                return Some((projection, trial));
            }
        }
        None
    }

    fn open_channels(&self, obs: &Obs, book: &mut Book, channels: &[Channel]) {
        for c in channels.iter().copied().filter(|c| !c.existing) {
            let ready = c.first_sale(book.turn, book.turn);
            let committed_stock: u128 = book.outlets.iter()
                .filter(|o| o.target > 0)
                .map(|o| o.target).sum();
            let stock = self.supply_ready(book, ready).saturating_sub(committed_stock);
            let horizon = u128::from((TURNS + 1).saturating_sub(ready));
            // The sales projection assumes repeat turnover only when a funded pipeline remains possible.
            let can_restock = book.active[2] > 0 && horizon > 3 && book.attempts_left > self.cfg.reserve_attempts
                && self.unit_cost(book, self.cfg.min_lot, self.cfg.supply)
                    .is_some_and(|cost| book.headroom() >= c.setup() + cost * self.cfg.min_lot);
            let sellable = if can_restock { horizon.max(stock) } else { stock };
            let shared = if committed_stock == 0 { sellable } else { sellable.div_ceil(2) };
            if stock == 0 || self.contribution(c, shared, SALVAGE[2], ready, obs.turn) <= 0 {
                continue;
            }
            if let OutletKey::Store(site) = c.key {
                let _ = book.open_store(site, c.ask, c.stock_target);
            } else {
                let _ = book.configure(c.key, c.ask, c.stock_target);
            }
        }
    }

    fn finish_goods(&self, book: &mut Book, channels: &[Channel], supply: Supply) {
        let rule = Role::Trader.rules();
        let ready = book.turn + rule.duration;
        if ready > TURNS {
            return;
        }
        let max = self.desired(channels, ready, supply).saturating_sub(self.supply_ready(book, ready))
            .min(book.cap_left[2]).min(book.inv[1] / 2)
            .min((book.active[2] * rule.in_flight).saturating_sub(book.in_flight[2]));
        for lot in (1..=max).rev() {
            let held = book.quote_sell(1, lot * 2).unwrap_or(0).max(lot * 2 * SALVAGE[1]);
            let cost = held.div_ceil(lot) + rule.fee_per_unit + ACTION_FEE.div_ceil(lot)
                + HOLDING[2] * self.cfg.holding_turns;
            let Some(listing) = self.listing_for_batch(book, channels, cost, ready, lot) else { continue };
            let mut trial = book.clone();
            trial.attempt_reserve = u128::from(!listing.existing);
            if trial.produce(Role::Trader, lot).is_ok() && self.funded_followup(&trial, listing, 0, ready) {
                trial.attempt_reserve = 0;
                *book = trial;
                return;
            }
        }
    }

    fn buy_parts(&mut self, book: &mut Book, channels: &[Channel]) {
        let ready = book.turn + 3;
        if ready > TURNS || book.active[2] == 0 {
            return;
        }
        let cycles = book.attempts_left.saturating_sub(self.cfg.reserve_attempts).div_ceil(2).max(1);
        let gap = u128::from(TURNS.saturating_sub(book.turn + 4)).div_ceil(cycles);
        if self.last_buy.is_some_and(|t| u128::from(book.turn.saturating_sub(t)) < gap) {
            return;
        }
        let max = self.desired(channels, ready, Supply::Amm).saturating_sub(self.supply_ready(book, ready))
            .min(book.active[2] * Role::Trader.rules().capacity);
        for lot in (self.cfg.min_lot..=max).rev() {
            let need = (2 * lot).saturating_sub(book.inv[1]);
            if need == 0 {
                continue;
            }
            let Some(cost) = self.unit_cost(book, lot, Supply::Amm) else { continue };
            let Some(listing) = self.listing_for_batch(book, channels, cost, ready, lot) else { continue };
            let mut trial = book.clone();
            trial.attempt_reserve = self.cfg.reserve_attempts.max(1 + u128::from(!listing.existing));
            let production = ACTION_FEE + lot * (Role::Trader.rules().fee_per_unit + HOLDING[2]);
            if trial.buy(1, need).is_ok() && self.funded_followup(&trial, listing, production, ready) {
                trial.attempt_reserve = 0;
                *book = trial;
                self.last_buy = Some(book.turn);
                return;
            }
        }
    }

    fn integrate(&self, book: &mut Book, channels: &[Channel]) {
        let availability = |book: &Book, role: Role, due: u16| {
            book.inv[role.idx()] + book.jobs.iter()
                .filter(|(when, r, _)| *r == role && *when <= due)
                .map(|(_, _, qty)| qty).sum::<u128>()
        };
        for (role, lead, multiplier) in [(Role::Manufacturer, 4, 2), (Role::Producer, 5, 4)] {
            let ready = book.turn + lead;
            if ready > TURNS || book.active[role.idx()..].contains(&0) {
                continue;
            }
            let desired = self.desired(channels, ready, Supply::Integrated);
            let deficit = desired.saturating_sub(self.supply_ready(book, ready));
            let parts = availability(book, Role::Manufacturer, ready - 2);
            let mut units = (multiplier * deficit).saturating_sub(parts * (multiplier / 2));
            if role == Role::Manufacturer {
                units = units.min(book.inv[0] / 2);
            } else {
                units = units.saturating_sub(availability(book, Role::Producer, ready - 4));
            }
            units = units.min(book.cap_left[role.idx()])
                .min((book.active[role.idx()] * role.rules().in_flight).saturating_sub(book.in_flight[role.idx()]));
            if units == 0 {
                continue;
            }
            let lot = units / multiplier;
            if lot == 0 {
                continue;
            }
            let cost = self.unit_cost(book, lot, Supply::Integrated).unwrap();
            let Some(listing) = self.listing_for_batch(book, channels, cost, ready, lot) else { continue };
            let mut trial = book.clone();
            trial.attempt_reserve = (2 - role.idx()) as u128 + u128::from(!listing.existing);
            if trial.produce(role, units).is_ok() && self.funded_followup(&trial, listing, cost * lot, ready) {
                trial.attempt_reserve = 0;
                *book = trial;
                return;
            }
        }
    }

    fn revise_asks(&self, obs: &Obs, book: &mut Book) {
        let (Some(cfg), Some(aggregate)) = (&self.cfg.adapt, obs.previous_sales) else { return };
        if book.turn % cfg.review_every != 0 {
            return;
        }
        for o in obs.outlets.iter().filter(|o| o.status == OutletStatus::Active && o.stock > 0) {
            let Some(sell_through) = self.learning.sell_through_milli(o.key, cfg) else { continue };
            let market = aggregate[channel(o.key)];
            let (Some(low), Some(high)) = (market.lowest, market.highest) else { continue };
            let rival = obs.rivals.iter()
                .filter(|r| obs.statuses[r.seat as usize] == Status::Active)
                .filter(|r| match (o.location, r.location) {
                    (None, None) => true,
                    (Some((x, y)), Some((rx, ry))) => u128::from(x.abs_diff(rx)) + u128::from(y.abs_diff(ry)) <= 2 * TRAVEL_LIMIT,
                    _ => false,
                })
                .filter(|r| (low..=high).contains(&r.ask)).map(|r| r.ask).min();
            let delta = cfg.step_ticks * ASK_TICK;
            let ask = if sell_through < cfg.lower_below_milli && rival.is_some_and(|ask| ask < o.ask) {
                (o.ask.saturating_sub(delta)).max(rival.unwrap())
            } else if sell_through >= cfg.raise_above_milli && high >= o.ask + delta
                && rival.is_none_or(|ask| ask >= o.ask + delta)
            {
                o.ask + delta
            } else {
                continue;
            };
            let fee = if o.key == OutletKey::Online { ONLINE_FULFILMENT } else { 0 };
            let Some(cost) = self.unit_cost(book, self.cfg.min_lot, self.cfg.supply) else { continue };
            let remaining = u128::from(TURNS + 1 - book.turn).min(u128::from(cfg.review_every));
            let old_volume = o.stock.min(self.learning.demand_milli(o.key, cfg) * remaining / 1_000);
            let new_volume = o.stock.min(old_volume + u128::from(ask < o.ask));
            let old_net = o.ask.saturating_sub(fee + cost) * old_volume;
            let new_net = ask.saturating_sub(fee + cost) * new_volume;
            let gain = new_net.saturating_sub(old_net);
            if (ASK_MIN..=ASK_MAX).contains(&ask) && ask >= cost + fee + cfg.min_margin_mgc && gain > ACTION_FEE {
                book.attempt_reserve = self.cfg.reserve_attempts;
                let _ = book.configure(o.key, ask, o.target);
                book.attempt_reserve = 0;
            }
        }
    }

    fn liquidate(&self, book: &mut Book, supply: Supply) {
        for pool in 0..2 {
            let can_use = book.turn < if pool == 0 { 57 } else { 58 };
            if can_use || (pool == 0 && supply == Supply::Integrated && book.turn == 57) {
                continue;
            }
            let lot = book.inv[pool].min(POOL_RULES[pool].swap_qty_cap);
            if lot > 0 {
                let _ = book.sell(pool, lot, lot * SALVAGE[pool] + ACTION_FEE);
            }
        }
    }
}

impl Policy for Retailer {
    fn decide(&mut self, obs: &Obs) -> Vec<Value> {
        if let Some(cfg) = &self.cfg.adapt {
            self.learning.observe(obs, cfg);
        }
        let mut book = Book::from_obs(obs);
        if book.try_cash_rescue() {
            return book.into_intents();
        }
        let mut supply = self.cfg.supply;
        let channels = self.channels(obs, &book);
        if self.cfg.flexible_supply {
            let amm = self.maybe_build(&book, &channels, Supply::Amm);
            let integrated = self.maybe_build(&book, &channels, Supply::Integrated);
            let already_integrated = book.active[..2].iter().all(|&n| n > 0);
            let prefer_integrated = integrated.as_ref().is_some_and(|(net, _)| {
                amm.as_ref().is_none_or(|(amm_net, _)| net > amm_net)
            });
            if already_integrated || prefer_integrated {
                supply = Supply::Integrated;
            }
            let expansion = if supply == Supply::Integrated { integrated } else { amm };
            if book.active[2] == 0 && book.pending[2] == 0 && expansion.is_none() && book.inv[2] == 0 {
                let mut raw_policy = self.raw.clone();
                let mut part_policy = self.part.clone();
                let (raw_gain, raw) = raw_policy.plan(obs);
                let (part_gain, part) = part_policy.plan(obs);
                return if part_gain > raw_gain {
                    self.part = part_policy;
                    part
                } else {
                    self.raw = raw_policy;
                    raw
                };
            }
        }
        if let Some((_, trial)) = self.maybe_build(&book, &channels, supply) {
            book = trial;
        }
        self.open_channels(obs, &mut book, &channels);
        self.revise_asks(obs, &mut book);
        let channels = self.channels(obs, &book);
        self.finish_goods(&mut book, &channels, supply);
        match supply {
            Supply::Amm => self.buy_parts(&mut book, &channels),
            Supply::Integrated => self.integrate(&mut book, &channels),
        }
        self.liquidate(&mut book, supply);
        let intents = book.into_intents();
        self.learning.record_actions(&intents);
        intents
    }
}
