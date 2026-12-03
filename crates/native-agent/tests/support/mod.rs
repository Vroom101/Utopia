//! Shared lawful-input builders for the Wave 3 tests: P20 INIT frames and Seat-visible OBSERVATION frames.
#![allow(dead_code)]

use serde_json::{Value, json};

use super::wave3::obs::{self, Obs};

pub fn golden_init() -> Value {
    serde_json::from_str(include_str!("../../../../fixtures/golden/retail/init-p20-byte-bound.json")).unwrap()
}

pub fn init_frame(seat: u8, tier: u8) -> Value {
    let mut init = golden_init();
    init["seatId"] = json!(seat.to_string());
    init["tierId"] = json!(tier.to_string());
    init["limits"]["attempts"] = json!(["50", "100", "180"][tier as usize]);
    init
}

fn golden_frame() -> Value {
    serde_json::from_str(include_str!("../../../../fixtures/golden/retail/observation-p20-projection.json")).unwrap()
}

/// A builder over a lawful, empty Seat at `turn` (genesis pools, 12 canonical sites, no rivals).
#[derive(Clone)]
pub struct Sim {
    pub turn: u16,
    pub o: Value,
}

pub const CAPACITY: [u128; 3] = [40, 24, 12];
pub const ROLES: [&str; 3] = ["Producer", "Manufacturer", "Trader"];

impl Sim {
    pub fn new(turn: u16) -> Sim {
        let golden = golden_frame();
        let g = &golden["observation"];
        let o = json!({
            "activeFacilities": {"Manufacturer": "0", "Producer": "0", "Trader": "0"},
            "cashMgc": "10000000",
            "eligibleSites": g["eligibleSites"],
            "inventory": {"GOODS": "0", "PART": "0", "RAW": "0"},
            "jobs": [],
            "neighbourhoodResidents": g["neighbourhoodResidents"],
            "ownOutlets": [],
            "pendingFacilities": {"Manufacturer": "0", "Producer": "0", "Trader": "0"},
            "pools": {"PART": {"reserveMgc": "43200000", "reserveQty": "1500"},
                "RAW": {"reserveMgc": "40000000", "reserveQty": "4000"}},
            "previousChannelSales": if turn == 1 { Value::Null } else { json!({
                "ONLINE": {"filledQty": "0", "highestAcceptedAskMgc": null, "lowestAcceptedAskMgc": null},
                "STORE": {"filledQty": "0", "highestAcceptedAskMgc": null, "lowestAcceptedAskMgc": null}}) },
            "previousCompetitorChannels": [],
            "previousCompetitorOutlets": [],
            "remainingAttempts": "180",
            "remainingCapacity": {"Manufacturer": "0", "Producer": "0", "Trader": "0"},
            "schemaVersion": "0.9",
            "seatStatuses": ["ACTIVE", "ACTIVE", "ACTIVE", "ACTIVE", "ACTIVE", "ACTIVE"],
            "shockNotices": [],
            "turnCaps": {"agentMessages": "8", "economicIntents": "3", "infoRequests": "1"},
            "warehouseGoodsQty": "0",
        });
        Sim { turn, o }
    }

