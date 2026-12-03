use super::*;

pub(super) const SINKS: [&str; 4] = ["FEE", "FACILITY", "RECIPE", "SEIZURE"];
pub(super) const FEE: usize = 0;
pub(super) const FACILITY: usize = 1;
const RECIPE: usize = 2;
const SEIZURE: usize = 3;

#[derive(Clone, Copy)]
pub(super) enum Account {
    Agent(usize),
    Pool(usize),
    Npc,
    Wallet(usize),
    Sink(usize),
}

impl Account {
    fn wire(self) -> Value {
        match self {
            Self::Agent(seat) => json!({"kind": "AGENT", "seat": decimal(seat)}),
            Self::Pool(pool) => json!({"kind": "POOL", "pool": RESOURCES[pool]}),
            Self::Npc => json!({"kind": "NPC"}),
            Self::Wallet(customer) => json!({"kind": "NPC_WALLET", "customerId": decimal(customer)}),
            Self::Sink(sink) => json!({"kind": SINKS[sink]}),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Action {
    pub(super) seat: usize,
    pub(super) index: usize,
}

impl Action {
    pub(super) fn payload(self, mut data: Value) -> Value {
        data["seat"] = decimal(self.seat);
        data["intentIndex"] = decimal(self.index);
        data
    }
}

impl Match<'_> {
    fn balance(&mut self, account: Account) -> &mut u128 {
        match account {
            Account::Agent(seat) => &mut self.seats[seat].cash,
            Account::Pool(pool) => &mut self.pools[pool].cash,
            Account::Npc => &mut self.treasury,
            Account::Wallet(customer) => self.retail.as_mut().expect("retail wallet").wallet(customer),
            Account::Sink(sink) => &mut self.sinks[sink],
        }
    }

    pub(super) fn transfer(&mut self, from: Account, to: Account, amount: u128, reason: &str) -> Result<()> {
        let diagnostic = match reason {
            "ONLINE_SETUP" => "RETAIL_SETUP_COST",
            "RETAIL_CONSTRUCTION" => "RETAIL_CONSTRUCTION_COST",
            "ONLINE_FULFILMENT" => "NPC_FULFILMENT_COST",
            "NPC_PURCHASE" => "NPC_SETTLEMENT_MISMATCH",
            "FORECAST_FEE" if self.retail.is_some() => "WRONG_FORECAST",
            _ => "INVALID_TRANSFER",
        };
        let debit = self.balance(from).checked_sub(amount).ok_or("INVALID_TRANSFER")?;
        let credit = add(*self.balance(to), amount)?;
        check(credit <= i64::MAX as u128, "INVALID_TRANSFER")?;
        *self.balance(from) = debit;
        *self.balance(to) = credit;
        self.emit("LEDGER_TRANSFER", json!({"from": from.wire(), "to": to.wire(), "amountMgc": decimal(amount),
            "reason": reason}), diagnostic)
    }

    pub(super) fn resolve(&mut self) -> Result<()> {
        let priority = (self.base + usize::from(self.turn) - 1) % SEATS;
        let fee = n(&self.rules["actionFeeMgc"])?;
        for offset in 0..SEATS {
            let seat = (priority + offset) % SEATS;
            for (index, intent) in std::mem::take(&mut self.seats[seat].intents).iter().enumerate() {
                let action = Action { seat, index };
                let rejection = if self.seats[seat].cash < fee {
                    Some("NO_FEE_CASH")
                } else {
                    self.transfer(Account::Agent(seat), Account::Sink(FEE), fee, "ACTION_FEE")?;
                    match string(&intent["type"])? {
                        "build" => self.build(action, intent)?,
                        "produce" => self.produce(action, intent)?,
                        "swap" => self.swap(action, intent)?,
                        "offer_goods" => self.reserve(action, intent)?,
                        "open_retail_store" | "configure_sales" => self.retail_listing(action, intent)?,
                        _ => return Err("SCHEMA"),
                    }
                };
                if let Some(code) = rejection {
                    self.emit("ACTION_REJECTED", action.payload(json!({"code": code})), "WRONG_ACTION_OUTCOME")?;
                } else {
                    self.emit("ACTION_ACCEPTED", action.payload(json!({})), "WRONG_ACTION_OUTCOME")?;
                }
            }
        }
        Ok(())
    }

    fn build(&mut self, action: Action, intent: &Value) -> Result<Option<&'static str>> {
        let name = string(&intent["role"])?;
        let role = index(ROLES, name)?;
        let recipe = &self.rules["production"][name];
        let seat = &self.seats[action.seat];
        if add(seat.facilities[role], seat.pending[role])? >= n(&recipe["maxFacilities"])? {
            return Ok(Some("LIMIT_REACHED"));
        }
        let cost = n(&recipe["facilityCostMgc"])?;
        if seat.cash < cost {
            return Ok(Some("INSUFFICIENT_CASH"));
        }
        self.transfer(Account::Agent(action.seat), Account::Sink(FACILITY), cost, "FACILITY_COST")?;
        self.seats[action.seat].pending[role] += 1;
        self.emit("FACILITY_BUILT", action.payload(json!({"role": name})), "WRONG_PRODUCTION_TRANSITION")?;
        Ok(None)
    }

    fn produce(&mut self, action: Action, intent: &Value) -> Result<Option<&'static str>> {
        let qty = n(&intent["qty"])?;
        if qty == 0 {
            return Ok(Some("PARAMS"));
        }
        let name = string(&intent["role"])?;
        let role = index(ROLES, name)?;
        let seat = &self.seats[action.seat];
        let facilities = seat.facilities[role];
        let recipe = &self.rules["production"][name];
        if facilities == 0 {
            return Ok(Some("NO_FACILITY"));
        }
        let capacity = mul(facilities, n(&recipe["capacityPerTurn"])?)?;
        if qty > capacity - seat.counters.capacity[role] {
            return Ok(Some("CAPACITY"));
        }
        let in_flight = seat.jobs.iter().filter(|job| job.role == role).map(|job| job.qty).sum::<u128>();
        if add(qty, in_flight)? > mul(facilities, n(&recipe["maxInFlight"])?)? {
            return Ok(Some("INFLIGHT_LIMIT"));
        }
        let inputs = [mul(qty, n(&recipe["inputsPerUnit"]["RAW"])?)?, mul(qty, n(&recipe["inputsPerUnit"]["PART"])?)?];
        if (0..2).any(|resource| seat.inventory[resource] < inputs[resource]) {
            return Ok(Some("INSUFFICIENT_INPUT"));
        }
        let fee = mul(qty, n(&recipe["feePerUnitMgc"])?)?;
        if seat.cash < fee {
            return Ok(Some("INSUFFICIENT_CASH"));
        }
        let job = Job { id: self.next_job, role, qty, inputs, fee, start: self.turn,
            finish: self.turn.checked_add(number(&recipe["durationTurns"])?).ok_or("ARITHMETIC")? };
        self.transfer(Account::Agent(action.seat), Account::Sink(RECIPE), fee, "RECIPE_FEE")?;
        let seat = &mut self.seats[action.seat];
        for (resource, consumption) in inputs.into_iter().enumerate() {
            seat.inventory[resource] -= consumption;
        }
        seat.counters.capacity[role] += qty;
        let wire = job.wire(action.seat);
        seat.jobs.push(job);
        self.next_job = self.next_job.checked_add(1).ok_or("ARITHMETIC")?;
        self.emit("JOB_STARTED", action.payload(json!({"job": wire})), "WRONG_PRODUCTION_TRANSITION")?;
        Ok(None)
    }

