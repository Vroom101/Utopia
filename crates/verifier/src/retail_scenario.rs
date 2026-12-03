use alloy_primitives::{B256, U256, keccak256};

use crate::{Result, Value, check, decimal, json, n, number, rows};

pub(crate) const REGIMES: [&str; 3] = ["LOW", "NORMAL", "HIGH"];
const PREFERENCES: [&str; 3] = ["NEUTRAL", "STORE", "ONLINE"];

pub(crate) struct Draws {
    preimage: [u8; 160],
    next: [u64; 20],
}

impl Draws {
    pub(crate) fn new(seed: B256, turn: u16) -> Self {
        let mut preimage = [0; 160];
        preimage[..32].copy_from_slice(keccak256(b"AGENTCAPITAL_RNG_V1").as_slice());
        preimage[32..64].copy_from_slice(seed.as_slice());
        preimage[126..128].copy_from_slice(&turn.to_be_bytes());
        Self { preimage, next: [0; 20] }
    }

    #[cfg(test)]
    pub(crate) fn word(&mut self, stream: usize, index: u32) -> B256 {
        rng_word(&mut self.preimage, stream, index)
    }

    pub(crate) fn range(&mut self, stream: usize, min: u128, max: u128) -> Result<u128> {
        let width = U256::from(max.checked_sub(min).ok_or("RULESET_RANGE")?) + U256::from(1);
        let preimage = &mut self.preimage;
        let offset = bounded(&mut self.next[stream], width, |index| {
            U256::from_be_bytes(rng_word(preimage, stream, index).0)
        })?;
        min.checked_add(offset).ok_or("ARITHMETIC")
    }

    fn index(&mut self, stream: usize, len: usize) -> Result<usize> {
        check(len != 0, "RULESET_RANGE")?;
        Ok(self.range(stream, 0, (len - 1) as u128)? as usize)
    }

    fn weighted(&mut self, stream: usize, weights: &[u128]) -> Result<usize> {
        let total = weights.iter().try_fold(0u128, |sum, weight| sum.checked_add(*weight).ok_or("ARITHMETIC"))?;
        let mut ticket = self.range(stream, 0, total.checked_sub(1).ok_or("RULESET_RANGE")?)?;
        for (index, weight) in weights.iter().enumerate() {
            if ticket < *weight {
                return Ok(index);
            }
            ticket -= weight;
        }
        Err("RULESET_RANGE")
    }

    fn trait_value(&mut self, stream: usize, range: &Value) -> Result<u128> {
        self.range(stream, n(&range["min"])?, n(&range["max"])?)
    }
}

fn rng_word(preimage: &mut [u8; 160], stream: usize, index: u32) -> B256 {
    preimage[95] = stream as u8;
    preimage[156..].copy_from_slice(&index.to_be_bytes());
    keccak256(*preimage)
}

pub(crate) fn bounded(cursor: &mut u64, width: U256, mut word_at: impl FnMut(u32) -> U256) -> Result<u128> {
    let rejected_tail = ((U256::MAX % width) + U256::from(1)) % width;
    let last_accepted = U256::MAX - rejected_tail;
    loop {
        let index = u32::try_from(*cursor).map_err(|_| "RNG_DRAW_EXHAUSTED")?;
        let word = word_at(index);
        *cursor += 1;
        if word <= last_accepted {
            return Ok((word % width).to::<u128>());
        }
    }
}

pub(crate) fn priority_base(seed: B256) -> Result<usize> {
    Draws::new(seed, 0).index(19, 6)
}

pub(crate) struct Customer {
    pub(crate) home: usize,
    pub(crate) wallet: u128,
    pub(crate) base_wtp: u128,
    pub(crate) price_sensitivity: u128,
    pub(crate) convenience_sensitivity: u128,
    pub(crate) preference: &'static str,
}

impl Customer {
    pub(crate) fn wire(&self, id: usize) -> Value {
        json!({"customerId": decimal(id), "homeId": decimal(self.home), "walletMgc": decimal(self.wallet),
            "baseWtpMgc": decimal(self.base_wtp), "priceSensitivity": decimal(self.price_sensitivity),
            "convenienceSensitivity": decimal(self.convenience_sensitivity), "channelPreference": self.preference})
    }
}

