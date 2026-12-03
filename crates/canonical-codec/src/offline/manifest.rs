//! The offline Match manifest: seed derivation, construction from a plan, and validation against a plan.

use serde_json::{Value, json};

use super::digest::{arm_root, match_evidence_id, typed_digest};
use super::plan::{REVISION, Plan};
use super::syntax::{closed, dec, digest, digest_bytes, schema, text, token, u32_of};
use crate::{B256, Result, canonicalize_json, derive_agent_seed, derive_cal_dev_seed, derive_match_seed,
    derive_scenario_seed, error, parse_json};

const MANIFEST_FIELDS: [&str; 19] = [
    "schemaRevision", "planSha256", "suiteId", "armId", "armRootSha256", "stage", "scenarioIndex", "tierId", "rotation",
    "matchIndex", "attempt", "priorityTreatment", "priorityBaseSeat", "scenarioSeed", "matchSeed", "rulesetSha256",
    "runtimeConfigurationSha256", "genesisStateSha256", "seats",
];
const SEAT_FIELDS: [&str; 7] =
    ["seatId", "lineupSlot", "policyId", "policyIdentitySha256", "calibrationRole", "executableSha256", "agentSeed"];

/// The logical Match identity. `attempt` is not part of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MatchKey {
    pub arm_id: String,
    pub stage: u8,
    pub scenario_index: u32,
    pub tier: u8,
    pub rotation: u8,
}

/// `matchIndex = (scenarioIndex * 3 + tierId) * 6 + rotation`.
pub fn match_index(scenario_index: u32, tier: u8, rotation: u8) -> u32 {
    (scenario_index * 3 + u32::from(tier)) * 6 + u32::from(rotation)
}

