//! The shared deterministic decision planner: a simulated, funded, attempt-aware order book for one Turn.
//!
//! A `Book` starts from the lawful Observation and accumulates the Intents a policy decides, in
//! submission order. Each `try`-style method either appends exactly one Intent and updates the
//! simulation, or refuses and changes nothing. Rules enforced here for every policy:
//! * integer AMM quotes with both post-swap reserve legs, swap caps and input caps (`amm`);
//! * Action fee plus cost paid from certain cash only: swap proceeds are conditional and never fund a later
//!   action, and swap purchases are not production inputs until observed (unless a plan opts in);
//! * a charge envelope (upkeep, store upkeep, holding for the next `envelope_turns` Turns, no income)
//!   must stay covered after every action, so a plan never walks into bankruptcy on its own;
//! * three economic intents per Turn, an attempt reserve left unspent, and no job that cannot complete by
//!   Turn 60.
use serde_json::{Value, json};

use super::amm::{self, Fill, Reject, Reserves};
use super::obs::{Obs, Outlet, OutletKey, OutletStatus};
use super::rules::{self, ACTION_FEE, HOLDING, POOL_RULES, Role};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refuse {
    NoSlot,
    NoAttempts,
    Params,
    Limit,
    NoFacility,
    Capacity,
    InFlight,
    TooLate,
    InsufficientInput,
    Inventory,
    Unfunded,
    Unprofitable,
    Quote(Reject),
}

pub type Planned<T> = Result<T, Refuse>;

#[derive(Clone, Debug)]
pub struct Book {
    pub turn: u16,
    /// Cash that is certain: the Observation cash less every fee and cost already planned.
    pub cash: u128,
    /// Swap proceeds planned this Turn. They are conditional on the swap resolving and are never
    /// available to fund a later action.
    pub conditional_cash_in: u128,
    pub inv: [u128; 3],
    /// Units bought by a planned swap this Turn: not usable as inputs unless `same_turn_dependent`.
    pub unconfirmed: [u128; 3],
    /// Units a planned swap would sell; still counted as held for the charge envelope.
    pub sold_pending: [u128; 3],
    pub warehouse: u128,
    pub active: [u128; 3],
    pub pending: [u128; 3],
    pub cap_left: [u128; 3],
    pub in_flight: [u128; 3],
    /// `(completionTurn, role, quantity)` for existing and planned jobs.
    pub jobs: Vec<(u16, Role, u128)>,
    pub pools: [Reserves; 2],
    pub outlets: Vec<Outlet>,
    pub attempts_left: u128,
    pub slots_left: usize,
    /// Attempts that must remain unspent after this Turn's plan.
    pub attempt_reserve: u128,
    pub same_turn_dependent: bool,
    pub envelope_turns: u8,
    pub tolerance_bps: u128,
    pub intents: Vec<Value>,
}

impl Book {
    pub fn from_obs(obs: &Obs) -> Book {
        let mut in_flight = [0u128; 3];
        let mut jobs = Vec::new();
        for job in &obs.jobs {
            in_flight[job.role.idx()] += job.quantity;
            jobs.push((job.completion, job.role, job.quantity));
        }
        Book {
            turn: obs.turn,
            cash: obs.cash,
            conditional_cash_in: 0,
            inv: obs.inv,
            unconfirmed: [0; 3],
            sold_pending: [0; 3],
            warehouse: obs.warehouse,
            active: obs.active,
            pending: obs.pending,
            cap_left: obs.capacity,
            in_flight,
            jobs,
            pools: obs.pools,
            outlets: obs.outlets.clone(),
            attempts_left: obs.attempts,
            slots_left: rules::MAX_INTENTS,
            attempt_reserve: 0,
            same_turn_dependent: false,
            envelope_turns: 2,
            tolerance_bps: 200,
            intents: Vec::new(),
        }
    }

