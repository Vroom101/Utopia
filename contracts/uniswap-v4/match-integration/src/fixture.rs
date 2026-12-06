//! The local fixture Match: the retail 0.9 Match manifest (frozen schema), its identities and the shock schedule.
//!
//! Manifest derivation follows `match_runner::season` (`match_row`): `matchSeed = derive_match_seed(scenarioSeed, tier,
//! matchIndex)`, `agentSeed = derive_agent_seed(matchSeed, seat)`, priority from Stream 19 of `RetailScenario`, the
//! genesis digest from `match_runner::retail_genesis_sha` and the Runtime configuration typed digest. The scenario seed
//! is the configured local fixture seed (no Season master seed).
//!
//! Identities (shared evidence profile §2, as corrected by the orchestrator):
//! * `seasonId` word: the big-endian uint256 of the manifest's decimal `seasonId`.
//! * `logicalMatchId = LogicalMatchV1(seasonWord, stage, matchIndex)`; authority `attempt = manifest.attempt - 1`.
//! * `scenarioSeedCommitment` = the raw manifest `scenarioSeed`; `scenarioId = keccak256(abi.encode(
//!   SCENARIO_TYPEHASH_V1, scenarioSeedCommitment))` (what the qualified `EngineStart::verify` requires).
//! * `matchDomain = MatchDomainV1(31337, attemptId, scenarioId, rulesetSha256)`.
use agent_capital_identity as identity;
use canonical_codec as codec;
use market_settlement::core::{typehashes, ScheduledShock, Word};
use market_settlement::shocks::ShockSchedule;
use match_runner::RetailScenario;
use serde_json::{json, Value};

use crate::config::RunConfig;
use crate::{Error, Result};

const VERSION: &str = "0.9";

fn digest(domain: &str, schema: &str, value: &Value) -> Result<String> {
    Ok(hex::encode(codec::sha256_json::retail(domain, schema, value.to_string().as_bytes(), VERSION)?))
}

/// The retail 0.9 Match manifest of the fixture. Every Seat maps to the same native executable (`artifactSha256` is
/// its raw SHA-256); the per-Seat policy selector and configuration digest are bound in `match/seats.json`.
pub fn manifest(cfg: &RunConfig, executable_sha256: &str) -> Result<Value> {
    let rules = &cfg.ruleset;
    let seed = codec::B256::from(cfg.scenario_seed);
    let scenario = RetailScenario::new(seed, rules.to_string().as_bytes())?;
    let match_seed = codec::derive_match_seed(seed, cfg.tier, cfg.match_index);
    let seats: Vec<Value> = (0..crate::config::SEATS).map(|seat| json!({
        "kind": "0", "seatId": seat.to_string(), "participantId": (seat + 1).to_string(), "slot": "0",
        "submissionSeq": "1", "artifactSha256": executable_sha256,
        "agentSeed": hex::encode(codec::derive_agent_seed(match_seed, seat as u8)),
    })).collect();
    let ruleset_sha256 = digest("RULESET", "ruleset", rules)?;
    if scenario.genesis()["rulesetSha256"] != ruleset_sha256 {
        return Err(Error::new("WRONG_COMMITMENT", "Scenario genesis binds another Ruleset digest"));
    }
    let manifest = json!({
        "schemaVersion": VERSION, "seasonId": cfg.season_id.to_string(), "stage": cfg.stage.to_string(),
        "scenarioIndex": cfg.scenario_index.to_string(), "tierId": cfg.tier.to_string(),
        "matchIndex": cfg.match_index.to_string(), "priorityBaseSeat": scenario.priority_base()?.to_string(),
        "scenarioSeed": hex::encode(seed), "matchSeed": hex::encode(match_seed),
        "attempt": cfg.manifest_attempt.to_string(), "seats": seats, "rulesetSha256": ruleset_sha256,
        "runtimeConfigurationSha256": digest("RUNTIME_CONFIGURATION", "runtime-configuration", &rules["runtime"])?,
        "genesisStateSha256": match_runner::retail_genesis_sha(rules, &hex::encode(seed), cfg.tier)?,
    });
    // Exactly the validation `match_runner::play` applies.
    Ok(codec::validate_json::retail_anchored("match-manifest", manifest.to_string().as_bytes(), VERSION)?)
}

/// The fixture's identities, all derived from the Match manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identities {
    pub season_word: Word,
    pub stage: u8,
    pub match_index: u32,
    pub attempt: u32,
    pub logical_match_id: Word,
    pub attempt_id: Word,
    pub scenario_seed_commitment: Word,
    pub scenario_id: Word,
    pub ruleset_sha256: Word,
    pub match_domain: Word,
    pub chain_id: u64,
}

fn word_hex(value: &Value, field: &str) -> Result<Word> {
    value.as_str().and_then(|text| hex::decode(text).ok()).and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| Error::new("SCHEMA", format!("{field} is not a 32-byte hex digest")))
}

