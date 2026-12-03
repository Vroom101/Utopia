//! Strict typed views of the 0.9 INIT frame and the Seat-visible OBSERVATION payload.
//!
//! Parsing is closed: an unknown field, a missing field, a native JSON number, a non-canonical decimal
//! string or an out-of-range value is an error, and the caller then plays the legal fallback (WAIT).
//! The INIT must match the pinned P20 candidate exactly, so a policy never runs under other rules.
use serde_json::{Value, json};

use super::amm::Reserves;
use super::rules::{self, Role};

type Res<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Init {
    pub seat: u8,
    pub tier: u8,
    pub attempts: u128,
    pub max_intents: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OutletKey {
    Store(u32),
    Online,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutletStatus {
    Pending,
    Active,
    Suspended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outlet {
    pub key: OutletKey,
    pub status: OutletStatus,
    pub ask: u128,
    pub stock: u128,
    pub target: u128,
    pub unmet: u128,
    pub location: Option<(u32, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub id: u32,
    pub x: u32,
    pub y: u32,
    pub catchment: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub role: Role,
    pub quantity: u128,
    pub start: u16,
    pub completion: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ChannelSales {
    pub filled: u128,
    pub lowest: Option<u128>,
    pub highest: Option<u128>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rival {
    pub seat: u8,
    pub key: OutletKey,
    pub ask: u128,
    pub location: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Active,
    Inactive,
    Bankrupt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obs {
    pub turn: u16,
    pub cash: u128,
    /// Completed RAW, PART, GOODS. GOODS is the total including outlet stock.
    pub inv: [u128; 3],
    pub warehouse: u128,
    pub active: [u128; 3],
    pub pending: [u128; 3],
    pub capacity: [u128; 3],
    pub attempts: u128,
    pub pools: [Reserves; 2],
    pub jobs: Vec<Job>,
    pub statuses: [Status; 6],
    pub outlets: Vec<Outlet>,
    pub sites: Vec<Site>,
    pub residents: Vec<u32>,
    pub rivals: Vec<Rival>,
    pub previous_sales: Option<[ChannelSales; 2]>,
}

fn int(value: &Value, what: &str) -> Res<u128> {
    let text = value.as_str().ok_or_else(|| format!("{what} must be a decimal string"))?;
    let canonical = !text.is_empty() && text.len() <= 39 && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text.len() == 1 || !text.starts_with('0'));
    if !canonical {
        return Err(format!("{what} is not a canonical decimal"));
    }
    text.parse().map_err(|_| format!("{what} overflows u128"))
}

fn small(value: &Value, what: &str, max: u128) -> Res<u128> {
    let n = int(value, what)?;
    if n > max { Err(format!("{what} exceeds {max}")) } else { Ok(n) }
}

fn exact<'a>(value: &'a Value, keys: &[&str], what: &str) -> Res<&'a serde_json::Map<String, Value>> {
    let object = value.as_object().ok_or_else(|| format!("{what} must be an object"))?;
    if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
        return Err(format!("{what} must have exactly {keys:?}"));
    }
    Ok(object)
}

fn array<'a>(value: &'a Value, what: &str) -> Res<&'a Vec<Value>> {
    value.as_array().ok_or_else(|| format!("{what} must be an array"))
}

/// The INIT frame of the P20 candidate, field for field.
pub fn parse_init(frame: &Value) -> Res<Init> {
    exact(frame, &["agentSeed", "forecastEnabled", "id", "limits", "matchIndex", "retailRules", "schemaVersion",
        "seatId", "tierId", "turn", "type"], "INIT")?;
    if frame["schemaVersion"] != "0.9" || frame["type"] != "INIT" || frame["id"] != "4" || frame["turn"] != "1" {
        return Err("INIT header is not the 0.9 INIT frame".into());
    }
    if frame["forecastEnabled"] != json!(false) {
        return Err("P20 disables Forecast".into());
    }
    let seed = frame["agentSeed"].as_str().ok_or("agentSeed")?;
    if seed.len() != 64 || !seed.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err("agentSeed must be a 64-hex digest".into());
    }
    int(&frame["matchIndex"], "matchIndex")?;
    let seat = small(&frame["seatId"], "seatId", 5)? as u8;
    let tier = small(&frame["tierId"], "tierId", 2)? as u8;
    let limits = &frame["limits"];
    exact(limits, &["attempts", "byteLimits", "turnCaps"], "limits")?;
    let attempts = int(&limits["attempts"], "attempts")?;
    if attempts != rules::ATTEMPTS[tier as usize] {
        return Err("attempts do not equal the P20 budget of the Tier".into());
    }
    let pinned = json!({
        "byteLimits": {"maxMatchBytes": rules::MAX_MATCH_BYTES.to_string(),
            "maxMessageBytes": rules::MAX_MESSAGE_BYTES.to_string(),
            "maxTurnBytes": rules::MAX_TURN_BYTES.to_string()},
        "turnCaps": {"agentMessages": rules::MAX_MESSAGES.to_string(),
            "economicIntents": rules::MAX_INTENTS.to_string(), "infoRequests": "1"},
    });
    if limits["byteLimits"] != pinned["byteLimits"] || limits["turnCaps"] != pinned["turnCaps"] {
        return Err("byte limits or Turn caps differ from P20".into());
    }
    let listing = json!({"askTickMgc": rules::ASK_TICK.to_string(), "maxAskMgc": rules::ASK_MAX.to_string(),
        "maxStockTargetQty": rules::TARGET_MAX.to_string(), "minAskMgc": rules::ASK_MIN.to_string()});
    let retail = json!({
        "listing": {"ONLINE": listing, "STORE": listing},
        "onlineFulfilmentMgc": rules::ONLINE_FULFILMENT.to_string(),
        "onlineSetupMgc": rules::ONLINE_SETUP.to_string(),
        "physicalTravelLimit": rules::TRAVEL_LIMIT.to_string(),
        "storeConstructionMgc": rules::STORE_COST.to_string(),
        "storeLimitPerSeat": rules::STORES_MAX.to_string(),
        "storeUpkeepMgc": rules::STORE_UPKEEP.to_string(),
    });
    if frame["retailRules"] != retail {
        return Err("retail rules differ from the pinned P20 constants".into());
    }
    Ok(Init { seat, tier, attempts, max_intents: rules::MAX_INTENTS })
}

