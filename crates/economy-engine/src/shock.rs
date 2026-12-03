use alloy_primitives::U256;
use canonical_codec::{B256, derive_rng_draw};

use super::*;

fn uniform(seed: B256, stream: u8, turn: u16, bound: u128) -> Result<u128> {
    let divisor = U256::from(bound);
    // The rejected suffix has length 2^256 mod bound, computed without representing 2^256.
    let rejected = ((U256::MAX % divisor) + U256::ONE) % divisor;
    let last_accepted = U256::MAX - rejected;
    for index in 0..=u32::MAX {
        let word = U256::from_be_bytes(derive_rng_draw(seed, stream, turn, index).0);
        if word <= last_accepted {
            return Ok((word % divisor).to::<u128>());
        }
    }
    Err(EngineError::overflow())
}

impl Engine<'_> {
    pub(super) fn apply_shock(&mut self) -> Result<()> {
        let rules = &self.rules["shock"];
        let Some((direction, magnitude)) = self.shock_draw(rules)? else {
            return Ok(());
        };
        self.apply_resolved_shock(direction, magnitude)
    }

    pub(super) fn apply_resolved_shock(&mut self, direction: &str, magnitude: u128) -> Result<()> {
        let rules = &self.rules["shock"];
        let previous = number(&self.state["pools"]["RAW"]["reserveQty"])?;
        let requested = mul(previous, magnitude)? / 100;
        let (realized, next) = if direction == "drain" {
            let available = previous.saturating_sub(number(&rules["minDrainReserveQty"])?);
            let realized = requested.min(available);
            (realized, sub(previous, realized)?)
        } else {
            let ceiling = number(&self.rules["amm"]["pools"]["RAW"]["maxReserveQty"])?;
            let available = ceiling.saturating_sub(previous);
            let realized = requested.min(available);
            (realized, add(previous, realized)?)
        };
        self.state["pools"]["RAW"]["reserveQty"] = wire(next);
        self.state["shockNotices"] = json!([{"direction": direction, "realizedQty": wire(realized)}]);
        self.emit("SHOCK_APPLIED", json!({
            "direction": direction.to_ascii_uppercase(), "requestedQty": wire(requested),
            "realizedQty": wire(realized), "previousReserveQty": wire(previous), "newReserveQty": wire(next),
        }))
    }

    fn shock_draw(&self, rules: &Value) -> Result<Option<(&'static str, u128)>> {
        match (self.context.get("rawShock"), self.context.get("scenarioSeed")) {
            (Some(Value::Null), None) => Ok(None),
            (Some(shock), None) => {
                let direction = match string(&shock["direction"])? {
                    "drain" => "drain",
                    "inject" => "inject",
                    _ => return Err(EngineError::invalid("invalid resolved RAW shock direction")),
                };
                let magnitude = number(&shock["magnitudePercent"])?;
                if magnitude > 100 {
                    return Err(EngineError::invalid("invalid resolved RAW shock"));
                }
                Ok(Some((direction, magnitude)))
            }
            (None, Some(seed)) => {
                let seed = string(seed)?;
                if seed.len() != 64 || !seed.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
                    return Err(EngineError::invalid("invalid Scenario seed"));
                }
                let mut bytes = [0; 32];
                hex::decode_to_slice(seed, &mut bytes).map_err(|_| EngineError::invalid("invalid Scenario seed"))?;
                let seed = B256::from(bytes);
                if uniform(seed, 4, self.turn, 100)? >= number(&rules["occurrencePct"])? {
                    return Ok(None);
                }
                let direction = if uniform(seed, 5, self.turn, 2)? == 0 { "drain" } else { "inject" };
                let minimum = number(&rules["minMagnitudePct"])?;
                let maximum = number(&rules["maxMagnitudePct"])?;
                let bound = add(sub(maximum, minimum)?, 1)?;
                let magnitude = add(minimum, uniform(seed, 6, self.turn, bound)?)?;
                Ok(Some((direction, magnitude)))
            }
            _ => Err(EngineError::invalid("expected exactly one RAW shock source")),
        }
    }
}
