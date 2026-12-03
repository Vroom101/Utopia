//! Idle, BuyAndHold and the two AMM-facing sellers (Producer, Manufacturer).
//!
//! Every decision is a pure function of the lawful Observation, the policy configuration and the
//! policy's own earlier plans. All money arithmetic is integer mGC; `i128` is used only for signed nets.
use serde_json::Value;

use super::agent::Policy;
use super::book::Book;
use super::config::{BuyHoldCfg, SellerCfg};
use super::obs::Obs;
use super::rules::{ACTION_FEE, HOLDING, POOL_RULES, Role, SALVAGE, TURNS};
pub use super::merchant::Retailer;

/// Always WAIT. Retains all cash; a calibration negative control, never a Baseline.
pub struct Idle;

impl Policy for Idle {
    fn decide(&mut self, _obs: &Obs) -> Vec<Value> {
        Vec::new()
    }
}

/// Buy RAW with cash once, hold it to the end, never produce, never sell (retained Baseline: a negative
/// control). A purchase that is not observed in inventory is retried a bounded number of times.
pub struct BuyAndHold {
    cfg: BuyHoldCfg,
    tries: u8,
    acquired: bool,
}

impl BuyAndHold {
    pub fn new(cfg: BuyHoldCfg) -> Self {
        BuyAndHold { cfg, tries: 0, acquired: false }
    }
}

impl Policy for BuyAndHold {
    fn decide(&mut self, obs: &Obs) -> Vec<Value> {
        self.acquired |= obs.inv[0] > 0;
        if self.acquired || self.tries >= self.cfg.max_tries {
            return Vec::new();
        }
        let mut book = Book::from_obs(obs);
        book.envelope_turns = (TURNS + 1 - obs.turn) as u8;
        if book.buy(0, self.cfg.hold_qty).is_ok() {
            self.tries += 1;
        }
        book.into_intents()
    }
}

/// Producer (RAW) or Manufacturer (PART): sell finished output when the AMM beats the final mark, keep a
/// cadence the attempt budget can afford, and start only batches whose conservative net is positive.
#[derive(Clone)]
pub struct Seller {
    cfg: SellerCfg,
    /// Turn of the last planned cycle start (Producer: produce; Manufacturer: RAW purchase).
    last_start: Option<u16>,
}

fn ceil_div(a: u128, b: u128) -> u128 {
    a.div_ceil(b.max(1))
}

impl Seller {
    pub fn new(cfg: SellerCfg) -> Self {
        Seller { cfg, last_start: None }
    }

    fn role(&self) -> Role {
        self.cfg.role
    }

    /// The output pool/good index: RAW for the Producer, PART for the Manufacturer.
    fn out(&self) -> usize {
        self.role().idx()
    }

    fn attempts_per_cycle(&self) -> u128 {
        if self.role() == Role::Producer { 2 } else { 3 }
    }

    /// The last Turn on which a cycle may start so that it can still be produced, completed and sold by Turn 60.
    fn last_start_turn(&self) -> u16 {
        // Producer: produce at t, complete t+1 <= 60. Manufacturer: buy at t, produce at t+1, complete t+3 <= 60.
        if self.role() == Role::Producer { TURNS - 1 } else { TURNS - 3 }
    }

    fn cycles_possible(&self, book: &Book, first_turn: u16) -> u128 {
        let last = self.last_start_turn();
        if first_turn > last {
            return 0;
        }
        let turns = u128::from(last - first_turn + 1);
        let spendable = book.attempts_left.saturating_sub(self.cfg.reserve_attempts);
        turns.min(spendable / self.attempts_per_cycle())
    }

    /// May a new cycle start this Turn? The gap between starts is the number of remaining start Turns
    /// divided by the cycles the attempt budget can pay for.
    fn cycle_ok(&self, book: &Book) -> bool {
        let cycles = self.cycles_possible(book, book.turn);
        if cycles == 0 {
            return false;
        }
        let horizon = u128::from(self.last_start_turn() - book.turn + 1);
        let gap = ceil_div(horizon, cycles).max(1);
        self.last_start.is_none_or(|last| u128::from(book.turn - last) >= gap)
    }