fn per_role(value: &Value, what: &str, max: u128) -> Res<[u128; 3]> {
    exact(value, &["Manufacturer", "Producer", "Trader"], what)?;
    let mut out = [0; 3];
    for role in Role::ALL {
        out[role.idx()] = small(&value[role.name()], what, max)?;
    }
    Ok(out)
}

fn outlet_key(value: &Value) -> Res<OutletKey> {
    match value["channel"].as_str() {
        Some("ONLINE") => {
            exact(value, &["channel"], "outlet")?;
            Ok(OutletKey::Online)
        }
        Some("STORE") => {
            exact(value, &["channel", "siteId"], "outlet")?;
            Ok(OutletKey::Store(small(&value["siteId"], "siteId", 4_294_967_295)? as u32))
        }
        _ => Err("unknown outlet channel".into()),
    }
}

fn cell(value: &Value) -> Res<(u32, u32)> {
    exact(value, &["x", "y"], "cell")?;
    Ok((small(&value["x"], "x", 4_294_967_295)? as u32, small(&value["y"], "y", 4_294_967_295)? as u32))
}

fn location(key: OutletKey, value: &Value) -> Res<Option<(u32, u32)>> {
    match (key, value.is_null()) {
        (OutletKey::Online, true) => Ok(None),
        (OutletKey::Store(_), false) => Ok(Some(cell(value)?)),
        _ => Err("location must be null for ONLINE and a cell for a STORE".into()),
    }
}

