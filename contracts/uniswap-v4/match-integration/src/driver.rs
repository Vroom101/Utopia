//! The settlement driver: `match_runner::RealStep` over the qualified orchestrator.
//!
//! START gate (owner directive, replaces profile P5): `start` is called by the runner right after the dry step and
//! before any Observation of the Turn is built or delivered. With the `start-gate` feature (default) it calls
//! `Orchestrator::settle_start(dry_request)`, which settles and reconciles the Turn's scheduled shock on chain, and
//! checks that the returned post-START books equal the dry output's pools (the dry step has only WAIT inputs, so its
//! pools are exactly the post-START pools). An error or an unknown outcome returns `Err`, which aborts the Match
//! before any Observation of the Turn exists. Without the feature `start` does nothing and the shock settles inside
//! `run_turn`: such a run is labeled LEGACY_RUN_TURN_NOT_QUALIFYING.
//!
//! `real_step` passes the runner's exact real-step request to `run_turn` and returns `CommittedTurn.output`
//! unchanged. Any `SettleError` aborts the Match with that error: there is no native fallback and no repricing.
//! After each committed Turn it reads both pool books from the chain (`AnvilPort::reserves` at the head block) for
//! the per-Turn reserve comparison. Wall-clock timings are host telemetry only.
//!
//! Live START recovery (`RecoveryPlan`, never part of a qualifying run). On chosen scheduled START-shock Turns of ONE
//! Match on ONE chain, the driver simulates a loss of the settlement host inside `settle_start` and recovers:
//! * `SubmittedOutcomeUnknown`: interrupt at `AfterBroadcast` (the shock transaction is broadcast, its receipt is not
//!   read, the journal says SUBMITTED), drop the orchestrator, `Orchestrator::resume` from the on-disk journal, then
//!   `settle_start(same dry request)`;
//! * `MinedNotJournaled`: interrupt at `AfterMined` (the shock is mined, CONFIRMED_SUCCESS is not journaled), resume,
//!   `settle_start(same dry request)`;
//! * `SealedBeforeObservations`: `settle_start` succeeds (START_SEALED persisted, shock CONFIRMED_SUCCESS), then the
//!   host is lost before any Observation is delivered: resume, `settle_start(same dry request)` (idempotent), and the
//!   runner continues with Observations and `run_turn`.
//! The simulated loss drops the orchestrator object (its journal lock and in-memory state) and resumes a NEW
//! orchestrator from disk in the same process; the Anvil node and the Agent processes stay alive. It is not an Anvil
//! restart, a machine failure or a reorg. For every case the driver records the custodian ordinal, the head block,
//! the journal SUBMITTED records of the shock, and the chain's `ShockApplied` logs of the Turn around every step, and
//! fails the Match if any of them shows a second shock settlement.
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use market_settlement::chain::anvil::AnvilPort;
use market_settlement::core::Pool;
#[cfg(feature = "start-gate")]
use market_settlement::core::Reserves;
use market_settlement::orchestrator::{CommittedTurn, Config, MarketCheckpoint, Orchestrator, SettleError};
use market_settlement::port::SettlementPort;
use match_runner::{RealStep, RunnerError};
use serde_json::{json, Value};

/// One committed Turn as the driver saw it.
pub struct TurnRecord {
    pub committed: CommittedTurn,
    /// Chain pool books right after the commit: `{RAW:{reserveQty,reserveMgc}, PART:{...}}`.
    pub chain_reserves: Value,
    pub head_block: u64,
    pub last_ordinal: u64,
    pub timing: Value,
}

/// Phase observer installed through `Orchestrator::set_checkpoint`. It timestamps the boundaries and never
/// interrupts, except for the one armed point of a recovery test (disarmed when it fires).
pub type Marks = Rc<RefCell<Vec<(u32, Option<String>, MarketCheckpoint, Instant)>>>;
pub type Armed = Rc<Cell<Option<(u32, MarketCheckpoint)>>>;

pub fn observer(marks: Marks, armed: Armed) -> Box<dyn Fn(&market_settlement::orchestrator::CheckpointEvent) -> bool> {
    Box::new(move |event| {
        marks.borrow_mut().push((event.turn, event.op.map(|op| op.hex()), event.point, Instant::now()));
        if armed.get() == Some((event.turn, event.point)) {
            armed.set(None);
            return true;
        }
        false
    })
}