    /// Conservative net of one full cycle of `lot` units at the current simulated quotes.
    fn cycle_net(&self, book: &Book, lot: u128, held_inputs: u128) -> Option<i128> {
        let rule = self.role().rules();
        let out_pool = self.out();
        let sale = book.quote_sell(out_pool, lot).ok()?;
        let mark = lot * SALVAGE[out_pool];
        let proceeds = (sale * self.cfg.haircut_bps / 10_000).max(mark);
        let mut cost = lot * rule.fee_per_unit + lot * HOLDING[out_pool];
        match self.role() {
            Role::Producer => cost += 2 * ACTION_FEE,
            _ => {
                let inputs = 2 * lot;
                // Inputs already held are valued at their best use outside this batch; the rest are bought.
                let held = held_inputs.min(inputs);
                let held_value = if held == 0 {
                    0
                } else {
                    let sold = book.quote_sell(0, held.min(POOL_RULES[0].swap_qty_cap)).unwrap_or(0);
                    (sold * self.cfg.haircut_bps / 10_000).max(held * SALVAGE[0])
                };
                let bought = inputs - held;
                let buy_cost = if bought == 0 { 0 } else { book.quote_buy(0, bought).ok()?.amount_in };
                cost += held_value + buy_cost + 3 * ACTION_FEE + inputs * HOLDING[0];
            }
        }
        Some(i128::try_from(proceeds).ok()? - i128::try_from(cost).ok()?)
    }

    /// The candidate lot with the best total net that clears the per-unit margin; ties take the smaller lot.
    fn best_lot(&self, book: &Book, max: u128, held_inputs: u128) -> Option<u128> {
        let mut best: Option<(i128, u128)> = None;
        for lot in 1..=max {
            let Some(net) = self.cycle_net(book, lot, held_inputs) else { continue };
            if net < i128::try_from(lot * self.cfg.min_unit_net_mgc).unwrap_or(i128::MAX) {
                continue;
            }
            if best.is_none_or(|(value, size)| net > value || (net == value && lot < size)) {
                best = Some((net, lot));
            }
        }
        best.map(|(_, lot)| lot)
    }

    fn room(&self, book: &Book) -> u128 {
        let role = self.role();
        (book.active[role.idx()] * role.rules().in_flight).saturating_sub(book.in_flight[role.idx()])
    }

    fn maybe_build(&self, book: &mut Book) -> i128 {
        let role = self.role();
        let have = book.active[role.idx()] + book.pending[role.idx()];
        if have >= self.cfg.facilities || book.turn > self.cfg.build_cutoff_turn {
            return 0;
        }
        let Some(lot) = self.best_lot(book, role.rules().capacity, 0) else { return 0 };
        let held_inputs = 0;
        let Some(net) = self.cycle_net(book, lot, held_inputs) else { return 0 };
        if net < i128::try_from(lot * self.cfg.min_unit_net_mgc).unwrap_or(i128::MAX) {
            return 0;
        }
        let cycles = self.cycles_possible(book, book.turn + 1);
        let fixed = role.rules().facility_cost + role.rules().upkeep * u128::from(TURNS - book.turn);
        let gain = u128::try_from(net).unwrap_or(0) * cycles;
        let mut trial = book.clone();
        if gain * 10_000 >= fixed * self.cfg.fixed_cover_bps && trial.build(role).is_ok() {
            let funding = lot * role.rules().fee_per_unit + 2 * ACTION_FEE + lot * HOLDING[role.idx()];
            let inputs = if role == Role::Manufacturer {
                let Ok(fill) = trial.quote_buy(0, 2 * lot) else { return 0 };
                fill.amount_in + ACTION_FEE + 2 * lot * HOLDING[0]
            } else {
                0
            };
            if trial.cash >= trial.envelope_through(book.turn + 2 + role.rules().duration) + funding + inputs
                && trial.attempts_left >= self.attempts_per_cycle()
            {
                *book = trial;
                return gain as i128 - fixed as i128;
            }
        }
        0
    }