fn sales_row(value: &Value) -> Res<ChannelSales> {
    exact(value, &["filledQty", "highestAcceptedAskMgc", "lowestAcceptedAskMgc"], "channel sales")?;
    let filled = int(&value["filledQty"], "filledQty")?;
    if filled == 0 {
        if !value["lowestAcceptedAskMgc"].is_null() || !value["highestAcceptedAskMgc"].is_null() {
            return Err("zero fills must carry null prices".into());
        }
        return Ok(ChannelSales { filled, lowest: None, highest: None });
    }
    Ok(ChannelSales {
        filled,
        lowest: Some(int(&value["lowestAcceptedAskMgc"], "lowestAcceptedAskMgc")?),
        highest: Some(int(&value["highestAcceptedAskMgc"], "highestAcceptedAskMgc")?),
    })
}

/// The Seat-visible Observation payload delivered with the OBSERVATION frame of `turn`.
pub fn parse_observation(turn: &str, observation: &Value) -> Res<Obs> {
    let turn_number = int(&json!(turn), "turn")?;
    if !(1..=u128::from(rules::TURNS)).contains(&turn_number) {
        return Err("turn outside 1..=60".into());
    }
    let turn = turn_number as u16;
    exact(observation, &["activeFacilities", "cashMgc", "eligibleSites", "inventory", "jobs",
        "neighbourhoodResidents", "ownOutlets", "pendingFacilities", "pools", "previousChannelSales",
        "previousCompetitorChannels", "previousCompetitorOutlets", "remainingAttempts", "remainingCapacity",
        "schemaVersion", "seatStatuses", "shockNotices", "turnCaps", "warehouseGoodsQty"], "observation")?;
    if observation["schemaVersion"] != "0.9" {
        return Err("observation is not tagged 0.9".into());
    }
    if observation["turnCaps"] != json!({"agentMessages": "8", "economicIntents": "3", "infoRequests": "1"}) {
        return Err("Turn caps differ from P20".into());
    }
    let cash = int(&observation["cashMgc"], "cashMgc")?;
    exact(&observation["inventory"], &["GOODS", "PART", "RAW"], "inventory")?;
    let inv = [
        small(&observation["inventory"]["RAW"], "RAW", 1_000_000)?,
        small(&observation["inventory"]["PART"], "PART", 1_000_000)?,
        small(&observation["inventory"]["GOODS"], "GOODS", 1_000_000)?,
    ];
    let warehouse = small(&observation["warehouseGoodsQty"], "warehouseGoodsQty", 1_000_000)?;
    if warehouse > inv[2] {
        return Err("warehouse GOODS exceed total GOODS".into());
    }
    let active = per_role(&observation["activeFacilities"], "activeFacilities", 3)?;
    let pending = per_role(&observation["pendingFacilities"], "pendingFacilities", 3)?;
    let capacity = per_role(&observation["remainingCapacity"], "remainingCapacity", u128::MAX)?;
    let attempts = int(&observation["remainingAttempts"], "remainingAttempts")?;

    exact(&observation["pools"], &["PART", "RAW"], "pools")?;
    let mut pools = [Reserves { qty: 0, cash: 0 }; 2];
    for (index, name) in ["RAW", "PART"].iter().enumerate() {
        exact(&observation["pools"][name], &["reserveMgc", "reserveQty"], "pool")?;
        pools[index] = Reserves {
            qty: int(&observation["pools"][name]["reserveQty"], "reserveQty")?,
            cash: int(&observation["pools"][name]["reserveMgc"], "reserveMgc")?,
        };
    }

    let mut jobs = Vec::new();
    for job in array(&observation["jobs"], "jobs")? {
        exact(job, &["completionTurn", "gcSpentMgc", "id", "inputsConsumed", "owner", "quantity", "role",
            "startTurn"], "job")?;
        let role = match job["role"].as_str() {
            Some("Producer") => Role::Producer,
            Some("Manufacturer") => Role::Manufacturer,
            Some("Trader") => Role::Trader,
            _ => return Err("unknown job role".into()),
        };
        jobs.push(Job {
            role,
            quantity: int(&job["quantity"], "job quantity")?,
            start: small(&job["startTurn"], "startTurn", 60)? as u16,
            completion: small(&job["completionTurn"], "completionTurn", 62)? as u16,
        });
    }

    let seat_statuses = array(&observation["seatStatuses"], "seatStatuses")?;
    if seat_statuses.len() != 6 {
        return Err("seatStatuses must list six Seats".into());
    }
    let mut statuses = [Status::Active; 6];
    for (slot, status) in statuses.iter_mut().zip(seat_statuses) {
        *slot = match status.as_str() {
            Some("ACTIVE") => Status::Active,
            Some("INACTIVE") => Status::Inactive,
            Some("BANKRUPT") => Status::Bankrupt,
            _ => return Err("unknown Seat status".into()),
        };
    }
    if array(&observation["shockNotices"], "shockNotices")?.len() > 1 {
        return Err("at most one shock notice".into());
    }

    let mut outlets = Vec::new();
    for row in array(&observation["ownOutlets"], "ownOutlets")? {
        exact(row, &["askMgc", "location", "outlet", "status", "stockQty", "stockTargetQty", "unmetTargetQty"],
            "own outlet")?;
        let key = outlet_key(&row["outlet"])?;
        let status = match row["status"].as_str() {
            Some("PENDING") => OutletStatus::Pending,
            Some("ACTIVE") => OutletStatus::Active,
            Some("SUSPENDED") => OutletStatus::Suspended,
            _ => return Err("unknown outlet status".into()),
        };
        outlets.push(Outlet {
            key,
            status,
            ask: int(&row["askMgc"], "askMgc")?,
            stock: small(&row["stockQty"], "stockQty", 1_000_000)?,
            target: small(&row["stockTargetQty"], "stockTargetQty", 1_000_000)?,
            unmet: small(&row["unmetTargetQty"], "unmetTargetQty", 1_000_000)?,
            location: location(key, &row["location"])?,
        });
    }

    let mut sites = Vec::new();
    for row in array(&observation["eligibleSites"], "eligibleSites")? {
        exact(row, &["householdCatchmentCount", "siteId", "x", "y"], "site")?;
        sites.push(Site {
            id: small(&row["siteId"], "siteId", 4_294_967_295)? as u32,
            x: small(&row["x"], "x", 4_294_967_295)? as u32,
            y: small(&row["y"], "y", 4_294_967_295)? as u32,
            catchment: small(&row["householdCatchmentCount"], "catchment", 4_294_967_295)? as u32,
        });
    }

    let mut residents = Vec::new();
    for row in array(&observation["neighbourhoodResidents"], "neighbourhoodResidents")? {
        exact(row, &["neighbourhoodId", "residentCount"], "residents")?;
        residents.push(small(&row["residentCount"], "residentCount", 4_294_967_295)? as u32);
    }

    let mut rivals = Vec::new();
    for row in array(&observation["previousCompetitorOutlets"], "previousCompetitorOutlets")? {
        exact(row, &["askMgc", "location", "outlet", "seat"], "rival outlet")?;
        let key = outlet_key(&row["outlet"])?;
        rivals.push(Rival { seat: small(&row["seat"], "seat", 5)? as u8, key,
            ask: int(&row["askMgc"], "askMgc")?, location: location(key, &row["location"])? });
    }
    for row in array(&observation["previousCompetitorChannels"], "previousCompetitorChannels")? {
        exact(row, &["channels", "seat"], "rival channels")?;
        small(&row["seat"], "seat", 5)?;
    }

    let previous_sales = if observation["previousChannelSales"].is_null() {
        None
    } else {
        exact(&observation["previousChannelSales"], &["ONLINE", "STORE"], "previousChannelSales")?;
        Some([sales_row(&observation["previousChannelSales"]["STORE"])?,
            sales_row(&observation["previousChannelSales"]["ONLINE"])?])
    };
    if (turn == 1) != previous_sales.is_none() {
        return Err("previousChannelSales must be null exactly on Turn 1".into());
    }

    Ok(Obs {
        turn, cash, inv, warehouse, active, pending, capacity, attempts, pools, jobs, statuses, outlets, sites,
        residents, rivals, previous_sales,
    })
}