#[cfg(feature = "start-gate")]
pub const START_GATE: &str = "ORCHESTRATOR_START_GATE_BEFORE_OBSERVATIONS";
#[cfg(not(feature = "start-gate"))]
pub const START_GATE: &str = "LEGACY_RUN_TURN_NOT_QUALIFYING";
/// Only a START-gated run can be the qualifying Match (it must also be anchored and not a recovery test).
pub const START_GATED: bool = cfg!(feature = "start-gate");

/// Require the START gate on the orchestrator (once, right after `create` / `resume`).
pub fn enable_start_gate<P: SettlementPort>(orchestrator: &mut Orchestrator<P>) {
    #[cfg(feature = "start-gate")]
    orchestrator.require_start_gate();
    #[cfg(not(feature = "start-gate"))]
    let _ = orchestrator;
}

/// One live START recovery case (see the module comment).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryCase {
    /// (a) shock submitted, outcome unknown: crash at `AfterBroadcast`.
    SubmittedOutcomeUnknown,
    /// (b) shock mined, CONFIRMED_SUCCESS not persisted: crash at `AfterMined`.
    MinedNotJournaled,
    /// (c) START_SEALED persisted and shock confirmed, Observations not yet delivered: host loss after `settle_start`.
    SealedBeforeObservations,
}

impl RecoveryCase {
    pub const ALL: [RecoveryCase; 3] =
        [Self::SubmittedOutcomeUnknown, Self::MinedNotJournaled, Self::SealedBeforeObservations];

    pub fn name(self) -> &'static str {
        match self {
            Self::SubmittedOutcomeUnknown => "a:SHOCK_SUBMITTED_OUTCOME_UNKNOWN(AfterBroadcast)",
            Self::MinedNotJournaled => "b:SHOCK_MINED_CONFIRMED_NOT_PERSISTED(AfterMined)",
            Self::SealedBeforeObservations => "c:START_SEALED_CONFIRMED_OBSERVATIONS_NOT_DELIVERED(host loss)",
        }
    }

    #[cfg_attr(not(feature = "start-gate"), allow(dead_code))]
    fn crash_point(self) -> Option<MarketCheckpoint> {
        match self {
            Self::SubmittedOutcomeUnknown => Some(MarketCheckpoint::AfterBroadcast),
            Self::MinedNotJournaled => Some(MarketCheckpoint::AfterMined),
            Self::SealedBeforeObservations => None,
        }
    }
}

/// Live START recovery on chosen Turns of one Match (never part of a qualifying run).
pub struct RecoveryPlan {
    pub cases: Vec<(u16, RecoveryCase)>,
    /// One evidence object per case, in Turn order (filled while the Match runs).
    pub evidence: Vec<Value>,
}

impl RecoveryPlan {
    fn case_of(&self, turn: u16) -> Option<RecoveryCase> {
        self.cases.iter().find(|(t, _)| *t == turn).map(|(_, case)| *case)
    }

    fn evidence_mut(&mut self, turn: u16) -> Option<&mut Value> {
        self.evidence.iter_mut().find(|row| row["turn"] == turn.to_string())
    }
}

pub struct SettlementDriver {
    orchestrator: Option<Orchestrator<AnvilPort>>,
    config: Box<dyn Fn() -> Config>,
    pub port: AnvilPort,
    pub turns: Vec<TurnRecord>,
    /// `(class, debug)` of the settlement error that aborted the Match, if any.
    pub error: Option<Value>,
    /// One row per START gate call: Turn, shock operation and transaction, post-START books, duration.
    pub starts: Vec<Value>,
    /// Order of the runner's calls: `start:<t>`, `startOk:<t>`, `real:<t>`. The runner builds and delivers the
    /// Observations of Turn t strictly between a successful `start` (`startOk:t`) and `real:t`.
    pub calls: Vec<String>,
    start_us: Option<String>,
    pub marks: Marks,
    armed: Armed,
    pub recovery: Option<RecoveryPlan>,
    /// Number of times the orchestrator was dropped and resumed from the journal.
    pub resumes: u32,
    /// Every bounded retry after `SettleError::OutcomeUnknown` (same request, no Observation built meanwhile).
    pub retries: Vec<Value>,
    /// Operations prepared by orchestrators dropped in a simulated host loss (a resumed orchestrator only holds the
    /// operations it prepared itself). Keyed by operation id hex; the export checks each against the journal.
    pub known_ops: std::collections::BTreeMap<String, market_settlement::core::MarketOperation>,
    last_return: Instant,
}

