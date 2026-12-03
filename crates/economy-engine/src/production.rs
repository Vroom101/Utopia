use super::*;

fn resource_for(role: &Value) -> Result<&'static str> {
    match string(role)? {
        "Producer" => Ok("RAW"),
        "Manufacturer" => Ok("PART"),
        "Trader" => Ok("GOODS"),
        _ => Err(EngineError::invalid("invalid production role")),
    }
}

impl Engine<'_> {
    pub(super) fn produce(&mut self, seat: usize, index: usize, intent: &Value) -> Result<Option<&'static str>> {
        let role = string(&intent["role"])?;
        let quantity = number(&intent["qty"])?;
        if !ROLES.contains(&role) || quantity == 0 {
            return Ok(Some("PARAMS"));
        }
        let rule = &self.rules["production"][role];
        let row = &self.state["seats"][seat];
        let active = number(&row["activeFacilities"][role])?;
        if active == 0 {
            return Ok(Some("NO_FACILITY"));
        }
        let used = number(&row["turnCounters"]["capacityUsed"][role])?;
        let next_used = add(used, quantity)?;
        if next_used > mul(active, number(&rule["capacityPerTurn"])?)? {
            return Ok(Some("CAPACITY"));
        }
        let inflight = row["jobs"].as_array().unwrap().iter().filter(|job| job["role"] == role)
            .try_fold(0, |sum, job| add(sum, number(&job["quantity"])?))?;
        if add(inflight, quantity)? > mul(active, number(&rule["maxInFlight"])?)? {
            return Ok(Some("INFLIGHT_LIMIT"));
        }
        let raw = mul(quantity, number(&rule["inputsPerUnit"]["RAW"])?)?;
        let part = mul(quantity, number(&rule["inputsPerUnit"]["PART"])?)?;
        let raw_on_hand = number(&row["inventory"]["RAW"])?;
        let part_on_hand = number(&row["inventory"]["PART"])?;
        if raw > raw_on_hand || part > part_on_hand {
            return Ok(Some("INSUFFICIENT_INPUT"));
        }
        let cost = mul(quantity, number(&rule["feePerUnitMgc"])?)?;
        if cost > number(&row["cashMgc"])? {
            return Ok(Some("INSUFFICIENT_CASH"));
        }
        let id = u64::try_from(number(&self.state["nextJobId"])?).map_err(|_| EngineError::overflow())?;
        let next_id = id.checked_add(1).ok_or_else(EngineError::overflow)?;
        let completion = add(u128::from(self.turn), number(&rule["durationTurns"])?)?;
        let job = json!({
            "id": wire(id), "owner": wire(seat), "role": role, "quantity": wire(quantity),
            "inputsConsumed": {"RAW": wire(raw), "PART": wire(part)}, "gcSpentMgc": wire(cost),
            "startTurn": wire(self.turn), "completionTurn": wire(completion),
        });

        self.transfer(Account::Seat(seat), Account::Sink("RECIPE"), cost, "RECIPE_FEE")?;
        let row = &mut self.state["seats"][seat];
        row["inventory"]["RAW"] = wire(sub(raw_on_hand, raw)?);
        row["inventory"]["PART"] = wire(sub(part_on_hand, part)?);
        row["turnCounters"]["capacityUsed"][role] = wire(next_used);
        row["jobs"].as_array_mut().unwrap().push(job.clone());
        self.state["nextJobId"] = wire(next_id);
        self.emit("JOB_STARTED", json!({"seat": wire(seat), "intentIndex": wire(index), "job": job}))?;
        self.accepted(seat, index)?;
        Ok(None)
    }

    fn take_jobs(&mut self, seat: usize) -> Vec<Value> {
        let mut jobs = std::mem::take(self.state["seats"][seat]["jobs"].as_array_mut().unwrap());
        jobs.sort_by_key(|job| job["id"].as_str().unwrap().parse::<u64>().unwrap());
        jobs
    }

    pub(super) fn complete_jobs(&mut self) -> Result<()> {
        for seat in 0..self.seats {
            for job in self.take_jobs(seat) {
                let row = &mut self.state["seats"][seat];
                if number(&job["completionTurn"])? != u128::from(self.turn) {
                    row["jobs"].as_array_mut().unwrap().push(job);
                    continue;
                }
                let resource = resource_for(&job["role"])?;
                let inventory = &mut row["inventory"][resource];
                let quantity = add(number(inventory)?, number(&job["quantity"])?)?;
                if quantity > MAX_INVENTORY {
                    return Err(EngineError::overflow());
                }
                *inventory = wire(quantity);
                if self.retail && resource == "GOODS" {
                    increment(&mut row["warehouseGoodsQty"], number(&job["quantity"])?)?;
                }
                self.emit("JOB_COMPLETED", json!({"job": job}))?;
            }
        }
        Ok(())
    }

    pub(super) fn cancel_jobs(&mut self, seat: usize, reason: &str) -> Result<()> {
        for job in self.take_jobs(seat) {
            self.destroy(seat, resource_for(&job["role"])?, number(&job["quantity"])?, reason)?;
        }
        Ok(())
    }
}