    fn swap(&mut self, action: Action, intent: &Value) -> Result<Option<&'static str>> {
        let amount = n(&intent["amountIn"])?;
        let minimum = n(&intent["minOut"])?;
        if amount == 0 {
            return Ok(Some("PARAMS"));
        }
        let name = string(&intent["pool"])?;
        let pool = index(["RAW", "PART"], name)?;
        let direction = string(&intent["direction"])?;
        let buy = direction == "buy";
        let amm = &self.rules["amm"];
        let bounds = &amm["pools"][name];
        let cap = n(&bounds["swapQtyCap"])?;
        if !buy && amount > cap {
            return Ok(Some("QTY_CAP"));
        }
        if buy && amount > n(&bounds["maxBuyInputMgc"])? {
            return Ok(Some("INPUT_CAP"));
        }
        let seat = &self.seats[action.seat];
        if amount > if buy { seat.cash } else { seat.inventory[pool] } {
            return Ok(Some("INSUFFICIENT_BALANCE"));
        }
        let previous = self.pools[pool];
        let (input, output) = if buy { (previous.cash, previous.qty) } else { (previous.qty, previous.cash) };
        let weighted_input = mul(n(&amm["feeMultiplier"])?, amount)?;
        let denominator = add(mul(n(&amm["feeDenominator"])?, input)?, weighted_input)?;
        check(denominator > 0, "ARITHMETIC")?;
        let out = mul(weighted_input, output)? / denominator;
        if out == 0 {
            return Ok(Some("ZERO_OUTPUT"));
        }
        if buy && out > cap {
            return Ok(Some("OUTPUT_QTY_CAP"));
        }
        let (qty, cash) = if buy { (previous.qty - out, add(previous.cash, amount)?) }
            else { (add(previous.qty, amount)?, previous.cash - out) };
        if !(n(&bounds["minReserveQty"])?..=n(&bounds["maxReserveQty"])?).contains(&qty)
            || !(n(&bounds["minReserveMgc"])?..=n(&bounds["maxReserveMgc"])?).contains(&cash) {
            return Ok(Some("RESERVE_BOUND"));
        }
        if out < minimum {
            return Ok(Some("SLIPPAGE"));
        }
        check(mul(qty, cash)? >= mul(previous.qty, previous.cash)?, "WRONG_AMM_OUTCOME")?;
        if buy {
            let inventory = add(seat.inventory[pool], out)?;
            check(inventory <= MAX_INVENTORY, "INVENTORY_LIMIT")?;
            self.transfer(Account::Agent(action.seat), Account::Pool(pool), amount, "SWAP")?;
            self.seats[action.seat].inventory[pool] = inventory;
        } else {
            self.transfer(Account::Pool(pool), Account::Agent(action.seat), out, "SWAP")?;
            self.seats[action.seat].inventory[pool] -= amount;
        }
        self.pools[pool].qty = qty;
        self.emit("SWAP_EXECUTED", action.payload(json!({"pool": name, "direction": direction,
            "amountIn": decimal(amount), "amountOut": decimal(out), "previousReserves": previous.wire(),
            "newReserves": self.pools[pool].wire()})), "WRONG_AMM_OUTCOME")?;
        Ok(None)
    }

    fn reserve(&mut self, action: Action, intent: &Value) -> Result<Option<&'static str>> {
        let qty = n(&intent["qty"])?;
        let ask = n(&intent["askMgc"])?;
        let rules = &self.rules["npc"]["offers"];
        let tick = n(&rules["askTickMgc"])?;
        if ask == 0 || tick == 0 || ask % tick != 0
            || !(n(&rules["minQty"])?..=n(&rules["maxQty"])?).contains(&qty)
            || !(n(&rules["minAskMgc"])?..=n(&rules["maxAskMgc"])?).contains(&ask) {
            return Ok(Some("PARAMS"));
        }
        let reserved = self.offers.iter().filter(|offer| offer.seat == action.seat).map(|offer| offer.qty).sum::<u128>();
        if qty > self.seats[action.seat].inventory[2] - reserved {
            return Ok(Some("INSUFFICIENT_GOODS"));
        }
        self.offers.push(Offer { seat: action.seat, intent: action.index, qty, ask });
        self.emit("OFFER_RESERVED", action.payload(json!({"qty": decimal(qty), "askMgc": decimal(ask)})), "WRONG_RESERVATION")?;
        Ok(None)
    }

    pub(super) fn clear(&mut self) -> Result<()> {
        if self.retail.is_some() {
            return self.retail_clear();
        }
        let mut offers = std::mem::take(&mut self.offers);
        // Resolution inserted offers in cyclic Seat and intent order. Stable sorting preserves those ties.
        offers.sort_by_key(|offer| offer.ask);
        let mut remaining = self.demand;
        let mut low = None;
        let mut high = None;
        let mut releases = Vec::new();
        for offer in offers {
            let action = Action { seat: offer.seat, index: offer.intent };
            let fill = if offer.ask <= self.cap { offer.qty.min(remaining).min(self.treasury / offer.ask) } else { 0 };
            if fill > 0 {
                let payment = mul(fill, offer.ask)?;
                self.transfer(Account::Npc, Account::Agent(offer.seat), payment, "GOODS_FILL")?;
                self.seats[offer.seat].inventory[2] -= fill;
                remaining -= fill;
                self.emit("GOODS_FILLED", action.payload(json!({"qty": decimal(fill), "askMgc": decimal(offer.ask),
                    "paidMgc": decimal(payment)})), "WRONG_CLEARING_OUTCOME")?;
                low.get_or_insert(offer.ask);
                high = Some(offer.ask);
            }
            if fill < offer.qty {
                releases.push(action.payload(json!({"qty": decimal(offer.qty - fill)})));
            }
        }
        for release in releases {
            self.emit("RESERVATION_RELEASED", release, "WRONG_RESERVATION")?;
        }
        self.previous_sale = json!({"filledQty": decimal(self.demand - remaining), "lowestAskMgc": low.map(decimal),
            "highestAskMgc": high.map(decimal)});
        Ok(())
    }

    pub(super) fn charge(&mut self) -> Result<()> {
        for index in 0..SEATS {
            let seat = &self.seats[index];
            if seat.status == Status::Bankrupt {
                continue;
            }
            let upkeep = ROLES.into_iter().zip(seat.facilities).try_fold(0, |sum, (role, count)| {
                add(sum, mul(count, n(&self.rules["production"][role]["upkeepMgc"])?)?)
            })?;
            let holding = weighted(seat.inventory, RESOURCES, &self.rules["holdingMgc"])?;
            let retail = self.retail.is_some();
            let stores = if retail { seat.activated_stores(self.turn) } else { 0 };
            let store_upkeep = if stores > 0 {
                mul(stores as u128, n(&self.rules["npc"]["retail"]["storeUpkeepMgc"])?)?
            } else { 0 };
            let due = add(add(upkeep, holding)?, store_upkeep)?;
            if seat.cash < due {
                self.bankrupt(index)?;
            } else if due > 0 {
                let mut payload = json!({"seat": decimal(index), "upkeepMgc": decimal(upkeep), "holdingMgc": decimal(holding)});
                if retail {
                    self.trace.expect_mandatory_charge(self.turn, index, due)?;
                    payload["storeUpkeepMgc"] = decimal(store_upkeep);
                }
                self.transfer(Account::Agent(index), Account::Sink(FEE), due, "MANDATORY_CHARGES")?;
                self.emit("CHARGES_APPLIED", payload, if retail { "RETAIL_UPKEEP_COST" } else { "WRONG_CHARGES" })?;
            }
        }
        Ok(())
    }

    fn bankrupt(&mut self, seat: usize) -> Result<()> {
        let cash = self.seats[seat].cash;
        let retail = self.retail.is_some();
        if !retail || cash > 0 {
            self.transfer(Account::Agent(seat), Account::Sink(SEIZURE), cash, "BANKRUPTCY_SEIZURE")?;
        }
        let state = &mut self.seats[seat];
        state.status = Status::Bankrupt;
        state.facilities = [0; 3];
        state.pending = [0; 3];
        let inventory = std::mem::take(&mut state.inventory);
        let jobs = std::mem::take(&mut state.jobs);
        if retail {
            state.outlets.clear();
        }
        for (resource, qty) in inventory.into_iter().enumerate() {
            self.destroy(seat, resource, qty, "BANKRUPTCY_INVENTORY")?;
        }
        for job in jobs {
            self.destroy(seat, job.role, job.qty, "BANKRUPTCY_WORK_IN_PROGRESS")?;
        }
        self.emit("BANKRUPTCY", json!({"seat": decimal(seat), "seizedMgc": decimal(cash)}),
            if retail { "RETAIL_BANKRUPTCY_MISMATCH" } else { "WRONG_BANKRUPTCY_TRANSITION" })
    }

    fn destroy(&mut self, seat: usize, resource: usize, qty: u128, reason: &str) -> Result<()> {
        if qty > 0 {
            self.emit("RESOURCE_DESTROYED", json!({"seat": decimal(seat), "qty": decimal(qty),
                "resource": RESOURCES[resource], "reason": reason}), "WRONG_RESOURCE_DESTRUCTION")?;
        }
        Ok(())
    }

    pub(super) fn destroy_unfinished(&mut self) -> Result<()> {
        for seat in 0..SEATS {
            for job in std::mem::take(&mut self.seats[seat].jobs) {
                self.destroy(seat, job.role, job.qty, "MATCH_END_WORK_IN_PROGRESS")?;
            }
        }
        Ok(())
    }
}

fn index<const N: usize>(names: [&str; N], name: &str) -> Result<usize> {
    names.iter().position(|candidate| *candidate == name).ok_or("SCHEMA")
}
