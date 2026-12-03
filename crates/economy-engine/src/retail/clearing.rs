use std::cmp::Reverse;

use super::observation::outlet_location;
use super::*;

struct Reservation {
    seat: usize,
    index: usize,
    key: Value,
    ask: u128,
    remaining: u128,
    location: Value,
}

impl Engine<'_> {
    pub(in crate) fn clear_retail(&mut self) -> Result<()> {
        self.state["phase"] = json!("GOODS_CLEARING");
        let mut reservations = self.allocate_outlet_stock()?;
        let mut sales = empty_sales();
        let count = rows(&self.state["customers"]).len();
        let first = (usize::from(self.turn) - 1) % count;
        for customer in (first..count).chain(0..first) {
            while self.state["customers"][customer]["turnDemand"]["remainingQty"] != "0" {
                let Some(winner) = self.choose_outlet(customer, &reservations)? else {
                    break;
                };
                let reservation = &mut reservations[winner];
                self.settle_sale(customer, reservation)?;
                update_sales(&mut sales[string(&reservation.key["channel"])?], reservation.ask)?;
            }
        }
        for reservation in reservations {
            if reservation.remaining > 0 {
                self.emit("OUTLET_RESERVATION_RELEASED", json!({
                    "seat":wire(reservation.seat), "outlet":reservation.key, "qty":wire(reservation.remaining),
                }))?;
            }
        }
        self.state["previousChannelSales"] = sales;
        outlets::validate_stock(&self.state, self.rules)
    }

    fn allocate_outlet_stock(&mut self) -> Result<Vec<Reservation>> {
        let mut reservations = Vec::new();
        for seat in 0..self.seats {
            let row = &self.state["seats"][seat];
            if row["status"] != "ACTIVE" {
                continue;
            }
            let outlets = rows(&row["outlets"]);
            let mut activated_outlets = Vec::new();
            for (index, outlet) in outlets.iter().enumerate() {
                if activated(outlet, self.turn)? {
                    activated_outlets.push(index);
                }
            }
            for &index in &activated_outlets {
                self.move_stock(seat, index, true)?;
            }
            for &index in &activated_outlets {
                self.move_stock(seat, index, false)?;
            }
            for index in activated_outlets {
                let outlet = &self.state["seats"][seat]["outlets"][index];
                let qty = number(&outlet["stockQty"])?;
                if qty == 0 {
                    continue;
                }
                let key = outlet["outlet"].clone();
                let ask = number(&outlet["askMgc"])?;
                let location = outlet_location(&self.state, &key)?;
                self.emit("OUTLET_STOCK_RESERVED", json!({
                    "seat":wire(seat), "outlet":key, "qty":wire(qty), "askMgc":wire(ask),
                }))?;
                reservations.push(Reservation { seat, index, key, ask, remaining: qty, location });
            }
        }
        Ok(reservations)
    }

    fn move_stock(&mut self, seat: usize, index: usize, returning: bool) -> Result<()> {
        let row = &mut self.state["seats"][seat];
        let warehouse = number(&row["warehouseGoodsQty"])?;
        let outlet = &row["outlets"][index];
        let stock = number(&outlet["stockQty"])?;
        let target = number(&outlet["stockTargetQty"])?;
        let qty = if returning { stock.saturating_sub(target) } else { target.saturating_sub(stock).min(warehouse) };
        if qty == 0 {
            return Ok(());
        }
        let key = outlet["outlet"].clone();
        let (warehouse, stock, direction) = if returning {
            (add(warehouse, qty)?, sub(stock, qty)?, "TO_WAREHOUSE")
        } else {
            (sub(warehouse, qty)?, add(stock, qty)?, "TO_OUTLET")
        };
        row["warehouseGoodsQty"] = wire(warehouse);
        row["outlets"][index]["stockQty"] = wire(stock);
        self.emit("OUTLET_STOCK_MOVED", json!({
            "seat":wire(seat), "outlet":key, "direction":direction, "qty":wire(qty),
        }))
    }

    fn choose_outlet(&self, id: usize, reservations: &[Reservation]) -> Result<Option<usize>> {
        let customer = &self.state["customers"][id];
        let home = &self.state["town"]["homes"][number(&customer["homeId"])? as usize];
        let wallet = number(&customer["walletMgc"])?;
        let wtp = number(&customer["turnDemand"]["wtpMgc"])?;
        let price_sensitivity = number(&customer["priceSensitivity"])?;
        let convenience = number(&customer["convenienceSensitivity"])?;
        let preferred = &customer["channelPreference"];
        let rule = &self.rules["npc"]["retail"];
        let mut best = None;
        for (index, reservation) in reservations.iter().enumerate() {
            if reservation.remaining == 0 || reservation.ask > wallet || reservation.ask > wtp {
                continue;
            }
            let channel = &reservation.key["channel"];
            let distance = if *channel == "ONLINE" {
                number(&rule["onlineInconvenience"])?
            } else {
                let distance = distance(home, &reservation.location)?;
                if distance > number(&rule["physicalTravelLimit"])? {
                    continue;
                }
                distance
            };
            let surplus = signed(mul(price_sensitivity, sub(wtp, reservation.ask)?)?)?;
            let inconvenience = signed(mul(convenience, distance)?)?;
            let preference = if channel == preferred { signed(number(&rule["preferenceWeight"])?)? } else { 0 };
            let utility = surplus.checked_sub(inconvenience).and_then(|score| score.checked_add(preference))
                .ok_or_else(EngineError::overflow)?;
            if utility <= 0 {
                continue;
            }
            let priority = (reservation.seat + self.seats - self.priority) % self.seats;
            let rank = (utility, Reverse(reservation.ask), Reverse(priority), Reverse(reservation.index));
            if best.as_ref().is_none_or(|(previous, _)| rank > *previous) {
                best = Some((rank, index));
            }
        }
        Ok(best.map(|(_, index)| index))
    }

    fn settle_sale(&mut self, customer: usize, reservation: &mut Reservation) -> Result<()> {
        let seat = reservation.seat;
        let key = &reservation.key;
        self.transfer(Account::Customer(customer), Account::Seat(seat), reservation.ask, "NPC_PURCHASE")?;
        let gross_sequence = self.sequence;
        let fulfilment = if key["channel"] == "ONLINE" {
            let fee = number(&self.rules["npc"]["retail"]["onlineFulfilmentMgc"])?;
            self.transfer(Account::Seat(seat), Account::Sink("FEE"), fee, "ONLINE_FULFILMENT")?;
            let home = number(&self.state["customers"][customer]["homeId"])? as usize;
            json!({
                "origin":self.state["town"]["onlineHub"], "destination":location(&self.state["town"]["homes"][home]),
                "feeMgc":wire(fee), "feeTransferSequence":(fee > 0).then(|| wire(self.sequence)),
            })
        } else {
            Value::Null
        };

        let row = &mut self.state["seats"][seat];
        decrement(&mut row["inventory"]["GOODS"])?;
        decrement(&mut row["outlets"][reservation.index]["stockQty"])?;
        decrement(&mut self.state["customers"][customer]["turnDemand"]["remainingQty"])?;
        reservation.remaining = sub(reservation.remaining, 1)?;
        self.emit("NPC_PURCHASED", json!({
            "seat":wire(seat), "customerId":wire(customer), "outlet":key, "qty":"1",
            "askMgc":wire(reservation.ask), "grossTransferSequence":wire(gross_sequence), "fulfilment":fulfilment,
        }))?;
        self.state["customers"][customer]["purchaseSequences"].as_array_mut().unwrap().push(wire(self.sequence));
        Ok(())
    }
}

fn signed(value: u128) -> Result<i128> {
    i128::try_from(value).map_err(|_| EngineError::overflow())
}

fn decrement(value: &mut Value) -> Result<()> {
    *value = wire(sub(number(value)?, 1)?);
    Ok(())
}

fn update_sales(sales: &mut Value, ask: u128) -> Result<()> {
    increment(&mut sales["filledQty"], 1)?;
    for (key, better) in [
        ("lowestAcceptedAskMgc", u128::min as fn(u128, u128) -> u128),
        ("highestAcceptedAskMgc", u128::max),
    ] {
        let current = &mut sales[key];
        *current = if current.is_null() { wire(ask) } else { wire(better(number(current)?, ask)) };
    }
    Ok(())
}
