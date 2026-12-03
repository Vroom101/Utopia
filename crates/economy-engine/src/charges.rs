use super::*;

impl Engine<'_> {
    pub(super) fn charge(&mut self) -> Result<()> {
        self.state["phase"] = json!("MANDATORY_CHARGES");
        for seat in 0..self.seats {
            let row = &self.state["seats"][seat];
            if row["status"] == "BANKRUPT" {
                continue;
            }
            let upkeep = ROLES.into_iter().try_fold(0, |sum, role| {
                add(sum, mul(number(&row["activeFacilities"][role])?, number(&self.rules["production"][role]["upkeepMgc"])?)?)
            })?;
            let holding = self.inventory_value(seat, "holdingMgc")?;
            let store_upkeep = if self.retail { self.retail_store_upkeep(seat)? } else { 0 };
            let due = add(add(upkeep, holding)?, store_upkeep)?;
            if number(&row["cashMgc"])? < due {
                self.bankrupt(seat)?;
                continue;
            }
            if due > 0 {
                self.transfer(Account::Seat(seat), Account::Sink("FEE"), due, "MANDATORY_CHARGES")?;
                let mut charges = json!({"seat": wire(seat), "upkeepMgc": wire(upkeep), "holdingMgc": wire(holding)});
                if self.retail {
                    charges["storeUpkeepMgc"] = wire(store_upkeep);
                }
                self.emit("CHARGES_APPLIED", charges)?;
            }
        }
        Ok(())
    }

    fn inventory_value(&self, seat: usize, rule: &str) -> Result<u128> {
        let inventory = &self.state["seats"][seat]["inventory"];
        RESOURCES.into_iter().try_fold(0, |sum, resource| {
            add(sum, mul(number(&inventory[resource])?, number(&self.rules[rule][resource])?)?)
        })
    }

    fn bankrupt(&mut self, seat: usize) -> Result<()> {
        let cash = number(&self.state["seats"][seat]["cashMgc"])?;
        self.transfer(Account::Seat(seat), Account::Sink("SEIZURE"), cash, "BANKRUPTCY_SEIZURE")?;
        for resource in RESOURCES {
            let inventory = &mut self.state["seats"][seat]["inventory"][resource];
            let qty = number(inventory)?;
            *inventory = wire(0);
            self.destroy(seat, resource, qty, "BANKRUPTCY_INVENTORY")?;
        }
        self.cancel_jobs(seat, "BANKRUPTCY_WORK_IN_PROGRESS")?;
        let row = &mut self.state["seats"][seat];
        row["activeFacilities"] = zero_roles();
        row["pendingFacilities"] = zero_roles();
        row["status"] = json!("BANKRUPT");
        if self.retail {
            row["warehouseGoodsQty"] = wire(0);
            row["outlets"] = json!([]);
        }
        self.emit("BANKRUPTCY", json!({"seat": wire(seat), "seizedMgc": wire(cash)}))
    }

    pub(super) fn destroy(&mut self, seat: usize, resource: &str, qty: u128, reason: &str) -> Result<()> {
        if qty > 0 {
            self.emit("RESOURCE_DESTROYED", json!({
                "seat": wire(seat), "resource": resource, "qty": wire(qty), "reason": reason,
            }))?;
        }
        Ok(())
    }

    pub(super) fn finish_match(&mut self) -> Result<Vec<Value>> {
        let starting_cash = number(&self.rules["match"]["startingCashMgc"])?;
        let mut marks = Vec::with_capacity(self.seats);
        for seat in 0..self.seats {
            self.cancel_jobs(seat, "MATCH_END_WORK_IN_PROGRESS")?;
            let cash = number(&self.state["seats"][seat]["cashMgc"])?;
            let salvage = self.inventory_value(seat, "salvageMgc")?;
            let mark = add(cash, salvage)?;
            let magnitude = i128::try_from(mark.abs_diff(starting_cash))
                .map_err(|_| EngineError::overflow())?;
            let profit = if mark < starting_cash { -magnitude } else { magnitude };
            marks.push(json!({
                "seat": wire(seat), "cashMgc": wire(cash), "salvageMgc": wire(salvage),
                "finalMarkMgc": wire(mark), "profitMgc": wire(profit),
            }));
        }
        Ok(marks)
    }
}
