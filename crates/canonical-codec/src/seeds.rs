use alloy_primitives::{B256, keccak256};
use alloy_sol_types::{SolValue, sol};
use serde_json::Value;

use crate::{Result, abi::keccak_domain, error, schema};

sol! {
    struct SeasonFields {
        uint256 chainId;
        address registryAddress;
        uint64 seasonId;
        uint8 mode;
        bytes32 rulesetSha256;
        bytes32 calibrationReportSha256;
        bytes32 rosterKeccak256;
        bytes32 schedulePolicySha256;
        bytes32 baselineSetSha256;
        uint64 targetBlock;
    }

    struct MasterSeedPreimage { bytes32 domain; bytes32 seasonCommitment; bytes32 targetBlockHash; }
    struct ScenarioPreimage { bytes32 domain; bytes32 masterSeed; uint8 stage; uint32 scenarioIndex; }
    struct MatchPreimage { bytes32 domain; bytes32 scenarioSeed; uint8 tierId; uint32 matchIndex; }
    struct AgentSeedPreimage { bytes32 domain; bytes32 matchSeed; uint8 seatId; }
    struct BaselineSeedPreimage {
        bytes32 domain;
        bytes32 scenarioSeed;
        uint8 tierId;
        uint8 seatId;
        bytes32 artifactSha256;
    }
    struct RngPreimage {
        bytes32 domain;
        bytes32 scenarioSeed;
        uint8 streamId;
        uint16 turn;
        uint32 drawIndex;
    }
    struct CalDevPreimage { bytes32 domain; uint32 devEpoch; }
    struct CalHeldOutPreimage { bytes32 domain; bytes32 candidate; uint32 heldoutEpoch; }
}

pub fn derive_season_commitment(fields: SeasonFields) -> Result<B256> {
    if fields.mode > 1 {
        return Err(error("SCHEMA", "invalid Season mode"));
    }
    // A static struct contributes its fields inline to the argument sequence.
    Ok(keccak256((keccak_domain("SEASON"), fields).abi_encode_params()))
}

pub fn derive_master_seed(season_commitment: B256, target_block_hash: B256) -> B256 {
    keccak256(MasterSeedPreimage {
        domain: keccak_domain("MASTER_SEED"),
        seasonCommitment: season_commitment,
        targetBlockHash: target_block_hash,
    }.abi_encode_params())
}

pub fn derive_scenario_seed(master_seed: B256, stage: u8, scenario_index: u32) -> B256 {
    keccak256(ScenarioPreimage {
        domain: keccak_domain("SCENARIO"),
        masterSeed: master_seed,
        stage,
        scenarioIndex: scenario_index,
    }.abi_encode_params())
}

pub fn derive_match_seed(scenario_seed: B256, tier_id: u8, match_index: u32) -> B256 {
    keccak256(MatchPreimage {
        domain: keccak_domain("MATCH"),
        scenarioSeed: scenario_seed,
        tierId: tier_id,
        matchIndex: match_index,
    }.abi_encode_params())
}

pub fn derive_agent_seed(match_seed: B256, seat_id: u8) -> B256 {
    keccak256(AgentSeedPreimage {
        domain: keccak_domain("AGENT_SEED"),
        matchSeed: match_seed,
        seatId: seat_id,
    }.abi_encode_params())
}

pub fn derive_baseline_seed(
    scenario_seed: B256, tier_id: u8, seat_id: u8, baseline_id: &str, artifact: B256,
    baseline_set: &Value,
) -> Result<B256> {
    if tier_id > 2 {
        return Err(error("BASELINE_TIER_INVALID", "Baseline Tier must be in 0..=2"));
    }
    if seat_id > 5 {
        return Err(error("BASELINE_SEAT_INVALID", "Baseline Seat must be in 0..=5"));
    }
    schema::validate("baseline-set", baseline_set)?;
    schema::check_baseline_seed_identity(baseline_set, baseline_id, &hex::encode(artifact))?;
    Ok(keccak256(encode_baseline_seed_preimage(scenario_seed, tier_id, seat_id, artifact)))
}

/// Unchecked ABI projection. Callers outside this crate must use `derive_baseline_seed`.
pub(crate) fn encode_baseline_seed_preimage(scenario_seed: B256, tier_id: u8, seat_id: u8, artifact: B256) -> Vec<u8> {
    BaselineSeedPreimage {
        domain: keccak_domain("BASELINE_SEED"),
        scenarioSeed: scenario_seed,
        tierId: tier_id,
        seatId: seat_id,
        artifactSha256: artifact,
    }.abi_encode_params()
}

