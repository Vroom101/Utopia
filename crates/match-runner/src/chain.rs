//! The offline boundary for supplied chain facts through Qualification.

use std::collections::{BTreeMap, BTreeSet};

use canonical_codec::{self as codec, B256, RosterEntry, SeasonFields};
use serde_json::{Value, json};

use crate::util::{Result, RunnerError};

pub(crate) const QUALIFICATION_URI: &str = "https://evidence.invalid/qualification";
const QUALIFICATION_DIGESTS: [(&str, &str); 4] = [
    ("qualificationResultSha256", "resultSha256"),
    ("finalRosterKeccak256", "finalRosterKeccak256"),
    ("finalMatrixSha256", "finalMatrixSha256"),
    ("evidenceManifestSha256", "evidenceManifestSha256"),
];

pub(crate) struct ChainEvidence {
    document: Value,
    pub(crate) master_seed: B256,
}

impl ChainEvidence {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self> {
        let document = codec::validate_json("chain-evidence", bytes)?;
        let season = &document["season"];
        check(season["mode"] == "1" && season["config"]["minParticipants"] == "1", "CHAIN_MODE",
            "the local runner requires an Exhibition Season with minimum one Participant")?;
        verify_lifecycle(&document)?;
        let master_seed = verify_seed(season, &document["roster"])?;
        Ok(Self { document, master_seed })
    }

    pub(crate) fn document(&self) -> &Value {
        &self.document
    }

    /// Compare every committed input to the Runner's independently built documents and Artifact.
    pub(crate) fn bind(&self, roster: &Value, commitments: [(&str, &str); 4]) -> Result<&Value> {
        let season = &self.document["season"];
        for (key, digest) in commitments {
            check(season[key] == digest, "CHAIN_CONFIG_MISMATCH",
                format!("{key} differs from the local Season inputs"))?;
        }
        check(self.document["roster"] == roster["entries"], "CHAIN_ARTIFACT_MISMATCH",
            "the approved roster differs from the local Submission (Participant, Slot, sequence, Artifact or source manifest)")?;
        Ok(season)
    }

    /// A committed file is evidence only when its four digests match the produced bundle.
    pub(crate) fn verify_qualification(&self, computed: &Value) -> Result<()> {
        let published = &self.document["qualificationCommitment"];
        if !published.is_null() {
            for (key, _) in QUALIFICATION_DIGESTS {
                check(published[key] == computed[key], "CHAIN_QUALIFICATION_MISMATCH",
                    format!("{key} differs from the published Qualification commitment"))?;
            }
        }
        Ok(())
    }
}

pub(crate) fn publisher_inputs(computed: &Value, uri: &str) -> Value {
    let mut inputs = json!({"uri": uri});
    for (on_chain, input) in QUALIFICATION_DIGESTS {
        inputs[input] = json!(format!("0x{}", text(&computed[on_chain])));
    }
    inputs
}

fn verify_seed(season: &Value, roster: &Value) -> Result<B256> {
    let season_id = codec::parse_unsigned(text(&season["seasonId"]))?;
    let entries = roster.as_array().expect("validated roster").iter().map(|entry| Ok(RosterEntry {
        participantId: codec::parse_unsigned(text(&entry["participantId"]))?,
        slot: codec::parse_unsigned(text(&entry["slot"]))?,
        submissionSeq: codec::parse_unsigned(text(&entry["submissionSeq"]))?,
        artifactSha256: parsed(&entry["artifactSha256"])?,
        sourceManifestSha256: parsed(&entry["sourceManifestSha256"])?,
    })).collect::<Result<Vec<_>>>()?;
    let roster_hash = codec::keccak256(codec::encode_roster(season_id, entries)?);
    check(hex::encode(roster_hash) == season["rosterKeccak256"], "CHAIN_ROSTER_MISMATCH",
        "the approved roster does not reproduce rosterKeccak256")?;
    let commitment = codec::derive_season_commitment(SeasonFields {
        chainId: parsed(&season["chainId"])?,
        registryAddress: parsed(&season["registryAddress"])?,
        seasonId: season_id,
        mode: codec::parse_unsigned(text(&season["mode"]))?,
        rulesetSha256: parsed(&season["rulesetSha256"])?,
        calibrationReportSha256: parsed(&season["calibrationReportSha256"])?,
        rosterKeccak256: roster_hash,
        schedulePolicySha256: parsed(&season["schedulePolicySha256"])?,
        baselineSetSha256: parsed(&season["baselineSetSha256"])?,
        targetBlock: codec::parse_unsigned(text(&season["targetBlock"]))?,
    })?;
    check(hex::encode(commitment) == season["seasonCommitmentKeccak256"], "CHAIN_SEASON_MISMATCH",
        "the chain facts do not reproduce seasonCommitmentKeccak256")?;
    let master_seed = codec::derive_master_seed(commitment, parsed(&season["targetBlockHash"])?);
    check(hex::encode(master_seed) == season["masterSeed"], "CHAIN_SEED_MISMATCH",
        "the Season commitment and target block hash do not reproduce masterSeed")?;
    Ok(master_seed)
}

