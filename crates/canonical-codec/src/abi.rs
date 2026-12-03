use alloy_primitives::{B256, keccak256};
use alloy_sol_types::{SolValue, sol};
use serde_json::Value;

use crate::{Result, error, schema};

pub fn keccak_domain(domain: &str) -> B256 {
    keccak256(format!("AGENTCAPITAL_{domain}_V1"))
}

sol! {
    struct RosterEntry {
        uint32 participantId;
        uint8 slot;
        uint64 submissionSeq;
        bytes32 artifactSha256;
        bytes32 sourceManifestSha256;
    }

    struct ApprovedRosterPreimage {
        bytes32 domain;
        uint64 seasonId;
        RosterEntry[] entries;
    }

    struct FinalRosterEntry {
        uint8 kind;
        uint32 participantId;
        uint8 slot;
        bytes32 artifactSha256;
    }

    struct FinalRosterPreimage {
        bytes32 domain;
        uint64 seasonId;
        FinalRosterEntry[] entrants;
    }
}

pub fn encode_final_roster(roster: &Value, baseline_set: &Value) -> Result<Vec<u8>> {
    schema::validate("final-roster", roster)?;
    schema::validate("baseline-set", baseline_set)?;
    let mut previous_participant = 0;
    let mut previous_baseline = None;
    let mut entrants = Vec::new();
    for row in roster["entrants"].as_array().expect("validated entrants") {
        let participant_id = row["participantId"].as_str().unwrap().parse().unwrap();
        let artifact = row["artifactSha256"].as_str().unwrap();
        let baseline = row["kind"] == "1";
        if baseline {
            let id = row["baselineId"].as_str().unwrap();
            schema::check_baseline_identity(baseline_set, id, artifact)?;
            let rank = schema::baseline_rank(id);
            if previous_baseline.is_some_and(|previous| previous >= rank) {
                return Err(error("FINAL_ROSTER_ORDER", "Baselines must follow the declared fill order"));
            }
            previous_baseline = Some(rank);
        } else {
            if previous_baseline.is_some() || participant_id <= previous_participant {
                return Err(error("FINAL_ROSTER_ORDER", "Finalists must appear first in ascending participant order"));
            }
            previous_participant = participant_id;
        }
        entrants.push(FinalRosterEntry {
            kind: u8::from(baseline),
            participantId: participant_id,
            slot: row["slot"].as_str().unwrap().parse().unwrap(),
            artifactSha256: artifact.parse().expect("validated digest"),
        });
    }
    Ok(FinalRosterPreimage {
        domain: keccak_domain("FINAL_ROSTER"),
        seasonId: roster["seasonId"].as_str().unwrap().parse().unwrap(),
        entrants,
    }.abi_encode_params())
}

/// Encode the registry Season ID and rows in ascending numeric participant/Slot order.
pub fn encode_roster(season_id: u64, mut entries: Vec<RosterEntry>) -> Result<Vec<u8>> {
    if entries.iter().any(|row| row.participantId == 0 || row.slot > 2 || row.submissionSeq == 0) {
        return Err(error("SCHEMA", "invalid Approved Roster participant, Slot or Submission sequence"));
    }
    entries.sort_unstable_by_key(|row| (row.participantId, row.slot));
    if entries.windows(2).any(|rows| {
        (rows[0].participantId, rows[0].slot) == (rows[1].participantId, rows[1].slot)
    }) {
        return Err(error("ROSTER_DUPLICATE_SLOT", "duplicate Approved Roster participant and Slot"));
    }
    Ok(ApprovedRosterPreimage {
        domain: keccak_domain("ROSTER"),
        seasonId: season_id,
        entries,
    }.abi_encode_params())
}