    pub fn cash(mut self, mgc: u128) -> Self {
        self.o["cashMgc"] = json!(mgc.to_string());
        self
    }
    pub fn attempts(mut self, n: u128) -> Self {
        self.o["remainingAttempts"] = json!(n.to_string());
        self
    }
    pub fn inv(mut self, raw: u128, part: u128, goods: u128) -> Self {
        self.o["inventory"] = json!({"RAW": raw.to_string(), "PART": part.to_string(), "GOODS": goods.to_string()});
        self
    }
    pub fn warehouse(mut self, n: u128) -> Self {
        self.o["warehouseGoodsQty"] = json!(n.to_string());
        self
    }
    /// `n` active facilities of `role` (full per-Turn capacity remaining).
    pub fn active(mut self, role: &str, n: u128) -> Self {
        let index = ROLES.iter().position(|r| *r == role).unwrap();
        self.o["activeFacilities"][role] = json!(n.to_string());
        self.o["remainingCapacity"][role] = json!((n * CAPACITY[index]).to_string());
        self
    }
    pub fn pending(mut self, role: &str, n: u128) -> Self {
        self.o["pendingFacilities"][role] = json!(n.to_string());
        self
    }
    pub fn capacity_left(mut self, role: &str, n: u128) -> Self {
        self.o["remainingCapacity"][role] = json!(n.to_string());
        self
    }
    pub fn pools(mut self, raw: (u128, u128), part: (u128, u128)) -> Self {
        self.o["pools"] = json!({
            "RAW": {"reserveQty": raw.0.to_string(), "reserveMgc": raw.1.to_string()},
            "PART": {"reserveQty": part.0.to_string(), "reserveMgc": part.1.to_string()},
        });
        self
    }
    pub fn job(mut self, role: &str, qty: u128, start: u16, completion: u16) -> Self {
        let id = self.o["jobs"].as_array().unwrap().len() + 1;
        let (raw, part) = match role {
            "Manufacturer" => (qty * 2, 0),
            "Trader" => (0, qty * 2),
            _ => (0, 0),
        };
        self.o["jobs"].as_array_mut().unwrap().push(json!({
            "completionTurn": completion.to_string(), "gcSpentMgc": "0", "id": id.to_string(),
            "inputsConsumed": {"PART": part.to_string(), "RAW": raw.to_string()}, "owner": "0",
            "quantity": qty.to_string(), "role": role, "startTurn": start.to_string(),
        }));
        self
    }
    pub fn online(self, status: &str, ask: u128, stock: u128, target: u128) -> Self {
        let unmet = target.saturating_sub(stock);
        self.outlet(json!({"askMgc": ask.to_string(), "location": null, "outlet": {"channel": "ONLINE"},
            "status": status, "stockQty": stock.to_string(), "stockTargetQty": target.to_string(),
            "unmetTargetQty": unmet.to_string()}))
    }
    pub fn store(self, site: u32, status: &str, ask: u128, stock: u128, target: u128) -> Self {
        let sites = self.o["eligibleSites"].as_array().unwrap().clone();
        let cell = sites.iter().find(|s| s["siteId"] == site.to_string()).unwrap().clone();
        let unmet = target.saturating_sub(stock);
        self.outlet(json!({"askMgc": ask.to_string(), "location": {"x": cell["x"], "y": cell["y"]},
            "outlet": {"channel": "STORE", "siteId": site.to_string()},
            "status": status, "stockQty": stock.to_string(), "stockTargetQty": target.to_string(),
            "unmetTargetQty": unmet.to_string()}))
    }
    fn outlet(mut self, row: Value) -> Self {
        self.o["ownOutlets"].as_array_mut().unwrap().push(row);
        self
    }
    pub fn sales(mut self, store: (u128, Option<u128>, Option<u128>), online: (u128, Option<u128>, Option<u128>))
        -> Self {
        let row = |(filled, low, high): (u128, Option<u128>, Option<u128>)| json!({
            "filledQty": filled.to_string(),
            "lowestAcceptedAskMgc": low.map(|v| v.to_string()), "highestAcceptedAskMgc": high.map(|v| v.to_string())});
        self.o["previousChannelSales"] = json!({"STORE": row(store), "ONLINE": row(online)});
        self
    }
    pub fn rival_online(mut self, seat: u8, ask: u128) -> Self {
        self.o["previousCompetitorOutlets"].as_array_mut().unwrap().push(json!({
            "askMgc": ask.to_string(), "location": null, "outlet": {"channel": "ONLINE"}, "seat": seat.to_string()}));
        self
    }
    pub fn edit(mut self, f: impl FnOnce(&mut Value)) -> Self {
        f(&mut self.o);
        self
    }
    pub fn obs(&self) -> Obs {
        obs::parse_observation(&self.turn.to_string(), &self.o).expect("lawful test observation")
    }
    /// The full OBSERVATION frame as the host writes it (`id = 4 * turn + 1`).
    pub fn frame(&self) -> Value {
        json!({"id": (4 * u64::from(self.turn) + 1).to_string(), "observation": self.o, "schemaVersion": "0.9",
            "turn": self.turn.to_string(), "type": "OBSERVATION"})
    }
}

pub fn types(intents: &[Value]) -> Vec<String> {
    intents.iter().map(|i| i["type"].as_str().unwrap().to_owned()).collect()
}