    /// Sell held output while the net proceeds beat the final mark plus the Action fee.
    fn sell_output(&self, book: &mut Book) {
        let pool = self.out();
        for _ in 0..2 {
            let units = book.inv[pool].min(POOL_RULES[pool].swap_qty_cap);
            if units == 0 || book.sell(pool, units, units * SALVAGE[pool] + ACTION_FEE).is_err() {
                break;
            }
        }
    }

    /// From the terminal Turn on, leftover RAW inputs are sold if that beats their mark.
    fn liquidate_inputs(&self, book: &mut Book) {
        if self.role() != Role::Manufacturer || book.turn < self.cfg.terminal_turn {
            return;
        }
        let units = book.inv[0].min(POOL_RULES[0].swap_qty_cap);
        if units > 0 {
            let _ = book.sell(0, units, units * SALVAGE[0] + ACTION_FEE);
        }
    }

    fn produce_producer(&mut self, book: &mut Book) {
        let role = Role::Producer;
        if book.active[0] == 0 || !self.cycle_ok(book) {
            return;
        }
        let max = book.cap_left[0].min(self.room(book));
        let Some(lot) = self.best_lot(book, max, 0) else { return };
        book.attempt_reserve = self.cfg.reserve_attempts;
        if book.produce(role, lot).is_ok() {
            self.last_start = Some(book.turn);
        }
        book.attempt_reserve = 0;
    }

    fn produce_manufacturer(&mut self, book: &mut Book) {
        let role = Role::Manufacturer;
        let ri = role.idx();
        if book.active[ri] == 0 {
            return;
        }
        // (a) Produce from RAW that is observed in inventory.
        let max = (book.inv[0] / 2).min(book.cap_left[ri]).min(self.room(book));
        if max > 0 {
            if let Some(lot) = self.best_lot(book, max, 2 * max) {
                book.attempt_reserve = self.cfg.reserve_attempts;
                let _ = book.produce(role, lot);
                book.attempt_reserve = 0;
            }
        }
        // (b) Buy RAW for the next batch, if the cadence allows and the batch can still finish by Turn 60.
        if book.turn > self.last_start_turn() || !self.cycle_ok(book) {
            return;
        }
        let capacity = book.active[ri] * role.rules().capacity;
        let room = (book.active[ri] * role.rules().in_flight)
            .saturating_sub(book.in_flight[ri])
            .min(capacity)
            .min(POOL_RULES[0].swap_qty_cap / 2);
        let held = book.inv[0];
        let Some(lot) = self.best_lot(book, room, held) else { return };
        let need = (2 * lot).saturating_sub(held);
        if need == 0 {
            return;
        }
        book.attempt_reserve = self.cfg.reserve_attempts + 2;
        let mut trial = book.clone();
        let funding = lot * role.rules().fee_per_unit + 2 * ACTION_FEE + lot * HOLDING[ri];
        if trial.buy(0, need).is_ok()
            && trial.cash >= trial.envelope_through(book.turn + 3) + funding
        {
            *book = trial;
            self.last_start = Some(book.turn);
        }
        book.attempt_reserve = 0;
    }
}

impl Policy for Seller {
    fn decide(&mut self, obs: &Obs) -> Vec<Value> {
        self.plan(obs).1
    }
}

impl Seller {
    pub fn plan(&mut self, obs: &Obs) -> (i128, Vec<Value>) {
        let mut book = Book::from_obs(obs);
        if book.try_cash_rescue() {
            return (book.conditional_cash_in as i128, book.into_intents());
        }
        let gain = self.maybe_build(&mut book);
        self.sell_output(&mut book);
        self.liquidate_inputs(&mut book);
        match self.role() {
            Role::Producer => self.produce_producer(&mut book),
            _ => self.produce_manufacturer(&mut book),
        }
        let sale = book.conditional_cash_in as i128;
        let score = gain.max(sale - (obs.cash - book.cash) as i128)
            .max(i128::from(!book.intents.is_empty()));
        (score, book.into_intents())
    }
}
