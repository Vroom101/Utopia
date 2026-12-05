#![allow(dead_code)]
//! Shared helpers for the integration tests.
use market_settlement::core::*;
use serde_json::{json, Value};

pub fn w(byte: u8) -> Word {
    [byte; 32]
}

pub fn identity(seats: usize) -> DeploymentIdentity {
    let (binding, accounts) = market_settlement::fixtures::test_binding(seats);
    DeploymentIdentity::new(binding, accounts).unwrap()
}

pub fn wire(v: u128) -> Value {
    Value::String(v.to_string())
}

pub fn reserves_json(qty: u128, mgc: u128) -> Value {
    json!({"reserveQty": wire(qty), "reserveMgc": wire(mgc)})
}

pub fn ev(sequence: u64, kind: &str, payload: Value) -> Value {
    json!({"schemaVersion":"0.9","turn":"2","sequence":sequence.to_string(),"type":kind,"payload":payload})
}

pub fn collected(seq: u64, seat: usize, index: usize, intent: Value) -> Value {
    ev(seq, "INTENT_COLLECTED", json!({
        "seat": seat.to_string(), "intentIndex": index.to_string(), "intent": intent,
        "attemptsUsed":"1","attemptsRemaining":"49"}))
}

pub fn swap_intent(pool: &str, direction: &str, amount: u128, min_out: u128) -> Value {
    json!({"type":"swap","pool":pool,"direction":direction,"amountIn":wire(amount),"minOut":wire(min_out)})
}

#[allow(clippy::too_many_arguments)]
pub fn swapped(seq: u64, seat: usize, index: usize, pool: &str, direction: &str, amount_in: u128, out: u128,
    prev: (u128, u128), next: (u128, u128)) -> Value {
    ev(seq, "SWAP_EXECUTED", json!({
        "seat": seat.to_string(), "intentIndex": index.to_string(), "pool": pool, "direction": direction,
        "amountIn": wire(amount_in), "amountOut": wire(out),
        "previousReserves": reserves_json(prev.0, prev.1), "newReserves": reserves_json(next.0, next.1)}))
}

pub fn fee_transfer(seq: u64, seat: usize) -> Value {
    ev(seq, "LEDGER_TRANSFER", json!({"from":{"kind":"AGENT","seat":seat.to_string()},"to":{"kind":"FEE"},
        "amountMgc":"1000","reason":"ACTION_FEE"}))
}

pub fn rejected(seq: u64, seat: usize, index: usize, code: &str) -> Value {
    ev(seq, "ACTION_REJECTED", json!({"seat": seat.to_string(), "intentIndex": index.to_string(), "code": code}))
}

pub fn shock_event(seq: u64, direction: &str, requested: u128, realized: u128, prev: u128, next: u128) -> Value {
    ev(seq, "SHOCK_APPLIED", json!({"direction": direction, "requestedQty": wire(requested),
        "realizedQty": wire(realized), "previousReserveQty": wire(prev), "newReserveQty": wire(next)}))
}

pub fn plan_of(turn: u32, events: Vec<Value>) -> TurnPlan {
    let output = json!({"state": {"turn": turn.to_string()}, "events": events, "toolAccounting": [],
        "stateDigest": "00".repeat(32)});
    TurnPlan::new(turn, output).expect("plan")
}

pub struct TempDir(pub std::path::PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "ms-test-{}-{}-{}", std::process::id(), tag, NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---- orchestrator-level helpers ------------------------------------------------------------------
use market_settlement::fixtures::{SeatSetup, World};
use market_settlement::orchestrator::*;
use market_settlement::shocks::{ShockSchedule, StaticDerivation};
use market_settlement::testchain::TestChain;
use std::collections::BTreeMap;

pub fn schedule(entries: &[(u32, bool, u64)]) -> ShockSchedule {
    let map: BTreeMap<u32, ScheduledShock> =
        entries.iter().map(|(t, i, m)| (*t, ScheduledShock { inject: *i, magnitude_percent: *m })).collect();
    ShockSchedule::derive(60, &StaticDerivation(map))
}

pub fn config(root: &std::path::Path, policy: ProvenancePolicy, sched: ShockSchedule) -> Config {
    // `World::new` starts at prevState.turn 1, so every fixture attempt plays Turn 2 first.
    Config { engine_start: None, mode: MarketMode::UniswapV4Local, policy, identity: market_settlement::fixtures::test_identity(&sched, 2, identity(6).genesis()), schedule: sched, root: root.to_path_buf(),
        first_turn: 2 }
}

pub fn world(cash: u128) -> World {
    World::new(&[SeatSetup { cash, raw: 60, part: 30, goods: 0 }])
}

pub fn chain_for(world: &World) -> TestChain {
    let [raw, part] = world.pools();
    TestChain::new(31337, identity(6).hook, raw, part)
}

pub fn native(request: &Value) -> Value {
    economy_engine::step(request).expect("native step")
}

pub fn count_events(output: &Value, kind: &str) -> usize {
    output["events"].as_array().unwrap().iter().filter(|e| e["type"] == kind).count()
}

pub fn fee_transfers(output: &Value) -> usize {
    output["events"].as_array().unwrap().iter()
        .filter(|e| e["type"] == "LEDGER_TRANSFER" && e["payload"]["reason"] == "ACTION_FEE").count()
}

pub fn states_of(orch: &Orchestrator<TestChain>, id: &OperationId) -> Vec<&'static str> {
    orch.journal().unwrap().op_view(id).unwrap().history.iter().map(|s| s.name()).collect()
}

pub fn checkpoint_files(root: &std::path::Path, turn: u32) -> usize {
    let dir = root.join(hex::encode(identity(6).attempt_id)).join("turn");
    match std::fs::read_dir(dir) {
        Ok(rd) => rd.filter(|e| e.as_ref().unwrap().file_name().to_string_lossy()
            .starts_with(&format!("{turn:06}-"))).count(),
        Err(_) => 0,
    }
}