    /// Mandatory charges at the end of the Turn `offset` Turns from now, assuming no sale and no
    /// consumption: facility upkeep, activated-store upkeep and holding on completed inventory.
    fn due(&self, offset: u16) -> u128 {
        let mut total = 0;
        for role in Role::ALL {
            let facilities = if offset == 0 {
                self.active[role.idx()]
            } else {
                self.active[role.idx()] + self.pending[role.idx()]
            };
            total += facilities * role.rules().upkeep;
        }
        let stores = self
            .outlets
            .iter()
            .filter(|o| matches!(o.key, OutletKey::Store(_)) && (offset > 0 || o.status != OutletStatus::Pending))
            .count() as u128;
        total += stores * rules::STORE_UPKEEP;
        let mut held = [0u128; 3];
        for (good, slot) in held.iter_mut().enumerate() {
            *slot = self.inv[good] + self.unconfirmed[good] + self.sold_pending[good];
        }
        for (completion, role, qty) in &self.jobs {
            if offset > 0 && *completion > self.turn && *completion <= self.turn + offset {
                held[role.idx()] += qty;
            }
        }
        for (good, units) in held.iter().enumerate() {
            total += units * HOLDING[good];
        }
        total
    }

    /// Cash that must remain after this Turn's plan so mandatory charges are covered with no income:
    /// the sum of the charges of the next `envelope_turns` Turns.
    pub fn envelope(&self) -> u128 {
        let Some(tail) = self.envelope_turns.checked_sub(1) else { return 0 };
        self.envelope_through(self.turn + u16::from(tail))
    }

    pub fn envelope_through(&self, turn: u16) -> u128 {
        (0..=rules::TURNS.min(turn).saturating_sub(self.turn)).map(|offset| self.due(offset)).sum()
    }

    pub fn headroom(&self) -> u128 {
        self.cash.saturating_sub(self.envelope())
    }

    pub fn quote_sell(&self, pool: usize, units: u128) -> Planned<u128> {
        amm::sell(&POOL_RULES[pool], self.pools[pool], units).map(|fill| fill.amount_out).map_err(Refuse::Quote)
    }

    pub fn quote_buy(&self, pool: usize, units: u128) -> Planned<Fill> {
        amm::buy_exact_units(&POOL_RULES[pool], self.pools[pool], units, self.tolerance_bps).map_err(Refuse::Quote)
    }

    fn gate(&self) -> Planned<()> {
        if self.slots_left == 0 {
            return Err(Refuse::NoSlot);
        }
        if self.attempts_left <= self.attempt_reserve {
            return Err(Refuse::NoAttempts);
        }
        Ok(())
    }

    /// Pay the Action fee plus `cost` from certain cash.
    fn pay(&mut self, cost: u128) -> Planned<()> {
        let total = ACTION_FEE.checked_add(cost).ok_or(Refuse::Unfunded)?;
        self.cash = self.cash.checked_sub(total).ok_or(Refuse::Unfunded)?;
        Ok(())
    }

    /// Accept `trial` as the new state only if the envelope is still covered; consume one slot and attempt.
    fn commit(&mut self, mut trial: Book, intent: Value) -> Planned<()> {
        if trial.cash < trial.envelope() {
            return Err(Refuse::Unfunded);
        }
        trial.slots_left -= 1;
        trial.attempts_left -= 1;
        trial.intents.push(intent);
        *self = trial;
        Ok(())
    }

    pub fn build(&mut self, role: Role) -> Planned<()> {
        self.gate()?;
        let rule = role.rules();
        if self.active[role.idx()] + self.pending[role.idx()] >= rule.max_facilities {
            return Err(Refuse::Limit);
        }
        let mut trial = self.clone();
        trial.pay(rule.facility_cost)?;
        trial.pending[role.idx()] += 1;
        self.commit(trial, json!({"type": "build", "role": role.name()}))
    }

