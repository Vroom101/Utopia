use std::collections::BTreeMap;

use serde_json::{Value, json};
use tournament_runner::attempts::{
    AttemptOutcome, AttemptRecord, LedgerFault, MatchExecutor, StageError, audit_ledger, run_stage,
};

fn rows(count: u32) -> Vec<Value> {
    (0..count).map(|i| json!({"stage": "0", "matchIndex": i.to_string()})).collect()
}

fn result(stage: u8, index: u32, profit: i64) -> Value {
    json!({"stage": stage.to_string(), "matchIndex": index.to_string(), "seatId": "0",
        "profitMgc": profit.to_string(), "attempts": "3"})
}

/// Test double: a script of outcomes per Match index; missing script means one clean completion.
struct Scripted {
    script: BTreeMap<u32, Vec<AttemptOutcome>>,
    calls: Vec<(u32, u32)>,
}

impl Scripted {
    fn new(script: Vec<(u32, Vec<AttemptOutcome>)>) -> Self {
        Self { script: script.into_iter().collect(), calls: Vec::new() }
    }
}

impl MatchExecutor for Scripted {
    fn execute(&mut self, row: &Value, attempt: u32) -> Result<AttemptOutcome, StageError> {
        let index: u32 = row["matchIndex"].as_str().unwrap().parse().unwrap();
        self.calls.push((index, attempt));
        Ok(self.script
            .get(&index)
            .and_then(|outcomes| outcomes.get(attempt as usize - 1).cloned())
            .unwrap_or_else(|| AttemptOutcome::Completed(result(0, index, 100 + i64::from(index)))))
    }
}

fn void() -> AttemptOutcome {
    AttemptOutcome::InfraVoid("host crash".into())
}

#[test]
fn first_valid_attempt_is_selected_after_two_genuine_infrastructure_voids() {
    let mut exec = Scripted::new(vec![(1, vec![void(), void(), AttemptOutcome::Completed(result(0, 1, 7))])]);
    let run = run_stage(&mut exec, 0, &rows(3)).unwrap();
    assert_eq!(run.selected.len(), 3);
    assert_eq!(run.selected[1], result(0, 1, 7));
    let attempts: Vec<_> = run.records.iter().filter(|r| r.match_index == 1).map(|r| r.attempt).collect();
    assert_eq!(attempts, vec![1, 2, 3]);
    assert_eq!(run.records.len(), 5);
}

#[test]
fn a_third_void_exhausts_retries_and_fails_the_stage() {
    let mut exec = Scripted::new(vec![(2, vec![void(), void(), void(), AttemptOutcome::Completed(result(0, 2, 1))])]);
    let error = run_stage(&mut exec, 0, &rows(3)).unwrap_err();
    assert_eq!(error, StageError::InfraRetryExhausted { stage: 0, match_index: 2 });
    assert!(!exec.calls.contains(&(2, 4)), "no fourth attempt may be launched");
}

#[test]
fn agent_failure_is_a_completed_outcome_and_is_never_retried() {
    // A bankrupt or inactive Agent still returns a completed result row.
    let mut exec = Scripted::new(vec![(0, vec![AttemptOutcome::Completed(result(0, 0, -5000))])]);
    let run = run_stage(&mut exec, 0, &rows(1)).unwrap();
    assert_eq!(exec.calls, vec![(0, 1)]);
    assert_eq!(run.selected[0], result(0, 0, -5000));
}

#[test]
fn no_attempt_is_launched_after_a_valid_completion() {
    let mut exec = Scripted::new(vec![]);
    run_stage(&mut exec, 0, &rows(4)).unwrap();
    assert_eq!(exec.calls, vec![(0, 1), (1, 1), (2, 1), (3, 1)]);
}

#[test]
fn executor_result_for_a_different_match_is_rejected() {
    let mut exec = Scripted::new(vec![(1, vec![AttemptOutcome::Completed(result(0, 0, 1))])]);
    let error = run_stage(&mut exec, 0, &rows(2)).unwrap_err();
    assert_eq!(error, StageError::Ledger(LedgerFault::ResultIdentityMismatch(1)));
}

fn record(index: u32, attempt: u32, outcome: AttemptOutcome) -> AttemptRecord {
    AttemptRecord { stage: 0, match_index: index, attempt, outcome }
}

fn done(index: u32) -> AttemptOutcome {
    AttemptOutcome::Completed(result(0, index, 1))
}

#[test]
fn audit_accepts_a_complete_retained_ledger_and_returns_the_selected_rows() {
    let records = vec![record(0, 1, done(0)), record(1, 1, void()), record(1, 2, done(1))];
    let selected = audit_ledger(0, 2, &records).unwrap();
    assert_eq!(selected, vec![result(0, 0, 1), result(0, 1, 1)]);
}

#[test]
fn audit_rejects_every_ledger_defect() {
    let ok = || vec![record(0, 1, done(0)), record(1, 1, done(1))];
    let mut missing = ok();
    missing.pop();
    assert_eq!(audit_ledger(0, 2, &missing).unwrap_err(), LedgerFault::MissingMatch(1));

    let mut extra = ok();
    extra.push(record(2, 1, done(2)));
    assert_eq!(audit_ledger(0, 2, &extra).unwrap_err(), LedgerFault::UnexpectedMatch(2));

    let mut after = ok();
    after.push(record(0, 2, done(0)));
    assert_eq!(audit_ledger(0, 2, &after).unwrap_err(), LedgerFault::AttemptAfterCompletion(0));

    let gap = vec![record(0, 1, void()), record(0, 3, done(0)), record(1, 1, done(1))];
    assert_eq!(audit_ledger(0, 2, &gap).unwrap_err(), LedgerFault::NonContiguousAttempts(0));

    let duplicate = vec![record(0, 1, void()), record(0, 1, done(0)), record(1, 1, done(1))];
    assert_eq!(audit_ledger(0, 2, &duplicate).unwrap_err(), LedgerFault::DuplicateAttempt { match_index: 0, attempt: 1 });

    let fourth = vec![record(0, 1, void()), record(0, 2, void()), record(0, 3, void()), record(0, 4, done(0)),
        record(1, 1, done(1))];
    assert_eq!(audit_ledger(0, 2, &fourth).unwrap_err(), LedgerFault::AttemptOutOfRange { match_index: 0, attempt: 4 });

    let exhausted = vec![record(0, 1, void()), record(0, 2, void()), record(0, 3, void()), record(1, 1, done(1))];
    assert_eq!(audit_ledger(0, 2, &exhausted).unwrap_err(), LedgerFault::NoCompletion(0));

    let wrong = vec![record(0, 1, done(1)), record(1, 1, done(1))];
    assert_eq!(audit_ledger(0, 2, &wrong).unwrap_err(), LedgerFault::ResultIdentityMismatch(0));
}

#[test]
fn reordered_void_after_completion_is_rejected_by_attempt_number() {
    let records = vec![record(0, 2, void()), record(0, 1, done(0))];
    assert_eq!(audit_ledger(0, 1, &records).unwrap_err(), LedgerFault::AttemptAfterCompletion(0));
}