fn decimal<T: std::str::FromStr>(value: &Value, field: &str) -> Result<T> {
    value.as_str().and_then(|text| text.parse().ok()).ok_or_else(|| Error::new("SCHEMA", format!("invalid {field}")))
}

pub fn identities(manifest: &Value, chain_id: u64) -> Result<Identities> {
    let ty = typehashes();
    let season_word = identity::word_u64(decimal(&manifest["seasonId"], "seasonId")?);
    let stage: u8 = decimal(&manifest["stage"], "stage")?;
    let match_index: u32 = decimal(&manifest["matchIndex"], "matchIndex")?;
    let manifest_attempt: u32 = decimal(&manifest["attempt"], "attempt")?;
    let attempt = manifest_attempt.checked_sub(1).ok_or_else(|| Error::new("SCHEMA", "manifest attempt starts at 1"))?;
    let logical_match_id = identity::logical_match_id(&ty, &season_word, stage, match_index);
    let attempt_id = identity::attempt_id(&ty, &logical_match_id, attempt);
    let scenario_seed_commitment = word_hex(&manifest["scenarioSeed"], "scenarioSeed")?;
    let scenario_id = identity::scenario_id(&ty, &scenario_seed_commitment);
    let ruleset_sha256 = word_hex(&manifest["rulesetSha256"], "rulesetSha256")?;
    let match_domain = identity::match_domain(&ty, chain_id, &attempt_id, &scenario_id, &ruleset_sha256);
    Ok(Identities { season_word, stage, match_index, attempt, logical_match_id, attempt_id, scenario_seed_commitment,
        scenario_id, ruleset_sha256, match_domain, chain_id })
}

/// Scheduled RAW shocks `(turn, inject, magnitudePercent)` for Turns `1..=turns`, drawn from a `RetailScenario`
/// cursor separate from the one the Match plays. `draw` yields at most one `rawShock` per Turn; the result is also
/// checked by `ShockSchedule::from_entries`, which refuses a duplicate slot (R3).
pub fn shock_entries(rules: &Value, scenario_seed: [u8; 32]) -> Result<Vec<(u32, bool, u64)>> {
    let mut scenario = RetailScenario::new(codec::B256::from(scenario_seed), rules.to_string().as_bytes())?;
    let turns: u16 = decimal(&rules["match"]["turns"], "match.turns")?;
    let mut entries = Vec::new();
    for turn in 1..=turns {
        let draw = scenario.draw(turn)?;
        let shock = &draw["rawShock"];
        if shock.is_null() {
            continue;
        }
        let inject = match shock["direction"].as_str() {
            Some("inject") => true,
            Some("drain") => false,
            _ => return Err(Error::new("SCHEMA", format!("Turn {turn}: unknown shock direction"))),
        };
        entries.push((u32::from(turn), inject, decimal(&shock["magnitudePercent"], "magnitudePercent")?));
    }
    schedule(u32::from(turns), &entries)?;
    Ok(entries)
}

pub fn schedule(turns: u32, entries: &[(u32, bool, u64)]) -> Result<ShockSchedule> {
    ShockSchedule::from_entries(turns, entries.iter().map(|&(turn, inject, magnitude_percent)|
        (turn, ScheduledShock { inject, magnitude_percent })))
        .map_err(|error| Error::new("SHOCK_SCHEDULE", format!("{error:?}")))
}

fn wait_message(turn: u16, id: usize) -> Value {
    json!({"schemaVersion": VERSION, "type": "WAIT", "id": id.to_string(), "turn": turn.to_string()})
}

/// The Turn-1 Engine request with every Seat waiting, built exactly as `play`'s dry step builds it: genesis state,
/// the Turn-1 Scenario context with `tierId` and `priorityBaseSeat`, and the event cursor after `MATCH_START` and
/// `TOWN_GENERATED`. `EngineStart::verify` replays it to tie the binding's genesis to the Engine.
pub fn turn_one_probe(rules: &Value, manifest: &Value) -> Result<Value> {
    let seed = codec::B256::from(word_hex(&manifest["scenarioSeed"], "scenarioSeed")?);
    let mut scenario = RetailScenario::new(seed, rules.to_string().as_bytes())?;
    let tier: u8 = decimal(&manifest["tierId"], "tierId")?;
    let state = scenario.initial_state(tier)?;
    let mut context = scenario.draw(1)?;
    context["tierId"] = manifest["tierId"].clone();
    context["priorityBaseSeat"] = manifest["priorityBaseSeat"].clone();
    let inputs: Vec<Value> = (0..crate::config::SEATS).map(|seat| json!({"seatId": seat.to_string(), "message": wait_message(1, seat + 1)})).collect();
    let sizes: Vec<Value> = inputs.iter().map(|input| json!(input["message"].to_string().len().to_string())).collect();
    Ok(json!({"ruleset": rules, "prevState": state, "scenarioContext": context, "lastEventSequence": "2",
        "agentInputs": inputs, "agentInputPayloadBytes": sizes, "runtimeFailureObservations": []}))
}