    pub fn produce(&mut self, role: Role, qty: u128) -> Planned<()> {
        self.gate()?;
        let rule = role.rules();
        if qty == 0 {
            return Err(Refuse::Params);
        }
        if self.turn + rule.duration > rules::TURNS {
            return Err(Refuse::TooLate);
        }
        let active = self.active[role.idx()];
        if active == 0 {
            return Err(Refuse::NoFacility);
        }
        if qty > self.cap_left[role.idx()] {
            return Err(Refuse::Capacity);
        }
        if self.in_flight[role.idx()] + qty > active * rule.in_flight {
            return Err(Refuse::InFlight);
        }
        let mut trial = self.clone();
        for (good, per_unit) in [(0usize, rule.raw_in), (1usize, rule.part_in)] {
            let mut need = qty * per_unit;
            let from_confirmed = need.min(trial.inv[good]);
            trial.inv[good] -= from_confirmed;
            need -= from_confirmed;
            if need > 0 {
                if !trial.same_turn_dependent || need > trial.unconfirmed[good] {
                    return Err(Refuse::InsufficientInput);
                }
                trial.unconfirmed[good] -= need;
            }
        }
        trial.pay(qty * rule.fee_per_unit)?;
        trial.cap_left[role.idx()] -= qty;
        trial.in_flight[role.idx()] += qty;
        trial.jobs.push((self.turn + rule.duration, role, qty));
        self.commit(trial, json!({"type": "produce", "role": role.name(), "qty": qty.to_string()}))
    }

    /// Sell `units` into pool `pool` (0 RAW, 1 PART). Refused unless the exact-input output is at least
    /// `min_net_out`. The proceeds are recorded as conditional and never become spendable this Turn.
    pub fn sell(&mut self, pool: usize, units: u128, min_net_out: u128) -> Planned<u128> {
        self.gate()?;
        let fill = amm::sell(&POOL_RULES[pool], self.pools[pool], units).map_err(Refuse::Quote)?;
        if units > self.inv[pool] {
            return Err(Refuse::Inventory);
        }
        if fill.amount_out < min_net_out {
            return Err(Refuse::Unprofitable);
        }
        let min_out = (fill.amount_out * (10_000 - self.tolerance_bps) / 10_000).max(min_net_out);
        let mut trial = self.clone();
        trial.pay(0)?;
        trial.inv[pool] -= units;
        trial.sold_pending[pool] += units;
        trial.conditional_cash_in += fill.amount_out;
        trial.pools[pool] = fill.next;
        let name = if pool == 0 { "RAW" } else { "PART" };
        self.commit(trial, json!({"type": "swap", "pool": name, "direction": "sell",
            "amountIn": units.to_string(), "minOut": min_out.to_string()}))?;
        Ok(fill.amount_out)
    }

    /// At immediate risk of bankruptcy, attempt a single bounded sale whose minOut covers the
    /// current charge if filled. This is always the final action and gives no spendable proceeds.
    pub fn try_cash_rescue(&mut self) -> bool {
        if self.cash >= self.due(0) || self.cash < ACTION_FEE || self.gate().is_err() {
            return false;
        }
        let mut best = None;
        for (pool, rule) in POOL_RULES.iter().enumerate() {
            for units in 1..=self.inv[pool].min(rule.swap_qty_cap) {
                let Ok(out) = self.quote_sell(pool, units) else { continue };
                let min_out = out * (10_000 - self.tolerance_bps) / 10_000;
                let due_after_sale = self.due(0) - units * HOLDING[pool];
                if self.cash - ACTION_FEE + min_out >= due_after_sale {
                    let candidate = (units * rules::SALVAGE[pool], std::cmp::Reverse(min_out), pool, units);
                    if best.is_none_or(|old| candidate < old) {
                        best = Some(candidate);
                    }
                }
            }
        }
        let Some((_, std::cmp::Reverse(min_out), pool, units)) = best else { return false };
        self.attempts_left -= 1;
        self.slots_left = 0;
        self.cash -= ACTION_FEE;
        self.conditional_cash_in = self.quote_sell(pool, units).expect("validated rescue quote");
        let name = ["RAW", "PART"][pool];
        self.intents.push(json!({"type":"swap", "pool": name, "direction":"sell",
            "amountIn":units.to_string(), "minOut":min_out.to_string()}));
        true
    }

