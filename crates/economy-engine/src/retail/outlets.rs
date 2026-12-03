use super::*;

fn valid_listing(rules: &Value, key: &Value, listing: &Value) -> Result<bool> {
    let rule = &rules["npc"]["retail"]["listing"][string(&key["channel"])?];
    let ask = number(&listing["askMgc"])?;
    let tick = number(&rule["askTickMgc"])?;
    Ok((number(&rule["minAskMgc"])?..=number(&rule["maxAskMgc"])?).contains(&ask)
        && ask.checked_rem(tick) == Some(0)
        && number(&listing["stockTargetQty"])? <= number(&rule["maxStockTargetQty"])?)
}

fn outlet_row(key: &Value, turn: impl ToString, listing: &Value) -> Value {
    json!({
        "outlet":key, "activationTurn":wire(turn), "stockQty":"0",
        "askMgc":listing["askMgc"], "stockTargetQty":listing["stockTargetQty"],
    })
}

pub(super) fn outlet_order(key: &Value) -> Result<(bool, u128)> {
    if key["channel"] == "ONLINE" {
        Ok((true, 0))
    } else {
        Ok((false, number(&key["siteId"])?))
    }
}

pub(in crate) fn validate_stock(state: &Value, rules: &Value) -> Result<()> {
    let last_turn = number(&state["turn"])?;
    let stores_limit = number(&rules["npc"]["retail"]["storeLimitPerSeat"])?;
    let sites = rows(&state["town"]["retailSites"]).len() as u128;
    for row in rows(&state["seats"]) {
        let mut total = number(&row["warehouseGoodsQty"])?;
        let mut previous = None;
        let mut stores = 0;
        for outlet in rows(&row["outlets"]) {
            let key = &outlet["outlet"];
            let order @ (online, site) = outlet_order(key)?;
            range(previous.is_none_or(|prior| prior < order), "outlets must be unique and canonically sorted")?;
            previous = Some(order);
            let activation = number(&outlet["activationTurn"])?;
            let stock = number(&outlet["stockQty"])?;
            if online {
                range(activation <= last_turn, "online outlet activation cannot be pending")?;
            } else {
                stores += 1;
                range(site < sites && activation <= add(last_turn, 1)? && activation >= 2,
                    "invalid store site or activation Turn")?;
            }
            range(valid_listing(rules, key, outlet)? && (activation <= last_turn || stock == 0),
                "invalid listing or stocked pending outlet")?;
            total = add(total, stock)?;
        }
        range(stores <= stores_limit, "Seat exceeds store limit")?;
        range(total == number(&row["inventory"]["GOODS"])?, "warehouse and outlet stock must equal completed GOODS")?;
    }
    Ok(())
}

impl Engine<'_> {
    pub(in crate) fn retail_store_upkeep(&self, seat: usize) -> Result<u128> {
        let mut count = 0;
        for outlet in rows(&self.state["seats"][seat]["outlets"]) {
            if outlet["outlet"]["channel"] == "STORE" && activated(outlet, self.turn)? {
                count = add(count, 1)?;
            }
        }
        mul(count, number(&self.rules["npc"]["retail"]["storeUpkeepMgc"])?)
    }

    pub(in crate) fn open_retail_store(&mut self, seat: usize, index: usize, intent: &Value) -> Result<Option<&'static str>> {
        let key = json!({"channel":"STORE", "siteId":intent["siteId"]});
        let (_, site) = outlet_order(&key)?;
        if site >= rows(&self.state["town"]["retailSites"]).len() as u128
            || !valid_listing(self.rules, &key, intent)?
        {
            return Ok(Some("PARAMS"));
        }
        let row = &self.state["seats"][seat];
        let retail = &self.rules["npc"]["retail"];
        let mut stores = 0;
        let mut insertion = 0;
        for outlet in rows(&row["outlets"]) {
            let (online, existing) = outlet_order(&outlet["outlet"])?;
            if !online {
                if existing == site {
                    return Ok(Some("LIMIT_REACHED"));
                }
                stores += 1;
                insertion += usize::from(existing < site);
            }
        }
        if stores >= number(&retail["storeLimitPerSeat"])? {
            return Ok(Some("LIMIT_REACHED"));
        }
        let cost = number(&retail["storeConstructionMgc"])?;
        if number(&row["cashMgc"])? < cost {
            return Ok(Some("INSUFFICIENT_CASH"));
        }
        let activation = add(u128::from(self.turn), 1)?;
        self.transfer(Account::Seat(seat), Account::Sink("FACILITY"), cost, "RETAIL_CONSTRUCTION")?;
        self.state["seats"][seat]["outlets"].as_array_mut().unwrap()
            .insert(insertion, outlet_row(&key, activation, intent));
        self.emit("RETAIL_STORE_BUILT", json!({
            "seat":wire(seat), "intentIndex":wire(index), "siteId":intent["siteId"], "activationTurn":wire(activation),
            "askMgc":intent["askMgc"], "stockTargetQty":intent["stockTargetQty"],
        }))?;
        self.accepted(seat, index)?;
        Ok(None)
    }

    pub(in crate) fn activate_retail_stores(&mut self) -> Result<()> {
        for seat in 0..self.seats {
            let count = rows(&self.state["seats"][seat]["outlets"]).len();
            for index in 0..count {
                let outlet = &self.state["seats"][seat]["outlets"][index];
                if outlet["outlet"]["channel"] == "STORE" && number(&outlet["activationTurn"])? == u128::from(self.turn) {
                    self.emit("RETAIL_STORE_ACTIVATED", json!({"seat":wire(seat), "siteId":outlet["outlet"]["siteId"]}))?;
                }
            }
        }
        Ok(())
    }

    pub(in crate) fn configure_sales(&mut self, seat: usize, index: usize, intent: &Value) -> Result<Option<&'static str>> {
        let key = &intent["outlet"];
        if !valid_listing(self.rules, key, intent)? {
            return Ok(Some("PARAMS"));
        }
        let row = &self.state["seats"][seat];
        let existing = rows(&row["outlets"]).iter().position(|outlet| outlet["outlet"] == *key);
        if let Some(existing) = existing {
            let outlet = &mut self.state["seats"][seat]["outlets"][existing];
            outlet["askMgc"] = intent["askMgc"].clone();
            outlet["stockTargetQty"] = intent["stockTargetQty"].clone();
        } else {
            if key["channel"] != "ONLINE" {
                return Ok(Some("PARAMS"));
            }
            let cost = number(&self.rules["npc"]["retail"]["onlineSetupMgc"])?;
            if number(&row["cashMgc"])? < cost {
                return Ok(Some("INSUFFICIENT_CASH"));
            }
            self.transfer(Account::Seat(seat), Account::Sink("FACILITY"), cost, "ONLINE_SETUP")?;
            self.state["seats"][seat]["outlets"].as_array_mut().unwrap().push(outlet_row(key, self.turn, intent));
        }
        self.emit("SALES_CONFIGURED", json!({
            "seat":wire(seat), "intentIndex":wire(index), "outlet":key,
            "askMgc":intent["askMgc"], "stockTargetQty":intent["stockTargetQty"],
        }))?;
        self.accepted(seat, index)?;
        Ok(None)
    }
}