impl MatchKey {
    pub fn match_index(&self) -> u32 {
        match_index(self.scenario_index, self.tier, self.rotation)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seeds {
    pub scenario: B256,
    pub match_seed: B256,
    pub agents: [B256; 6],
}

/// Facts only the Scenario engine can supply; the producer recomputes them from the real retail Scenario.
#[derive(Clone, Debug)]
pub struct Derived {
    pub priority_base: u8,
    pub genesis_sha256: String,
}

/// Stage 2 seeds from the development epoch with the existing keccak conventions. Stage 3 has no seed function.
pub fn derive_seeds(plan: &Plan, scenario_index: u32, tier: u8, match_index: u32) -> Result<Seeds> {
    if plan.stage != 2 {
        return Err(error("OFFLINE_HELDOUT_FORBIDDEN", "no seed is derived for stage 3 in this revision"));
    }
    let master = derive_cal_dev_seed(plan.epoch);
    let scenario = derive_scenario_seed(master, 2, scenario_index);
    let match_seed = derive_match_seed(scenario, tier, match_index);
    Ok(Seeds { scenario, match_seed, agents: std::array::from_fn(|seat| derive_agent_seed(match_seed, seat as u8)) })
}

/// Build the canonical manifest document for one attempt of one logical Match.
pub fn build_manifest(plan: &Plan, key: &MatchKey, attempt: u8, derived: &Derived) -> Result<Value> {
    let arm = plan.arm(&key.arm_id).ok_or_else(|| error("OFFLINE_ARM_UNKNOWN", "arm is not in the plan"))?;
    let lineup = plan.lineup(&arm.lineup_id).ok_or_else(|| error("OFFLINE_ARM_UNKNOWN", "arm lineup is not in the plan"))?;
    let index = key.match_index();
    let seeds = derive_seeds(plan, key.scenario_index, key.tier, index)?;
    let seats: Vec<Value> = (0..6u8).map(|seat| {
        let slot = (usize::from(seat) + 6 - usize::from(key.rotation)) % 6;
        let policy = plan.policy(&lineup.slots[slot]).expect("lineup policies exist in a parsed plan");
        json!({
            "seatId": dec(seat), "lineupSlot": dec(slot), "policyId": policy.id,
            "policyIdentitySha256": policy.identity_sha256, "calibrationRole": policy.role,
            "executableSha256": policy.executable_sha256, "agentSeed": hex::encode(seeds.agents[usize::from(seat)]),
        })
    }).collect();
    Ok(json!({
        "schemaRevision": REVISION, "planSha256": plan.sha256, "suiteId": plan.suite_id, "armId": arm.id, "armRootSha256": arm.root_sha256,
        "stage": dec(key.stage), "scenarioIndex": dec(key.scenario_index), "tierId": dec(key.tier),
        "rotation": dec(key.rotation), "matchIndex": dec(index), "attempt": dec(attempt),
        "priorityTreatment": "CANONICAL_STREAM_19", "priorityBaseSeat": dec(derived.priority_base),
        "scenarioSeed": hex::encode(seeds.scenario), "matchSeed": hex::encode(seeds.match_seed),
        "rulesetSha256": plan.ruleset_sha256, "runtimeConfigurationSha256": plan.runtime_sha256,
        "genesisStateSha256": derived.genesis_sha256, "seats": seats,
    }))
}

/// Full-width range check before any narrowing cast: a value of 256 or more must never alias a small one.
fn narrow(value: u32, max: u32, field: &str) -> Result<u8> {
    if value > max {
        return Err(schema(format!("{field} {value} is outside 0..={max}")));
    }
    Ok(value as u8)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatRow {
    pub seat_id: u8,
    pub lineup_slot: u8,
    pub policy_id: String,
    pub policy_identity_sha256: String,
    pub role: String,
    pub executable_sha256: String,
    pub agent_seed: String,
}

/// A manifest that passed every plan-relative check.
#[derive(Clone, Debug)]
pub struct Manifest {
    pub document: Value,
    pub sha256: String,
    pub key: MatchKey,
    pub attempt: u8,
    pub arm_root_sha256: String,
    pub evidence_id: String,
    pub priority_base: u8,
    pub scenario_seed: String,
    pub match_seed: String,
    pub genesis_sha256: String,
    pub ruleset_sha256: String,
    pub runtime_sha256: String,
    pub seats: Vec<SeatRow>,
}

impl Manifest {
    pub fn match_index(&self) -> u32 {
        self.key.match_index()
    }

    pub fn canonical_bytes(&self) -> Vec<u8> {
        crate::canonical::encode(&self.document)
    }

    pub fn digest(&self) -> [u8; 32] {
        digest_bytes(&self.sha256)
    }
}

/// Parse canonical manifest bytes and check them against the plan.
pub fn parse_manifest(plan: &Plan, bytes: &[u8]) -> Result<Manifest> {
    let document = parse_json(bytes)?;
    if canonicalize_json(bytes)? != bytes {
        return Err(error("OFFLINE_NOT_CANONICAL", "manifest bytes are not the RFC 8785 canonical encoding"));
    }
    let object = closed(&document, &MANIFEST_FIELDS, "manifest")?;
    if object["schemaRevision"] != REVISION {
        return Err(error("OFFLINE_REVISION", "schemaRevision must be offline-cal-2"));
    }
    let arm_id = token(&object["armId"], "armId")?.to_owned();
    let stage = match text(&object["stage"], "stage")? {
        "2" => 2,
        "3" => 3,
        _ => return Err(error("OFFLINE_STAGE_INVALID", "offline calibration uses stage 2 or 3 only")),
    };
    let tier = u32_of(&object["tierId"], "tierId")?;
    let rotation = u32_of(&object["rotation"], "rotation")?;
    let scenario_index = u32_of(&object["scenarioIndex"], "scenarioIndex")?;
    let attempt = u32_of(&object["attempt"], "attempt")?;
    if !(1..=3).contains(&attempt) {
        return Err(error("OFFLINE_ATTEMPT_ORDER", "attempt must be 1, 2 or 3"));
    }
    let mismatch = |reason: &str| error("OFFLINE_MATCH_KEY_MISMATCH", reason.to_owned());
    if tier > 2 || rotation > 5 || scenario_index >= plan.scenario_count {
        return Err(mismatch("tier, rotation or scenario index is outside the plan"));
    }
    let key = MatchKey { arm_id, stage, scenario_index, tier: narrow(tier, 2, "tierId")?, rotation: narrow(rotation, 5, "rotation")?};
    let attempt = narrow(attempt, 3, "attempt")?;
    let seats = object["seats"].as_array().ok_or_else(|| schema("seats must be an array"))?.iter().map(|seat| {
        let row = closed(seat, &SEAT_FIELDS, "seat")?;
        Ok(SeatRow {
            seat_id: narrow(u32_of(&row["seatId"], "seatId")?, 5, "seatId")?,
            lineup_slot: narrow(u32_of(&row["lineupSlot"], "lineupSlot")?, 5, "lineupSlot")?,
            policy_id: token(&row["policyId"], "policyId")?.to_owned(),
            policy_identity_sha256: digest(&row["policyIdentitySha256"], "policyIdentitySha256")?.to_owned(),
            role: text(&row["calibrationRole"], "calibrationRole")?.to_owned(),
            executable_sha256: digest(&row["executableSha256"], "executableSha256")?.to_owned(),
            agent_seed: digest(&row["agentSeed"], "agentSeed")?.to_owned(),
        })
    }).collect::<Result<Vec<_>>>()?;
    if stage != plan.stage {
        return Err(error("OFFLINE_STAGE_INVALID", "manifest stage differs from the plan stage"));
    }
    if text(&object["suiteId"], "suiteId")? != plan.suite_id {
        return Err(error("OFFLINE_SUITE_MISMATCH", "manifest suite differs from the plan suite"));
    }
    if digest(&object["planSha256"], "planSha256")? != plan.sha256 {
        return Err(error("OFFLINE_PLAN_MISMATCH", "manifest is bound to a different plan"));
    }
    let arm = plan.arm(&key.arm_id).ok_or_else(|| error("OFFLINE_ARM_UNKNOWN", "arm is not in the plan"))?;
    if digest(&object["armRootSha256"], "armRootSha256")? != arm.root_sha256 {
        return Err(error("OFFLINE_ARM_ROOT_MISMATCH", "arm root does not recompute from the plan digest and arm id"));
    }
    if object["priorityTreatment"] != "CANONICAL_STREAM_19" {
        return Err(error("OFFLINE_TREATMENT_UNSUPPORTED", "only CANONICAL_STREAM_19 is supported"));
    }
    if u32_of(&object["matchIndex"], "matchIndex")? != key.match_index()
        || plan.selection.as_ref().is_some_and(|rows| rows.binary_search(&key.match_index()).is_err()) {
        return Err(mismatch("matchIndex is not (scenario*3+tier)*6+rotation or is outside the plan selection"));
    }
    let seeds = derive_seeds(plan, key.scenario_index, key.tier, key.match_index())?;
    if object["scenarioSeed"] != hex::encode(seeds.scenario) || object["matchSeed"] != hex::encode(seeds.match_seed) {
        return Err(error("OFFLINE_SEED_MISMATCH", "scenario or match seed does not recompute from the development epoch"));
    }
    if object["rulesetSha256"] != plan.ruleset_sha256 || object["runtimeConfigurationSha256"] != plan.runtime_sha256 {
        return Err(error("OFFLINE_PLAN_MISMATCH", "Ruleset or Runtime Configuration differs from the plan"));
    }
    if seats.len() != 6 {
        return Err(schema("a Match has exactly six Seats"));
    }
    let lineup = plan.lineup(&arm.lineup_id).expect("a parsed plan's arm lineup exists");
    for (index, seat) in seats.iter().enumerate() {
        let slot = (index + 6 - usize::from(key.rotation)) % 6;
        let assignment = |reason: &str| error("OFFLINE_SEAT_ASSIGNMENT_MISMATCH", format!("Seat {index}: {reason}"));
        if usize::from(seat.seat_id) != index || usize::from(seat.lineup_slot) != slot {
            return Err(assignment("Seat order or lineup slot differs from the rotation rule"));
        }
        if seat.policy_id != lineup.slots[slot] {
            return Err(assignment("policy differs from the lineup slot"));
        }
        let policy = plan.policy(&seat.policy_id).expect("lineup policies exist in a parsed plan");
        if seat.role != policy.role {
            return Err(error("OFFLINE_ROLE_SUBSTITUTION", format!("Seat {index}: role differs from the plan policy")));
        }
        if seat.executable_sha256 != policy.executable_sha256 || seat.policy_identity_sha256 != policy.identity_sha256 {
            return Err(error("OFFLINE_POLICY_IDENTITY_MISMATCH",
                format!("Seat {index}: identity differs from the plan policy")));
        }
        if seat.agent_seed != hex::encode(seeds.agents[index]) {
            return Err(error("OFFLINE_SEED_MISMATCH", format!("Seat {index}: agent seed does not recompute")));
        }
    }
    let sha256 = hex::encode(typed_digest("OFFLINE_CAL_MATCH_MANIFEST", &document)?);
    let root_bytes = arm_root(&plan.digest(), &key.arm_id);
    let id = match_evidence_id(&root_bytes, stage, key.match_index());
    Ok(Manifest {
        sha256, attempt, arm_root_sha256: hex::encode(root_bytes), evidence_id: hex::encode(id),
        priority_base: narrow(u32_of(&object["priorityBaseSeat"], "priorityBaseSeat")?, 5, "priorityBaseSeat")?,
        scenario_seed: digest(&object["scenarioSeed"], "scenarioSeed")?.to_owned(),
        match_seed: digest(&object["matchSeed"], "matchSeed")?.to_owned(),
        genesis_sha256: digest(&object["genesisStateSha256"], "genesisStateSha256")?.to_owned(),
        ruleset_sha256: digest(&object["rulesetSha256"], "rulesetSha256")?.to_owned(),
        runtime_sha256: digest(&object["runtimeConfigurationSha256"], "runtimeConfigurationSha256")?.to_owned(),
        document, key, seats,
    })
}