pub(crate) struct Scenario {
    seed: B256,
    pub(crate) priority_base: usize,
    pub(crate) town: Value,
    pub(crate) customers: Vec<Customer>,
}

pub(crate) struct Turn {
    pub(crate) regime: usize,
    pub(crate) signal: usize,
    pub(crate) assigned: Vec<u128>,
    pub(crate) shock: Option<(bool, u128)>,
}

impl Turn {
    pub(crate) fn demand_payload(&self) -> Value {
        json!({"qty": decimal(self.assigned.iter().sum::<u128>()),
            "allocations": self.assigned.iter().enumerate().map(|(id, qty)| {
                json!({"customerId": decimal(id), "assignedQty": decimal(qty)})
            }).collect::<Vec<_>>()})
    }
}

impl Scenario {
    pub(crate) fn new(rules: &Value, seed: B256) -> Result<Self> {
        let town = &rules["npc"]["retail"]["town"];
        let neighbourhoods = rows(&town["neighbourhoods"])?;
        check(neighbourhoods.len() == 4, "RULESET_RANGE")?;
        let mut draws = Draws::new(seed, 0);
        let homes = select_cells(&mut draws, neighbourhoods, 8, "homeCandidateCells", "homeCount", "homeId")?;
        let sites = select_cells(&mut draws, neighbourhoods, 9, "siteCandidateCells", "siteCount", "siteId")?;
        let hub = rows(&town["hubCandidateCells"])?;
        check(hub.len() == 48, "RULESET_RANGE")?;
        let online_hub = &hub[draws.index(10, hub.len())?];
        let areas: Vec<_> = neighbourhoods.iter().map(|row| {
            json!({"neighbourhoodId": row["neighbourhoodId"], "xMin": row["xMin"],
                "yMin": row["yMin"], "xMaxExclusive": row["xMaxExclusive"],
                "yMaxExclusive": row["yMaxExclusive"]})
        }).collect();
        let customers = customers(rules, &mut draws, neighbourhoods, &homes)?;
        Ok(Self { seed, priority_base: draws.index(19, 6)?, customers,
            town: json!({"width": town["width"], "height": town["height"],
                "neighbourhoods": areas, "homes": homes, "retailSites": sites, "onlineHub": online_hub}) })
    }

    #[cfg(test)]
    pub(crate) fn customer_rows(&self) -> Value {
        json!(self.customers.iter().enumerate().map(|(id, customer)| customer.wire(id)).collect::<Vec<_>>())
    }

    pub(crate) fn advance(&self, rules: &Value, turn: u16, previous: Option<usize>) -> Result<Turn> {
        let npc = &rules["npc"];
        let mut draws = Draws::new(self.seed, turn);
        let (stream, regime_weights) = match previous {
            Some(regime) => (1, &npc["transitionWeights"][REGIMES[regime]]),
            None => (0, &npc["initialRegimeWeights"]),
        };
        let regime = draws.weighted(stream, &weights(regime_weights, REGIMES)?)?;
        let range = &npc["demand"][REGIMES[regime]];
        let qty = draws.range(2, n(&range["minQty"])?, n(&range["maxQty"])?)?;
        check(qty <= 20, "RULESET_RANGE")?;
        let mut assigned = vec![0; self.customers.len()];
        for _ in 0..qty {
            assigned[draws.index(18, self.customers.len())?] += 1;
        }
        let shock = &rules["shock"];
        let shock = if draws.range(4, 0, 99)? < n(&shock["occurrencePct"])? {
            let inject = draws.range(5, 0, 99)? >= n(&shock["drainPct"])?;
            let magnitude = draws.range(6, n(&shock["minMagnitudePct"])?, n(&shock["maxMagnitudePct"])?)?;
            Some((inject, magnitude))
        } else {
            None
        };
        let accuracy = n(&rules["forecast"]["accuracyPct"])?;
        let roll = draws.range(7, 0, 99)?;
        let signal = if roll < accuracy {
            regime
        } else {
            let wrong = usize::from(roll - accuracy >= (100 - accuracy) / 2);
            (0..3).filter(|alternative| *alternative != regime).nth(wrong).ok_or("WRONG_FORECAST")?
        };
        Ok(Turn { regime, signal, assigned, shock })
    }
}