fn verify_lifecycle(chain: &Value) -> Result<()> {
    let state = text(&chain["lifecycleState"]);
    let published = &chain["qualificationCommitment"];
    check(matches!(state, "QUALIFICATION" | "QUALIFICATION_COMMITTED")
        && (state == "QUALIFICATION_COMMITTED") == published.is_object()
        && ["finalStartedBlock", "finalStartedAt", "resultsCommitment", "finalizedBlock", "finalizedAt", "cancellation"]
            .iter().all(|key| chain[key].is_null())
        && chain["invalidityEvents"].as_array().is_some_and(Vec::is_empty), "CHAIN_LIFECYCLE",
        "the local runner consumes a Season in Qualification or with a published Qualification")?;

    let season = &chain["season"];
    let config = &season["config"];
    let close = &chain["submissionClose"];
    let deadline = clock(&config["submissionDeadline"])?;
    let close_time = clock(&close["blockTimestamp"])?;
    let close_height = clock(&close["blockHeight"])?;
    let frozen = clock(&chain["frozenBlock"])?;
    check(close_time >= deadline, "SUBMISSION_CLOSE_EARLY", "SubmissionsClosed precedes the submission deadline")?;
    check(close_height <= frozen && close["seasonId"] == season["seasonId"]
        && close["submissionDeadline"] == config["submissionDeadline"]
        && close["transactionHash"] == close["receiptReference"]["transactionHash"],
        "SUBMISSION_CLOSE_LIFECYCLE_MISMATCH", "the close receipt disagrees with the Season or freeze")?;
    clock(&close["receiptReference"]["logIndex"])?;

    let target = clock(&season["targetBlock"])?;
    let seeded = clock(&chain["seedFinalizedBlock"])?;
    let depth = clock(&config["confirmDepth"])?;
    let started = clock(&chain["qualificationStartedBlock"])?;
    let start_time = clock(&chain["qualificationStartedAt"])?;
    check(target == frozen + clock(&config["targetDistanceBlocks"])?, "WRONG_TARGET_BLOCK", "target block differs from freeze plus distance")?;
    check(seeded > target && seeded - target <= 256, "SEED_FINALIZATION_WINDOW", "seed finalized outside the target block window")?;
    check(started >= seeded + depth, "SEED_CONFIRMATION_DEPTH", "Qualification started before the seed confirmation depth")?;
    check(start_time >= close_time, "SUBMISSION_CLOSE_LIFECYCLE_MISMATCH", "Qualification started before submissions closed")?;
    if !published.is_null() {
        let expiry = start_time + clock(&config["qualificationDuration"])?;
        check(clock(&published["blockNumber"])? >= started && (start_time..=expiry).contains(&clock(&published["committedAt"])?),
            "QUALIFICATION_COMMITMENT_WINDOW", "Qualification commitment is outside its block or time window")?;
    }
    verify_receipts(chain, close_height, clock(&config["registrationDeadline"])?, deadline)
}

fn verify_receipts(chain: &Value, close: u128, registration_cutoff: u128, submission_cutoff: u128) -> Result<()> {
    let mut registered = BTreeMap::new();
    for row in chain["registrations"].as_array().expect("validated registration receipts") {
        let time = clock(&row["timestamp"])?;
        let height = clock(&row["blockNumber"])?;
        check(time < registration_cutoff, "REGISTRATION_DEADLINE", "registration receipt is at or after its deadline")?;
        check(height <= close && registered.insert(text(&row["participantId"]), (height, time)).is_none(),
            "CHAIN_RECEIPTS_MISMATCH", "registration is duplicated or included after the close block")?;
    }
    let mut submitted = BTreeSet::new();
    for row in chain["submissions"].as_array().expect("validated submission receipts") {
        let time = clock(&row["timestamp"])?;
        let height = clock(&row["blockNumber"])?;
        let participant = text(&row["participantId"]);
        check(time < submission_cutoff, "SUBMISSION_DEADLINE", "submission receipt is at or after its deadline")?;
        check(height <= close && registered.get(participant).is_some_and(|&(block, timestamp)| block <= height && timestamp <= time)
            && submitted.insert((participant, text(&row["slot"]))), "CHAIN_RECEIPTS_MISMATCH",
            "submission is duplicated, included after the close block, or lacks a preceding registration")?;
    }
    for row in chain["roster"].as_array().expect("validated roster") {
        check(submitted.contains(&(text(&row["participantId"]), text(&row["slot"]))),
            "CHAIN_RECEIPTS_MISMATCH", "approved roster row lacks a submission receipt")?;
    }
    Ok(())
}

fn text(value: &Value) -> &str {
    value.as_str().expect("validated chain string")
}

fn parsed<T: std::str::FromStr>(value: &Value) -> Result<T> {
    text(value).parse().map_err(|_| RunnerError::new("SCHEMA", format!("invalid chain value {value}")))
}

fn clock(value: &Value) -> Result<u128> {
    let number = value.as_str().ok_or_else(|| RunnerError::new("CHAIN_LIFECYCLE", "missing block or timestamp"))?;
    Ok(u128::from(codec::parse_unsigned::<u64>(number)?))
}

fn check(condition: bool, code: &'static str, reason: impl Into<String>) -> Result<()> {
    if condition { Ok(()) } else { Err(RunnerError::new(code, reason)) }
}