/// Bounded retry of `OutcomeUnknown` (for example Anvil automine lagging `eth_sendRawTransaction`, so the lookup right
/// after broadcast is still Pending): the SAME request is given again to the orchestrator, which continues from the
/// journal (at most one transaction is ever mined per operation). Backoff 250 ms doubling to 4 s; the budget is
/// 30 s per call. Exhaustion returns the last error, which aborts the Match (no fallback).
pub const RETRY_BUDGET_MS: u64 = 30_000;
const RETRY_FIRST_MS: u64 = 250;
const RETRY_MAX_MS: u64 = 4_000;

impl SettlementDriver {
    pub fn new(orchestrator: Orchestrator<AnvilPort>, config: Box<dyn Fn() -> Config>, port: AnvilPort, marks: Marks,
        armed: Armed, recovery: Option<RecoveryPlan>) -> Self
    {
        Self { orchestrator: Some(orchestrator), config, port, turns: Vec::new(), error: None, starts: Vec::new(),
            calls: Vec::new(), start_us: None, marks, armed, recovery, resumes: 0, retries: Vec::new(), known_ops: Default::default(),
            last_return: Instant::now() }
    }

    pub fn into_orchestrator(self) -> Orchestrator<AnvilPort> {
        self.orchestrator.expect("orchestrator present")
    }

    fn orch(&mut self) -> &mut Orchestrator<AnvilPort> {
        self.orchestrator.as_mut().expect("orchestrator present")
    }

    /// Run `call` and retry it while it fails with `OutcomeUnknown`, within the retry budget. Every retry is recorded.
    fn with_retry<T>(&mut self, turn: u16, what: &'static str,
        mut call: impl FnMut(&mut Orchestrator<AnvilPort>) -> Result<T, SettleError>) -> Result<T, SettleError>
    {
        let started = Instant::now();
        let mut wait = RETRY_FIRST_MS;
        let mut attempt = 0u32;
        loop {
            let result = call(self.orch());
            let Err(error @ SettleError::OutcomeUnknown { .. }) = &result else { return result };
            let elapsed = started.elapsed().as_millis() as u64;
            let exhausted = elapsed + wait > RETRY_BUDGET_MS;
            attempt += 1;
            self.retries.push(json!({"turn": turn.to_string(), "call": what, "retry": attempt.to_string(),
                "error": format!("{error:?}"), "elapsedMs": elapsed.to_string(),
                "action": if exhausted { "RETRY_BUDGET_EXHAUSTED_MATCH_STOPS".to_owned() } else { format!("retry same request after {wait} ms") }}));
            if exhausted {
                return result;
            }
            std::thread::sleep(std::time::Duration::from_millis(wait));
            wait = (wait * 2).min(RETRY_MAX_MS);
        }
    }

    fn ms(from: Instant, to: Instant) -> String {
        to.saturating_duration_since(from).as_micros().to_string()
    }

    /// Simulated loss of the settlement host: drop the orchestrator (journal lock and memory released) and resume a
    /// new one from the on-disk journal, with the START gate and the observer installed again.
    #[cfg_attr(not(feature = "start-gate"), allow(dead_code))]
    fn restart(&mut self) -> Result<(), SettleError> {
        if let Some(old) = self.orchestrator.as_ref() {
            let ids: Vec<String> = old.journal().map(|j| j.records().iter().filter_map(|r| r.op_id.clone()).collect()).unwrap_or_default();
            for hex in ids {
                if let Some(op) = market_settlement::canon::parse_hex32(&hex).and_then(|w| old.prepared_op(&market_settlement::core::OperationId(w))) {
                    self.known_ops.entry(hex).or_insert(op);
                }
            }
        }
        drop(self.orchestrator.take());
        let mut resumed = Orchestrator::resume((self.config)(), self.port.clone())?;
        enable_start_gate(&mut resumed);
        resumed.set_checkpoint(observer(self.marks.clone(), self.armed.clone()));
        self.orchestrator = Some(resumed);
        self.resumes += 1;
        Ok(())
    }

