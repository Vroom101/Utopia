//! Validates the starting state for an authorized C4a Engine execution range.

use std::ops::RangeInclusive;

use serde_json::Value;

use crate::canon::{canon, parse_hex32, sha256};
use crate::core::{dec, typehashes, DeploymentIdentity, Pool, Reserves, Word};
use crate::shocks::ShockSchedule;

#[derive(Clone, Debug)]
pub struct EngineStart {
    binding_digest: Word,
    first_turn: u32,
    authorized_last: u32,
    first_state: Word,
    first_sequence: Value,
}

fn state_hash(state: &Value) -> Word {
    sha256(&[canon(state).as_bytes()])
}

fn reserves(state: &Value) -> Result<[Reserves; 2], String> {
    let [raw, part] = Pool::ALL.map(|pool| Reserves::from_json(&state["pools"][pool.name()]));
    Ok([raw.map_err(|e| e.to_string())?, part.map_err(|e| e.to_string())?])
}

impl EngineStart {
    /// Replay every preceding Turn with the unchanged P20 Engine. The caller supplies the
    /// resolved inputs and the authorized Turn range from the match authorization.
    /// The V1 scenario seed commitment is the 32-byte scenario anchor supplied to the Engine.
    pub fn verify(
        id: &DeploymentIdentity,
        schedule: &ShockSchedule,
        authorized: RangeInclusive<u32>,
        preceding: &[Value],
        first_request: &Value,
    ) -> Result<Self, String> {
        let rules = &first_request["ruleset"];
        let scenario_turns = u32::try_from(dec(&rules["match"]["turns"]).map_err(|e| e.to_string())?)
            .map_err(|_| "scenario turns exceed uint32")?;
        if !schedule.contains_turn(id.first_turn) || *authorized.start() == 0 || !authorized.contains(&id.first_turn)
            || *authorized.end() > scenario_turns || scenario_turns != schedule.turns()
            || u16::try_from(scenario_turns).is_err()
        {
            return Err("firstTurn or authorized range lies outside the scenario".into());
        }
        schedule.check_published_root(id, &id.shock_schedule_root).map_err(|e| format!("{e:?}"))?;
        if preceding.len() != (id.first_turn - 1) as usize {
            return Err("preceding history must cover every Turn from genesis".into());
        }
        let genesis = &preceding.first().unwrap_or(first_request)["prevState"];
        let first_state = &first_request["prevState"];
        let seed = genesis["scenarioSeed"].as_str().and_then(|hex| parse_hex32(&format!("0x{hex}")))
            .ok_or("missing scenario seed commitment")?;
        if agent_capital_identity::scenario_id(&typehashes(), &seed) != id.scenario_id
            || genesis["rulesetSha256"] != hex::encode(id.ruleset_sha256)
            || rules["schemaVersion"] != "0.9"
        {
            return Err("Engine genesis is not tied to the binding's P20 Ruleset and scenario".into());
        }
        if genesis["turn"] != "0" || genesis["phase"] != "GENESIS"
            || reserves(genesis)? != reserves(&rules["genesis"])?
        {
            return Err("history must start with Ruleset genesis reserves at Turn zero".into());
        }
        let mut expected_state = genesis.clone();
        let mut sequence = preceding.first().unwrap_or(first_request)["lastEventSequence"].clone();
        for (i, request) in preceding.iter().chain(std::iter::once(first_request)).enumerate() {
            let turn = u32::try_from(i + 1).map_err(|_| "history Turn exceeds uint32")?;
            if request["ruleset"] != *rules || request["prevState"] != expected_state
                || request["lastEventSequence"] != sequence
            {
                return Err(format!("Turn {turn} does not continue the verified Engine history"));
            }
            let expected_shock = schedule.scheduled(turn).map_or(Value::Null, |shock| serde_json::json!({
                "direction": if shock.inject { "inject" } else { "drain" },
                "magnitudePercent": shock.magnitude_percent.to_string()
            }));
            if request["scenarioContext"]["rawShock"] != expected_shock {
                return Err(format!("Turn {turn} shock differs from the committed schedule"));
            }
            // The Engine verifies the typed Ruleset digest, scenario seed and Turn carried by the input.
            let result = economy_engine::step(request).map_err(|e| format!("Turn {turn}: {} {}", e.code, e.reason))?;
            sequence = result["events"].as_array().and_then(|events| events.last())
                .ok_or("Engine returned no event sequence")?["sequence"].clone();
            expected_state = result["state"].clone();
        }
        if reserves(first_state)? != id.genesis()
            || dec(&first_state["expectedSupplyMgc"]).map_err(|e| e.to_string())? != id.gc_supply
        {
            return Err("Engine start reserves or GC supply differ from the V2 binding".into());
        }
        Ok(Self {
            binding_digest: id.deployment_record_digest(),
            first_turn: id.first_turn,
            authorized_last: *authorized.end(),
            first_state: state_hash(first_state),
            first_sequence: first_request["lastEventSequence"].clone(),
        })
    }

    pub(crate) fn binds(&self, id: &DeploymentIdentity) -> bool {
        self.binding_digest == id.deployment_record_digest()
    }

    pub(crate) fn check(&self, turn: u32, request: &Value) -> Result<(), String> {
        if !(self.first_turn..=self.authorized_last).contains(&turn) {
            return Err(format!("Turn {turn} lies outside the authorized execution range"));
        }
        if turn == self.first_turn && (state_hash(&request["prevState"]) != self.first_state
            || request["lastEventSequence"] != self.first_sequence)
        {
            return Err("first Turn does not start at the verified Engine state and event cursor".into());
        }
        Ok(())
    }
}
