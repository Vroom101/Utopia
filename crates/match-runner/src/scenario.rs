//! The deterministic Scenario: regime, sealed NPC demand and forecast signal for each Turn,
//! drawn from the Scenario seed through the codec's RNG preimage (RULESET.md Turn order, START).

use alloy_primitives::U256;
use canonical_codec::{B256, derive_rng_draw};
use serde_json::Value;

use crate::util::{Result, RunnerError, num};

const REGIMES: [&str; 3] = ["LOW", "NORMAL", "HIGH"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnDraw {
    pub regime: &'static str,
    pub demand_qty: u128,
    pub demand_cap_mgc: u128,
    pub forecast_signal: &'static str,
}

pub struct Scenario<'a> {
    seed: B256,
    rules: &'a Value,
    regime: Option<usize>,
}

impl<'a> Scenario<'a> {
    pub fn new(seed: B256, rules: &'a Value) -> Self {
        Self { seed, rules, regime: None }
    }

    /// Rejection-sampled uniform integer in `min..=max`.
    fn uniform(&self, stream: u8, turn: u16, min: u128, max: u128) -> Result<u128> {
        let width = U256::from(max - min + 1);
        let rejected = ((U256::MAX % width) + U256::from(1)) % width;
        for index in 0..=u32::MAX {
            let word = U256::from_be_bytes::<32>(derive_rng_draw(self.seed, stream, turn, index).into());
            if word <= U256::MAX - rejected {
                return Ok(min + (word % width).to::<u128>());
            }
        }
        Err(RunnerError::new("RNG_DRAW_EXHAUSTED", "no accepted RNG word"))
    }

    /// Advance to `turn` (Turns must be drawn in order from 1).
    pub fn draw(&mut self, turn: u16) -> Result<TurnDraw> {
        let npc = &self.rules["npc"];
        let (stream, weights) = match self.regime {
            None => (0, &npc["initialRegimeWeights"]),
            Some(previous) => (1, &npc["transitionWeights"][REGIMES[previous]]),
        };
        let roll = self.uniform(stream, turn, 0, 99)?;
        let low = num(&weights["LOW"])?;
        let normal = num(&weights["NORMAL"])?;
        let regime = usize::from(roll >= low) + usize::from(roll >= low + normal);
        let range = &npc["demand"][REGIMES[regime]];
        let demand_qty = self.uniform(2, turn, num(&range["minQty"])?, num(&range["maxQty"])?)?;
        let cap_gc = self.uniform(3, turn, num(&range["minCapMgc"])? / 1000, num(&range["maxCapMgc"])? / 1000)?;
        self.regime = Some(regime);

        let accuracy = num(&self.rules["forecast"]["accuracyPct"])?;
        let draw = self.uniform(7, turn, 0, 99)?;
        let signal = if draw < accuracy {
            regime
        } else {
            let wrong = usize::from(draw - accuracy >= (100 - accuracy) / 2);
            (0..3).filter(|index| *index != regime).nth(wrong).expect("two other regimes")
        };
        Ok(TurnDraw {
            regime: REGIMES[regime],
            demand_qty,
            demand_cap_mgc: cap_gc * 1000,
            forecast_signal: REGIMES[signal],
        })
    }
}
