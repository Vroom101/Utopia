mod clearing;

use std::collections::BTreeSet;

use super::settlement::{Account, Action, FACILITY};
use super::*;
use crate::retail_scenario::Scenario;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum OutletKey {
    Store(usize),
    Online,
}

impl OutletKey {
    fn parse(value: &Value) -> Result<Self> {
        match string(&value["channel"])? {
            "STORE" => Ok(Self::Store(number(&value["siteId"])?)),
            "ONLINE" => Ok(Self::Online),
            _ => Err("SCHEMA"),
        }
    }

    fn wire(self) -> Value {
        match self {
            Self::Store(site) => json!({"channel": "STORE", "siteId": decimal(site)}),
            Self::Online => json!({"channel": "ONLINE"}),
        }
    }

    fn channel(self) -> &'static str {
        match self {
            Self::Store(_) => "STORE",
            Self::Online => "ONLINE",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Outlet {
    activation: u16,
    ask: u128,
    target: u128,
    stock: u128,
}

#[cfg(test)]
impl Outlet {
    // Test seam: an outlet whose activation Turn is chosen by the test, with no stock.
    pub(super) fn pending(activation: u16, ask: u128, target: u128) -> Self {
        Self { activation, ask, target, stock: 0 }
    }
}

struct CustomerTurn {
    assigned: u128,
    remaining: u128,
    wtp: u128,
}

pub(super) struct Retail {
    scenario: Scenario,
    ruleset_digest: Value,
    pub(super) genesis_sink: u128,
    turn_demand: Vec<CustomerTurn>,
    signal: Option<usize>,
    purchases: Vec<Vec<usize>>,
    previous_outlets: [Vec<Value>; SEATS],
    previous_channels: [Vec<&'static str>; SEATS],
    previous_sales: Value,
    eligible_sites: Vec<Value>,
    residents: Vec<Value>,
}

impl Retail {
    pub(super) fn new(rules: &Value, manifest: &Value, seed: codec::B256, base: usize) -> Result<Self> {
        let ruleset_digest = decimal(hex::encode(retail_digest(rules, "RULESET", "ruleset")?));
        check(ruleset_digest == manifest["rulesetSha256"], "WRONG_COMMITMENT")?;
        let scenario = Scenario::new(rules, seed)?;
        check(scenario.priority_base == base, "PRIORITY_BASE_MISMATCH")?;
        let homes = rows(&scenario.town["homes"])?;
        let mut people = [0; 4];
        let mut occupied_homes = BTreeSet::new();
        for customer in &scenario.customers {
            let area: usize = number(&homes[customer.home]["neighbourhoodId"])?;
            *people.get_mut(area).ok_or("TOWN_MISMATCH")? += 1;
            occupied_homes.insert(customer.home);
        }
        let max_distance = n(&rules["npc"]["retail"]["physicalTravelLimit"])?;
        let eligible_sites = rows(&scenario.town["retailSites"])?.iter().map(|site| {
            let mut count = 0;
            for &home in &occupied_homes {
                count += usize::from(distance(site, &homes[home])? <= max_distance);
            }
            let mut projected = site.clone();
            projected["householdCatchmentCount"] = decimal(count);
            Ok(projected)
        }).collect::<Result<Vec<_>>>()?;
        let residents = people.into_iter().enumerate().map(|(id, count)| {
            json!({"neighbourhoodId": decimal(id), "residentCount": decimal(count)})
        }).collect();
        let purchases = vec![Vec::new(); scenario.customers.len()];
        Ok(Self { scenario, ruleset_digest, genesis_sink: n(&rules["genesis"]["sinks"]["GENESIS_PART"])?,
            turn_demand: Vec::new(), purchases, signal: None, previous_outlets: array::from_fn(|_| Vec::new()),
            previous_channels: array::from_fn(|_| Vec::new()), previous_sales: Value::Null, eligible_sites, residents })
    }

    pub(super) fn state(&self, state: &mut Value, seed: codec::B256) {
        let customers = self.scenario.customers.iter().enumerate().map(|(id, customer)| {
            let mut wire = customer.wire(id);
            wire["turnDemand"] = self.turn_demand.get(id).map_or(Value::Null, |demand| {
                json!({"assignedQty": decimal(demand.assigned), "remainingQty": decimal(demand.remaining),
                    "wtpMgc": decimal(demand.wtp)})
            });
            wire["purchaseSequences"] = json!(self.purchases[id].iter().map(decimal).collect::<Vec<_>>());
            wire
        }).collect::<Vec<_>>();
        for field in ["npcTreasuryMgc", "demand", "reservations", "previousNpcResult"] {
            state.as_object_mut().expect("constructed state object").remove(field);
        }
        state["schemaVersion"] = json!("0.9");
        state["scenarioSeed"] = decimal(hex::encode(seed));
        state["rulesetSha256"] = self.ruleset_digest.clone();
        state["sinks"]["GENESIS_PART"] = decimal(self.genesis_sink);
        state["town"] = self.scenario.town.clone();
        state["customers"] = json!(customers);
        state["outletReservations"] = json!([]);
        state["retailDemandQty"] = if self.turn_demand.is_empty() { Value::Null }
            else { decimal(self.turn_demand.iter().map(|demand| demand.assigned).sum::<u128>()) };
        state["previousChannelSales"] = self.previous_sales.clone();
    }

    pub(super) fn terminal_balances(&self, balances: &mut Value) {
        balances["GENESIS_PART"] = decimal(self.genesis_sink);
        balances["npcWallets"] = json!(self.scenario.customers.iter().enumerate().map(|(id, customer)| {
            json!({"customerId": decimal(id), "walletMgc": decimal(customer.wallet)})
        }).collect::<Vec<_>>());
    }

    pub(super) fn forecast_signal(&self) -> Result<usize> {
        self.signal.ok_or("WRONG_FORECAST")
    }

    pub(super) fn wallet(&mut self, customer: usize) -> &mut u128 {
        &mut self.scenario.customers[customer].wallet
    }

    pub(super) fn observation(&self, value: &mut Value, seat: usize, state: &Seat, turn: u16) -> Result<()> {
        value.as_object_mut().expect("constructed observation").remove("previousNpcResult");
        value["schemaVersion"] = json!("0.9");
        value["warehouseGoodsQty"] = decimal(state.warehouse()?);
        value["ownOutlets"] = json!(state.outlets.iter().map(|(&key, &outlet)| {
            let status = if outlet.activation > turn { "PENDING" } else if outlet.target == 0 { "SUSPENDED" } else { "ACTIVE" };
            json!({"outlet": key.wire(), "status": status, "askMgc": decimal(outlet.ask), "stockQty": decimal(outlet.stock),
                "stockTargetQty": decimal(outlet.target), "unmetTargetQty": decimal(outlet.target.saturating_sub(outlet.stock)),
                "location": self.location(key)})
        }).collect::<Vec<_>>());
        value["eligibleSites"] = json!(self.eligible_sites);
        value["neighbourhoodResidents"] = json!(self.residents);
        value["previousCompetitorOutlets"] = json!(self.previous_outlets.iter().enumerate()
            .filter(|(owner, _)| *owner != seat).flat_map(|(_, outlets)| outlets).collect::<Vec<_>>());
        value["previousCompetitorChannels"] = json!(self.previous_channels.iter().enumerate()
            .filter(|(owner, channels)| *owner != seat && !channels.is_empty())
            .map(|(owner, channels)| json!({"seat": decimal(owner), "channels": channels})).collect::<Vec<_>>());
        value["previousChannelSales"] = self.previous_sales.clone();
        Ok(())
    }

    fn location(&self, key: OutletKey) -> Value {
        match key {
            OutletKey::Online => Value::Null,
            OutletKey::Store(site) => cell(&self.scenario.town["retailSites"][site]),
        }
    }
}

fn cell(row: &Value) -> Value {
    json!({"x": row["x"], "y": row["y"]})
}

fn distance(left: &Value, right: &Value) -> Result<u128> {
    add(n(&left["x"])?.abs_diff(n(&right["x"])?), n(&left["y"])?.abs_diff(n(&right["y"])?))
}

impl Seat {
    pub(super) fn activated_stores(&self, turn: u16) -> usize {
        self.outlets.iter().filter(|(key, outlet)| matches!(key, OutletKey::Store(_))
            && outlet.activation <= turn).count()
    }

    pub(super) fn warehouse(&self) -> Result<u128> {
        let allocated = self.outlets.values().try_fold(0, |sum, outlet| add(sum, outlet.stock))?;
        self.inventory[2].checked_sub(allocated).ok_or("RETAIL_STOCK_MISMATCH")
    }

    pub(super) fn retail_outlet_rows(&self) -> Value {
        json!(self.outlets.iter().map(|(&key, outlet)| {
            json!({"outlet": key.wire(), "activationTurn": decimal(outlet.activation), "askMgc": decimal(outlet.ask),
                "stockTargetQty": decimal(outlet.target), "stockQty": decimal(outlet.stock)})
        }).collect::<Vec<_>>())
    }
}

impl Match<'_> {
    pub(super) fn retail_genesis(&mut self, state_digest: &str, manifest: &Value) -> Result<()> {
        self.emit("MATCH_START", json!({"genesisStateSha256": manifest["genesisStateSha256"]}), "WRONG_GENESIS")?;
        let retail = self.retail.as_ref().ok_or("SCHEMA")?;
        let claimed = self.trace.next_payload(self.turn, "TOWN_GENERATED").ok_or("TOWN_MISMATCH")?;
        check(claimed["town"] == retail.scenario.town, "TOWN_MISMATCH")?;
        let actual = rows(&claimed["customerHomes"])?;
        check(actual.len() == retail.scenario.customers.len()
            && actual.iter().enumerate().all(|(id, row)| row["customerId"] == decimal(id)), "NPC_CUSTOMER_SET")?;
        let homes = retail.scenario.customers.iter().enumerate().map(|(id, customer)| {
            json!({"customerId": decimal(id), "homeId": decimal(customer.home)})
        }).collect::<Vec<_>>();
        self.emit("TOWN_GENERATED", json!({"town": retail.scenario.town, "customerHomes": homes}), "NPC_HOME_MISMATCH")?;
        check(state_digest == manifest["genesisStateSha256"], "NPC_GENESIS_TRAITS")
    }

    pub(super) fn retail_activate(&mut self) -> Result<()> {
        for seat in 0..SEATS {
            let due = self.seats[seat].outlets.iter().filter_map(|(&key, outlet)| match key {
                OutletKey::Store(site) if outlet.activation == self.turn => Some(site),
                _ => None,
            }).collect::<Vec<_>>();
            for site in due {
                self.emit("RETAIL_STORE_ACTIVATED", json!({"seat": decimal(seat), "siteId": decimal(site)}),
                    "RETAIL_ACTIVATION_MISMATCH")?;
            }
        }
        Ok(())
    }

    pub(super) fn retail_start(&mut self) -> Result<()> {
        let retail = self.retail.as_mut().ok_or("SCHEMA")?;
        let resolved = retail.scenario.advance(self.rules, self.turn, self.regime)?;
        let regime = REGIMES[resolved.regime];
        self.regime = Some(resolved.regime);
        let delta: i128 = parsed(&self.rules["npc"]["retail"]["wtpDeltaMgc"][regime])?;
        retail.turn_demand = retail.scenario.customers.iter().zip(&resolved.assigned).map(|(customer, &qty)| {
            let base = i128::try_from(customer.base_wtp).map_err(|_| "ARITHMETIC")?;
            let wtp = base.checked_add(delta).ok_or("ARITHMETIC")?.max(0) as u128;
            Ok(CustomerTurn { assigned: qty, remaining: qty, wtp })
        }).collect::<Result<Vec<_>>>()?;
        retail.signal = Some(resolved.signal);
        self.notice.clear();
        if let Some((injection, magnitude)) = resolved.shock {
            let old = self.pools[0].qty;
            let requested = mul(old, magnitude)? / 100;
            let (direction, new, realized) = if injection {
                let cap = n(&self.rules["amm"]["pools"]["RAW"]["maxReserveQty"])?;
                let realized = requested.min(cap.saturating_sub(old));
                ("INJECT", add(old, realized)?, realized)
            } else {
                let floor = n(&self.rules["shock"]["minDrainReserveQty"])?;
                let realized = requested.min(old.saturating_sub(floor));
                ("DRAIN", old - realized, realized)
            };
            self.pools[0].qty = new;
            self.notice.push(json!({"direction": direction.to_ascii_lowercase(), "realizedQty": decimal(realized)}));
            self.emit("SHOCK_APPLIED", json!({"direction": direction, "requestedQty": decimal(requested),
                "realizedQty": decimal(realized), "previousReserveQty": decimal(old), "newReserveQty": decimal(new)}),
                "SHOCK_MISMATCH")?;
        } else {
            check(self.trace.next_payload(self.turn, "SHOCK_APPLIED").is_none(), "SHOCK_MISMATCH")?;
        }
        self.emit("REGIME_UPDATED", json!({"regime": regime}), "NPC_REGIME_MISMATCH")?;
        self.emit("NPC_DEMAND_DRAWN", resolved.demand_payload(), "NPC_DEMAND_MISMATCH")
    }

    pub(super) fn retail_record(&mut self) -> Result<()> {
        let Some(retail) = self.retail.as_mut() else { return Ok(()) };
        let mut supply = retail.genesis_sink;
        for cash in self.sinks.into_iter().chain(self.pools.map(|pool| pool.cash))
            .chain(retail.scenario.customers.iter().map(|customer| customer.wallet)) {
            supply = add(supply, cash)?;
        }
        for (seat, state) in self.seats.iter().enumerate() {
            supply = add(supply, state.cash)?;
            state.warehouse()?;
            let mut rows = Vec::new();
            let mut channels = Vec::new();
            if state.status == Status::Active {
                for (&key, outlet) in &state.outlets {
                    if outlet.activation <= self.turn && outlet.target > 0 {
                        let channel = key.channel();
                        if channels.last() != Some(&channel) {
                            channels.push(channel);
                        }
                        rows.push(json!({"seat": decimal(seat), "outlet": key.wire(), "askMgc": decimal(outlet.ask),
                            "location": retail.location(key)}));
                    }
                }
            }
            retail.previous_outlets[seat] = rows;
            retail.previous_channels[seat] = channels;
        }
        check(supply == self.supply, "INVALID_TRANSFER")
    }

    pub(super) fn retail_listing(&mut self, action: Action, intent: &Value) -> Result<Option<&'static str>> {
        let opening_store = intent["type"] == "open_retail_store";
        let key = if opening_store {
            OutletKey::Store(number(&intent["siteId"])?)
        } else if intent["outlet"]["channel"] == "ONLINE" {
            OutletKey::Online
        } else {
            OutletKey::Store(number(&intent["outlet"]["siteId"])?)
        };
        let rules = &self.rules["npc"]["retail"];
        let listing = &rules["listing"][key.channel()];
        let ask = n(&intent["askMgc"])?;
        let target = n(&intent["stockTargetQty"])?;
        let tick = n(&listing["askTickMgc"])?;
        if !(n(&listing["minAskMgc"])?..=n(&listing["maxAskMgc"])?).contains(&ask)
            || !ask.is_multiple_of(tick) || target > n(&listing["maxStockTargetQty"])? {
            return Ok(Some("PARAMS"));
        }
        let seat = &self.seats[action.seat];
        let existing = seat.outlets.get(&key).copied();
        let cost = if opening_store {
            let OutletKey::Store(site) = key else { return Err("SCHEMA") };
            if site >= 12 {
                return Ok(Some("PARAMS"));
            }
            let stores = seat.outlets.keys().filter(|key| matches!(key, OutletKey::Store(_))).count();
            if existing.is_some() || stores >= number(&rules["storeLimitPerSeat"])? {
                return Ok(Some("LIMIT_REACHED"));
            }
            n(&rules["storeConstructionMgc"])?
        } else if existing.is_none() {
            if key != OutletKey::Online {
                return Ok(Some("PARAMS"));
            }
            n(&rules["onlineSetupMgc"])?
        } else {
            0
        };
        if seat.cash < cost {
            return Ok(Some("INSUFFICIENT_CASH"));
        }
        if cost > 0 {
            self.transfer(Account::Agent(action.seat), Account::Sink(FACILITY), cost,
                if opening_store { "RETAIL_CONSTRUCTION" } else { "ONLINE_SETUP" })?;
        }
        let activation = if opening_store { self.turn + 1 } else { self.turn };
        let outlet = Outlet { ask, target, ..existing.unwrap_or(Outlet { activation, ask, target, stock: 0 }) };
        self.seats[action.seat].outlets.insert(key, outlet);
        let payload = json!({"askMgc": decimal(ask), "stockTargetQty": decimal(target)});
        if let OutletKey::Store(site) = key && opening_store {
            let mut payload = payload;
            payload["siteId"] = decimal(site);
            payload["activationTurn"] = decimal(activation);
            self.emit("RETAIL_STORE_BUILT", action.payload(payload), "RETAIL_ACTIVATION_MISMATCH")?;
        } else {
            let mut payload = payload;
            payload["outlet"] = key.wire();
            self.emit("SALES_CONFIGURED", action.payload(payload), "RETAIL_LISTING_UNAUTHORISED")?;
        }
        Ok(None)
    }
}