    /// Chain and journal facts of a START-shock Turn: custodian ordinal, head block, `ShockApplied` logs of the Turn,
    /// both pool books, and the journal's records of the Turn's START shock.
    #[cfg_attr(not(feature = "start-gate"), allow(dead_code))]
    fn probe(&self, turn: u16) -> Result<Value, String> {
        let ordinal = self.port.last_ordinal().map_err(|e| e.to_string())?;
        let head = self.port.head_block().map_err(|e| e.to_string())?;
        let logs = self.port.shock_logs(u32::from(turn)..u32::from(turn) + 1).map_err(|e| e.to_string())?;
        let raw = self.port.reserves(Pool::Raw).map_err(|e| e.to_string())?;
        let part = self.port.reserves(Pool::Part).map_err(|e| e.to_string())?;
        let journal = self.orchestrator.as_ref().and_then(|o| o.journal());
        let start_sealed = journal.and_then(|j| j.turn_record(market_settlement::journal::RecordKind::StartSealed, u32::from(turn)));
        let shock = start_sealed.and_then(|body| body["shockOpId"].as_str().map(str::to_owned));
        let (submitted, history) = match (journal, shock.as_deref()) {
            (Some(j), Some(op)) => (
                j.records().iter().filter(|r| r.op_id.as_deref() == Some(op) && r.to.map(|s| s.name()) == Some("SUBMITTED")).count(),
                j.records().iter().filter(|r| r.op_id.as_deref() == Some(op)).filter_map(|r| r.to.map(|s| s.name())).collect::<Vec<_>>(),
            ),
            _ => (0, Vec::new()),
        };
        Ok(json!({"lastOrdinal": ordinal.to_string(), "headBlock": head.to_string(),
            "shockAppliedLogsForTurn": logs.len().to_string(), "startSealedJournaled": start_sealed.is_some(),
            "shockOp": shock, "journalSubmittedRecords": submitted.to_string(), "journalStates": history,
            "chainReserves": {"RAW": raw.to_json(), "PART": part.to_json()}}))
    }
}

fn settle_error(turn: u16, error: &SettleError) -> (Value, String) {
    (json!({"turn": turn.to_string(), "class": error.class(), "debug": format!("{error:?}")}),
        format!("Turn {turn}: {} {error:?}", error.class()))
}

#[cfg_attr(not(feature = "start-gate"), allow(dead_code))]
fn count(value: &Value, field: &str) -> u64 {
    value[field].as_str().and_then(|text| text.parse().ok()).unwrap_or(u64::MAX)
}