pub fn derive_rng_draw(scenario_seed: B256, stream_id: u8, turn: u16, draw_index: u32) -> B256 {
    keccak256(RngPreimage {
        domain: keccak_domain("RNG"),
        scenarioSeed: scenario_seed,
        streamId: stream_id,
        turn,
        drawIndex: draw_index,
    }.abi_encode_params())
}

pub fn derive_cal_dev_seed(dev_epoch: u32) -> B256 {
    keccak256(CalDevPreimage { domain: keccak_domain("CAL_DEV"), devEpoch: dev_epoch }.abi_encode_params())
}

pub fn derive_cal_heldout_seed(candidate: B256, heldout_epoch: u32) -> B256 {
    keccak256(CalHeldOutPreimage {
        domain: keccak_domain("CAL_HELDOUT"),
        candidate,
        heldoutEpoch: heldout_epoch,
    }.abi_encode_params())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baseline_seed_vector() -> (Value, Value) {
        let seeds: Value =
            serde_json::from_str(include_str!("../../../fixtures/golden/seeds.json")).unwrap();
        let rosters: Value =
            serde_json::from_str(include_str!("../../../fixtures/golden/final-roster.json")).unwrap();
        (seeds["valid"][0].clone(), rosters["valid"][0]["baselineSet"].clone())
    }

    fn baseline_digest(value: &Value) -> B256 {
        value.as_str().unwrap().parse().unwrap()
    }

    fn baseline_seed_result(
        vector: &Value, tier: u8, seat: u8, id: &str, artifact: B256, set: &Value,
    ) -> Result<B256> {
        derive_baseline_seed(baseline_digest(&vector["scenarioSeed"]), tier, seat, id, artifact, set)
    }

    fn assert_baseline_error(result: Result<B256>, code: &str, reason: &str) {
        let err = result.unwrap_err();
        assert_eq!((err.code, err.reason.as_str()), (code, reason));
    }

    #[test]
    fn baseline_seed_accepts_frozen_identity() {
        let (vector, set) = baseline_seed_vector();
        let artifact = baseline_digest(&vector["baseline"]["artifactSha256"]);
        let seed = baseline_seed_result(&vector, 2, 5, "Producer", artifact, &set).unwrap();
        assert_eq!(seed, baseline_digest(&vector["baselineSeed"]));
    }

    #[test]
    fn baseline_seed_rejects_unknown_id() {
        let (vector, set) = baseline_seed_vector();
        let artifact = baseline_digest(&vector["baseline"]["artifactSha256"]);
        assert_baseline_error(
            baseline_seed_result(&vector, 2, 5, "Unknown", artifact, &set),
            "BASELINE_ID_UNKNOWN", "Baseline Unknown is absent from the frozen set",
        );
    }

    #[test]
    fn baseline_seed_rejects_artifact_for_another_id() {
        let (vector, set) = baseline_seed_vector();
        let artifact = baseline_digest(&set["baselines"][1]["artifactSha256"]);
        assert_baseline_error(
            baseline_seed_result(&vector, 2, 5, "Producer", artifact, &set),
            "BASELINE_IDENTITY_MISMATCH", "Artifact does not belong to Baseline Producer",
        );
    }

    #[test]
    fn baseline_seed_rejects_unknown_artifact() {
        let (vector, set) = baseline_seed_vector();
        assert_baseline_error(
            baseline_seed_result(&vector, 2, 5, "Producer", B256::ZERO, &set),
            "BASELINE_ARTIFACT_UNKNOWN", "Artifact is absent from the frozen set",
        );
    }

    #[test]
    fn baseline_seed_rejects_duplicate_artifact() {
        let (vector, mut set) = baseline_seed_vector();
        let digest = &vector["baseline"]["artifactSha256"];
        set["baselines"][1]["artifactSha256"] = digest.clone();
        assert_baseline_error(
            baseline_seed_result(&vector, 2, 5, "Producer", baseline_digest(digest), &set),
            "DUPLICATE_BASELINE_ARTIFACT", "Baseline Artifacts must be distinct",
        );
    }

    #[test]
    fn baseline_seed_rejects_invalid_seat() {
        let (vector, set) = baseline_seed_vector();
        let artifact = baseline_digest(&vector["baseline"]["artifactSha256"]);
        assert_baseline_error(
            baseline_seed_result(&vector, 2, 6, "Producer", artifact, &set),
            "BASELINE_SEAT_INVALID", "Baseline Seat must be in 0..=5",
        );
    }

    #[test]
    fn baseline_seed_rejects_invalid_tier() {
        let (vector, set) = baseline_seed_vector();
        let artifact = baseline_digest(&vector["baseline"]["artifactSha256"]);
        assert_baseline_error(
            baseline_seed_result(&vector, 3, 5, "Producer", artifact, &set),
            "BASELINE_TIER_INVALID", "Baseline Tier must be in 0..=2",
        );
    }
}
