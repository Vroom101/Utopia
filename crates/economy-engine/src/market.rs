use super::*;

pub(super) struct Offer {
    seat: usize,
    index: usize,
    quantity: u128,
    ask: u128,
}

impl Engine<'_> {
    pub(super) fn reserve_goods(&mut self, seat: usize, index: usize, intent: &Value) -> Result<Option<&'static str>> {
        let quantity = number(&intent["qty"])?;
        let ask = number(&intent["askMgc"])?;
        let rule = &self.rules["npc"]["offers"];
        let tick = number(&rule["askTickMgc"])?;
        if quantity == 0 || ask == 0 || !ask.is_multiple_of(tick)
            || !(number(&rule["minQty"])?..=number(&rule["maxQty"])?).contains(&quantity)
            || !(number(&rule["minAskMgc"])?..=number(&rule["maxAskMgc"])?).contains(&ask)
        {
            return Ok(Some("PARAMS"));
        }
        let reserved = self.offers.iter().filter(|offer| offer.seat == seat)
            .try_fold(0, |sum, offer| add(sum, offer.quantity))?;
        let inventory = number(&self.state["seats"][seat]["inventory"]["GOODS"])?;
        if quantity > sub(inventory, reserved)? {
            return Ok(Some("INSUFFICIENT_GOODS"));
        }
        self.offers.push(Offer { seat, index, quantity, ask });
        self.emit("OFFER_RESERVED", json!({
            "seat": wire(seat), "intentIndex": wire(index), "qty": wire(quantity), "askMgc": wire(ask),
        }))?;
        self.accepted(seat, index)?;
        Ok(None)
    }

    pub(super) fn clear_goods(&mut self) -> Result<()> {
        self.state["phase"] = json!("GOODS_CLEARING");
        let mut offers = std::mem::take(&mut self.offers);
        // Stable sort preserves cyclic Seat priority and submission order for equal asks.
        offers.sort_by_key(|offer| offer.ask);
        let demand = number(&self.state["demand"]["qty"])?;
        let cap = number(&self.state["demand"]["capMgc"])?;
        let mut remaining = demand;
        let mut lowest = None;
        let mut highest = None;
        let mut releases = Vec::new();
        for Offer { seat, index, quantity, ask } in offers {
            let treasury = number(&self.state["npcTreasuryMgc"])?;
            let filled = if ask <= cap { quantity.min(remaining).min(treasury / ask) } else { 0 };
            if filled > 0 {
                let payment = mul(filled, ask)?;
                self.transfer(Account::Npc, Account::Seat(seat), payment, "GOODS_FILL")?;
                let inventory = &mut self.state["seats"][seat]["inventory"]["GOODS"];
                *inventory = wire(sub(number(inventory)?, filled)?);
                remaining = sub(remaining, filled)?;
                lowest.get_or_insert(ask);
                highest = Some(ask);
                self.emit("GOODS_FILLED", json!({
                    "seat": wire(seat), "intentIndex": wire(index), "qty": wire(filled),
                    "askMgc": wire(ask), "paidMgc": wire(payment),
                }))?;
            }
            let unfilled = sub(quantity, filled)?;
            if unfilled > 0 {
                releases.push(json!({"seat": wire(seat), "intentIndex": wire(index), "qty": wire(unfilled)}));
            }
        }
        for release in releases {
            self.emit("RESERVATION_RELEASED", release)?;
        }
        self.state["previousNpcResult"] = json!({
            "filledQty": wire(sub(demand, remaining)?), "lowestAskMgc": lowest.map(wire),
            "highestAskMgc": highest.map(wire),
        });
        Ok(())
    }
}