#[cfg(feature = "start-gate")]
impl SettlementDriver {
    /// The live recovery case of `turn` (see the module comment). Returns the final `settle_start` result.
    fn recover_start(&mut self, turn: u16, case: RecoveryCase, dry_request: &Value, dry_output: &Value)
        -> Result<market_settlement::orchestrator::StartSettled, RunnerError>
    {
        let fail = |reason: String| RunnerError::new("RECOVERY_TEST_FAILED", format!("Turn {turn} {}: {reason}", case.name()));
        let mut steps = Vec::new();
        let before = self.probe(turn).map_err(&fail)?;
        if count(&before, "shockAppliedLogsForTurn") != 0 {
            return Err(fail("a ShockApplied log of this Turn exists before its START".into()));
        }
        steps.push(json!({"step": "before START (no Observation of this Turn exists)", "facts": before}));
        let ordinal0 = count(&before, "lastOrdinal");

        let settled = match case.crash_point() {
            Some(point) => {
                // 1. Crash inside settle_start at the armed boundary of the START shock.
                self.armed.set(Some((u32::from(turn), point)));
                let first = self.orch().settle_start(dry_request);
                self.armed.set(None);
                match &first {
                    Err(SettleError::Interrupted(at)) if *at == point => {}
                    other => return Err(fail(format!("expected Interrupted({point:?}), got {other:?}"))),
                }
                let crashed = self.probe(turn).map_err(&fail)?;
                steps.push(json!({"step": format!("settle_start interrupted at {point:?} (simulated settlement-host loss)"),
                    "result": format!("{first:?}"), "facts": crashed}));
                if crashed["startSealedJournaled"] != true || count(&crashed, "journalSubmittedRecords") != 1 {
                    return Err(fail(format!("the crash did not leave START_SEALED and one SUBMITTED record: {crashed}")));
                }
                if crashed["journalStates"].as_array().is_some_and(|s| s.iter().any(|x| x == "CONFIRMED_SUCCESS")) {
                    return Err(fail("CONFIRMED_SUCCESS was journaled before the simulated crash".into()));
                }
                // 2. Resume from the journal; settle_start with the same dry request completes without resubmitting.
                self.restart().map_err(|e| fail(format!("Orchestrator::resume: {e:?}")))?;
                let settled = self.with_retry(turn, "settle_start", |o| o.settle_start(dry_request))
                    .map_err(|e| fail(format!("settle_start after resume: {e:?}")))?;
                let resumed = self.probe(turn).map_err(&fail)?;
                steps.push(json!({"step": "Orchestrator::resume from the on-disk journal + settle_start(same dry request)",
                    "shockOp": settled.shock_op.map(|id| id.hex()),
                    "shockTx": settled.shock_tx.map(|tx| market_settlement::canon::hex32(&tx)), "facts": resumed}));
                if settled.shock_op.is_none() || count(&resumed, "lastOrdinal") != ordinal0 + 1
                    || count(&resumed, "journalSubmittedRecords") != 1 || count(&resumed, "shockAppliedLogsForTurn") != 1
                    || resumed["headBlock"] != crashed["headBlock"]
                {
                    return Err(fail(format!("recovery settled the shock again or lost it: {resumed}")));
                }
                settled
            }
            None => {
                // 1. START settles normally: START_SEALED persisted, shock CONFIRMED_SUCCESS, chain reconciled.
                let settled = self.with_retry(turn, "settle_start", |o| o.settle_start(dry_request))
                    .map_err(|e| fail(format!("settle_start: {e:?}")))?;
                let sealed = self.probe(turn).map_err(&fail)?;
                steps.push(json!({"step": "settle_start succeeded (START_SEALED persisted, shock confirmed and reconciled)",
                    "shockOp": settled.shock_op.map(|id| id.hex()),
                    "shockTx": settled.shock_tx.map(|tx| market_settlement::canon::hex32(&tx)), "facts": sealed}));
                if settled.shock_op.is_none() || count(&sealed, "lastOrdinal") != ordinal0 + 1
                    || count(&sealed, "shockAppliedLogsForTurn") != 1
                {
                    return Err(fail(format!("START did not settle exactly one shock: {sealed}")));
                }
                // 2. Host loss before any Observation is delivered: resume and settle_start again (idempotent).
                self.restart().map_err(|e| fail(format!("Orchestrator::resume: {e:?}")))?;
                let again = self.with_retry(turn, "settle_start", |o| o.settle_start(dry_request))
                    .map_err(|e| fail(format!("settle_start after resume: {e:?}")))?;
                let resumed = self.probe(turn).map_err(&fail)?;
                steps.push(json!({"step": "Orchestrator::resume from the on-disk journal + settle_start(same dry request)",
                    "sameResult": again == settled, "facts": resumed}));
                if again != settled || resumed["lastOrdinal"] != sealed["lastOrdinal"] || resumed["headBlock"] != sealed["headBlock"]
                    || count(&resumed, "journalSubmittedRecords") != 1 || count(&resumed, "shockAppliedLogsForTurn") != 1
                {
                    return Err(fail(format!("idempotent settle_start changed the result or the chain: {resumed}")));
                }
                settled
            }
        };
        // Recovered reserves: the chain books after recovery equal the Engine's post-START pools of the dry step.
        let pools = &dry_output["state"]["pools"];
        let last = self.probe(turn).map_err(&fail)?;
        let books_equal = Reserves::from_json(&pools["RAW"]).ok() == Some(settled.post_start[0])
            && Reserves::from_json(&pools["PART"]).ok() == Some(settled.post_start[1])
            && last["chainReserves"]["RAW"] == settled.post_start[0].to_json()
            && last["chainReserves"]["PART"] == settled.post_start[1].to_json();
        if !books_equal {
            return Err(fail(format!("recovered chain reserves {} differ from the Engine post-START pools {}",
                last["chainReserves"], json!({"RAW": pools["RAW"], "PART": pools["PART"]}))));
        }
        if let Some(plan) = self.recovery.as_mut() {
            plan.evidence.push(json!({
                "turn": turn.to_string(), "case": case.name(),
                "kind": "LIVE_EVM_RECOVERY (same Anvil node and chain, same process; orchestrator dropped and resumed from the on-disk journal; Agents alive)",
                "shockOp": settled.shock_op.map(|id| id.hex()),
                "shockTx": settled.shock_tx.map(|tx| market_settlement::canon::hex32(&tx)),
                "ordinalBefore": ordinal0.to_string(), "ordinalAfterRecovery": last["lastOrdinal"],
                "ordinalAdvancedExactlyOnce": count(&last, "lastOrdinal") == ordinal0 + 1,
                "shockAppliedLogsForTurnAfterRecovery": last["shockAppliedLogsForTurn"],
                "journalSubmittedRecordsForShock": last["journalSubmittedRecords"],
                "recoveredChainReserves": last["chainReserves"],
                "enginePostStartPools": {"RAW": settled.post_start[0].to_json(), "PART": settled.post_start[1].to_json()},
                "recoveredReservesEqualEnginePostStart": books_equal,
                "observationsBuiltBeforeReconciliation": false,
                "observationOrderingBasis": "match_runner::play_with builds and delivers a Turn's Observations only after RealStep::start returns Ok (test play_with_driver_error_aborts_without_fallback); the driver's call order is in recovery-evidence.json callOrder",
                "steps": steps,
            }));
        }
        Ok(settled)
    }
}

