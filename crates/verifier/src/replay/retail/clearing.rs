use super::*;
use super::super::settlement::FEE;

type Reservations = BTreeMap<(usize, OutletKey), u128>;

#[derive(Clone, Copy)]
struct Choice {
    seat: usize,
    key: OutletKey,
    ask: u128,
    utility: i128,
    priority: usize,
}

impl Choice {
    fn order(self) -> (std::cmp::Reverse<i128>, u128, usize, OutletKey) {
        (std::cmp::Reverse(self.utility), self.ask, self.priority, self.key)
    }
}

#[derive(Default)]
struct ChannelSales {
    count: u128,
    low: Option<u128>,
    high: Option<u128>,
}

impl ChannelSales {
    fn add(&mut self, ask: u128) {
        self.count += 1;
        self.low = Some(self.low.map_or(ask, |lowest| lowest.min(ask)));
        self.high = Some(self.high.map_or(ask, |highest| highest.max(ask)));
    }

    fn wire(&self) -> Value {
        json!({"filledQty": decimal(self.count), "lowestAcceptedAskMgc": self.low.map(decimal),
            "highestAcceptedAskMgc": self.high.map(decimal)})
    }
}

impl Match<'_> {
    pub(in crate::replay) fn retail_clear(&mut self) -> Result<()> {
        let mut reservations = self.allocate_outlet_stock()?;
        let mut sales = [ChannelSales::default(), ChannelSales::default()];
        let customer_count = self.retail.as_ref().ok_or("SCHEMA")?.scenario.customers.len();
        let shift = (usize::from(self.turn) - 1) % customer_count;
        for offset in 0..customer_count {
            let customer = (shift + offset) % customer_count;
            while self.retail.as_ref().ok_or("SCHEMA")?.turn_demand[customer].remaining > 0 {
                let Some(winner) = self.winner(customer, &reservations)? else { break };
                self.check_claimed_purchase(&reservations, Some((customer, winner)))?;
                self.settle_purchase(customer, winner, &mut reservations)?;
                let channel = usize::from(winner.key == OutletKey::Online);
                sales[channel].add(winner.ask);
            }
        }
        self.check_claimed_purchase(&reservations, None)?;
        for ((seat, key), qty) in reservations {
            if qty > 0 {
                self.emit("OUTLET_RESERVATION_RELEASED", json!({"seat": decimal(seat), "outlet": key.wire(),
                    "qty": decimal(qty)}), "RETAIL_STOCK_MISMATCH")?;
            }
        }
        self.retail.as_mut().ok_or("SCHEMA")?.previous_sales = json!({"STORE": sales[0].wire(), "ONLINE": sales[1].wire()});
        Ok(())
    }

    fn allocate_outlet_stock(&mut self) -> Result<Reservations> {
        let mut reservations = Reservations::new();
        for seat in 0..SEATS {
            if self.seats[seat].status != Status::Active {
                continue;
            }
            let keys: Vec<_> = self.seats[seat].outlets.iter()
                .filter_map(|(&key, outlet)| (outlet.activation <= self.turn).then_some(key)).collect();
            for &key in &keys {
                let outlet = self.seats[seat].outlets.get_mut(&key).ok_or("RETAIL_STOCK_MISMATCH")?;
                let returned = outlet.stock.saturating_sub(outlet.target);
                if returned > 0 {
                    outlet.stock -= returned;
                    self.stock_move(seat, key, returned, "TO_WAREHOUSE")?;
                }
            }
            let mut warehouse = self.seats[seat].warehouse()?;
            for &key in &keys {
                let outlet = self.seats[seat].outlets.get_mut(&key).ok_or("RETAIL_STOCK_MISMATCH")?;
                let replenished = warehouse.min(outlet.target - outlet.stock);
                if replenished > 0 {
                    outlet.stock += replenished;
                    warehouse -= replenished;
                    self.stock_move(seat, key, replenished, "TO_OUTLET")?;
                }
            }
            for key in keys {
                let outlet = self.seats[seat].outlets[&key];
                if outlet.stock > 0 {
                    reservations.insert((seat, key), outlet.stock);
                    self.emit("OUTLET_STOCK_RESERVED", json!({"seat": decimal(seat), "outlet": key.wire(),
                        "qty": decimal(outlet.stock), "askMgc": decimal(outlet.ask)}), "RETAIL_STOCK_MISMATCH")?;
                }
            }
        }
        Ok(reservations)
    }

    fn stock_move(&mut self, seat: usize, key: OutletKey, qty: u128, direction: &str) -> Result<()> {
        self.emit("OUTLET_STOCK_MOVED", json!({"seat": decimal(seat), "outlet": key.wire(),
            "direction": direction, "qty": decimal(qty)}), "RETAIL_STOCK_MISMATCH")
    }

    fn winner(&self, customer: usize, reservations: &Reservations) -> Result<Option<Choice>> {
        let retail = self.retail.as_ref().ok_or("SCHEMA")?;
        let wallet = retail.scenario.customers[customer].wallet;
        let mut selected: Option<Choice> = None;
        let first_seat = (self.base + usize::from(self.turn) - 1) % SEATS;
        for (&(seat, key), &qty) in reservations {
            let ask = self.seats[seat].outlets[&key].ask;
            if qty == 0 || ask > wallet {
                continue;
            }
            if let Some(utility) = self.purchase_utility(customer, key, ask)? && utility > 0 {
                let choice = Choice { seat, key, ask, utility, priority: (seat + SEATS - first_seat) % SEATS };
                if selected.is_none_or(|current| choice.order() < current.order()) {
                    selected = Some(choice);
                }
            }
        }
        Ok(selected)
    }

    fn purchase_utility(&self, customer: usize, key: OutletKey, price: u128) -> Result<Option<i128>> {
        let retail = self.retail.as_ref().ok_or("SCHEMA")?;
        let rules = &self.rules["npc"]["retail"];
        let preferences = &retail.scenario.customers[customer];
        let wtp = retail.turn_demand[customer].wtp;
        if price > wtp {
            return Ok(None);
        }
        let inconvenience = match key {
            OutletKey::Store(site) => {
                let travel = distance(&retail.scenario.town["homes"][preferences.home],
                    &retail.scenario.town["retailSites"][site])?;
                if travel > n(&rules["physicalTravelLimit"])? {
                    return Ok(None);
                }
                travel
            }
            OutletKey::Online => n(&rules["onlineInconvenience"])?,
        };
        let gain = mul(preferences.price_sensitivity, wtp - price)?;
        let cost = mul(preferences.convenience_sensitivity, inconvenience)?;
        let bonus = if key.channel() == preferences.preference { n(&rules["preferenceWeight"])? } else { 0 };
        let positive = i128::try_from(add(gain, bonus)?).map_err(|_| "ARITHMETIC")?;
        let negative = i128::try_from(cost).map_err(|_| "ARITHMETIC")?;
        Ok(Some(positive.checked_sub(negative).ok_or("ARITHMETIC")?))
    }

    fn check_claimed_purchase(&self, reservations: &Reservations, winner: Option<(usize, Choice)>) -> Result<()> {
        let Some(claim) = self.trace.retail_purchase(self.turn) else {
            return check(winner.is_none(), "NPC_UTILITY_MISMATCH");
        };
        let retail = self.retail.as_ref().ok_or("SCHEMA")?;
        let customer: usize = number(&claim["customerId"])?;
        let buyer = retail.scenario.customers.get(customer).ok_or("NPC_CUSTOMER_SET")?;
        let seat: usize = number(&claim["seat"])?;
        let seller = self.seats.get(seat).ok_or("SCHEMA")?;
        let key = OutletKey::parse(&claim["outlet"])?;
        check(seller.status == Status::Active, "RETAIL_SELLER_STATUS")?;
        let outlet = seller.outlets.get(&key).ok_or(if key == OutletKey::Online {
            "NPC_ONLINE_ORDER"
        } else { "NPC_INELIGIBLE_SALE" })?;
        check(outlet.activation <= self.turn, "RETAIL_ACTIVATION_MISMATCH")?;
        check(outlet.target > 0, "NPC_INELIGIBLE_SALE")?;
        let price = n(&claim["askMgc"])?;
        check(price == outlet.ask, "NPC_POSTED_PRICE")?;
        check(price <= buyer.wallet, "NPC_WALLET_OVERSPEND")?;
        let utility = self.purchase_utility(customer, key, price)?.ok_or("NPC_INELIGIBLE_SALE")?;
        check(utility > 0, "NPC_UTILITY_MISMATCH")?;
        check(reservations.get(&(seat, key)).is_some_and(|qty| *qty > 0), "NPC_RESERVATION_DEPLETED")?;
        check(retail.turn_demand[customer].remaining > 0, if key == OutletKey::Online {
            "NPC_ONLINE_ORDER"
        } else { "NPC_PURCHASE_ORDER" })?;
        let (expected_customer, best) = winner.ok_or("NPC_UTILITY_MISMATCH")?;
        check(customer == expected_customer, "NPC_PURCHASE_ORDER")?;
        check(seat == best.seat && key == best.key, "NPC_OUTLET_SELECTION")
    }

    fn settle_purchase(&mut self, customer: usize, winner: Choice, reservations: &mut Reservations) -> Result<()> {
        let gross_sequence = self.trace.next_sequence();
        let agent = Account::Agent(winner.seat);
        self.transfer(Account::Wallet(customer), agent, winner.ask, "NPC_PURCHASE")?;
        let fulfilment = if winner.key == OutletKey::Online {
            let fee = n(&self.rules["npc"]["retail"]["onlineFulfilmentMgc"])?;
            let fee_sequence = if fee == 0 {
                None
            } else {
                let sequence = self.trace.next_sequence();
                self.transfer(agent, Account::Sink(FEE), fee, "ONLINE_FULFILMENT")?;
                Some(decimal(sequence))
            };
            let retail = self.retail.as_ref().ok_or("SCHEMA")?;
            let home = retail.scenario.customers[customer].home;
            json!({"origin": retail.scenario.town["onlineHub"], "destination": cell(&retail.scenario.town["homes"][home]),
                "feeMgc": decimal(fee), "feeTransferSequence": fee_sequence})
        } else { Value::Null };
        let purchase_sequence = self.trace.next_sequence();
        self.emit("NPC_PURCHASED", json!({"customerId": decimal(customer), "seat": decimal(winner.seat),
            "outlet": winner.key.wire(), "qty": "1", "askMgc": decimal(winner.ask),
            "grossTransferSequence": decimal(gross_sequence), "fulfilment": fulfilment}),
            if winner.key == OutletKey::Online { "NPC_ONLINE_ORDER" } else { "NPC_SETTLEMENT_MISMATCH" })?;
        let retail = self.retail.as_mut().ok_or("SCHEMA")?;
        retail.purchases[customer].push(purchase_sequence);
        retail.turn_demand[customer].remaining -= 1;
        let seller = &mut self.seats[winner.seat];
        seller.inventory[2] -= 1;
        seller.outlets.get_mut(&winner.key).ok_or("NPC_RESERVATION_DEPLETED")?.stock -= 1;
        *reservations.get_mut(&(winner.seat, winner.key)).ok_or("NPC_RESERVATION_DEPLETED")? -= 1;
        Ok(())
    }
}
