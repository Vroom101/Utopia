//! The pre-run plan: policies, lineups, arms, coverage. Parsing yields a validated, immutable `Plan`.

use serde_json::Value;

use super::digest::{arm_root, typed_digest};
use super::syntax::{closed, digest, digest_bytes, label, schema, text, token, u32_of};
use crate::{Result, canonicalize_json, error, parse_json};

pub const REVISION: &str = "offline-cal-2";

/// The normative stage-to-suite mapping of revision 2. Stage 2 is the pre-Season development suite; stage 3 is a
/// synthetic enumeration-only suite that never derives a seed or executes.
pub const SUITES: [(u8, &str); 2] = [(2, "CAL_DEV_STAGE2_V1"), (3, "ENUMERATION_ONLY_STAGE3_V1")];

/// Closed calibration role registry, revision 1.
pub const ROLES: [&str; 13] = [
    "IDLE", "BUY_AND_HOLD", "PRODUCER", "MANUFACTURER", "TRADER", "ADAPTIVE", "RAW_PRODUCER", "PART_PRODUCER",
    "PHYSICAL_RETAILER", "ONLINE_RETAILER", "MIXED_CHANNEL_MERCHANT", "VERTICALLY_INTEGRATED", "MIXED_RETAILER",
];
const DISPATCH: [&str; 2] = ["NATIVE_EXECUTABLE_V1", "NATIVE_EXECUTABLE_ENV_SELECT_V1"];
const PURPOSES: [&str; 2] = ["CORRECTNESS_FIXTURE", "FORMAL_DEVELOPMENT"];
const TREATMENT: &str = "CANONICAL_STREAM_19";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub id: String,
    pub role: String,
    pub dispatch: String,
    pub selector: Option<String>,
    pub executable_sha256: String,
    pub configuration_sha256: String,
    /// The full policy document (what the identity digest covers).
    pub document: Value,
    /// `typed(OFFLINE_CAL_POLICY, document)`, lowercase hex.
    pub identity_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lineup {
    pub id: String,
    pub slots: [String; 6],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arm {
    pub id: String,
    pub lineup_id: String,
    pub root_sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    FullMatrix,
    PartialFixture,
}

impl Coverage {
    pub fn label(self) -> &'static str {
        match self {
            Self::FullMatrix => "FULL_MATRIX",
            Self::PartialFixture => "PARTIAL_FIXTURE",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub document: Value,
    pub sha256: String,
    pub purpose: String,
    pub stage: u8,
    pub suite_id: String,
    pub epoch: u32,
    pub ruleset_sha256: String,
    pub runtime_sha256: String,
    pub scenario_count: u32,
    pub selection: Option<Vec<u32>>,
    pub policies: Vec<Policy>,
    pub lineups: Vec<Lineup>,
    pub arms: Vec<Arm>,
}

const POLICY_FIELDS: [&str; 9] = [
    "schemaRevision", "policyId", "calibrationRole", "configVersion", "configurationSha256", "executableSha256",
    "dispatchMechanism", "selectorValue", "provenance",
];
const PROVENANCE_FIELDS: [&str; 7] = [
    "sourceAvailability", "sourceArtifactSha256", "cargoLockSha256", "compilerVersion", "compilationTarget",
    "buildProfile", "buildInputsSha256",
];
const PLAN_FIELDS: [&str; 12] = [
    "schemaRevision", "purpose", "stage", "suiteId", "epoch", "rulesetSha256", "runtimeConfigurationSha256", "scenarioCount",
    "matchSelection", "policies", "lineups", "arms",
];

fn revision(value: &Value) -> Result<()> {
    if value == REVISION { Ok(()) } else { Err(error("OFFLINE_REVISION", "schemaRevision must be offline-cal-2")) }
}

fn parse_policy(value: &Value) -> Result<Policy> {
    let object = closed(value, &POLICY_FIELDS, "policy")?;
    revision(&object["schemaRevision"])?;
    let id = token(&object["policyId"], "policyId")?.to_owned();
    let role = text(&object["calibrationRole"], "calibrationRole")?.to_owned();
    label(&object["configVersion"], "configVersion")?;
    let configuration = digest(&object["configurationSha256"], "configurationSha256")?.to_owned();
    let executable = digest(&object["executableSha256"], "executableSha256")?.to_owned();
    if !ROLES.contains(&role.as_str()) {
        return Err(error("OFFLINE_ROLE_UNKNOWN", format!("{role} is not in the calibration role registry")));
    }
    let dispatch = text(&object["dispatchMechanism"], "dispatchMechanism")?.to_owned();
    if !DISPATCH.contains(&dispatch.as_str()) {
        return Err(error("OFFLINE_DISPATCH_UNKNOWN", format!("{dispatch} is not a dispatch mechanism")));
    }
    let selector = match &object["selectorValue"] {
        Value::Null => None,
        other => Some(token(other, "selectorValue")?.to_owned()),
    };
    if (dispatch == "NATIVE_EXECUTABLE_ENV_SELECT_V1") != selector.is_some() {
        return Err(error("OFFLINE_DISPATCH_INCONSISTENT",
            "a selector value is required exactly for the environment-selected dispatch mechanism"));
    }
    let provenance = closed(&object["provenance"], &PROVENANCE_FIELDS, "provenance")?;
    let availability = text(&provenance["sourceAvailability"], "sourceAvailability")?;
    if !matches!(availability, "SUPPLIED" | "NOT_SUPPLIED") {
        return Err(schema("sourceAvailability must be SUPPLIED or NOT_SUPPLIED"));
    }
    match (&provenance["sourceArtifactSha256"], availability) {
        (Value::Null, "NOT_SUPPLIED") => {}
        (other, "SUPPLIED") if !other.is_null() => {
            digest(other, "sourceArtifactSha256")?;
        }
        _ => return Err(schema("sourceArtifactSha256 must be present exactly when the source is SUPPLIED")),
    }
    digest(&provenance["cargoLockSha256"], "cargoLockSha256")?;
    label(&provenance["compilerVersion"], "compilerVersion")?;
    label(&provenance["compilationTarget"], "compilationTarget")?;
    if !matches!(text(&provenance["buildProfile"], "buildProfile")?, "debug" | "release") {
        return Err(schema("buildProfile must be debug or release"));
    }
    digest(&provenance["buildInputsSha256"], "buildInputsSha256")?;
    let identity = hex::encode(typed_digest("OFFLINE_CAL_POLICY", value)?);
    Ok(Policy {
        id, role, dispatch, selector, executable_sha256: executable, configuration_sha256: configuration,
        document: value.clone(), identity_sha256: identity,
    })
}

impl Plan {
    /// Parse and validate canonical plan bytes. Any deviation is a specific `OFFLINE_*` code.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let document = parse_json(bytes)?;
        if canonicalize_json(bytes)? != bytes {
            return Err(error("OFFLINE_NOT_CANONICAL", "plan bytes are not the RFC 8785 canonical encoding"));
        }
        let object = closed(&document, &PLAN_FIELDS, "plan")?;
        revision(&object["schemaRevision"])?;
        let purpose = text(&object["purpose"], "purpose")?.to_owned();
        if !PURPOSES.contains(&purpose.as_str()) {
            return Err(schema("purpose must be CORRECTNESS_FIXTURE or FORMAL_DEVELOPMENT"));
        }
        let stage: u8 = match text(&object["stage"], "stage")? {
            "2" => 2,
            "3" => 3,
            _ => return Err(error("OFFLINE_STAGE_INVALID", "offline calibration uses stage 2 or 3 only")),
        };
        let suite = text(&object["suiteId"], "suiteId")?.to_owned();
        if SUITES.iter().find(|(number, _)| *number == stage).map(|(_, name)| *name) != Some(suite.as_str()) {
            return Err(error("OFFLINE_SUITE_MISMATCH", format!("suite {suite} is not the normative suite of stage {stage}")));
        }
        if stage == 3 && purpose != "CORRECTNESS_FIXTURE" {
            return Err(error("OFFLINE_HELDOUT_FORBIDDEN", "stage 3 is representable only as a synthetic correctness fixture"));
        }
        let epoch = u32_of(&object["epoch"], "epoch")?;
        let ruleset = digest(&object["rulesetSha256"], "rulesetSha256")?.to_owned();
        let runtime = digest(&object["runtimeConfigurationSha256"], "runtimeConfigurationSha256")?.to_owned();
        let scenario_count = u32_of(&object["scenarioCount"], "scenarioCount")?;
        if scenario_count == 0 || scenario_count > if stage == 2 { 24 } else { 60 } {
            return Err(schema("scenarioCount is outside 1..=24 (stage 2) or 1..=60 (stage 3)"));
        }
        let selection = match &object["matchSelection"] {
            Value::Null => None,
            Value::Array(rows) => {
                Some(rows.iter().map(|row| u32_of(row, "matchSelection")).collect::<Result<Vec<_>>>()?)
            }
            _ => return Err(schema("matchSelection must be null or an array")),
        };
        if let Some(rows) = &selection {
            let ascending = rows.windows(2).all(|pair| pair[0] < pair[1]);
            if rows.is_empty() || !ascending || rows.last().is_some_and(|last| *last >= scenario_count * 18)
                || purpose != "CORRECTNESS_FIXTURE" {
                return Err(error("OFFLINE_SELECTION_INVALID",
                    "matchSelection must be a non-empty ascending in-range list and is allowed for fixtures only"));
            }
        }
        let policies = object["policies"].as_array().ok_or_else(|| schema("policies must be an array"))?
            .iter().map(parse_policy).collect::<Result<Vec<_>>>()?;
        let mut lineups = Vec::new();
        for row in object["lineups"].as_array().ok_or_else(|| schema("lineups must be an array"))? {
            let fields = closed(row, &["lineupId", "slots"], "lineup")?;
            let slots = fields["slots"].as_array().filter(|slots| slots.len() == 6)
                .ok_or_else(|| schema("a lineup has exactly six slots"))?;
            let slots = slots.iter().map(|slot| token(slot, "slot policyId").map(str::to_owned))
                .collect::<Result<Vec<_>>>()?;
            lineups.push(Lineup {
                id: token(&fields["lineupId"], "lineupId")?.to_owned(),
                slots: slots.try_into().expect("six slots"),
            });
        }
        let plan_digest = typed_digest("OFFLINE_CAL_PLAN", &document)?;
        let mut arms = Vec::new();
        for row in object["arms"].as_array().ok_or_else(|| schema("arms must be an array"))? {
            let fields = closed(row, &["armId", "lineupId", "treatment"], "arm")?;
            if text(&fields["treatment"], "treatment")? != TREATMENT {
                return Err(error("OFFLINE_TREATMENT_UNSUPPORTED", "only CANONICAL_STREAM_19 is supported"));
            }
            let id = token(&fields["armId"], "armId")?.to_owned();
            let root = hex::encode(arm_root(&plan_digest, &id));
            arms.push(Arm { id, lineup_id: token(&fields["lineupId"], "lineupId")?.to_owned(), root_sha256: root });
        }
        if policies.is_empty() || lineups.is_empty() || arms.is_empty() {
            return Err(schema("a plan needs at least one policy, lineup and arm"));
        }
        for pair in policies.windows(2) {
            if pair[0].id == pair[1].id {
                return Err(error("OFFLINE_POLICY_DUPLICATE", format!("policy {} appears twice", pair[0].id)));
            }
            if pair[0].id > pair[1].id {
                return Err(error("OFFLINE_POLICY_ORDER", "policies must be ordered ascending by policyId"));
            }
        }
        for pair in lineups.windows(2) {
            if pair[0].id >= pair[1].id {
                return Err(error("OFFLINE_LINEUP_ORDER", "lineups must be unique and ordered ascending by lineupId"));
            }
        }
        for lineup in &lineups {
            if let Some(unknown) = lineup.slots.iter().find(|slot| !policies.iter().any(|policy| &policy.id == *slot)) {
                return Err(error("OFFLINE_LINEUP_UNKNOWN_POLICY",
                    format!("lineup {} names unknown policy {unknown}", lineup.id)));
            }
        }
        for pair in arms.windows(2) {
            if pair[0].id == pair[1].id {
                return Err(error("OFFLINE_ARM_DUPLICATE", format!("arm {} appears twice", pair[0].id)));
            }
            if pair[0].id > pair[1].id {
                return Err(error("OFFLINE_ARM_ORDER", "arms must be ordered ascending by armId"));
            }
        }
        if let Some(arm) = arms.iter().find(|arm| !lineups.iter().any(|lineup| lineup.id == arm.lineup_id)) {
            return Err(error("OFFLINE_ARM_UNKNOWN", format!("arm {} names an unknown lineup", arm.id)));
        }
        Ok(Self {
            document, sha256: hex::encode(plan_digest), purpose, stage, suite_id: suite, epoch, ruleset_sha256: ruleset,
            runtime_sha256: runtime, scenario_count, selection, policies, lineups, arms,
        })
    }

    pub fn canonical_bytes(&self) -> Vec<u8> {
        crate::canonical::encode(&self.document)
    }

    pub fn digest(&self) -> [u8; 32] {
        digest_bytes(&self.sha256)
    }

    pub fn policy(&self, id: &str) -> Option<&Policy> {
        self.policies.iter().find(|policy| policy.id == id)
    }

    pub fn arm(&self, id: &str) -> Option<&Arm> {
        self.arms.iter().find(|arm| arm.id == id)
    }

    pub fn lineup(&self, id: &str) -> Option<&Lineup> {
        self.lineups.iter().find(|lineup| lineup.id == id)
    }

    /// Logical Matches the plan declares per arm.
    pub fn matches_per_arm(&self) -> usize {
        self.selection.as_ref().map_or(self.scenario_count as usize * 18, Vec::len)
    }

    pub fn coverage(&self) -> Coverage {
        let full = self.purpose == "FORMAL_DEVELOPMENT" && self.selection.is_none() && self.stage == 2
            && self.scenario_count == 24;
        if full { Coverage::FullMatrix } else { Coverage::PartialFixture }
    }
}