impl RealStep for SettlementDriver {
    #[cfg(feature = "start-gate")]
    fn start(&mut self, turn: u16, dry_request: &Value, dry_output: &Value) -> Result<(), RunnerError> {
        let entered = Instant::now();
        self.calls.push(format!("start:{turn}"));
        let case = self.recovery.as_ref().and_then(|plan| plan.case_of(turn));
        let settled = if let Some(case) = case {
            match self.recover_start(turn, case, dry_request, dry_output) {
                Ok(settled) => settled,
                Err(error) => {
                    self.error = Some(json!({"turn": turn.to_string(), "class": "RECOVERY_TEST_FAILED", "debug": error.reason}));
                    return Err(error);
                }
            }
        } else {
            match self.with_retry(turn, "settle_start", |o| o.settle_start(dry_request)) {
                Ok(settled) => settled,
                Err(error) => {
                    let (record, reason) = settle_error(turn, &error);
                    self.error = Some(record);
                    return Err(RunnerError::new("START_GATE_FAILED", reason));
                }
            }
        };
        let pools = &dry_output["state"]["pools"];
        let expected = [Reserves::from_json(&pools["RAW"]), Reserves::from_json(&pools["PART"])];
        let matches = match expected {
            [Ok(raw), Ok(part)] => settled.post_start == [raw, part],
            _ => false,
        };
        if settled.turn != u32::from(turn) || !matches {
            let detail = format!("Turn {turn}: START gate reported Turn {} books {:?}; dry output pools {}", settled.turn,
                settled.post_start, pools);
            self.error = Some(json!({"turn": turn.to_string(), "class": "START_GATE_MISMATCH", "debug": detail}));
            return Err(RunnerError::new("START_GATE_MISMATCH", detail));
        }
        self.calls.push(format!("startOk:{turn}"));
        self.start_us = Some(Self::ms(entered, Instant::now()));
        self.starts.push(json!({"turn": turn.to_string(), "shockOp": settled.shock_op.map(|id| id.hex()),
            "shockTx": settled.shock_tx.map(|tx| market_settlement::canon::hex32(&tx)),
            "postStart": {"RAW": settled.post_start[0].to_json(), "PART": settled.post_start[1].to_json()},
            "startGateUs": self.start_us}));
        Ok(())
    }

    #[cfg(not(feature = "start-gate"))]
    fn start(&mut self, turn: u16, _dry_request: &Value, _dry_output: &Value) -> Result<(), RunnerError> {
        // LEGACY (non-qualifying): the START shock settles inside run_turn, after Observations were delivered.
        self.calls.push(format!("start:{turn}"));
        Ok(())
    }

