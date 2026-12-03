//! Evidence layout, namespace classification, attempt ledger and inventory documents.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::digest::{match_evidence_id, typed_digest};
use super::plan::REVISION;
use super::syntax::{dec, digest_bytes};
use crate::{Result, error, sha256_raw};

pub const ARM_DIR_PREFIX: &str = "offline-calibration/arms/";
pub const PLAN_PATH: &str = "offline-calibration/plan.json";
pub const RULESET_PATH: &str = "offline-calibration/ruleset.json";
pub const INVENTORY_PATH: &str = "offline-calibration/evidence-inventory.json";

/// The closed infrastructure void reasons of the production match-trace schema.
pub const VOID_REASONS: [&str; 5] =
    ["HOST_CRASH", "SHARED_WORKER_FAILURE", "CORRUPTED_ENGINE_STATE", "HOST_RESOURCE_EXHAUSTION", "EVIDENCE_STORAGE_FAILURE"];

pub const MATCH_FILES: [&str; 5] =
    ["offline-match-manifest.json", "trace.jsonl", "agent-inputs.json", "observation-sidecar.json", "byte-counter-sidecar.json"];

/// `offline-calibration/arms/<armRoot>/matches/<stage>-<matchIndex>/attempt-<n>`
pub fn match_dir(arm_root_hex: &str, stage: u8, match_index: u32, attempt: u8) -> String {
    format!("{ARM_DIR_PREFIX}{arm_root_hex}/matches/{stage}-{match_index}/attempt-{attempt}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathKind {
    Plan,
    Ruleset,
    Inventory,
    ArmLedger { arm_root: String },
    MatchFile { arm_root: String, stage: u8, match_index: u32, attempt: u8, name: String },
}

/// Classify a bundle path of the offline namespace; anything else is `OFFLINE_NAMESPACE_PATH`.
pub fn classify_path(path: &str) -> Result<PathKind> {
    let bad = || error("OFFLINE_NAMESPACE_PATH", format!("{path:?} is not an offline calibration evidence path"));
    match path {
        PLAN_PATH => return Ok(PathKind::Plan),
        RULESET_PATH => return Ok(PathKind::Ruleset),
        INVENTORY_PATH => return Ok(PathKind::Inventory),
        _ => {}
    }
    let rest = path.strip_prefix(ARM_DIR_PREFIX).ok_or_else(bad)?;
    let (root, rest) = rest.split_once('/').ok_or_else(bad)?;
    if root.len() != 64 || !root.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) {
        return Err(bad());
    }
    let arm_root = root.to_owned();
    if rest == "attempt-ledger.json" {
        return Ok(PathKind::ArmLedger { arm_root });
    }
    let parts: Vec<&str> = rest.split('/').collect();
    let [matches, folder, attempt, name] = parts.as_slice() else { return Err(bad()) };
    let (stage, index) = folder.split_once('-').ok_or_else(bad)?;
    let canonical = |text: &str| {
        !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) && (text == "0" || !text.starts_with('0'))
    };
    let attempt = attempt.strip_prefix("attempt-").ok_or_else(bad)?;
    if *matches != "matches" || !MATCH_FILES.contains(name) || !canonical(index) || !matches!(stage, "2" | "3")
        || !matches!(attempt, "1" | "2" | "3") {
        return Err(bad());
    }
    Ok(PathKind::MatchFile {
        arm_root, stage: stage.parse().map_err(|_| bad())?, match_index: index.parse().map_err(|_| bad())?,
        attempt: attempt.parse().map_err(|_| bad())?, name: (*name).to_owned(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    Completed,
    Voided,
}

#[derive(Clone, Debug)]
pub struct AttemptRecord {
    pub attempt: u8,
    pub disposition: Disposition,
    pub void_reason: Option<String>,
    pub manifest_raw_sha256: String,
    pub trace_raw_sha256: String,
    /// Raw digests of `agent-inputs.json`, `observation-sidecar.json`, `byte-counter-sidecar.json`; `None` when voided.
    pub sidecars: Option<[String; 3]>,
    /// Replay-derived terminal rows (see `terminal_rows`); `None` when voided.
    pub terminal_rows: Option<Value>,
}

/// The six terminal Seat rows a ledger commits to: `(profitMgc, attemptsUsed)` per Seat, as decimal strings, exactly as
/// the independent replay derives them. The producer must give the same rows or the verifier reports a ledger mismatch.
pub fn terminal_rows<S: AsRef<str>>(rows: &[(S, S)]) -> Value {
    Value::Array(rows.iter().enumerate().map(|(seat, (profit, attempts))| json!({
        "seatId": dec(seat), "profitMgc": profit.as_ref(), "attemptsUsed": attempts.as_ref(),
    })).collect())
}

/// The attempt ledger of one arm. `rows` maps `matchIndex` to its attempts in attempt order.
pub fn build_ledger(plan_sha256: &str, arm_id: &str, arm_root_hex: &str, stage: u8,
    rows: &BTreeMap<u32, Vec<AttemptRecord>>) -> Result<(Value, [u8; 32])> {
    let root = digest_bytes(arm_root_hex);
    let rows: Vec<Value> = rows.iter().map(|(index, attempts)| {
        let accepted = attempts.iter().find(|record| record.disposition == Disposition::Completed);
        json!({
            "matchIndex": dec(index),
            "matchEvidenceId": hex::encode(match_evidence_id(&root, stage, *index)),
            "attempts": attempts.iter().map(|record| json!({
                "attempt": dec(record.attempt),
                "disposition": match record.disposition { Disposition::Completed => "COMPLETED", Disposition::Voided => "VOIDED" },
                "voidReason": record.void_reason,
                "manifestRawSha256": record.manifest_raw_sha256,
                "traceRawSha256": record.trace_raw_sha256,
                "agentInputsRawSha256": record.sidecars.as_ref().map(|rows| &rows[0]),
                "observationSidecarRawSha256": record.sidecars.as_ref().map(|rows| &rows[1]),
                "byteCounterRawSha256": record.sidecars.as_ref().map(|rows| &rows[2]),
                "terminalRows": record.terminal_rows,
            })).collect::<Vec<_>>(),
            "acceptedAttempt": accepted.map(|record| dec(record.attempt)),
        })
    }).collect();
    let ledger = json!({
        "schemaRevision": REVISION, "planSha256": plan_sha256, "armId": arm_id, "armRootSha256": arm_root_hex,
        "rows": rows,
    });
    let digest = typed_digest("OFFLINE_CAL_LEDGER", &ledger)?;
    Ok((ledger, digest))
}

/// The inventory over every file of `files` except the inventory itself, ordered by raw path bytes.
pub fn build_inventory(plan_sha256: &str, files: &BTreeMap<String, Vec<u8>>) -> Result<(Value, [u8; 32])> {
    if files.contains_key(INVENTORY_PATH) {
        return Err(error("OFFLINE_INVENTORY_MISMATCH", "the inventory cannot list itself"));
    }
    let rows: Vec<Value> = files.iter()
        .map(|(path, bytes)| json!({"path": path, "sha256": hex::encode(sha256_raw(bytes))})).collect();
    let inventory = json!({"schemaRevision": REVISION, "planSha256": plan_sha256, "files": rows});
    let digest = typed_digest("OFFLINE_CAL_INVENTORY", &inventory)?;
    Ok((inventory, digest))
}
