//! Genesis state and the Seat-visible Observation.
//!
//! The Economy Engine's `step` is atomic: it resolves a whole Turn from the Agents' inputs, so the
//! Observation delivered to each Seat during that Turn is not part of its output. The Runner
//! rebuilds it from the prior RECORD state and the START events of a dry step, then proves the
//! reconstruction by comparing its typed digest with the engine's own `OBSERVATION_ISSUED` hash.

use serde_json::{Value, json};

use crate::util::{Result, RunnerError, dec, num, validated};

mod retail;
pub(crate) use retail::retail_observations;

const ROLES: [&str; 3] = ["Producer", "Manufacturer", "Trader"];
const RESOURCES: [&str; 3] = ["RAW", "PART", "GOODS"];

fn zero_roles() -> Value {
    json!({"Producer": "0", "Manufacturer": "0", "Trader": "0"})
}

/// The genesis `game-state` for a Match under `rules` (RULESET.md section 3).
pub fn genesis(rules: &Value, tier: u8, priority_base: u8) -> Result<Value> {
    validated("game-state", &genesis_body(rules, tier, priority_base)?)
}

pub(super) fn genesis_body(rules: &Value, tier: u8, priority_base: u8) -> Result<Value> {
    let seats_count = num(&rules["match"]["seats"])?;
    let cash = num(&rules["match"]["startingCashMgc"])?;
    let pools = &rules["genesis"]["pools"];
    let supply = seats_count * cash
        + num(&rules["genesis"]["npcTreasuryMgc"])?
        + num(&pools["RAW"]["reserveMgc"])?
        + num(&pools["PART"]["reserveMgc"])?;
    let seat = json!({
        "status": "ACTIVE", "cashMgc": dec(cash),
        "inventory": {"RAW": "0", "PART": "0", "GOODS": "0"},
        "activeFacilities": zero_roles(), "pendingFacilities": zero_roles(),
        "jobs": [], "attemptsUsed": "0", "protocolViolations": "0",
        "turnCounters": {"capacityUsed": zero_roles(), "economicIntents": "0", "infoRequests": "0",
            "agentMessages": "0", "agentBytes": "0"},
        "matchAgentBytes": "0", "pendingIntents": [], "waitReceived": false,
    });
    Ok(json!({
        "schemaVersion": "0.8", "turn": "0", "phase": "GENESIS", "tierId": dec(tier),
        "priorityBaseSeat": dec(priority_base), "expectedSupplyMgc": dec(supply),
        "seats": vec![seat; seats_count as usize],
        "pools": {"RAW": pools["RAW"], "PART": pools["PART"]},
        "npcTreasuryMgc": rules["genesis"]["npcTreasuryMgc"],
        "sinks": {"FEE": "0", "FACILITY": "0", "RECIPE": "0", "SEIZURE": "0"},
        "regime": null, "demand": null, "reservations": [], "shockNotices": [],
        "previousNpcResult": null, "nextJobId": "1",
    }))
}

/// Per-Seat Observations for `turn`, given the RECORD state before it and the START events.
/// Seats that are not ACTIVE receive none.
pub fn observations(prev: &Value, rules: &Value, turn: u16, budget: u128, start_events: &[Value])
    -> Result<Vec<(usize, Value)>> {
    let shock = start_events.iter().find(|event| event["type"] == "SHOCK_APPLIED").map(|event| &event["payload"]);
    let mut pools = prev["pools"].clone();
    let mut notices = json!([]);
    if let Some(shock) = shock {
        pools["RAW"]["reserveQty"] = shock["newReserveQty"].clone();
        notices = json!([{
            "direction": shock["direction"].as_str().unwrap_or_default().to_ascii_lowercase(),
            "realizedQty": shock["realizedQty"],
        }]);
    }
    let statuses: Vec<Value> = prev["seats"].as_array().unwrap().iter().map(|seat| seat["status"].clone()).collect();
    let mut out = Vec::new();
    for (index, seat) in prev["seats"].as_array().unwrap().iter().enumerate() {
        if seat["status"] != "ACTIVE" {
            continue;
        }
        let mut inventory = seat["inventory"].clone();
        let mut remaining = Vec::new();
        let mut jobs: Vec<&Value> = seat["jobs"].as_array().unwrap().iter().collect();
        jobs.sort_by_key(|job| num(&job["id"]).unwrap_or(0));
        for job in jobs {
            if num(&job["completionTurn"])? == u128::from(turn) {
                let role = ROLES.iter().position(|role| job["role"] == *role)
                    .ok_or_else(|| RunnerError::new("SCHEMA", "unknown job role"))?;
                let resource = RESOURCES[role];
                inventory[resource] = dec(num(&inventory[resource])? + num(&job["quantity"])?);
            } else {
                remaining.push(job.clone());
            }
        }
        let mut active = zero_roles();
        let mut capacity = zero_roles();
        for role in ROLES {
            let count = num(&seat["activeFacilities"][role])? + num(&seat["pendingFacilities"][role])?;
            active[role] = dec(count);
            capacity[role] = dec(count * num(&rules["production"][role]["capacityPerTurn"])?);
        }
        out.push((index, json!({
            "cashMgc": seat["cashMgc"], "inventory": inventory, "activeFacilities": active,
            "pendingFacilities": zero_roles(), "remainingCapacity": capacity,
            "remainingAttempts": dec(budget - num(&seat["attemptsUsed"])?),
            "turnCaps": rules["turnCaps"], "pools": pools, "jobs": remaining,
            "seatStatuses": statuses, "shockNotices": notices,
            "previousNpcResult": prev["previousNpcResult"],
        })));
    }
    Ok(out)
}
