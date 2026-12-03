#![allow(dead_code)]
//! Shared fixtures for the coordinator tests: a deterministic Match executor test double.
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

use serde_json::{Value, json};
use tournament_runner::{
    attempts::{AttemptOutcome, MatchExecutor, StageError},
    coordinator::{Coordinator, Finish, IntakeCall, Journal, SeasonPlan, Step, Wait},
    evidence::EvidenceStore,
    model_chain::ModelChain,
};

static COUNTER: AtomicU32 = AtomicU32::new(0);

pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("w4-{}-{}-{name}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn digest(n: u64) -> String {
    format!("{n:064x}")
}

pub fn preferred() -> Value {
    serde_json::from_str(include_str!("../../../../fixtures/scheduler/preferred.json")).unwrap()
}

pub fn plan(season_id: u64) -> SeasonPlan {
    let fixture = preferred();
    let mut intake = Vec::new();
    // Submission order differs from Participant order; one rejected and one pending Submission.
    for (id, wallet) in [(3, "w3"), (1, "w1"), (2, "w2")] {
        intake.push(IntakeCall::Register { participant_id: id, wallet: wallet.into() });
    }
    for (n, wallet) in [(11, "w3"), (12, "w1"), (13, "w2"), (14, "w2"), (15, "w1")] {
        intake.push(IntakeCall::Submit { wallet: wallet.into(), artifact: digest(n), source: digest(n + 100) });
    }
    for (id, slot, approved) in [(3, 0, true), (1, 0, true), (2, 0, true), (2, 1, false)] {
        intake.push(IntakeCall::Review { participant_id: id, slot, approved, evidence: digest(900 + u64::from(id)) });
    }
    SeasonPlan {
        season_id,
        policy: fixture["input"]["policy"].clone(),
        baselines: fixture["input"]["baselines"].clone(),
        intake,
        retail: None,
    }
}

pub type Profit = fn(participant_id: u32) -> i64;

pub fn ascending(participant_id: u32) -> i64 {
    i64::from(participant_id) * 100
}

/// Deterministic executor test double; it never plays a Match.
pub struct Sim {
    pub profit: Profit,
    pub calls: Vec<(u8, u32, u32)>,
    pub void_script: BTreeMap<(u8, u32), u32>,
    pub rows: BTreeMap<(u8, u32), Value>,
    pub stall: Option<(ModelChain, u64)>,
}

impl Sim {
    pub fn new(profit: Profit) -> Self {
        Self { profit, calls: Vec::new(), void_script: BTreeMap::new(), rows: BTreeMap::new(), stall: None }
    }

    pub fn calls_in(&self, stage: u8) -> usize {
        self.calls.iter().filter(|(s, _, _)| *s == stage).count()
    }
}

impl MatchExecutor for Sim {
    fn execute(&mut self, row: &Value, attempt: u32) -> Result<AttemptOutcome, StageError> {
        let stage: u8 = row["stage"].as_str().unwrap().parse().unwrap();
        let index: u32 = row["matchIndex"].as_str().unwrap().parse().unwrap();
        self.calls.push((stage, index, attempt));
        self.rows.insert((stage, index), row.clone());
        if let Some((chain, seconds)) = self.stall.take() {
            chain.advance_time(seconds);
        }
        if attempt <= self.void_script.get(&(stage, index)).copied().unwrap_or(0) {
            return Ok(AttemptOutcome::InfraVoid("simulated host failure".into()));
        }
        let profit_of = |seat: &Value| -> i64 {
            if seat["kind"] == "0" { (self.profit)(seat["participantId"].as_str().unwrap().parse().unwrap()) } else { 50 }
        };
        let seats = row["seats"].as_array().unwrap();
        let result = if stage == 0 {
            let (seat_id, seat) = seats.iter().enumerate().find(|(_, s)| s["kind"] == "0").unwrap();
            json!({"stage": "0", "matchIndex": index.to_string(), "seatId": seat_id.to_string(),
                "profitMgc": profit_of(seat).to_string(), "attempts": "1"})
        } else {
            let per_seat: Vec<_> = seats.iter().enumerate()
                .map(|(i, s)| json!({"seatId": i.to_string(), "profitMgc": profit_of(s).to_string(), "attempts": "1"}))
                .collect();
            json!({"stage": "1", "matchIndex": index.to_string(), "seats": per_seat})
        };
        Ok(AttemptOutcome::Completed(result))
    }

    fn evidence(&self, stage: u8, match_index: u32, attempt: u32) -> Vec<(String, Vec<u8>)> {
        let row = self.rows.get(&(stage, match_index)).cloned().unwrap_or(Value::Null);
        vec![
            ("match-manifest.json".into(), row.to_string().into_bytes()),
            ("trace.jsonl".into(), format!("synthetic trace {stage}/{match_index}/{attempt}\n").into_bytes()),
        ]
    }
}

pub struct Harness {
    pub chain: ModelChain,
    pub coordinator: Coordinator<ModelChain, Sim>,
    pub dir: PathBuf,
}

pub fn harness(name: &str, profit: Profit) -> Harness {
    let dir = scratch(name);
    let chain = ModelChain::new(7, 1_000 + 500);
    let coordinator = restart(&chain, &dir, Sim::new(profit));
    Harness { chain, coordinator, dir }
}

/// A fresh Coordinator over the same chain, journal and evidence store (a process restart).
pub fn restart(chain: &ModelChain, dir: &std::path::Path, executor: Sim) -> Coordinator<ModelChain, Sim> {
    let store = EvidenceStore::open(dir.join("evidence")).unwrap();
    let journal = Journal::open(dir.join("journal.json"), 7).unwrap();
    Coordinator::new(chain.clone(), executor, store, journal, plan(7))
}

/// Advances the coordinator, mining blocks or time whenever it waits, until a stop condition.
pub fn drive(coordinator: &mut Coordinator<ModelChain, Sim>, chain: &ModelChain, stop_at: Option<&str>) -> Option<Finish> {
    for _ in 0..500 {
        if let Some(name) = stop_at {
            if chain.state().name() == name {
                return None;
            }
        }
        match coordinator.advance().expect("coordinator step") {
            Step::Sent(_) => {}
            Step::Waiting(Wait::SubmissionDeadline) | Step::Waiting(Wait::ChallengeWindow) => chain.advance_time(5),
            Step::Waiting(Wait::SeedTargetBlock) | Step::Waiting(Wait::Confirmations) => chain.mine(1),
            Step::Finished(finish) => return Some(finish),
        }
    }
    panic!("coordinator did not settle within 500 steps");
}
