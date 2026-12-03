use super::*;

pub(in crate::retail) fn outlet_location(state: &Value, key: &Value) -> Result<Value> {
    if key["channel"] == "ONLINE" {
        return Ok(Value::Null);
    }
    let site = usize::try_from(number(&key["siteId"])?).map_err(|_| EngineError::overflow())?;
    rows(&state["town"]["retailSites"]).get(site).map(location)
        .ok_or_else(|| EngineError::invalid("outlet references an unknown site"))
}

pub(in crate) fn project(
    observation: &mut Value, previous: &Value, state: &Value, rules: &Value, seat: usize, turn: u16,
) -> Result<()> {
    let mut own = Vec::new();
    let own_row = &state["seats"][seat];
    for outlet in rows(&own_row["outlets"]) {
        let status = if !activated(outlet, turn)? { "PENDING" }
            else if outlet["stockTargetQty"] == "0" { "SUSPENDED" }
            else { "ACTIVE" };
        own.push(json!({
            "outlet":outlet["outlet"], "status":status, "askMgc":outlet["askMgc"],
            "stockQty":outlet["stockQty"], "stockTargetQty":outlet["stockTargetQty"],
            "unmetTargetQty":wire(number(&outlet["stockTargetQty"])?.saturating_sub(number(&outlet["stockQty"])?)),
            "location":outlet_location(state, &outlet["outlet"])?,
        }));
    }
    let mut competitors = Vec::new();
    let mut channels = Vec::new();
    let prior_turn = turn - 1;
    for (opponent, row) in rows(&previous["seats"]).iter().enumerate() {
        if opponent == seat || row["status"] != "ACTIVE" || prior_turn == 0 {
            continue;
        }
        let mut included = Vec::new();
        for outlet in rows(&row["outlets"]) {
            if active(outlet, prior_turn)? {
                let key = &outlet["outlet"];
                competitors.push(json!({
                    "seat":wire(opponent), "outlet": key, "askMgc":outlet["askMgc"],
                    "location":outlet_location(state, key)?,
                }));
                if included.last() != Some(&key["channel"]) {
                    included.push(key["channel"].clone());
                }
            }
        }
        if !included.is_empty() {
            channels.push(json!({"seat":wire(opponent), "channels":included}));
        }
    }

    let town = &state["town"];
    let homes = rows(&town["homes"]);
    let mut occupancy = vec![0_u128; homes.len()];
    for customer in rows(&state["customers"]) {
        let home = number(&customer["homeId"])? as usize;
        occupancy[home] += 1;
    }
    let mut residents = vec![0_u128; rows(&town["neighbourhoods"]).len()];
    for (home, count) in homes.iter().zip(&occupancy) {
        let area = number(&home["neighbourhoodId"])? as usize;
        residents[area] += count;
    }
    let residents: Vec<_> = residents.into_iter().enumerate().map(|(id, count)| {
        json!({"neighbourhoodId":wire(id), "residentCount":wire(count)})
    }).collect();
    let limit = number(&rules["npc"]["retail"]["physicalTravelLimit"])?;
    let mut sites = Vec::new();
    for site in rows(&town["retailSites"]) {
        let mut catchment = 0_u128;
        for (home, count) in homes.iter().zip(&occupancy) {
            if *count > 0 && distance(site, home)? <= limit {
                catchment += 1;
            }
        }
        sites.push(json!({
            "siteId":site["siteId"], "x":site["x"], "y":site["y"], "householdCatchmentCount":wire(catchment),
        }));
    }
    observation["schemaVersion"] = json!("0.9");
    observation["warehouseGoodsQty"] = own_row["warehouseGoodsQty"].clone();
    observation["ownOutlets"] = json!(own);
    observation["eligibleSites"] = json!(sites);
    observation["neighbourhoodResidents"] = json!(residents);
    observation["previousCompetitorOutlets"] = json!(competitors);
    observation["previousCompetitorChannels"] = json!(channels);
    observation["previousChannelSales"] = previous["previousChannelSales"].clone();
    Ok(())
}