fn weights<const N: usize>(object: &Value, keys: [&str; N]) -> Result<[u128; N]> {
    let mut weights = [0; N];
    for (slot, key) in weights.iter_mut().zip(keys) {
        *slot = n(&object[key])?;
    }
    Ok(weights)
}

fn customers(rules: &Value, draws: &mut Draws, neighbourhoods: &[Value], homes: &[Value]) -> Result<Vec<Customer>> {
    let rule = &rules["npc"]["retail"]["customers"];
    let count: usize = number(&rule["count"])?;
    check(count == 96, "RULESET_RANGE")?;
    let residents = neighbourhoods.iter().map(|area| n(&area["residentWeight"])).collect::<Result<Vec<_>>>()?;
    let mut homes_by_area = [const { Vec::new() }; 4];
    for (id, row) in homes.iter().enumerate() {
        let area: usize = number(&row["neighbourhoodId"])?;
        homes_by_area.get_mut(area).ok_or("RULESET_RANGE")?.push(id);
    }
    let preferences = weights(&rule["channelPreferenceWeights"], PREFERENCES)?;
    let mut customers = Vec::with_capacity(count);
    let mut wallet_weights = Vec::with_capacity(count);
    for _ in 0..count {
        let area = draws.weighted(11, &residents)?;
        let homes = &homes_by_area[area];
        let home = homes[draws.index(12, homes.len())?];
        wallet_weights.push(draws.trait_value(13, &rule["budgetWeight"])?);
        customers.push(Customer { home, wallet: 0,
            base_wtp: draws.trait_value(14, &rule["baseWtpMgc"])?,
            price_sensitivity: draws.trait_value(15, &rule["priceSensitivity"])?,
            convenience_sensitivity: draws.trait_value(16, &rule["convenienceSensitivity"])?,
            preference: PREFERENCES[draws.weighted(17, &preferences)?] });
    }
    let treasury = n(&rules["genesis"]["npcTreasuryMgc"])?;
    let total_weight = wallet_weights.iter().try_fold(0u128, |sum, weight| {
        sum.checked_add(*weight).ok_or("ARITHMETIC")
    })?;
    check(total_weight != 0, "RULESET_RANGE")?;
    let mut residual = treasury;
    let mut remainders = Vec::with_capacity(count);
    for (id, (customer, weight)) in customers.iter_mut().zip(wallet_weights).enumerate() {
        let numerator = treasury.checked_mul(weight).ok_or("ARITHMETIC")?;
        customer.wallet = numerator / total_weight;
        residual = residual.checked_sub(customer.wallet).ok_or("ARITHMETIC")?;
        remainders.push((std::cmp::Reverse(numerator % total_weight), id));
    }
    check(residual < count as u128, "ARITHMETIC")?;
    remainders.sort_unstable();
    for (_, id) in remainders.into_iter().take(residual as usize) {
        customers[id].wallet += 1;
    }
    Ok(customers)
}

fn select_cells(draws: &mut Draws, areas: &[Value], stream: usize, candidates: &str,
    count: &str, id: &str) -> Result<Vec<Value>> {
    let mut selected = Vec::new();
    for area in areas {
        let cells = rows(&area[candidates])?;
        let count: usize = number(&area[count])?;
        check(cells.len() == 12 && count == if stream == 8 { 6 } else { 3 }, "RULESET_RANGE")?;
        let mut remaining = cells.iter().collect::<Vec<_>>();
        for _ in 0..count {
            let cell = remaining.remove(draws.index(stream, remaining.len())?);
            let x: u8 = number(&cell["x"])?;
            let y: u8 = number(&cell["y"])?;
            selected.push((y, x, &area["neighbourhoodId"]));
        }
    }
    selected.sort_unstable_by_key(|&(y, x, _)| (y, x));
    Ok(selected.into_iter().enumerate().map(|(index, (y, x, area))| {
        let mut row = json!({"x": decimal(x), "y": decimal(y)});
        row[id] = decimal(index);
        if stream == 8 {
            row["neighbourhoodId"] = area.clone();
        }
        row
    }).collect())
}
