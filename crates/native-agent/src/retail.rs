//! An online Trader baseline policy for the committed P20 candidate.

use serde_json::{Value, json};

use crate::{Context, GC, RESERVE_MGC, buy, frames_for, num};

const VERSION: &str = "0.9";

pub struct RetailContext {
    max_intents: usize,
    online: Value,
    setup_mgc: u128,
    fulfilment_mgc: u128,
}

impl RetailContext {
    pub fn from_init(init: &Value) -> Option<Self> {
        if init["schemaVersion"] != VERSION || init["type"] != "INIT" {
            return None;
        }
        let retail = &init["retailRules"];
        let online = &retail["listing"]["ONLINE"];
        let value = |value: &Value| value.as_str()?.parse::<u128>().ok();
        let min = value(&online["minAskMgc"])?;
        let max = value(&online["maxAskMgc"])?;
        let tick = value(&online["askTickMgc"])?;
        let target = value(&online["maxStockTargetQty"])?.min(6);
        if tick == 0 || min.div_ceil(tick) > max / tick || target == 0 {
            return None;
        }
        let ask = ((115 * GC / tick).clamp(min.div_ceil(tick), max / tick)) * tick;
        Some(Self {
            max_intents: Context::from_init(init)?.max_intents,
            online: json!({"type":"configure_sales","outlet":{"channel":"ONLINE"},
                "askMgc":ask.to_string(),"stockTargetQty":target.to_string()}),
            setup_mgc: value(&retail["onlineSetupMgc"])?,
            fulfilment_mgc: value(&retail["onlineFulfilmentMgc"])?,
        })
    }

    pub fn reply_frames(&self, turn: &str, observation: &Value) -> Vec<Value> {
        let intents = match turn.parse::<u16>() {
            Ok(turn) if observation["schemaVersion"] == VERSION => self.decide(turn, observation),
            _ => Vec::new(),
        };
        frames_for(VERSION, turn, intents)
    }

    fn decide(&self, turn: u16, observation: &Value) -> Vec<Value> {
        let cap = self.max_intents.min(num(&observation["remainingAttempts"]) as usize);
        if cap == 0 {
            return Vec::new();
        }
        let mut plan = Vec::new();
        let cash = num(&observation["cashMgc"]);
        let mut spendable = cash.saturating_sub(RESERVE_MGC);
        let online_exists = observation["ownOutlets"].as_array().is_some_and(|rows| {
            rows.iter().any(|row| row["outlet"]["channel"] == "ONLINE")
        });
        if !online_exists && spendable >= self.setup_mgc + GC {
            plan.push(self.online.clone());
            spendable -= self.setup_mgc + GC;
        }
        let active = num(&observation["activeFacilities"]["Trader"]);
        let pending = num(&observation["pendingFacilities"]["Trader"]);
        if active == 0 && pending == 0 && turn <= 56 && plan.len() < cap && spendable >= 501 * GC {
            plan.push(json!({"type":"build","role":"Trader"}));
        }
        if active == 0 || turn > 58 || plan.len() == cap {
            return plan;
        }

        let goods = num(&observation["inventory"]["GOODS"]);
        let in_flight: u128 = observation["jobs"].as_array().into_iter().flatten()
            .filter(|job| job["role"] == "Trader").map(|job| num(&job["quantity"])).sum();
        let qty = num(&self.online["stockTargetQty"]).saturating_sub(goods + in_flight)
            .min(num(&observation["remainingCapacity"]["Trader"]))
            .min((active * 24).saturating_sub(in_flight));
        let fee = qty * 6_500 + GC;
        if qty == 0 || spendable < fee {
            return plan;
        }
        let need = (2 * qty).saturating_sub(num(&observation["inventory"]["PART"]));
        if need > 0 {
            if cap - plan.len() < 2 {
                return plan;
            }
            let revenue = qty * num(&self.online["askMgc"]).saturating_sub(self.fulfilment_mgc);
            let max_input = spendable.min(revenue).saturating_sub(fee + GC).min(2_000 * GC);
            let Some(action) = buy(observation, "PART", need, max_input) else { return plan };
            plan.push(action);
        }
        plan.push(json!({"type":"produce","role":"Trader","qty":qty.to_string()}));
        plan
    }
}