    fn real_step(&mut self, turn: u16, request: &Value) -> Result<Value, RunnerError> {
        let entered = Instant::now();
        self.calls.push(format!("real:{turn}"));
        // Time since the previous real step returned: START gate, dry step, Observation build, delivery and replies.
        let host_and_agents = Self::ms(self.last_return, entered);
        self.marks.borrow_mut().clear();
        let result = self.with_retry(turn, "run_turn", |o| o.run_turn(request));
        let settled = Instant::now();
        let committed = match result {
            Ok(committed) => committed,
            Err(error) => {
                let (record, reason) = settle_error(turn, &error);
                self.error = Some(record);
                return Err(RunnerError::new("SETTLEMENT_FAILED", reason));
            }
        };
        if committed.turn != u32::from(turn) {
            return Err(RunnerError::new("SETTLEMENT_FAILED", format!("run_turn committed Turn {} for Turn {turn}", committed.turn)));
        }
        let read = |port: &AnvilPort| -> Result<(Value, u64, u64), market_settlement::port::PortError> {
            let raw = port.reserves(Pool::Raw)?;
            let part = port.reserves(Pool::Part)?;
            Ok((json!({"RAW": raw.to_json(), "PART": part.to_json()}), port.head_block()?, port.last_ordinal()?))
        };
        let (chain_reserves, head_block, last_ordinal) = read(&self.port)
            .map_err(|e| RunnerError::new("SETTLEMENT_FAILED", format!("Turn {turn}: chain read after commit: {e}")))?;
        // A recovery Turn: record the facts after its commit (the shock was not applied twice; swaps settled).
        if self.recovery.as_ref().is_some_and(|plan| plan.case_of(turn).is_some()) {
            let logs = self.port.shock_logs(u32::from(turn)..u32::from(turn) + 1)
                .map_err(|e| RunnerError::new("SETTLEMENT_FAILED", format!("Turn {turn}: shock logs: {e}")))?;
            let pools = &committed.output["state"]["pools"];
            let engine_books = json!({
                "RAW": {"reserveQty": pools["RAW"]["reserveQty"], "reserveMgc": pools["RAW"]["reserveMgc"]},
                "PART": {"reserveQty": pools["PART"]["reserveQty"], "reserveMgc": pools["PART"]["reserveMgc"]}});
            let after = json!({"committedOps": committed.op_ids.iter().map(|id| id.hex()).collect::<Vec<_>>(),
                "swapsSettledThisTurn": committed.op_ids.len().saturating_sub(1).to_string(),
                "shockAppliedLogsForTurnAfterCommit": logs.len().to_string(), "lastOrdinalAtCommit": last_ordinal.to_string(),
                "chainReservesAtCommit": chain_reserves, "engineReservesAtCommit": engine_books,
                "chainEqualsEngineAtCommit": engine_books == chain_reserves});
            if logs.len() != 1 || engine_books != chain_reserves {
                let detail = format!("Turn {turn}: after the recovered START the commit shows {} ShockApplied logs or books {} != Engine {}",
                    logs.len(), chain_reserves, engine_books);
                self.error = Some(json!({"turn": turn.to_string(), "class": "RECOVERY_TEST_FAILED", "debug": detail}));
                return Err(RunnerError::new("RECOVERY_TEST_FAILED", detail));
            }
            if let Some(row) = self.recovery.as_mut().and_then(|plan| plan.evidence_mut(turn)) {
                row["afterCommit"] = after;
            }
        }
        let marks = self.marks.borrow();
        let all_confirmed = marks.iter().find(|m| m.2 == MarketCheckpoint::BeforeApply).map(|m| m.3);
        let ops: Vec<Value> = committed.op_ids.iter().map(|id| {
            let at = |point| marks.iter().find(|m| m.1.as_deref() == Some(id.hex().as_str()) && m.2 == point).map(|m| m.3);
            json!({"opId": id.hex(),
                "prepareToSubmittedUs": at(MarketCheckpoint::BeforeReserve).zip(at(MarketCheckpoint::BeforeBroadcast))
                    .map(|(a, b)| Self::ms(a, b)),
                "broadcastUs": at(MarketCheckpoint::BeforeBroadcast).zip(at(MarketCheckpoint::AfterBroadcast)).map(|(a, b)| Self::ms(a, b)),
                "confirmationUs": at(MarketCheckpoint::AfterBroadcast).zip(at(MarketCheckpoint::AfterMined)).map(|(a, b)| Self::ms(a, b)),
            })
        }).collect();
        let timing = json!({
            "turn": turn.to_string(),
            "startGateUs": self.start_us.take(),
            "startDryObservationAndAgentUs": host_and_agents,
            "runTurnUs": Self::ms(entered, settled),
            "sealPlanAndSettleUs": all_confirmed.map(|t| Self::ms(entered, t)),
            "checkpointAndCommitUs": all_confirmed.map(|t| Self::ms(t, settled)),
            "chainReadbackUs": Self::ms(settled, Instant::now()),
            "operations": ops,
        });
        drop(marks);
        let output = committed.output.clone();
        self.turns.push(TurnRecord { committed, chain_reserves, head_block, last_ordinal, timing });
        self.last_return = Instant::now();
        Ok(output)
    }
}
