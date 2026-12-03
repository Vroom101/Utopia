//! The 0.9 frame layer: one Policy, one INIT, deterministic Agent frames.
use serde_json::{Value, json};

use super::obs::{self, Init, Obs};

/// A deterministic decision function: lawful Observation in, at most three Intents out. A policy may keep
/// state, but only what it derived from earlier lawful Observations and its own earlier plans.
pub trait Policy {
    fn decide(&mut self, obs: &Obs) -> Vec<Value>;
}

pub struct Agent {
    policy: Box<dyn Policy>,
    init: Init,
    attempts_left: u128,
}

/// One INTENT frame per Intent, then one WAIT. Ids increase strictly across the Match (`16 * turn +
/// position`), as the Runtime requires; at most 4 frames per Turn.
pub fn frames(turn: &str, intents: Vec<Value>) -> Vec<Value> {
    let base = 16 * turn.parse::<u64>().unwrap_or(0);
    let count = intents.len() as u64;
    let mut out: Vec<Value> = intents
        .into_iter()
        .enumerate()
        .map(|(index, intent)| {
            json!({"schemaVersion": "0.9", "type": "INTENT", "id": (base + index as u64 + 1).to_string(),
                "turn": turn, "intent": intent})
        })
        .collect();
    out.push(json!({"schemaVersion": "0.9", "type": "WAIT", "id": (base + count + 1).to_string(), "turn": turn}));
    out
}

impl Agent {
    pub fn new(init: Init, policy: Box<dyn Policy>) -> Agent {
        Agent { attempts_left: init.attempts, policy, init }
    }

    pub fn init(&self) -> &Init {
        &self.init
    }

    /// The reply frames for the OBSERVATION of `turn`. An Observation that fails strict parsing is
    /// answered with the legal WAIT alone: never a guess from malformed input.
    pub fn reply(&mut self, turn: &str, observation: &Value) -> Vec<Value> {
        let Ok(mut obs) = obs::parse_observation(turn, observation) else {
            return frames(turn, Vec::new());
        };
        obs.attempts = obs.attempts.min(self.attempts_left);
        let cap = usize::try_from(obs.attempts).unwrap_or(usize::MAX).min(self.init.max_intents);
        let mut intents = self.policy.decide(&obs);
        intents.truncate(cap);
        self.attempts_left = obs.attempts - intents.len() as u128;
        frames(turn, intents)
    }
}
