//! Seat-visible retail fields projected from the prior RECORD and the current START.

use std::collections::BTreeSet;

use canonical_codec::validate_json;
use serde_json::{Value, json};

use super::observations;
use crate::util::{Result, RunnerError, dec, num};

pub(crate) fn retail_observations(
    prior: &Value, rules: &Value, turn: u16, budget: u128, start_events: &[Value],
) -> Result<Vec<(usize, Value)>> {
    let mut snapshots = observations(prior, rules, turn, budget, start_events)?;
    let travel_limit = num(&rules["npc"]["retail"]["physicalTravelLimit"])?;
    let town = &prior["town"];
    let (eligible_sites, residents) = eligibility(town, rows(&prior["customers"])?, travel_limit)?;
    let prior_turn = num(&prior["turn"])?;
    let seats = rows(&prior["seats"])?;
    let sites = rows(&town["retailSites"])?;
    let mut previous_listings = Vec::new();
    if turn > 1 {
        for (seat, record) in seats.iter().enumerate() {
            if record["status"] == "ACTIVE" {
                let outlets = sorted_outlets(record)?;
                let mut listings = Vec::new();
                let mut channels = Vec::new();
                for outlet in outlets {
                    if num(&outlet["activationTurn"])? > prior_turn || outlet["stockTargetQty"] == "0" {
                        continue;
                    }
                    let channel = &outlet["outlet"]["channel"];
                    if channels.last() != Some(channel) {
                        channels.push(channel.clone());
                    }
                    listings.push(json!({
                        "seat":dec(seat),"outlet":outlet["outlet"],"askMgc":outlet["askMgc"],
                        "location":location(outlet, sites)?,
                    }));
                }
                if !listings.is_empty() {
                    previous_listings.push((seat, listings, json!({"seat":dec(seat),"channels":channels})));
                }
            }
        }
    }

    for (seat, observation) in &mut snapshots {
        let record = &seats[*seat];
        let completed_goods = num(&observation["inventory"]["GOODS"])?
            .checked_sub(num(&record["inventory"]["GOODS"])?)
            .and_then(|completed| num(&record["warehouseGoodsQty"]).ok()?.checked_add(completed))
            .ok_or_else(|| RunnerError::new("OBSERVATION_MISMATCH", "invalid warehouse GOODS arithmetic"))?;
        let own_outlets = sorted_outlets(record)?.into_iter().map(|outlet| {
            let target = num(&outlet["stockTargetQty"])?;
            let stock = num(&outlet["stockQty"])?;
            let status = if num(&outlet["activationTurn"])? > u128::from(turn) {
                "PENDING"
            } else if target == 0 {
                "SUSPENDED"
            } else {
                "ACTIVE"
            };
            Ok(json!({
                "outlet":outlet["outlet"],"status":status,"askMgc":outlet["askMgc"],
                "stockQty":outlet["stockQty"],"stockTargetQty":outlet["stockTargetQty"],
                "unmetTargetQty":dec(target.saturating_sub(stock)), "location":location(outlet, sites)?,
            }))
        }).collect::<Result<Vec<_>>>()?;
        let competitors: Vec<_> = previous_listings.iter().filter(|(owner, _, _)| owner != seat).collect();
        let competitor_outlets: Vec<_> = competitors.iter().flat_map(|(_, outlets, _)| outlets).collect();
        let competitor_channels: Vec<_> = competitors.iter().map(|(_, _, channels)| channels).collect();
        observation.as_object_mut().expect("projection object").remove("previousNpcResult");
        observation["schemaVersion"] = json!("0.9");
        observation["warehouseGoodsQty"] = dec(completed_goods);
        observation["ownOutlets"] = json!(own_outlets);
        observation["eligibleSites"] = eligible_sites.clone();
        observation["neighbourhoodResidents"] = residents.clone();
        observation["previousCompetitorOutlets"] = json!(competitor_outlets);
        observation["previousCompetitorChannels"] = json!(competitor_channels);
        observation["previousChannelSales"] = if turn == 1 { Value::Null } else { prior["previousChannelSales"].clone() };
        validate_json::retail_anchored("observation", observation.to_string().as_bytes(), "0.9")?;
    }
    Ok(snapshots)
}

fn eligibility(town: &Value, customers: &[Value], distance: u128) -> Result<(Value, Value)> {
    let homes = rows(&town["homes"])?;
    let mut occupied = BTreeSet::new();
    let mut residents = vec![0_usize; rows(&town["neighbourhoods"])?.len()];
    for customer in customers {
        let home_id = index(&customer["homeId"])?;
        let home = row(homes, home_id)?;
        let area = index(&home["neighbourhoodId"])?;
        let count = residents.get_mut(area).ok_or_else(|| invalid("unknown neighbourhood"))?;
        *count += 1;
        occupied.insert(point(home)?);
    }

    let sites = rows(&town["retailSites"])?.iter().map(|site| {
        let (x, y) = point(site)?;
        let count = occupied.iter().filter(|(hx, hy)| x.abs_diff(*hx) + y.abs_diff(*hy) <= distance).count();
        Ok(json!({"siteId":site["siteId"],"x":site["x"],"y":site["y"],"householdCatchmentCount":dec(count)}))
    }).collect::<Result<Vec<_>>>()?;
    let residents: Vec<_> = residents.into_iter().enumerate().map(|(id, count)| {
        json!({"neighbourhoodId":dec(id),"residentCount":dec(count)})
    }).collect();
    Ok((json!(sites), json!(residents)))
}

fn sorted_outlets(seat: &Value) -> Result<Vec<&Value>> {
    let mut keyed = rows(&seat["outlets"])?.iter().map(|outlet| {
        let key = &outlet["outlet"];
        let order = if key["channel"] == "ONLINE" { (true, 0) } else { (false, index(&key["siteId"])?) };
        Ok((order, outlet))
    }).collect::<Result<Vec<_>>>()?;
    keyed.sort_unstable_by_key(|(order, _)| *order);
    Ok(keyed.into_iter().map(|(_, outlet)| outlet).collect())
}

fn location(outlet: &Value, sites: &[Value]) -> Result<Value> {
    let key = &outlet["outlet"];
    if key["channel"] == "ONLINE" {
        return Ok(Value::Null);
    }
    let site = row(sites, index(&key["siteId"])?)?;
    Ok(json!({"x": site["x"], "y": site["y"]}))
}

fn index(value: &Value) -> Result<usize> {
    usize::try_from(num(value)?).map_err(|_| invalid("invalid row ID"))
}

fn point(value: &Value) -> Result<(u128, u128)> {
    Ok((num(&value["x"])?, num(&value["y"])?))
}

fn rows(value: &Value) -> Result<&[Value]> {
    value.as_array().map(Vec::as_slice).ok_or_else(|| invalid("expected a state array"))
}

fn row(rows: &[Value], id: usize) -> Result<&Value> {
    rows.get(id).ok_or_else(|| invalid("unknown row ID"))
}

fn invalid(reason: &str) -> RunnerError {
    RunnerError::new("SCHEMA", reason)
}