    /// Buy at least `units` from pool `pool`, paying the padded inverse-ceiling input. The units are
    /// recorded as unconfirmed: they are not inputs until a later Observation shows them.
    pub fn buy(&mut self, pool: usize, units: u128) -> Planned<Fill> {
        self.gate()?;
        let fill = self.quote_buy(pool, units)?;
        let mut trial = self.clone();
        trial.pay(fill.amount_in)?;
        trial.unconfirmed[pool] += fill.amount_out;
        trial.pools[pool] = fill.next;
        let name = if pool == 0 { "RAW" } else { "PART" };
        self.commit(trial, json!({"type": "swap", "pool": name, "direction": "buy",
            "amountIn": fill.amount_in.to_string(), "minOut": units.to_string()}))?;
        Ok(fill)
    }

    fn legal_listing(ask: u128, target: u128) -> bool {
        (rules::ASK_MIN..=rules::ASK_MAX).contains(&ask) && ask % rules::ASK_TICK == 0 && target <= rules::TARGET_MAX
    }

    fn stores(&self) -> usize {
        self.outlets.iter().filter(|o| matches!(o.key, OutletKey::Store(_))).count()
    }

    pub fn open_store(&mut self, site: u32, ask: u128, target: u128) -> Planned<()> {
        self.gate()?;
        if !Self::legal_listing(ask, target) {
            return Err(Refuse::Params);
        }
        if self.stores() >= rules::STORES_MAX || self.outlets.iter().any(|o| o.key == OutletKey::Store(site)) {
            return Err(Refuse::Limit);
        }
        let mut trial = self.clone();
        trial.pay(rules::STORE_COST)?;
        trial.outlets.push(Outlet {
            key: OutletKey::Store(site), status: OutletStatus::Pending, ask, stock: 0, target, unmet: 0, location: None,
        });
        trial.outlets.sort_by_key(|o| o.key);
        self.commit(trial, json!({"type": "open_retail_store", "siteId": site.to_string(),
            "askMgc": ask.to_string(), "stockTargetQty": target.to_string()}))
    }

    /// Set the ask and target of an own outlet. The first ONLINE configuration also pays the setup
    /// charge, even at target zero.
    pub fn configure(&mut self, key: OutletKey, ask: u128, target: u128) -> Planned<()> {
        self.gate()?;
        if !Self::legal_listing(ask, target) {
            return Err(Refuse::Params);
        }
        let mut trial = self.clone();
        let existing = trial.outlets.iter().position(|o| o.key == key);
        let status_for = |current: Option<OutletStatus>| {
            if current == Some(OutletStatus::Pending) {
                OutletStatus::Pending
            } else if target == 0 {
                OutletStatus::Suspended
            } else {
                OutletStatus::Active
            }
        };
        match (existing, key) {
            (Some(index), _) => {
                trial.pay(0)?;
                let outlet = &mut trial.outlets[index];
                outlet.status = status_for(Some(outlet.status));
                outlet.ask = ask;
                outlet.target = target;
            }
            (None, OutletKey::Online) => {
                trial.pay(rules::ONLINE_SETUP)?;
                trial.outlets.push(Outlet {
                    key, status: status_for(None), ask, stock: 0, target, unmet: 0, location: None,
                });
                trial.outlets.sort_by_key(|o| o.key);
            }
            (None, OutletKey::Store(_)) => return Err(Refuse::Params),
        }
        let outlet = match key {
            OutletKey::Online => json!({"channel": "ONLINE"}),
            OutletKey::Store(site) => json!({"channel": "STORE", "siteId": site.to_string()}),
        };
        self.commit(trial, json!({"type": "configure_sales", "outlet": outlet,
            "askMgc": ask.to_string(), "stockTargetQty": target.to_string()}))
    }

    pub fn into_intents(self) -> Vec<Value> {
        self.intents
    }
}
