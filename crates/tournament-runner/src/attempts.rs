//! Match execution seam and the attempt ledger.
//!
//! Match execution stays behind [`MatchExecutor`]; this crate never depends on the Match runner.
//! A void is a genuine infrastructure failure. Agent failure, inactivity and bankruptcy are
//! outcomes of a completed attempt, never voids.
use std::collections::BTreeMap;

use serde_json::Value;

/// Initial attempt plus at most two infrastructure retries (see `docs/RULESET.md` and the verifier replay).
pub const MAX_ATTEMPTS: u32 = 3;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AttemptOutcome {
    /// A valid completion. The row is the scheduler result row (`stage`, `matchIndex`, scores).
    Completed(Value),
    /// Genuine infrastructure failure; the Match is retried from identical inputs in a fresh instance.
    InfraVoid(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttemptRecord {
    pub stage: u8,
    pub match_index: u32,
    pub attempt: u32,
    pub outcome: AttemptOutcome,
}

pub trait MatchExecutor {
    /// Executes one logical Match attempt from its committed schedule row.
    fn execute(&mut self, schedule_row: &Value, attempt: u32) -> Result<AttemptOutcome, StageError>;

    /// Evidence files (trace, manifests, sidecars) retained for one attempt, as `(name, bytes)`.
    /// Void attempts keep their files too. The default retains nothing.
    fn evidence(&self, _stage: u8, _match_index: u32, _attempt: u32) -> Vec<(String, Vec<u8>)> {
        Vec::new()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LedgerFault {
    MissingMatch(u32),
    UnexpectedMatch(u32),
    AttemptOutOfRange { match_index: u32, attempt: u32 },
    DuplicateAttempt { match_index: u32, attempt: u32 },
    NonContiguousAttempts(u32),
    AttemptAfterCompletion(u32),
    NoCompletion(u32),
    ResultIdentityMismatch(u32),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StageError {
    InfraRetryExhausted { stage: u8, match_index: u32 },
    Execution(String),
    Ledger(LedgerFault),
}

#[derive(Clone, Debug)]
pub struct StageRun {
    pub records: Vec<AttemptRecord>,
    /// Selected (first valid) result rows ordered by Match index.
    pub selected: Vec<Value>,
}

fn row_u32(row: &Value, key: &str) -> Option<u32> {
    row[key].as_str()?.parse().ok()
}

fn identity_matches(row: &Value, stage: u8, match_index: u32) -> bool {
    row["stage"].as_str() == Some(stage.to_string().as_str()) && row_u32(row, "matchIndex") == Some(match_index)
}

/// Runs every committed row once to a valid completion or exhaustion.
pub fn run_stage(executor: &mut dyn MatchExecutor, stage: u8, rows: &[Value]) -> Result<StageRun, StageError> {
    let mut records = Vec::new();
    let selected = run_stage_recorded(executor, stage, rows, &mut records)?;
    Ok(StageRun { records, selected })
}

/// As [`run_stage`], but the caller keeps every attempt record even when the stage fails.
pub fn run_stage_recorded(
    executor: &mut dyn MatchExecutor,
    stage: u8,
    rows: &[Value],
    records: &mut Vec<AttemptRecord>,
) -> Result<Vec<Value>, StageError> {
    run_stage_with(stage, rows, records, |row, _, attempt| executor.execute(row, attempt))
}

pub(crate) fn run_stage_with<E: From<StageError>>(
    stage: u8,
    rows: &[Value],
    records: &mut Vec<AttemptRecord>,
    mut execute: impl FnMut(&Value, u32, u32) -> Result<AttemptOutcome, E>,
) -> Result<Vec<Value>, E> {
    let mut selected = Vec::with_capacity(rows.len());
    for (position, row) in rows.iter().enumerate() {
        let match_index = u32::try_from(position).expect("Match count fits uint32");
        let mut completed = None;
        for attempt in 1..=MAX_ATTEMPTS {
            let outcome = execute(row, match_index, attempt)?;
            records.push(AttemptRecord { stage, match_index, attempt, outcome: outcome.clone() });
            if let AttemptOutcome::Completed(result) = outcome {
                if !identity_matches(&result, stage, match_index) {
                    return Err(StageError::Ledger(LedgerFault::ResultIdentityMismatch(match_index)).into());
                }
                completed = Some(result);
                break;
            }
        }
        selected.push(completed.ok_or(StageError::InfraRetryExhausted { stage, match_index })?);
    }
    Ok(selected)
}

/// Independent audit of a retained ledger against the committed Match count.
/// Returns the selected result rows ordered by Match index.
pub fn audit_ledger(stage: u8, match_count: usize, records: &[AttemptRecord]) -> Result<Vec<Value>, LedgerFault> {
    let mut by_match: BTreeMap<u32, Vec<&AttemptRecord>> = BTreeMap::new();
    for record in records {
        if record.stage != stage || record.match_index as usize >= match_count {
            return Err(LedgerFault::UnexpectedMatch(record.match_index));
        }
        by_match.entry(record.match_index).or_default().push(record);
    }
    let mut selected = Vec::with_capacity(match_count);
    for index in 0..match_count as u32 {
        let mut attempts = by_match.remove(&index).ok_or(LedgerFault::MissingMatch(index))?;
        attempts.sort_unstable_by_key(|record| record.attempt);
        for (position, record) in attempts.iter().enumerate() {
            if record.attempt == 0 || record.attempt > MAX_ATTEMPTS {
                return Err(LedgerFault::AttemptOutOfRange { match_index: index, attempt: record.attempt });
            }
            if position > 0 && attempts[position - 1].attempt == record.attempt {
                return Err(LedgerFault::DuplicateAttempt { match_index: index, attempt: record.attempt });
            }
        }
        if attempts.iter().zip(1..).any(|(record, want)| record.attempt != want) {
            return Err(LedgerFault::NonContiguousAttempts(index));
        }
        let first = attempts.iter().position(|r| matches!(r.outcome, AttemptOutcome::Completed(_)));
        let Some(first) = first else { return Err(LedgerFault::NoCompletion(index)) };
        if first + 1 != attempts.len() {
            return Err(LedgerFault::AttemptAfterCompletion(index));
        }
        let AttemptOutcome::Completed(row) = &attempts[first].outcome else { unreachable!() };
        if !identity_matches(row, stage, index) {
            return Err(LedgerFault::ResultIdentityMismatch(index));
        }
        selected.push(row.clone());
    }
    Ok(selected)
}

/// Retained-ledger wire form (a JSON array of attempt records).
pub fn ledger_to_json(records: &[AttemptRecord]) -> Value {
    use serde_json::json;
    Value::Array(
        records
            .iter()
            .map(|r| match &r.outcome {
                AttemptOutcome::Completed(row) => json!({"stage": r.stage, "matchIndex": r.match_index,
                    "attempt": r.attempt, "outcome": "completed", "result": row}),
                AttemptOutcome::InfraVoid(reason) => json!({"stage": r.stage, "matchIndex": r.match_index,
                    "attempt": r.attempt, "outcome": "infrastructure-void", "reason": reason}),
            })
            .collect(),
    )
}

pub fn ledger_from_json(value: &Value) -> Option<Vec<AttemptRecord>> {
    value
        .as_array()?
        .iter()
        .map(|entry| {
            let outcome = match entry["outcome"].as_str()? {
                "completed" => AttemptOutcome::Completed(entry["result"].clone()),
                "infrastructure-void" => AttemptOutcome::InfraVoid(entry["reason"].as_str()?.to_string()),
                _ => return None,
            };
            Some(AttemptRecord {
                stage: u8::try_from(entry["stage"].as_u64()?).ok()?,
                match_index: u32::try_from(entry["matchIndex"].as_u64()?).ok()?,
                attempt: u32::try_from(entry["attempt"].as_u64()?).ok()?,
                outcome,
            })
        })
        .collect()
}
