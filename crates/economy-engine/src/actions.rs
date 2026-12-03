use super::*;

impl Engine<'_> {
    pub(super) fn resolve(&mut self) -> Result<()> {
        self.state["phase"] = json!("ACTION_RESOLUTION");
        for offset in 0..self.seats {
            let seat = (self.priority + offset) % self.seats;
            for (index, intent) in std::mem::take(&mut self.pending[seat]).iter().enumerate() {
                let fee = number(&self.rules["actionFeeMgc"])?;
                let rejection = if number(&self.state["seats"][seat]["cashMgc"])? < fee {
                    Some("NO_FEE_CASH")
                } else {
                    self.transfer(Account::Seat(seat), Account::Sink("FEE"), fee, "ACTION_FEE")?;
                    match string(&intent["type"])? {
                        "build" => self.build(seat, index, intent)?,
                        "swap" => self.swap(seat, index, intent)?,
                        "produce" => self.produce(seat, index, intent)?,
                        "open_retail_store" if self.retail => self.open_retail_store(seat, index, intent)?,
                        "configure_sales" if self.retail => self.configure_sales(seat, index, intent)?,
                        "offer_goods" => self.reserve_goods(seat, index, intent)?,
                        _ => Some("PARAMS"),
                    }
                };
                if let Some(code) = rejection {
                    self.emit("ACTION_REJECTED", json!({"seat": wire(seat), "intentIndex": wire(index), "code": code}))?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn accepted(&mut self, seat: usize, index: usize) -> Result<()> {
        self.emit("ACTION_ACCEPTED", json!({"seat": wire(seat), "intentIndex": wire(index)}))
    }

    fn build(&mut self, seat: usize, index: usize, intent: &Value) -> Result<Option<&'static str>> {
        let role = string(&intent["role"])?;
        if !ROLES.contains(&role) {
            return Ok(Some("PARAMS"));
        }
        let row = &self.state["seats"][seat];
        let rule = &self.rules["production"][role];
        let facilities = add(number(&row["activeFacilities"][role])?, number(&row["pendingFacilities"][role])?)?;
        if facilities >= number(&rule["maxFacilities"])? {
            return Ok(Some("LIMIT_REACHED"));
        }
        let cost = number(&rule["facilityCostMgc"])?;
        if number(&row["cashMgc"])? < cost {
            return Ok(Some("INSUFFICIENT_CASH"));
        }
        self.transfer(Account::Seat(seat), Account::Sink("FACILITY"), cost, "FACILITY_COST")?;
        increment(&mut self.state["seats"][seat]["pendingFacilities"][role], 1)?;
        self.emit("FACILITY_BUILT", json!({"seat": wire(seat), "intentIndex": wire(index), "role": role}))?;
        self.accepted(seat, index)?;
        Ok(None)
    }

    fn swap(&mut self, seat: usize, index: usize, intent: &Value) -> Result<Option<&'static str>> {
        let pool = string(&intent["pool"])?;
        let direction = string(&intent["direction"])?;
        let amount = number(&intent["amountIn"])?;
        let minimum = number(&intent["minOut"])?;
        if !["RAW", "PART"].contains(&pool) || !["buy", "sell"].contains(&direction) || amount == 0 {
            return Ok(Some("PARAMS"));
        }
        let buy = direction == "buy";
        let amm = &self.rules["amm"];
        let limits = &amm["pools"][pool];
        let cap = number(&limits["swapQtyCap"])?;
        if !buy && amount > cap {
            return Ok(Some("QTY_CAP"));
        }
        if buy && amount > number(&limits["maxBuyInputMgc"])? {
            return Ok(Some("INPUT_CAP"));
        }
        let row = &self.state["seats"][seat];
        let inventory = number(&row["inventory"][pool])?;
        let available = if buy { number(&row["cashMgc"])? } else { inventory };
        if available < amount {
            return Ok(Some("INSUFFICIENT_BALANCE"));
        }
        let previous = self.state["pools"][pool].clone();
        let qty = number(&previous["reserveQty"])?;
        let cash = number(&previous["reserveMgc"])?;
        let (reserve_in, reserve_out) = if buy { (cash, qty) } else { (qty, cash) };
        let effective = mul(amount, number(&amm["feeMultiplier"])?)?;
        let denominator = add(mul(reserve_in, number(&amm["feeDenominator"])?)?, effective)?;
        let output = mul(effective, reserve_out)?.checked_div(denominator).ok_or_else(EngineError::overflow)?;
        if output == 0 {
            return Ok(Some("ZERO_OUTPUT"));
        }
        if buy && output > cap {
            return Ok(Some("OUTPUT_QTY_CAP"));
        }
        let (next_qty, next_cash) = if buy { (sub(qty, output)?, add(cash, amount)?) }
            else { (add(qty, amount)?, sub(cash, output)?) };
        if !(number(&limits["minReserveQty"])?..=number(&limits["maxReserveQty"])?).contains(&next_qty)
            || !(number(&limits["minReserveMgc"])?..=number(&limits["maxReserveMgc"])?).contains(&next_cash)
        {
            return Ok(Some("RESERVE_BOUND"));
        }
        if output < minimum {
            return Ok(Some("SLIPPAGE"));
        }
        let (from, to, payment, next_inventory) = if buy {
            (Account::Seat(seat), Account::Pool(pool), amount, add(inventory, output)?)
        } else {
            (Account::Pool(pool), Account::Seat(seat), output, sub(inventory, amount)?)
        };
        if next_inventory > MAX_INVENTORY {
            return Err(EngineError::overflow());
        }
        self.transfer(from, to, payment, "SWAP")?;
        self.state["pools"][pool]["reserveQty"] = wire(next_qty);
        self.state["seats"][seat]["inventory"][pool] = wire(next_inventory);
        self.emit("SWAP_EXECUTED", json!({
            "seat": wire(seat), "intentIndex": wire(index), "pool": pool, "direction": direction,
            "amountIn": wire(amount), "amountOut": wire(output), "previousReserves": previous,
            "newReserves": self.state["pools"][pool],
        }))?;
        self.accepted(seat, index)?;
        Ok(None)
    }
}
