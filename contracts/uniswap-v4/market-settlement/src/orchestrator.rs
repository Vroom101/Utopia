//! The Turn orchestrator: external settlement around the UNCHANGED Economy Engine (design C).
//!
//! `economy_engine::step` is the pure planner and its numbers are authoritative. The orchestrator
//! derives the ordered market operations from the plan's events, settles each one through a
//! `SettlementPort`, proves every receipt equal to the plan, and only then commits the Engine output,
//! once, by publishing a write-once Turn checkpoint.
//!
//! Failure classes (`U2_FEE_AND_FUNDING_REPORT.md` section 3):
//! * A, economic rejection: decided by the Engine, never reaches the port; the 1 GC fee stays in the
//!   Rust ledger and is charged once because the Engine output is applied once.
//! * B, infrastructure: the Turn is fenced; the identical operation is retried, never released.
//! * C, unknown outcome: the Turn is fenced; nothing is released and nothing is resubmitted before a
//!   fresh lookup shows the slot unconsumed.
//! * D, a contract rejection or divergence on a plan-valid operation: QUARANTINE. Never converted
//!   into an Agent rejection, no native fallback, no compensating swap.
//!
//! No network code lives here. Local crash recovery is provided; no public-chain finality is claimed.
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::canon::{canon, hex32, parse_hex20, parse_hex32, sha256};
use crate::core::{
    addr_hex, derive_operations_from, verify_receipt, ConfirmedReceipt, DeploymentIdentity, DeriveError, MarketOperation,
    OpBody, OperationId, Pool, Provenance, Receipt, ReceiptBody, ReceiptError, Reserves, ShockOp, TurnPlan,
    VerifiedReceipt, Word,
};
use crate::journal::{
    AttemptHeader, FailureClass, Journal, JournalError, QuarantineReason, RecordKind, State, MAX_RESUBMISSIONS,
};
use crate::port::{ExecutionCall, Lookup, PortError, Preflight, SettlementPort, ShockLog, SignedTx};
use crate::shocks::{gate_g1_start, gate_g2_precommit, gate_g3_finish, ShockGateError, ShockSchedule};
use crate::storage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketMode {
    /// No port, no journal: behaviour byte-identical to calling the Engine.
    NativeReference,
    /// Settle every planned operation on a (local) chain through the port.
    UniswapV4Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProvenancePolicy {
    /// Production: only `Provenance::Chain` receipts are accepted.
    RequireChain,
    /// Fixture-only execution. Only test-double receipts and evidence are accepted.
    AllowTestDouble,
}

pub struct Config {
    pub engine_start: Option<crate::engine_start::EngineStart>,
    pub mode: MarketMode,
    pub policy: ProvenancePolicy,
    pub identity: DeploymentIdentity,
    pub schedule: ShockSchedule,
    /// Directory under which `<attemptId>/` holds the journal, sealed inputs and Turn checkpoints.
    pub root: PathBuf,
    /// The first Turn this attempt plays. A journal without a committed Turn accepts no other Turn, so
    /// a lost journal cannot be silently restarted in the middle of the attempt.
    pub first_turn: u32,
}

/// Turn state machine of design A section 6.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnPhase {
    TurnOpened,
    /// Entered by `settle_start` (U4 START gate); not entered by `run_turn`'s single-plan mode.
    StartSettled,
    /// Host-owned: observations are delivered to Agents outside this crate.
    ObservationsDelivered,
    FramesSealed,
    PlanComputed,
    Settling,
    AllConfirmed,
    Committed,
    Quarantined,
}

impl TurnPhase {
    pub fn can_advance(self, to: TurnPhase) -> bool {
        use TurnPhase::*;
        if self == Quarantined {
            return false;
        }
        if to == Quarantined {
            return true;
        }
        matches!(
            (self, to),
            (TurnOpened, StartSettled) | (TurnOpened, FramesSealed) | (StartSettled, ObservationsDelivered)
                | (ObservationsDelivered, FramesSealed) | (FramesSealed, PlanComputed) | (PlanComputed, Settling)
                | (Settling, AllConfirmed) | (AllConfirmed, Committed) | (Committed, TurnOpened)
        )
    }
}

/// Interruption points, following `Checkpoint` of the coordinator (`coordinator.rs:56-63`). The
/// callback returning `true` aborts the Turn as a simulated crash: nothing after it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketCheckpoint {
    /// Boundary 1: the operation is PREPARED, nothing is reserved.
    BeforeReserve,
    /// Boundary 2: RESERVED is durable.
    AfterReserve,
    /// Boundary 3 variant: signed, the SUBMITTED record not yet written.
    BeforeJournalSubmitted,
    /// Boundary 3: SUBMITTED is durable, nothing broadcast.
    BeforeBroadcast,
    /// Boundary 4: broadcast, the receipt not read.
    AfterBroadcast,
    /// Boundary 5: the receipt is read (mined), the journal still says SUBMITTED.
    AfterMined,
    /// Boundary 6: every operation is CONFIRMED_SUCCESS, the Turn checkpoint is not yet published.
    BeforeApply,
    /// Boundary 7: the Turn checkpoint is published, the journal not yet completed.
    AfterApplyBeforeJournal,
}

pub struct CheckpointEvent {
    pub turn: u32,
    pub op: Option<OperationId>,
    pub point: MarketCheckpoint,
}

pub type CheckpointFn = Box<dyn Fn(&CheckpointEvent) -> bool>;

/// What the committed Turn can be claimed to rest on.
#[derive(Clone, Debug)]
pub enum ExecutionEvidence {
    /// The Engine only. No market operation exists.
    NativeReference,
    /// TEST DOUBLE receipts: orchestration was exercised, nothing was executed on Uniswap.
    TestDouble,
    /// Verified receipts of actual chain executions (empty for a Turn with no operation).
    UniswapChain(Vec<ConfirmedReceipt>),
}

impl ExecutionEvidence {
    /// True only for chain provenance with at least one confirmed execution.
    pub fn claims_uniswap_execution(&self) -> bool {
        contract_backed_gate(self).is_ok()
    }
}

/// Why evidence does not satisfy the contract-backed acceptance gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateRefusal {
    NativeReference,
    TestDouble,
    /// `UniswapChain` with no confirmed receipt: nothing was executed.
    NoExecution,
}

/// The acceptance gate for "backed by the contract". It returns the confirmed chain receipts or a
/// refusal. A TEST DOUBLE can never pass: the only way to hold `UniswapChain` receipts is through
/// `ConfirmedReceipt`, which cannot be constructed from any other provenance. The distinction is the
/// type of the evidence, not a flag.
pub fn contract_backed_gate(evidence: &ExecutionEvidence) -> Result<&[ConfirmedReceipt], GateRefusal> {
    match evidence {
        ExecutionEvidence::NativeReference => Err(GateRefusal::NativeReference),
        ExecutionEvidence::TestDouble => Err(GateRefusal::TestDouble),
        ExecutionEvidence::UniswapChain(receipts) if receipts.is_empty() => Err(GateRefusal::NoExecution),
        ExecutionEvidence::UniswapChain(receipts) => Ok(receipts),
    }
}

/// Lifecycle of an attempt as far as its backing is concerned. `Fenced` is a quarantined attempt;
/// `Completed` is one closed normally. A Turn fenced by an unknown outcome is not an attempt fence:
/// the attempt is still `Active` and still owns its backing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptStatus {
    Active,
    Fenced,
    Completed,
}

/// Backing held by one attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptBacking {
    pub attempt_id: Word,
    pub status: AttemptStatus,
    pub amount: u128,
}

/// Total spendable backing: fenced and completed attempts contribute nothing.
pub fn spendable_total(backings: &[AttemptBacking]) -> u128 {
    backings.iter().filter(|b| b.status == AttemptStatus::Active).map(|b| b.amount).sum()
}

/// Why backing may not move to a replacement attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FundingError {
    SameAttempt,
    SourceFenced,
    SourceCompleted,
    /// An attempt's backing belongs to that attempt until it ends.
    SourceStillActive,
}

#[derive(Clone, Debug)]
pub struct CommittedTurn {
    pub turn: u32,
    /// The Engine's own output (`state`, `events`, `toolAccounting`, `stateDigest`), unmodified.
    pub output: Value,
    pub state_digest: String,
    pub plan_digest: Word,
    pub application_id: Word,
    pub op_ids: Vec<OperationId>,
    pub evidence: ExecutionEvidence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettlementClass {
    EconomicRejection,
    InfrastructureFailure,
    OutcomeUnknown,
    UnexpectedContractRejection,
    IntegrityFailure,
}

impl SettlementClass {
    pub fn name(self) -> &'static str {
        match self {
            Self::EconomicRejection => "ECONOMIC_REJECTION",
            Self::InfrastructureFailure => "INFRASTRUCTURE_FAILURE",
            Self::OutcomeUnknown => "OUTCOME_UNKNOWN",
            Self::UnexpectedContractRejection => "UNEXPECTED_CONTRACT_REJECTION",
            Self::IntegrityFailure => "INTEGRITY_FAILURE",
        }
    }
}

impl CommittedTurn {
    pub fn economic_rejections(&self) -> impl Iterator<Item = (SettlementClass, &Value)> {
        self.output["events"].as_array().into_iter().flatten()
            .filter(|event| event["type"] == "ACTION_REJECTED")
            .map(|event| (SettlementClass::EconomicRejection, event))
    }
}

#[derive(Debug)]
pub enum SettleError {
    FirstTurnMismatch { configured: u32, binding: u32 },
    ExecutionAuthorization(String),
    /// Simulated crash at a checkpoint.
    Interrupted(MarketCheckpoint),
    /// Class B: infrastructure failure. The Turn is fenced, nothing is committed.
    Infrastructure { op: Option<OperationId>, detail: String },
    /// Class C: outcome unknown. The Turn is fenced, nothing is released.
    OutcomeUnknown { op: OperationId, reason: &'static str },
    /// Class D and every integrity failure: the attempt ends.
    Quarantined { reason: QuarantineReason, op: Option<OperationId>, detail: String },
    /// The Engine refused the request. Not a game rejection and not a quarantine.
    Engine { code: String, reason: String },
    /// The request does not continue the committed ledger: an earlier Turn is still open, a Turn is
    /// skipped, or its prior state is not the last committed state. Nothing is journaled; not a quarantine.
    Continuity { turn: u32, detail: String },
    /// `finish` was called while a Turn or an operation is still open. Nothing is written.
    Unfinished { turn: u32, detail: String },
    Derive(DeriveError),
    Journal(JournalError),
    Io(String),
}

impl SettleError {
    pub fn settlement_class(&self) -> Option<SettlementClass> {
        match self {
            Self::Infrastructure { .. } => Some(SettlementClass::InfrastructureFailure),
            Self::OutcomeUnknown { .. } => Some(SettlementClass::OutcomeUnknown),
            Self::Quarantined { reason: QuarantineReason::ContractRejectedNativeValid, .. } =>
                Some(SettlementClass::UnexpectedContractRejection),
            Self::Quarantined { .. } => Some(SettlementClass::IntegrityFailure),
            _ => None,
        }
    }

    pub fn class(&self) -> &'static str {
        match self {
            SettleError::Infrastructure { .. } => "B",
            SettleError::OutcomeUnknown { .. } => "C",
            SettleError::Quarantined { .. } => "D",
            _ => "-",
        }
    }
}

impl std::fmt::Display for SettleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for SettleError {}

impl From<JournalError> for SettleError {
    fn from(error: JournalError) -> Self {
        SettleError::Journal(error)
    }
}

impl From<std::io::Error> for SettleError {
    fn from(error: std::io::Error) -> Self {
        SettleError::Io(error.to_string())
    }
}

fn infra(op: Option<&OperationId>) -> impl Fn(PortError) -> SettleError + '_ {
    move |error| SettleError::Infrastructure { op: op.copied(), detail: error.to_string() }
}

#[derive(Debug)]
pub struct FinishReport {
    pub shock_logs: usize,
    pub last_turn: u32,
}

/// The result of `Orchestrator::settle_start`: the Turn's START phase is sealed, its scheduled shock (if
/// any) is CONFIRMED_SUCCESS on chain, and the chain's books equal the post-START pools.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartSettled {
    pub turn: u32,
    /// The START shock operation; `None` for an unscheduled Turn.
    pub shock_op: Option<OperationId>,
    /// Hash of the transaction that settled the shock, when the journal knows it.
    pub shock_tx: Option<Word>,
    /// Post-START reserves `[RAW, PART]`, reconciled against the chain.
    pub post_start: [Reserves; 2],
}

/// The START phase derived from an all-WAIT dry step.
struct StartPlan {
    plan: TurnPlan,
    shock: Option<MarketOperation>,
    prior: [Reserves; 2],
    post_start: [Reserves; 2],
}

/// The Engine's START phase inside a plan: every event up to and including the last OBSERVATION_ISSUED
/// (the Engine ends START with the per-Seat observations; collection and resolution emit none). These
/// events do not depend on Agent inputs, so a dry and a real step of one Turn share them byte for byte.
fn start_events(plan: &TurnPlan) -> &[Value] {
    let events = plan.events();
    let end = events.iter().rposition(|event| event["type"] == "OBSERVATION_ISSUED").map_or(0, |i| i + 1);
    &events[..end]
}

/// Reserves after START: the prior pools with RAW's quantity moved by the shock (mGC and PART unchanged).
fn post_start_pools(prior: [Reserves; 2], shock: Option<&MarketOperation>) -> [Reserves; 2] {
    let [mut raw, part] = prior;
    if let Some(OpBody::Shock(shock)) = shock.map(|op| &op.body) {
        raw.qty = shock.new_qty;
    }
    [raw, part]
}

/// `startDigest` of START_SEALED: the plan's START events and the post-START pools.
fn start_digest(plan: &TurnPlan, post_start: &[Reserves; 2]) -> String {
    let body = json!({"startEvents": start_events(plan),
        "postStart": {"RAW": post_start[0].to_json(), "PART": post_start[1].to_json()}});
    hex32(&sha256(&[b"market-start/v1", canon(&body).as_bytes()]))
}

fn start_input_sha(dry_request: &Value) -> String {
    hex32(&sha256(&[b"market-start-input/v1", canon(dry_request).as_bytes()]))
}

/// A START request is the Engine's dry step: every Agent frame is a WAIT and no runtime failure is observed.
fn is_dry_request(request: &Value) -> bool {
    request["agentInputs"].as_array().is_some_and(|frames| frames.iter().all(|frame| frame["message"]["type"] == "WAIT"))
        && request["runtimeFailureObservations"].as_array().is_some_and(Vec::is_empty)
}

enum Resolved {
    Confirmed,
    Rebroadcast,
}

pub struct Orchestrator<P: SettlementPort> {
    cfg: Config,
    port: P,
    journal: Option<Journal>,
    fixture_only: bool,
    checkpoint: Option<CheckpointFn>,
    phase: TurnPhase,
    phases: Vec<TurnPhase>,
    ops: BTreeMap<OperationId, MarketOperation>,
    /// `require_start_gate`: `run_turn` needs the Turn's START settled first.
    start_gate: bool,
}

fn dec_u32(value: &Value) -> Option<u32> {
    value.as_str()?.parse().ok()
}

/// A u64 journal field: written as a decimal string (journal spec section 8); a JSON number written by
/// an earlier build of this crate is still read.
fn u64_field(value: &Value) -> Option<u64> {
    crate::manifest::decimal(value, "journal uint64").ok()
}

/// The u64 fields of a journaled receipt.
const RECEIPT_U64_FIELDS: [&str; 6] = ["position", "blockNumber", "logIndex", "txIndex", "gasUsed", "ordinal"];

/// A journaled receipt with any u64 field written as a JSON number (earlier build) re-encoded as a
/// decimal string, so it compares equal to `receipt_json` of the same receipt.
fn normalized_receipt(receipt: &Value) -> Value {
    let mut out = receipt.clone();
    for field in RECEIPT_U64_FIELDS {
        if let Some(n) = out.get(field).and_then(Value::as_u64) {
            out[field] = json!(n.to_string());
        }
    }
    out
}

fn receipt_json(receipt: &Receipt) -> Value {
    let (provenance, chain) = match receipt.provenance() {
        Provenance::Chain(c) => (json!({"kind": "Chain"}), Some(c)),
        Provenance::Native => (json!({"kind": "Native"}), None),
        Provenance::Simulation => (json!({"kind": "Simulation"}), None),
        Provenance::TestDouble { label } => (json!({"kind": "TestDouble", "label": label}), None),
    };
    let mut value = json!({
        "provenance": provenance, "opId": receipt.op_id.hex(), "payloadCommitment": hex32(&receipt.payload_commitment),
        "position": receipt.position.to_string(), "status": 1, "consumedAtBlock": true, "finalityRule": "LOCAL_INSTANT",
        "finality_ref": receipt.finality_ref,
        "chainId": chain.map(|c| c.chain_id().to_string()), "chainViewId": chain.map(|c| hex32(c.chain_view_id())),
        "emitter": chain.map(|c| addr_hex(c.hook())),
        "txHash": chain.map(|c| hex32(c.tx_hash())), "blockNumber": chain.map(|c| c.block_number().to_string()),
        "blockHash": chain.map(|c| hex32(c.block_hash())), "logIndex": chain.map(|c| c.log_index().to_string()),
        "txIndex": receipt.metadata.tx_index.to_string(), "gasUsed": receipt.metadata.gas_used.to_string(),
        "ordinal": receipt.metadata.ordinal.to_string(),
    });
    match &receipt.body {
        ReceiptBody::Swap { seat, token_in, token_out, amount_in, amount_out, previous, new } => {
            value["seat"] = json!(seat);
            value["tokenIn"] = json!(addr_hex(token_in));
            value["tokenOut"] = json!(addr_hex(token_out));
            value["amountIn"] = json!(amount_in.to_string());
            value["amountOut"] = json!(amount_out.to_string());
            value["preReservesObserved"] = previous.to_json();
            value["postReservesObserved"] = new.to_json();
        }
        ReceiptBody::Shock { requested, realized, previous_qty, previous_mgc, new_qty } => {
            value["requestedQty"] = json!(requested.to_string());
            value["realizedQty"] = json!(realized.to_string());
            value["previousQty"] = json!(previous_qty.to_string());
            value["previousMgc"] = json!(previous_mgc.to_string());
            value["newQty"] = json!(new_qty.to_string());
        }
    }
    value
}

fn reconciled_receipt_json(id: &DeploymentIdentity, receipt: &Receipt) -> Value {
    let mut value = receipt_json(receipt);
    value["attemptId"] = json!(hex32(&id.attempt_id));
    value["bindingDigest"] = json!(hex32(&id.deployment_record_digest()));
    value
}

fn tx_from_journal(body: &Value) -> Option<SignedTx> {
    Some(SignedTx {
        signer: parse_hex20(body["signer"].as_str()?)?,
        nonce: u64_field(&body["nonce"])?,
        tx_hash: parse_hex32(body["txHash"].as_str()?)?,
        raw_tx: hex::decode(body["rawTx"].as_str()?.strip_prefix("0x")?).ok()?,
        max_fee_per_gas: body["maxFeePerGas"].as_str()?.parse().ok()?,
        gas_limit: u64_field(&body["gasLimit"])?,
        deadline_block: u64_field(&body["deadlineBlock"])?,
        chain_view_id: parse_hex32(body["chainViewId"].as_str()?)?,
    })
}

fn submitted_body(seq: u32, tx: &SignedTx) -> Value {
    json!({
        "submissionSeq": seq, "signer": addr_hex(&tx.signer), "nonce": tx.nonce.to_string(), "txHash": hex32(&tx.tx_hash),
        "rawTx": format!("0x{}", hex::encode(&tx.raw_tx)), "maxFeePerGas": tx.max_fee_per_gas.to_string(),
        "gasLimit": tx.gas_limit.to_string(), "deadlineBlock": tx.deadline_block.to_string(), "chainViewId": hex32(&tx.chain_view_id),
    })
}

impl<P: SettlementPort> Orchestrator<P> {
    /// TEST AND FIXTURE ONLY. Open an orchestrator, creating the attempt's journal when none exists. It
    /// is limited to fixture ports and produces fixture evidence. Production callers use
    /// `create` (new attempt) and `resume` (recovery).
    #[doc(hidden)]
    pub fn new_for_tests(cfg: Config, port: P) -> Result<Orchestrator<P>, SettleError> {
        Orchestrator::with_journal(cfg, port, Journal::open_for_tests, true)
    }

    /// A new attempt: refused if the attempt already has a journal. ATTEMPT_OPEN binds `Config::first_turn`.
    /// It cannot know that a journal of the attempt existed and was lost: that needs an external anchor
    /// (see `U2_HANDOFF.md`, N-4).
    pub fn create(cfg: Config, port: P) -> Result<Orchestrator<P>, SettleError> {
        Orchestrator::with_journal(cfg, port, Journal::create, false)
    }

    /// Recovery of a started attempt: refused (`JournalError::Missing`) if its journal does not exist, and
    /// (`JournalError::Corrupt`) if its ATTEMPT_OPEN declares another identity or `firstTurn` than `cfg`.
    pub fn resume(cfg: Config, port: P) -> Result<Orchestrator<P>, SettleError> {
        let mut orchestrator = Orchestrator::with_journal(cfg, port, Journal::open_existing, false)?;
        if orchestrator.journal.is_some() && orchestrator.attempt_status() == AttemptStatus::Active {
            orchestrator.check_recovered_ordinal()?;
        }
        Ok(orchestrator)
    }

    fn with_journal(cfg: Config, port: P, open: fn(&std::path::Path, &AttemptHeader) -> Result<Journal, JournalError>, fixture: bool)
        -> Result<Orchestrator<P>, SettleError> {
        let fixture_only = fixture || cfg.policy == ProvenancePolicy::AllowTestDouble;
        if port.governs_swaps() && cfg.mode != MarketMode::UniswapV4Local {
            return Err(SettleError::ExecutionAuthorization("governed swaps require contract settlement mode".into()));
        }
        if cfg.first_turn != cfg.identity.first_turn {
            return Err(SettleError::FirstTurnMismatch { configured: cfg.first_turn, binding: cfg.identity.first_turn });
        }
        if cfg.mode == MarketMode::UniswapV4Local && !cfg.identity.match_domain_is_derived() {
            return Err(SettleError::Derive(DeriveError::Malformed(
                "matchDomain is not MatchDomainV1(chainId, attemptId, scenarioId, rulesetSha256)".into())));
        }
        if cfg.mode == MarketMode::UniswapV4Local {
            if !cfg.schedule.contains_turn(cfg.identity.first_turn) {
                return Err(SettleError::ExecutionAuthorization("firstTurn is outside the scenario".into()));
            }
            cfg.schedule.check_published_root(&cfg.identity, &cfg.identity.shock_schedule_root)
                .map_err(|e| SettleError::ExecutionAuthorization(format!("{e:?}")))?;
            let test_double = port.is_test_double();
            if cfg.engine_start.as_ref().is_some_and(|start| !start.binds(&cfg.identity))
                || (cfg.engine_start.is_none() && !(fixture_only && test_double))
            {
                return Err(SettleError::ExecutionAuthorization("verified Engine start is required for this binding".into()));
            }
            if fixture_only != test_double {
                let detail = if fixture_only { "fixture execution requires a test-double port" }
                    else { "a test-double port requires fixture execution" };
                return Err(SettleError::ExecutionAuthorization(detail.into()));
            }
            port.validate_identity(&cfg.identity).map_err(|error| match error {
                PortError::Rejected(detail) => SettleError::ExecutionAuthorization(detail),
                other => infra(None)(other),
            })?;
        }
        let header = AttemptHeader::from_identity(&cfg.identity).with_first_turn(cfg.identity.first_turn);
        let journal = match cfg.mode {
            MarketMode::NativeReference => None,
            MarketMode::UniswapV4Local => Some(open(&cfg.root, &header)?),
        };
        if let Some(journal) = &journal {
            if let Some(evidence) = (!fixture_only).then(|| port.identity_evidence()).flatten() {
                let path = journal.evidence_dir().join("verified-admission.json");
                let bytes = canon(&evidence);
                match storage::write_once(&path, bytes.as_bytes()) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists
                        && std::fs::read(&path)? == bytes.as_bytes() => {}
                    Err(e) => return Err(e.into()),
                }
            }
            for record in journal.records().iter().filter(|r| r.to == Some(State::Reserved)) {
                let id = record.op_id.as_deref().and_then(parse_hex32).map(OperationId).expect("verified reservation");
                let view = journal.op_view(&id).expect("verified operation");
                if view.op["opType"].as_u64() == Some(agent_capital_identity::OP_SWAP)
                    && port.governs_swaps() != journal.governed_reservation(&id).is_some()
                {
                    return Err(SettleError::ExecutionAuthorization("port differs from the journaled swap authorization mode".into()));
                }
            }
            for record in journal.records().iter().filter(|r| r.to == Some(State::Submitted)) {
                if let (Some(id), Some(tx)) = (record.op_id.as_deref().and_then(parse_hex32), tx_from_journal(&record.body)) {
                    let id = OperationId(id);
                    port.track_submission(&id, &tx).map_err(infra(Some(&id)))?;
                    if record.body.get("authorization").is_some() {
                        port.track_governed_submission(&id, &tx, &record.body).map_err(infra(Some(&id)))?;
                    }
                }
            }
        }
        let start_gate = port.governs_swaps() && !fixture_only;
        Ok(Orchestrator {
            cfg, port, journal, fixture_only, checkpoint: None, phase: TurnPhase::Committed, phases: Vec::new(), ops: BTreeMap::new(),
            start_gate,
        })
    }

    pub fn set_checkpoint(&mut self, checkpoint: CheckpointFn) {
        self.checkpoint = Some(checkpoint);
    }

    /// START gate (U4): from now on `run_turn` in `UniswapV4Local` mode refuses, with
    /// `ExecutionAuthorization` and nothing journaled, a Turn without START_SEALED or whose START shock is
    /// not CONFIRMED_SUCCESS. Without this call `run_turn` behaves as before for Turns without START_SEALED.
    pub fn require_start_gate(&mut self) {
        self.start_gate = true;
    }

    pub fn journal(&self) -> Option<&Journal> {
        self.journal.as_ref()
    }

    pub fn phase(&self) -> TurnPhase {
        self.phase
    }

    /// Phases entered by the last `run_turn`.
    pub fn phase_log(&self) -> &[TurnPhase] {
        &self.phases
    }

    pub fn prepared_op(&self, id: &OperationId) -> Option<MarketOperation> {
        self.ops.get(id).cloned()
    }

    fn j(&mut self) -> &mut Journal {
        self.journal.as_mut().expect("UniswapV4Local mode owns a journal")
    }

    fn jr(&self) -> &Journal {
        self.journal.as_ref().expect("UniswapV4Local mode owns a journal")
    }

    fn enter(&mut self, to: TurnPhase) {
        debug_assert!(self.phase.can_advance(to), "{:?} -> {:?}", self.phase, to);
        self.phase = to;
        self.phases.push(to);
    }

    fn cp(&self, turn: u32, op: Option<&OperationId>, point: MarketCheckpoint) -> Result<(), SettleError> {
        match &self.checkpoint {
            Some(f) if f(&CheckpointEvent { turn, op: op.copied(), point }) => Err(SettleError::Interrupted(point)),
            _ => Ok(()),
        }
    }

    /// Record an integrity failure and end the attempt. Never converted into an Agent rejection.
    fn quarantine(&mut self, op: Option<&OperationId>, reason: QuarantineReason, detail: impl Into<String>) -> SettleError {
        let detail = detail.into();
        let write = |this: &mut Self| -> Result<(), JournalError> {
            if let Some(id) = op {
                if let Some(view) = this.j().op_view(id) {
                    if !view.state.is_terminal() {
                        this.j().transition(id, State::Quarantined, json!({"reasonCode": reason.code(), "evidence": detail}))?;
                    }
                }
            }
            if !this.j().is_closed() {
                this.j().append_turn(RecordKind::AttemptClosed, None, json!({"reasonCode": reason.code(), "evidence": detail}))?;
            }
            Ok(())
        };
        if let Err(error) = write(self) {
            return SettleError::Journal(error);
        }
        self.phase = TurnPhase::Quarantined;
        self.phases.push(TurnPhase::Quarantined);
        SettleError::Quarantined { reason, op: op.copied(), detail }
    }

    fn refuse_if_ended(&self) -> Result<(), SettleError> {
        let j = self.jr();
        if !(j.is_quarantined() || j.is_closed() || j.is_fenced()) {
            return Ok(());
        }
        let reason = j.records().iter().rev().find_map(|r| {
            let code = match r.kind {
                RecordKind::AttemptClosed => r.body["reasonCode"].as_str(),
                RecordKind::OpTransition if r.to == Some(State::Quarantined) => r.body["reasonCode"].as_str(),
                _ => None,
            };
            code.and_then(QuarantineReason::from_code)
        });
        match reason {
            Some(reason) => Err(SettleError::Quarantined { reason, op: None, detail: "the attempt has ended".into() }),
            None => Err(SettleError::Journal(JournalError::AttemptClosed)),
        }
    }

    pub fn attempt_status(&self) -> AttemptStatus {
        match self.journal.as_ref() {
            None => AttemptStatus::Active,
            // A fencing record (operation QUARANTINED, or a close with a reason other than FINISHED) or the
            // fence marker: Fenced, even next to a FINISHED close. Only an unfenced FINISHED close completes.
            Some(j) if j.is_fenced() => AttemptStatus::Fenced,
            Some(j) if j.is_closed() => AttemptStatus::Completed,
            Some(_) => AttemptStatus::Active,
        }
    }

    /// Backing this attempt still holds for unapplied reservations. Zero once the attempt is fenced
    /// or completed: that backing is excluded from every funding computation.
    pub fn spendable_backing(&self) -> u128 {
        if self.attempt_status() != AttemptStatus::Active {
            return 0;
        }
        let Some(journal) = self.journal.as_ref() else { return 0 };
        journal.records().iter()
            .filter(|record| record.to == Some(State::Reserved))
            .filter_map(|record| {
                let id = OperationId(parse_hex32(record.op_id.as_deref()?)?);
                match journal.op_view(&id)?.state {
                    State::Reserved | State::Submitted | State::OutcomeUnknown | State::ConfirmedFailure => {
                        crate::core::dec(&record.body["reservedAmount"]).ok()
                    }
                    _ => None,
                }
            })
            .sum()
    }

    /// Typed refusal: this attempt's backing can never fund a replacement attempt. A fenced or
    /// completed attempt contributes nothing, and an active one keeps its backing for itself.
    pub fn fund_replacement(&self, replacement: Word) -> Result<(), FundingError> {
        if replacement == self.cfg.identity.attempt_id {
            return Err(FundingError::SameAttempt);
        }
        Err(match self.attempt_status() {
            AttemptStatus::Fenced => FundingError::SourceFenced,
            AttemptStatus::Completed => FundingError::SourceCompleted,
            AttemptStatus::Active => FundingError::SourceStillActive,
        })
    }

    /// Plan, settle and commit one Turn. Calling it again after any failure or crash continues from
    /// the journal: that is recovery.
    pub fn run_turn(&mut self, request: &Value) -> Result<CommittedTurn, SettleError> {
        match self.cfg.mode {
            MarketMode::NativeReference => self.native_turn(request),
            MarketMode::UniswapV4Local => self.local_turn(request),
        }
    }

    /// Recover a Turn from its sealed input without asking the caller for it again.
    pub fn resume_turn(&mut self, turn: u32) -> Result<CommittedTurn, SettleError> {
        let path = self.jr().evidence_dir().join(format!("turn-{turn:06}-input.json"));
        let request: Value = serde_json::from_slice(&std::fs::read(path)?).map_err(|e| SettleError::Io(e.to_string()))?;
        self.run_turn(&request)
    }

    /// START gate (U4). Settle the Turn's START phase BEFORE any Agent observation of the Turn is published.
    /// `dry_request` is the exact request of the Engine's all-WAIT dry step. The Engine's pure dry step
    /// computes START; START_SEALED is journaled (the dry input sealed write-once); the scheduled shock, if
    /// any, goes PREPARED -> RESERVED -> SUBMITTED -> CONFIRMED_SUCCESS through the ordinary settlement path;
    /// then G1, the shared ordinal and the post-START RAW and PART reserves are reconciled with the chain.
    /// Calling it again after a crash or failure continues from the journal without a second submission.
    /// The real step of the Turn then goes through `run_turn`, whose plan must derive the identical shock.
    pub fn settle_start(&mut self, dry_request: &Value) -> Result<StartSettled, SettleError> {
        if self.cfg.mode != MarketMode::UniswapV4Local {
            return Err(SettleError::ExecutionAuthorization("settle_start needs UniswapV4Local mode".into()));
        }
        self.phases.clear();
        self.phase = TurnPhase::Committed;
        self.refuse_if_ended()?;
        self.validate_live_identity()?;
        let turn = Self::turn_of(dry_request)?;
        if !self.cfg.schedule.contains_turn(turn) {
            return Err(SettleError::ExecutionAuthorization(format!("Turn {turn} is outside the scenario")));
        }
        if let Some(start) = &self.cfg.engine_start {
            start.check(turn, dry_request).map_err(SettleError::ExecutionAuthorization)?;
        }
        if !is_dry_request(dry_request) {
            return Err(SettleError::ExecutionAuthorization(
                "a START request is the dry step: only WAIT frames and no runtime failure".into()));
        }
        if self.jr().turn_record(RecordKind::FramesSealed, turn).is_some()
            || self.jr().turn_record(RecordKind::TurnCommitted, turn).is_some()
        {
            return Err(SettleError::Continuity { turn, detail: "the Turn's frames are already sealed: its START is closed".into() });
        }
        let input = canon(dry_request);
        let dry_sha = start_input_sha(dry_request);
        let sealed = self.jr().turn_record(RecordKind::StartSealed, turn).cloned();
        if sealed.is_none() {
            self.check_continuity(turn, dry_request)?;
        }
        let view = self.fence_view(None)?;
        self.enter(TurnPhase::TurnOpened);
        if let Some(sealed) = &sealed {
            if sealed["dryInputSha256"] != json!(dry_sha) {
                return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch, "dry request differs from the sealed START"));
            }
        }
        let start = self.derive_start(turn, dry_request, sealed.is_some())?;
        let dry_pools = Pool::ALL.map(|pool| Reserves::from_json(&start.plan.output["state"]["pools"][pool.name()]));
        if !matches!(dry_pools, [Ok(raw), Ok(part)] if [raw, part] == start.post_start) {
            return Err(SettleError::Derive(DeriveError::Malformed("the dry step's pools differ from the post-START pools".into())));
        }
        let digest = start_digest(&start.plan, &start.post_start);
        let prev_digest = hex32(&sha256(&[canon(&dry_request["prevState"]).as_bytes()]));
        let shock_id = start.shock.as_ref().map(|op| op.id.hex());
        match &sealed {
            Some(sealed) => {
                if sealed["startDigest"] != json!(digest) || sealed["shockOpId"] != json!(shock_id)
                    || sealed["prevStateDigest"] != json!(prev_digest)
                {
                    return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch,
                        "the recomputed START differs from START_SEALED"));
                }
            }
            None => {
                // Before START is sealed the slot is unconsumed and the chain equals the prior Engine state.
                self.check_pre_start(start.shock.as_ref(), start.prior)?;
                let path = self.jr().evidence_dir().join(format!("turn-{turn:06}-start-input.json"));
                match storage::write_once(&path, input.as_bytes()) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && std::fs::read(&path)? == input.as_bytes() => {}
                    Err(e) => return Err(e.into()),
                }
                self.j().append_turn(RecordKind::StartSealed, Some(turn), json!({
                    "dryInputSha256": dry_sha, "prevStateDigest": prev_digest, "startDigest": digest,
                    "chainViewId": hex32(&view), "shockOpId": shock_id, "dryPlanDigest": hex32(&start.plan.plan_digest),
                    "postStart": {"RAW": start.post_start[0].to_json(), "PART": start.post_start[1].to_json()},
                }))?;
            }
        }
        if let Some(op) = &start.shock {
            self.port.track_operation(op).map_err(infra(Some(&op.id)))?;
            let json = op.to_json();
            match self.jr().op_view(&op.id).map(|v| v.op.clone()) {
                None => {
                    // The same body fields `register` writes; planDigest and nextStateDigest are the dry plan's.
                    self.j().transition(&op.id, State::Prepared, json!({
                        "op": json, "planDigest": hex32(&start.plan.plan_digest), "planOpIndex": op.plan_index,
                        "prevStateDigest": prev_digest, "nextStateDigest": start.plan.state_digest(), "startDigest": digest,
                    }))?;
                }
                Some(journaled) if journaled == json => {}
                Some(_) => {
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::PlanDigestMismatch,
                        "the journaled START shock differs from the dry plan"));
                }
            }
            self.ops.insert(op.id, op.clone());
            if let Some(record) = self.jr().records().iter().find(|r| r.to == Some(State::Reserved)
                && r.op_id.as_deref() == Some(op.id.hex().as_str()))
            {
                if u64_field(&record.body["ordinal"]) != Some(op.ordinal) {
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::PlanDigestMismatch,
                        "reserved ordinal differs from the plan order"));
                }
            }
        }
        if self.jr().ops_of_turn(turn) != start.shock.iter().map(|op| op.id).collect::<Vec<_>>() {
            return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch,
                "the journal holds operations of the Turn that START does not derive"));
        }
        if let Some(op) = &start.shock {
            // A recovering START whose shock is still only PREPARED re-checks the chain before reserving.
            if sealed.is_some() && self.jr().op_view(&op.id).is_some_and(|v| v.state == State::Prepared) {
                self.check_pre_start(Some(op), start.prior)?;
            }
            self.settle_op(op, turn)?;
        }
        // G1: exactly the scheduled shock log (none for an unscheduled Turn), and it IS the confirmed receipt.
        let logs = self.port.shock_logs(turn..turn + 1).map_err(infra(None))?;
        let scheduled = self.cfg.schedule.scheduled(turn);
        let planned = start.shock.as_ref().and_then(|op| match &op.body {
            OpBody::Shock(shock) => Some((shock, self.jr().op_view(&op.id).and_then(|v| v.receipt.as_ref()))),
            OpBody::Swap(_) => None,
        });
        let gate = gate_g1_start(turn, scheduled, planned.map(|(shock, _)| shock), &logs)
            .and_then(|()| match planned {
                Some((shock, receipt)) => shock_log_is_the_receipt(turn, shock, receipt, &logs),
                None => Ok(()),
            });
        if let Err(error) = gate {
            return Err(self.quarantine(None, QuarantineReason::ShockGateFailed, format!("{error:?}")));
        }
        // The chain's books are the post-START pools before any observation is built.
        for (pool, expected) in Pool::ALL.into_iter().zip(start.post_start) {
            let actual = self.port.reserves(pool).map_err(infra(None))?;
            if actual != expected {
                return Err(self.quarantine(None, QuarantineReason::ReserveDivergence,
                    format!("{} chain {actual:?} post-START {expected:?}", pool.name())));
            }
        }
        // One ordinal sequence shared by shocks and swaps: the START shock consumed exactly its own.
        let committed = self.prior_committed_operations(turn);
        self.require_ordinal(committed + start.shock.iter().count() as u64, None)?;
        let shock_tx = start.shock.as_ref().and_then(|op| {
            let view = self.jr().op_view(&op.id)?;
            view.receipt.as_ref().and_then(|r| r["txHash"].as_str())
                .or_else(|| view.last_submitted.as_ref().and_then(|s| s["txHash"].as_str()))
                .and_then(parse_hex32)
        });
        self.enter(TurnPhase::StartSettled);
        Ok(StartSettled { turn, shock_op: start.shock.as_ref().map(|op| op.id), shock_tx, post_start: start.post_start })
    }

    /// The pure dry step and its START: only a shock may be derived (a swap means the request is not dry).
    fn derive_start(&mut self, turn: u32, dry_request: &Value, sealed: bool) -> Result<StartPlan, SettleError> {
        let plan = TurnPlan::new(turn, self.step(dry_request)?).map_err(SettleError::Derive)?;
        let prior = &dry_request["prevState"]["pools"];
        let raw = Reserves::from_json(&prior["RAW"]).map_err(SettleError::Derive)?;
        let part = Reserves::from_json(&prior["PART"]).map_err(SettleError::Derive)?;
        if turn == self.cfg.identity.first_turn && [raw, part] != self.cfg.identity.genesis() {
            return Err(self.quarantine(None, QuarantineReason::ReserveDivergence,
                "Engine start reserves differ from the V2 genesis reserves"));
        }
        let committed = self.prior_committed_operations(turn);
        let ops = match derive_operations_from(&plan, self.cfg.schedule.scheduled(turn), &self.cfg.identity, committed, raw.mgc) {
            Ok(ops) => ops,
            Err(e @ (DeriveError::UnscheduledShock | DeriveError::MissingShock | DeriveError::DuplicateShock
                | DeriveError::OutOfOrderShock | DeriveError::ShockMismatch { .. })) => {
                return Err(self.quarantine(None, QuarantineReason::ShockGateFailed, format!("{e:?}")));
            }
            Err(e) if sealed => {
                return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch,
                    format!("the sealed START no longer derives its operation: {e:?}")));
            }
            Err(e) => return Err(SettleError::Derive(e)),
        };
        if ops.iter().any(|op| !op.is_shock()) {
            return Err(SettleError::ExecutionAuthorization("the START dry step derives a swap".into()));
        }
        let shock = ops.into_iter().next();
        let post_start = post_start_pools([raw, part], shock.as_ref());
        Ok(StartPlan { plan, shock, prior: [raw, part], post_start })
    }

    /// Before the START shock is reserved: its slot is unconsumed and the chain equals the prior Engine state.
    fn check_pre_start(&mut self, shock: Option<&MarketOperation>, prior: [Reserves; 2]) -> Result<(), SettleError> {
        if let Some(op) = shock {
            self.port.track_operation(op).map_err(infra(Some(&op.id)))?;
            self.check_unjournaled(op)?;
        }
        for (pool, expected) in Pool::ALL.into_iter().zip(prior) {
            let actual = self.port.reserves(pool).map_err(infra(None))?;
            if actual != expected {
                return Err(self.quarantine(None, QuarantineReason::ReserveDivergence,
                    format!("{} chain {actual:?} engine {expected:?} before START", pool.name())));
            }
        }
        Ok(())
    }

    /// A Turn with START_SEALED: the real plan must continue the sealed START exactly (prior state, START
    /// events, post-START pools, the identical shock operation) and the START shock must be confirmed.
    /// Returns the post-START pools, against which the Turn's swaps are checked.
    fn check_real_against_start(&mut self, turn: u32, request: &Value, plan: &TurnPlan, ops: &[MarketOperation],
        start: &Value) -> Result<[Reserves; 2], SettleError> {
        let mismatch = |this: &mut Self, op: Option<&OperationId>, detail: &str| {
            Err(this.quarantine(op, QuarantineReason::PlanDigestMismatch, detail))
        };
        if start["prevStateDigest"] != json!(hex32(&sha256(&[canon(&request["prevState"]).as_bytes()]))) {
            return mismatch(self, None, "the request does not continue the state START_SEALED was sealed on");
        }
        let shock = ops.iter().find(|op| op.is_shock());
        if start["shockOpId"] != json!(shock.map(|op| op.id.hex())) {
            return mismatch(self, None, "the real plan's shock is not the operation START_SEALED names");
        }
        if let Some(op) = shock {
            if self.jr().op_view(&op.id).is_some_and(|view| view.op != op.to_json()) {
                return mismatch(self, Some(&op.id), "the real plan's shock differs from the journaled START shock");
            }
        }
        let prior = &request["prevState"]["pools"];
        let prior = [Reserves::from_json(&prior["RAW"]).map_err(SettleError::Derive)?,
            Reserves::from_json(&prior["PART"]).map_err(SettleError::Derive)?];
        let post_start = post_start_pools(prior, shock);
        if start["startDigest"] != json!(start_digest(plan, &post_start)) {
            return mismatch(self, None, "the real plan's START differs from START_SEALED");
        }
        if let Some(op) = shock {
            if !self.jr().op_view(&op.id).is_some_and(|view| matches!(view.state, State::ConfirmedSuccess | State::Applied)) {
                return Err(SettleError::ExecutionAuthorization(format!(
                    "Turn {turn}: the START shock is not confirmed; call settle_start before run_turn")));
            }
        }
        Ok(post_start)
    }

    fn step(&self, request: &Value) -> Result<Value, SettleError> {
        economy_engine::step(request).map_err(|e| SettleError::Engine { code: e.code.to_string(), reason: e.reason })
    }

    fn native_turn(&mut self, request: &Value) -> Result<CommittedTurn, SettleError> {
        let turn = Self::turn_of(request)?;
        let plan = TurnPlan::new(turn, self.step(request)?).map_err(SettleError::Derive)?;
        Ok(CommittedTurn {
            turn, state_digest: plan.state_digest().to_string(), plan_digest: plan.plan_digest, application_id: [0; 32],
            op_ids: Vec::new(), evidence: ExecutionEvidence::NativeReference, output: plan.output,
        })
    }

    /// The Turn being played. Checked: `turn + 1` must also be representable, because shock-log ranges
    /// use it. An unrepresentable Turn is an Engine-invalid request (the Engine bounds turns far lower).
    fn turn_of(request: &Value) -> Result<u32, SettleError> {
        dec_u32(&request["prevState"]["turn"]).and_then(|t| t.checked_add(1)).filter(|t| t.checked_add(1).is_some())
            .ok_or_else(|| SettleError::Engine { code: "SCHEMA".into(), reason: "prevState.turn is not a playable Turn".into() })
    }

    fn local_turn(&mut self, request: &Value) -> Result<CommittedTurn, SettleError> {
        self.phases.clear();
        self.phase = TurnPhase::Committed;
        self.refuse_if_ended()?;
        self.validate_live_identity()?;
        let turn = Self::turn_of(request)?;
        if !self.cfg.schedule.contains_turn(turn) {
            return Err(SettleError::ExecutionAuthorization(format!("Turn {turn} is outside the scenario")));
        }
        if let Some(start) = &self.cfg.engine_start {
            start.check(turn, request).map_err(SettleError::ExecutionAuthorization)?;
        }
        let start = self.jr().turn_record(RecordKind::StartSealed, turn).cloned();
        if self.start_gate && start.is_none() {
            return Err(SettleError::ExecutionAuthorization(format!(
                "Turn {turn} has no START_SEALED: settle_start must settle its START before observations and run_turn")));
        }
        let input = canon(request);
        let input_sha = hex32(&sha256(&[b"market-input/v1", input.as_bytes()]));
        let sealed = self.jr().turn_record(RecordKind::FramesSealed, turn).cloned();
        if sealed.is_none() {
            self.check_continuity(turn, request)?;
        }
        // A Turn already committed is only re-verified: the chain has legitimately moved on since.
        let replay = self.jr().turn_record(RecordKind::TurnCommitted, turn).is_some();
        // Chain-view fence: every run, resume and retry happens on the attempt's journaled chain view.
        let view = self.fence_view(None)?;
        self.enter(TurnPhase::TurnOpened);

        if let Some(sealed) = &sealed {
            if sealed["inputSha256"] != json!(input_sha) {
                return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch, "request differs from the sealed frames"));
            }
        }
        // The Engine step is pure: running it before sealing journals nothing for an invalid request.
        let plan = TurnPlan::new(turn, self.step(request)?).map_err(SettleError::Derive)?;
        // The operations are derived before sealing too: a derivation error leaves no sealed, uncommittable
        // Turn behind. A Turn that is already sealed and no longer derives is quarantined.
        let prior = &request["prevState"]["pools"];
        let raw = Reserves::from_json(&prior["RAW"]).map_err(SettleError::Derive)?;
        if turn == self.cfg.identity.first_turn {
            let part = Reserves::from_json(&prior["PART"]).map_err(SettleError::Derive)?;
            if [raw, part] != self.cfg.identity.genesis() {
                return Err(self.quarantine(None, QuarantineReason::ReserveDivergence,
                    "Engine start reserves differ from the V2 genesis reserves"));
            }
        }
        let committed = self.prior_committed_operations(turn);
        let ops = match derive_operations_from(&plan, self.cfg.schedule.scheduled(turn), &self.cfg.identity,
            committed, raw.mgc)
        {
            Ok(ops) => ops,
            Err(e @ (DeriveError::UnscheduledShock | DeriveError::MissingShock | DeriveError::DuplicateShock
                | DeriveError::OutOfOrderShock | DeriveError::ShockMismatch { .. })) => {
                return Err(self.quarantine(None, QuarantineReason::ShockGateFailed, format!("{e:?}")));
            }
            Err(e) if sealed.is_some() => {
                return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch,
                    format!("the sealed Turn no longer derives its operations: {e:?}")));
            }
            Err(e) => return Err(SettleError::Derive(e)),
        };
        // START gate: a Turn whose START is sealed continues it exactly, and its shock is already confirmed.
        let post_start = match &start {
            Some(start) => Some(self.check_real_against_start(turn, request, &plan, &ops, start)?),
            None => None,
        };
        let start_shock = start.as_ref().and_then(|s| s["shockOpId"].as_str()).and_then(parse_hex32).map(OperationId);

        // FramesSealed: the exact inputs of the real step are durable before any operation exists.
        match sealed {
            Some(_) => {}
            None => {
                let path = self.jr().evidence_dir().join(format!("turn-{turn:06}-input.json"));
                match storage::write_once(&path, input.as_bytes()) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && std::fs::read(&path)? == input.as_bytes() => {}
                    Err(e) => return Err(e.into()),
                }
                let prev_digest = hex32(&sha256(&[canon(&request["prevState"]).as_bytes()]));
                self.j().append_turn(RecordKind::FramesSealed, Some(turn), json!({
                    "inputSha256": input_sha, "frames": request["agentInputs"], "payloadBytes": request["agentInputPayloadBytes"],
                    "runtimeFailureObservations": request["runtimeFailureObservations"],
                    "scenarioContext": request["scenarioContext"], "prevStateDigest": prev_digest,
                    "chainViewId": hex32(&view),
                }))?;
            }
        }
        self.enter(TurnPhase::FramesSealed);

        // PlanComputed: the unchanged Engine decides everything economic.
        match self.jr().turn_record(RecordKind::PlanComputed, turn).cloned() {
            Some(sealed) => {
                if sealed["planDigest"] != json!(hex32(&plan.plan_digest)) {
                    return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch, "recomputed plan differs from the journaled plan"));
                }
            }
            None => {
                self.j().append_turn(RecordKind::PlanComputed, Some(turn), json!({
                    "planDigest": hex32(&plan.plan_digest), "stateDigest": plan.state_digest(),
                }))?;
            }
        }
        self.enter(TurnPhase::PlanComputed);

        self.register(request, turn, &plan, &ops)?;

        // Before any operation of the Turn is submitted the chain must equal the prior Engine state.
        // A RESERVED operation may already be on the chain (see `adopt_existing`), so only a Turn whose
        // operations are all still PREPARED can be compared with the prior Engine state. With START_SEALED the
        // confirmed START shock is excluded and the chain is compared with the post-START pools instead.
        let untouched = !replay && ops.iter().filter(|op| Some(op.id) != start_shock)
            .all(|op| self.jr().op_view(&op.id).is_some_and(|v| v.state == State::Prepared));
        if untouched {
            for op in ops.iter().filter(|op| Some(op.id) != start_shock) {
                self.check_unjournaled(op)?;
            }
            for (index, pool) in Pool::ALL.into_iter().enumerate() {
                let expected = match post_start {
                    Some(pools) => pools[index],
                    None => Reserves::from_json(&request["prevState"]["pools"][pool.name()]).map_err(SettleError::Derive)?,
                };
                let actual = self.port.reserves(pool).map_err(infra(None))?;
                if actual != expected {
                    return Err(self.quarantine(None, QuarantineReason::ReserveDivergence,
                        format!("{} chain {actual:?} engine {expected:?}", pool.name())));
                }
            }
        }

        self.enter(TurnPhase::Settling);
        for op in &ops {
            self.settle_op(op, turn)?;
        }
        self.enter(TurnPhase::AllConfirmed);
        self.pre_commit_gates(turn, &plan, replay)?;
        if !replay {
            self.require_ordinal(committed + ops.len() as u64, None)?;
        }
        self.apply(request, turn, &plan, &ops)
    }

    /// The attempt's chain view: fixed by its first contact with the chain (the first START_SEALED or FRAMES_SEALED, or,
    /// for a journal without one, the first SUBMITTED record).
    fn validate_live_identity(&mut self) -> Result<(), SettleError> {
        match self.port.validate_identity(&self.cfg.identity) {
            Ok(()) => Ok(()),
            Err(PortError::Rejected(detail)) => Err(self.quarantine(None, QuarantineReason::ChainViewInconsistent, detail)),
            Err(error) => Err(infra(None)(error)),
        }
    }

    fn attempt_view(&self) -> Option<Value> {
        self.jr().records().iter().find_map(|r| match r.kind {
            RecordKind::StartSealed | RecordKind::FramesSealed => r.body.get("chainViewId").filter(|v| v.is_string()).cloned(),
            RecordKind::OpTransition if r.to == Some(State::Submitted) => {
                r.body.get("chainViewId").filter(|v| v.is_string()).cloned()
            }
            _ => None,
        })
    }

    /// Read the port's chain view and require it to be the attempt's. An unreachable port is class B
    /// (nothing changes); a different view (node reset, other chain) quarantines before anything is
    /// signed, broadcast or committed. A torn SUBMITTED tail is only ever treated as "not broadcast"
    /// after this check has passed.
    fn fence_view(&mut self, op: Option<&OperationId>) -> Result<Word, SettleError> {
        let current = self.port.chain_view_id().map_err(infra(op))?;
        if let Some(expected) = self.attempt_view() {
            if expected != json!(hex32(&current)) {
                return Err(self.quarantine(op, QuarantineReason::ChainViewMismatch,
                    format!("the port's chain view {} is not the attempt's {expected}", hex32(&current))));
            }
        }
        Ok(current)
    }

    /// Every SUBMITTED record is on the attempt's chain view. Called after signing and before the
    /// SUBMITTED write: the port's view is read again (a node replaced while the operation was being
    /// signed) and the signed transaction must carry that same view. Otherwise nothing is journaled or
    /// broadcast and the attempt is quarantined.
    fn require_attempt_view(&mut self, op: &MarketOperation, tx: &SignedTx) -> Result<(), SettleError> {
        let current = self.fence_view(Some(&op.id))?;
        let expected = self.attempt_view().unwrap_or_else(|| json!(hex32(&current)));
        if tx.chain_view_id != current || json!(hex32(&tx.chain_view_id)) != expected {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewMismatch,
                format!("the transaction is signed for chain view {}, the attempt's is {expected}", hex32(&tx.chain_view_id))));
        }
        Ok(())
    }

    /// A new Turn must continue the committed ledger: no earlier Turn may be open (sealed but not
    /// committed), the Turn number is the next one, and the prior state is byte-for-byte the state
    /// the last checkpoint committed. Otherwise a predicted, unconfirmed result could become the base
    /// of a later commit. Refused before anything is journaled.
    fn check_continuity(&self, turn: u32, request: &Value) -> Result<(), SettleError> {
        let j = self.jr();
        let refuse = |detail: String| Err(SettleError::Continuity { turn, detail });
        let sealed_turns = j.records().iter().filter(|r| r.kind == RecordKind::FramesSealed).filter_map(|r| r.turn);
        if let Some(open) = sealed_turns.into_iter().find(|t| j.turn_record(RecordKind::TurnCommitted, *t).is_none()) {
            return refuse(format!("Turn {open} is sealed but not committed"));
        }
        let last = j.records().iter().filter(|r| r.kind == RecordKind::TurnCommitted).filter_map(|r| r.turn).max();
        let Some(last) = last else {
            // Nothing committed: only the attempt's first Turn may start it (a recreated journal is not a
            // licence to continue mid-attempt).
            if turn != self.cfg.identity.first_turn {
                return refuse(format!("no Turn is committed and the attempt starts at Turn {}", self.cfg.first_turn));
            }
            return Ok(());
        };
        if turn != last + 1 {
            return refuse(format!("the last committed Turn is {last}"));
        }
        let record = j.turn_record(RecordKind::TurnCommitted, last).expect("present");
        let prior = hex32(&sha256(&[canon(&request["prevState"]).as_bytes()]));
        if record["committedStateSha256"] != json!(prior) {
            return refuse(format!("the prior state is not the state committed by Turn {last}"));
        }
        // The Engine's other inter-Turn cursor: the event sequence continues from the committed events.
        if record["nextLastEventSequence"].is_null() || record["nextLastEventSequence"] != request["lastEventSequence"] {
            return refuse(format!("lastEventSequence is not the one committed by Turn {last}"));
        }
        // The previous Turn's ledger publication must exist and be the one TURN_COMMITTED recorded.
        let app = record["applicationId"].as_str().unwrap_or("").trim_start_matches("0x");
        let path = j.dir().join("turn").join(format!("{last:06}-{app}.checkpoint"));
        let published = std::fs::read(&path).ok().map(|bytes| json!(hex32(&sha256(&[&bytes]))));
        if record["checkpointSha256"].is_null() || published.as_ref() != Some(&record["checkpointSha256"]) {
            return refuse(format!("the Turn {last} checkpoint is missing or differs from TURN_COMMITTED (replay Turn {last})"));
        }
        Ok(())
    }

    /// One PREPARED record per planned operation, in plan order; a recovering run checks the
    /// journaled operations equal the re-derived ones.
    fn register(&mut self, request: &Value, turn: u32, plan: &TurnPlan, ops: &[MarketOperation]) -> Result<(), SettleError> {
        let prev_digest = hex32(&sha256(&[canon(&request["prevState"]).as_bytes()]));
        for op in ops {
            self.port.track_operation(op).map_err(infra(Some(&op.id)))?;
            let json = op.to_json();
            match self.jr().op_view(&op.id).map(|v| v.op.clone()) {
                None => {
                    self.j().transition(&op.id, State::Prepared, json!({
                        "op": json, "planDigest": hex32(&plan.plan_digest), "planOpIndex": op.plan_index,
                        "prevStateDigest": prev_digest, "nextStateDigest": plan.state_digest(),
                    }))?;
                }
                Some(journaled) if journaled == json => {}
                Some(_) => {
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::PlanDigestMismatch, "journaled operation differs from the plan"));
                }
            }
            self.ops.insert(op.id, op.clone());
        }
        for op in ops {
            if let Some(record) = self.jr().records().iter().find(|r| r.to == Some(State::Reserved)
                && r.op_id.as_deref() == Some(op.id.hex().as_str()))
            {
                if u64_field(&record.body["ordinal"]) != Some(op.ordinal) {
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::PlanDigestMismatch,
                        "reserved ordinal differs from the plan order"));
                }
            }
        }
        let journaled = self.jr().ops_of_turn(turn);
        if journaled != ops.iter().map(|o| o.id).collect::<Vec<_>>() {
            return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch, "the journal holds operations the plan does not derive"));
        }
        Ok(())
    }

    fn settle_op(&mut self, op: &MarketOperation, turn: u32) -> Result<(), SettleError> {
        let mut just_broadcast = false;
        loop {
            let state = self.jr().op_view(&op.id).expect("registered").state;
            match state {
                State::Applied | State::ConfirmedSuccess => return Ok(()),
                State::Released | State::Quarantined => {
                    return Err(SettleError::Quarantined {
                        reason: QuarantineReason::JournalCorrupt, op: Some(op.id), detail: format!("operation is {state:?}"),
                    });
                }
                State::Prepared => {
                    self.cp(turn, Some(&op.id), MarketCheckpoint::BeforeReserve)?;
                    self.reserve(op, turn)?;
                }
                State::Reserved => {
                    if self.port.governs_swaps() && !op.is_shock() {
                        self.submit_governed(op, turn)?;
                    } else if !self.adopt_existing(op)? {
                        self.submit(op, turn, true)?;
                    }
                    just_broadcast = true;
                }
                State::Submitted | State::OutcomeUnknown => {
                    let result = if self.jr().governed_reservation(&op.id).is_some() {
                        self.resolve_governed(op, turn, just_broadcast)?
                    } else {
                        self.resolve(op, turn, just_broadcast)?
                    };
                    if let Resolved::Rebroadcast = result {
                        just_broadcast = true;
                    }
                }
                State::ConfirmedFailure => {
                    if self.jr().governed_reservation(&op.id).is_some()
                        && self.jr().op_view(&op.id).and_then(|view| view.failure_class) == Some(FailureClass::B)
                    {
                        self.submit_governed(op, turn)?;
                    } else {
                        self.after_failure(op, turn, false)?;
                    }
                    just_broadcast = true;
                }
            }
        }
    }

    /// Whatever the chain shows for an operation the journal has not submitted is a violation.
    fn check_unjournaled(&mut self, op: &MarketOperation) -> Result<(), SettleError> {
        match self.port.lookup(&op.id).map_err(infra(Some(&op.id)))? {
            Lookup::NotSeen | Lookup::Reverted(_) => Ok(()),
            Lookup::Pending | Lookup::Confirmed(_) => Err(self.quarantine(Some(&op.id), QuarantineReason::UnjournaledSubmission,
                "the slot is pending or consumed but the journal never submitted it")),
            Lookup::Inconsistent(why) => Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent, why)),
        }
    }

    /// The pool on chain must equal the operation's planned pre-state; otherwise quarantine.
    fn check_pre_state(&mut self, op: &MarketOperation) -> Result<Reserves, SettleError> {
        let chain = self.port.reserves(op.pool()).map_err(infra(Some(&op.id)))?;
        let matches = match &op.body {
            OpBody::Swap(s) => chain == s.previous,
            OpBody::Shock(s) => chain == (Reserves { qty: s.previous_qty, mgc: s.previous_mgc }),
        };
        if !matches {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ReserveDivergence,
                format!("chain {chain:?} does not equal the planned pre-state")));
        }
        Ok(chain)
    }

    fn reserve(&mut self, op: &MarketOperation, turn: u32) -> Result<(), SettleError> {
        self.check_unjournaled(op)?;
        let chain = self.check_pre_state(op)?;
        let (asset, amount) = op.reservation();
        let ordinal = self.jr().settled_on_pool(op.pool().name());
        let authorization = if self.port.governs_swaps() && !op.is_shock() {
            self.port.governed_request(op).map_err(infra(Some(&op.id)))?.reservation()
        } else {
            Value::Null
        };
        self.j().transition(&op.id, State::Reserved, json!({
            "reservedAsset": asset, "reservedAmount": amount.to_string(), "ordinal": op.ordinal.to_string(),
            "expectedReserveRevision": {"poolOrdinal": ordinal, "preReserves": chain.to_json()},
            "fundingRef": format!("journal-only:{}", op.id.hex()), "authorizationRef": authorization,
        }))?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::AfterReserve)
    }

    /// The journal says RESERVED but the chain may already hold the operation: a crash after the
    /// broadcast and before the SUBMITTED record was durable, or an RPC call that timed out. The
    /// operation id is the idempotency key, so look it up before signing anything. A pending or
    /// consumed slot is adopted (SUBMITTED recovered by lookup) and reconciled; nothing is signed,
    /// broadcast or released. Returns false when the slot is unseen and a fresh submission is due.
    fn adopt_existing(&mut self, op: &MarketOperation) -> Result<bool, SettleError> {
        let mined = match self.port.lookup(&op.id).map_err(infra(Some(&op.id)))? {
            Lookup::NotSeen => return Ok(false),
            Lookup::Pending => None,
            Lookup::Confirmed(receipt) => Some(receipt),
            Lookup::Reverted(_) => {
                return Err(self.quarantine(Some(&op.id), QuarantineReason::UnjournaledSubmission,
                    "the chain holds a failed transaction for an operation the journal never submitted"));
            }
            Lookup::Inconsistent(why) => return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent, why)),
        };
        let view = match self.port.chain_view_id() {
            Ok(view) => hex32(&view),
            Err(error) => return Err(self.unknown_before_submitted(op, error)),
        };
        if let Some(expected) = self.attempt_view().filter(|expected| *expected != json!(view)) {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewMismatch,
                format!("the operation was found on chain view {view}, the attempt's is {expected}")));
        }
        self.record_adopted_submission(op, &view, mined.as_ref())?;
        Ok(true)
    }

    fn record_adopted_submission(&mut self, op: &MarketOperation, view: &str, receipt: Option<&Receipt>) -> Result<(), SettleError> {
        let mut reconciled = Value::Null;
        let mut found = Value::Null;
        if let Some(receipt) = receipt {
            self.check_provenance_policy(op, receipt)?;
            self.verify_operation_receipt(op, receipt.clone())?;
            if let Provenance::Chain(chain) = receipt.provenance() {
                if hex32(chain.chain_view_id()) != view {
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewMismatch,
                        "the recovered receipt was read from another chain view"));
                }
                found = json!(hex32(chain.tx_hash()));
                self.check_transaction_owner(op, found.as_str().expect("encoded hash"))?;
                let id = &self.cfg.identity;
                reconciled = reconciled_receipt_json(id, receipt);
            }
        }
        let seq = self.jr().op_view(&op.id).expect("registered").submissions + 1;
        let mut body = json!({
            "submissionSeq": seq, "signer": Value::Null, "nonce": Value::Null, "txHash": found, "rawTx": Value::Null,
            "maxFeePerGas": Value::Null, "gasLimit": Value::Null, "chainViewId": view,
            "recoveredByLookup": true, "deadlineBlock": Value::Null,
        });
        if !reconciled.is_null() { body["reconciledReceipt"] = reconciled; }
        self.j().transition(&op.id, State::Submitted, body)?;
        Ok(())
    }

    fn unknown_before_submitted(&self, op: &MarketOperation, error: PortError) -> SettleError {
        SettleError::Infrastructure { op: Some(op.id), detail: error.to_string() }
    }

    fn prior_committed_operations(&self, turn: u32) -> u64 {
        self.jr().records().iter().filter(|r| r.to == Some(State::Prepared))
            .filter_map(|r| parse_hex32(r.op_id.as_deref()?).map(OperationId))
            .filter(|id| self.jr().op_view(id).is_some_and(|v| v.turn < turn &&
                self.jr().turn_record(RecordKind::TurnCommitted, v.turn).is_some())).count() as u64
    }

    /// A fresh port has no plan to correlate a receipt when no signed transaction was journaled,
    /// including a recovered hash whose signed bytes were unavailable.
    /// Reconstruct the one outstanding operation from the sealed input before asking it for evidence.
    fn track_recovery_operation(&mut self, id: OperationId, ordinal: u64) -> Result<(), SettleError> {
        let view = self.jr().op_view(&id).expect("outstanding operation");
        let turn = view.turn;
        // A START shock is reconstructed from the sealed dry input of START_SEALED (no frames exist yet).
        if let Some(start) = self.jr().turn_record(RecordKind::StartSealed, turn).filter(|s| s["shockOpId"] == json!(id.hex())).cloned() {
            let journaled = view.op.clone();
            let path = self.jr().evidence_dir().join(format!("turn-{turn:06}-start-input.json"));
            let dry: Value = serde_json::from_slice(&std::fs::read(path)?).map_err(|e| SettleError::Io(e.to_string()))?;
            if start["dryInputSha256"] != json!(start_input_sha(&dry)) {
                return Err(self.quarantine(Some(&id), QuarantineReason::PlanDigestMismatch, "recovery START input differs from START_SEALED"));
            }
            let derived = self.derive_start(turn, &dry, true)?;
            let digest = start_digest(&derived.plan, &derived.post_start);
            if let Some(op) = derived.shock.filter(|op| op.id == id && op.ordinal == ordinal && op.to_json() == journaled) {
                if start["startDigest"] == json!(digest) {
                    return self.port.track_operation(&op).map_err(infra(Some(&id)));
                }
            }
            return Err(self.quarantine(Some(&id), QuarantineReason::PlanDigestMismatch, "recovery START shock differs from START_SEALED"));
        }
        let path = self.jr().evidence_dir().join(format!("turn-{turn:06}-input.json"));
        let request: Value = serde_json::from_slice(&std::fs::read(path)?).map_err(|e| SettleError::Io(e.to_string()))?;
        let sealed_input = hex32(&sha256(&[b"market-input/v1", canon(&request).as_bytes()]));
        if self.jr().turn_record(RecordKind::FramesSealed, turn).map(|r| &r["inputSha256"])
            != Some(&json!(sealed_input))
        {
            return Err(self.quarantine(Some(&id), QuarantineReason::PlanDigestMismatch, "recovery input differs from sealed frames"));
        }
        let plan = TurnPlan::new(turn, self.step(&request)?).map_err(SettleError::Derive)?;
        let raw = Reserves::from_json(&request["prevState"]["pools"]["RAW"]).map_err(SettleError::Derive)?;
        let matches_plan = self.jr().turn_record(RecordKind::PlanComputed, turn).map(|r| &r["planDigest"])
            == Some(&json!(hex32(&plan.plan_digest)));
        let operations = derive_operations_from(&plan, self.cfg.schedule.scheduled(turn), &self.cfg.identity,
            self.prior_committed_operations(turn), raw.mgc).map_err(SettleError::Derive)?;
        if let Some(op) = operations.iter().find(|op| op.id == id && op.ordinal == ordinal && op.to_json() == view.op) {
            if matches_plan {
                return self.port.track_operation(op).map_err(infra(Some(&id)));
            }
        }
        Err(self.quarantine(Some(&id), QuarantineReason::PlanDigestMismatch, "recovery operation differs from sealed plan"))
    }

    fn check_recovered_ordinal(&mut self) -> Result<(), SettleError> {
        self.fence_view(None)?;
        let records = self.jr().records();
        let confirmed = records.iter().filter(|r| r.to == Some(State::ConfirmedSuccess)).count() as u64;
        let actual = self.port.last_ordinal().map_err(infra(None))?;
        if actual == confirmed {
            return Ok(());
        }
        if confirmed.checked_add(1) == Some(actual) {
            let outstanding = records.iter().filter(|r| r.to == Some(State::Reserved)).find_map(|r| {
                let id = OperationId(parse_hex32(r.op_id.as_deref()?)?);
                let state = self.jr().op_view(&id)?.state;
                (matches!(state, State::Reserved | State::Submitted | State::OutcomeUnknown)
                    && u64_field(&r.body["ordinal"]) == Some(actual)).then_some(id)
            });
            if let Some(id) = outstanding {
                let view = self.jr().op_view(&id).expect("outstanding operation");
                let state = view.state;
                let governed = self.jr().governed_reservation(&id).is_some();
                let needs_plan = governed || view.state == State::Reserved || view.last_submitted.as_ref().is_some_and(|sub|
                    sub["recoveredByLookup"] == true && sub["rawTx"].is_null());
                if needs_plan && !self.fixture_only {
                    self.track_recovery_operation(id, actual)?;
                }
                // A governed receipt can be mined and still be missing terminal evidence.
                // Advance only to reconciliation of this outstanding operation.
                if governed && matches!(state, State::Submitted | State::OutcomeUnknown) {
                    return Ok(());
                }
                if matches!(self.port.lookup(&id).map_err(infra(Some(&id)))?,
                    Lookup::Confirmed(receipt) if receipt.metadata.ordinal == actual && receipt.op_id == id)
                    || self.port.has_mined_submission(&id, actual).map_err(infra(Some(&id)))?
                {
                    return Ok(()); // resolve/adopt will verify this receipt before the next signature.
                }
            }
        }
        Err(self.quarantine(None, QuarantineReason::UnjournaledSubmission,
            format!("custodian lastOrdinal {actual}; recovered journal confirms {confirmed}")))
    }

    fn require_ordinal(&mut self, expected: u64, op: Option<&OperationId>) -> Result<(), SettleError> {
        let actual = self.port.last_ordinal().map_err(infra(op))?;
        if actual == expected {
            return Ok(());
        }
        Err(self.quarantine(op, QuarantineReason::UnjournaledSubmission,
            format!("custodian lastOrdinal {actual}; journal expects {expected}")))
    }

    /// Verify all prior slots and any journaled START shock before authorizing another transaction.
    fn check_shocks_before_signing(&mut self, op: &MarketOperation) -> Result<(), SettleError> {
        let turn = op.turn();
        let logs = self.port.shock_logs(0..u32::MAX).map_err(infra(Some(&op.id)))?;
        let prior: Vec<_> = logs.iter().filter(|log| log.turn < turn).cloned().collect();
        let prior_schedule = self.cfg.schedule.window(self.cfg.identity.first_turn, turn - 1);
        let validate = || {
            gate_g3_finish(&prior_schedule, &prior)?;
            for log in &prior {
                let mut first_swap = None;
                let mut shock_position = None;
                for id in self.jr().ops_of_turn(log.turn) {
                    let view = self.jr().op_view(&id).expect("registered operation");
                    let position = view.receipt.as_ref().and_then(|r| u64_field(&r["position"]));
                    if view.op["opType"] == 1 {
                        first_swap = first_swap.into_iter().chain(position).min();
                    } else {
                        shock_position = position;
                    }
                }
                gate_g2_precommit(log.turn, prior_schedule.scheduled(log.turn), &prior, first_swap)?;
                if shock_position != Some(log.position) {
                    return Err(ShockGateError::Mismatch { turn: log.turn, field: "position" });
                }
            }
            if let Some(early) = logs.iter().find(|log| log.turn > turn) {
                return Err(ShockGateError::Unscheduled { turn: early.turn });
            }
            let current: Vec<_> = logs.iter().filter(|log| log.turn == turn).cloned().collect();
            let plan = self.jr().ops_of_turn(turn).into_iter().find_map(|id| match &self.ops.get(&id)?.body {
                OpBody::Shock(shock) => Some((shock, self.jr().op_view(&id)?.receipt.as_ref())),
                OpBody::Swap(_) => None,
            });
            if let Some((shock, Some(receipt))) = plan {
                gate_g1_start(turn, self.cfg.schedule.scheduled(turn), Some(shock), &current)?;
                shock_log_is_the_receipt(turn, shock, Some(receipt), &current)?;
                if prior.iter().any(|log| log.position >= current[0].position) {
                    return Err(ShockGateError::OutOfOrder { turn });
                }
            } else if !current.is_empty() {
                return Err(ShockGateError::Unscheduled { turn });
            }
            Ok(())
        };
        validate().map_err(|error| self.quarantine(Some(&op.id), QuarantineReason::ShockGateFailed, format!("{error:?}")))
    }

    /// Sign, journal (write-ahead), then broadcast. `first` runs the optional preflight.
    fn submit(&mut self, op: &MarketOperation, turn: u32, first: bool) -> Result<(), SettleError> {
        self.check_pre_state(op)?;
        self.check_shocks_before_signing(op)?;
        self.require_ordinal(op.ordinal - 1, Some(&op.id))?;
        let deadline = self.port.head_block().map_err(infra(Some(&op.id)))?.checked_add(16)
            .ok_or_else(|| self.unknown_before_submitted(op, PortError::Rejected("deadline overflow".into())))?;
        let call = ExecutionCall::for_operation(&self.cfg.identity, &self.cfg.schedule, op, deadline)
            .map_err(|e| self.quarantine(Some(&op.id), QuarantineReason::ShockGateFailed, e.to_string()))?;
        if first {
            match self.port.preflight(op, &call).map_err(infra(Some(&op.id)))? {
                Preflight::NotSupported | Preflight::Agrees => {}
                Preflight::Reverted { selector } => {
                    if selector == "Expired" {
                        return Err(self.unknown_before_submitted(op, PortError::Rejected(selector)));
                    }
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::ContractRejectedNativeValid,
                        format!("preflight reverted with {selector}")));
                }
                Preflight::Differs(why) => return Err(self.quarantine(Some(&op.id), QuarantineReason::ReceiptDivergence, why)),
            }
        }
        self.fence_view(Some(&op.id))?;
        let tx = self.port.sign(op, &call).map_err(infra(Some(&op.id)))?;
        if tx.deadline_block != call.deadline_block || tx.signer != call.operator {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent,
                "signed transaction differs from the authorized deadline or operator"));
        }
        self.require_attempt_view(op, &tx)?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::BeforeJournalSubmitted)?;
        let seq = self.jr().op_view(&op.id).expect("registered").submissions + 1;
        self.j().transition(&op.id, State::Submitted, submitted_body(seq, &tx))?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::BeforeBroadcast)?;
        self.broadcast(op, &tx)?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::AfterBroadcast)
    }

    fn submit_governed(&mut self, op: &MarketOperation, turn: u32) -> Result<(), SettleError> {
        use crate::port::governed::GovernedOutcome;
        let view = self.jr().op_view(&op.id).expect("governed operation is reserved");
        let next = view.submissions + 1;
        let previous = view.last_submitted.clone();
        if next > MAX_RESUBMISSIONS + 1 {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::RetryExhausted, "retry budget exhausted"));
        }
        let outcome = self.port.governed_outcome(op).map_err(infra(Some(&op.id)))?;
        let renewal = if let Some(previous) = &previous {
            let reconciled = tx_from_journal(previous).is_some_and(|tx| outcome.renewal_evidence(tx.tx_hash).is_some());
            if !reconciled {
                return Err(self.unknown(op, "GOVERNED_RENEWAL_UNRESOLVED", json!({"details": format!("{outcome:?}")})));
            }
            previous["authorization"]["authorizationDigest"].clone()
        } else if matches!(outcome, GovernedOutcome::Unseen) {
            Value::Null
        } else {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::UnjournaledSubmission,
                "governed operation cannot adopt an outcome without durable signed Account bytes"));
        };
        self.check_pre_state(op)?;
        self.check_shocks_before_signing(op)?;
        self.require_ordinal(op.ordinal - 1, Some(&op.id))?;
        let chain_view = self.fence_view(Some(&op.id))?;
        let request = self.port.governed_request(op).map_err(infra(Some(&op.id)))?;
        if self.jr().governed_reservation(&op.id) != Some(&request.reservation()) {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::PlanDigestMismatch,
                "the governed request differs from the durable reservation"));
        }
        let deadline = self.port.head_block().map_err(infra(Some(&op.id)))?.checked_add(16)
            .ok_or_else(|| self.unknown_before_submitted(op, PortError::Rejected("deadline overflow".into())))?;
        match self.jr().begin_governed_signing(&op.id, next, &json!({
            "requestDigest": hex32(&request.digest()), "deadlineBlock": deadline.to_string(),
            "chainViewId": hex32(&chain_view), "renewalOf": renewal,
        })) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(self.unknown(op, "GOVERNED_ISSUANCE_UNRESOLVED", json!({"submissionSeq": next})));
            }
            Err(error) => return Err(error.into()),
        }
        let prepared = match self.port.prepare_governed(op, &request, deadline) {
            Ok(prepared) => prepared,
            Err(PortError::Rejected(detail)) => return Err(self.quarantine(Some(&op.id),
                QuarantineReason::ContractRejectedNativeValid, detail)),
            Err(error) => return Err(self.unknown_before_submitted(op, error)),
        };
        if prepared.tx.deadline_block != deadline {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent,
                "signed governed transaction differs from its selected deadline"));
        }
        self.require_attempt_view(op, &prepared.tx)?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::BeforeJournalSubmitted)?;
        let mut body = submitted_body(next, &prepared.tx);
        body["authorization"] = prepared.authorization;
        body["authorization"]["renewalOf"] = renewal;
        body["accountMeta"] = prepared.account_meta;
        self.j().transition(&op.id, State::Submitted, body.clone())?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::BeforeBroadcast)?;
        self.port.track_governed_submission(&op.id, &prepared.tx, &body).map_err(infra(Some(&op.id)))?;
        self.broadcast(op, &prepared.tx)?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::AfterBroadcast)
    }

    fn resolve_governed(&mut self, op: &MarketOperation, turn: u32, just_broadcast: bool) -> Result<Resolved, SettleError> {
        use crate::port::governed::GovernedOutcome;
        let view = self.jr().op_view(&op.id).expect("submitted operation");
        let mut sub = view.last_submitted.clone().expect("governed submission");
        let next = view.submissions + 1;
        let tx = tx_from_journal(&sub).expect("verified governed submission");
        match self.port.chain_view_id() {
            Err(error) => return Err(self.unknown(op, "RPC_ERROR", json!({"chainView": error.to_string()}))),
            Ok(chain) if chain != tx.chain_view_id => return Err(self.quarantine(Some(&op.id),
                QuarantineReason::ChainViewMismatch, "governed submission chain view changed")),
            Ok(_) => {}
        }
        // Also restore tracking when execution was interrupted at BeforeBroadcast in this process.
        self.port.track_governed_submission(&op.id, &tx, &sub).map_err(infra(Some(&op.id)))?;
        match self.port.governed_outcome(op) {
            Err(error) => Err(self.unknown(op, "RPC_ERROR", json!({"lookup": error.to_string()}))),
            Ok(GovernedOutcome::Unknown(detail)) =>
                Err(self.unknown(op, "GOVERNED_RECEIPT_UNRESOLVED", json!({"detail": detail}))),
            Ok(GovernedOutcome::Confirmed { receipt, evidence }) => {
                self.cp(turn, Some(&op.id), MarketCheckpoint::AfterMined)?;
                self.check_receipt_provenance(op, &receipt)?;
                let verified = self.verify_operation_receipt(op, receipt)?;
                let body = self.confirmation_json(op, verified.receipt(), Some(evidence));
                self.j().transition(&op.id, State::ConfirmedSuccess, json!({"receipt": body}))?;
                Ok(Resolved::Confirmed)
            }
            Ok(GovernedOutcome::Failed { tx_hash, evidence, selector }) if tx_hash == tx.tx_hash => {
                self.j().transition(&op.id, State::ConfirmedFailure, json!({
                    "failureClass": "D", "revertSelector": selector, "evidence": evidence,
                    "fenceProof": "canonical governed transaction failed with the logical key unconsumed",
                }))?;
                self.after_failure(op, turn, true)?;
                Ok(Resolved::Rebroadcast)
            }
            Ok(outcome) if outcome.renewal_evidence(tx.tx_hash).is_some() => {
                let evidence = outcome.renewal_evidence(tx.tx_hash).expect("reconciled prior authorization");
                self.j().transition(&op.id, State::ConfirmedFailure, json!({
                    "failureClass": "B", "revertSelector": Value::Null, "evidence": evidence,
                    "fenceProof": "invalidated Engine authorization and superseded outer nonce on the same chain view",
                }))?;
                Ok(Resolved::Rebroadcast)
            }
            Ok(GovernedOutcome::Unseen) if !just_broadcast => {
                if next > MAX_RESUBMISSIONS + 1 {
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::RetryExhausted, "retry budget exhausted"));
                }
                if self.port.head_block().map_err(infra(Some(&op.id)))? >= tx.deadline_block {
                    return Err(self.unknown(op, "GOVERNED_AUTHORIZATION_EXPIRED", json!({"txHash": hex32(&tx.tx_hash)})));
                }
                self.check_pre_state(op)?;
                self.require_ordinal(op.ordinal - 1, Some(&op.id))?;
                self.check_shocks_before_signing(op)?;
                self.require_attempt_view(op, &tx)?;
                sub["submissionSeq"] = json!(next);
                self.j().transition(&op.id, State::Submitted, sub)?;
                self.cp(turn, Some(&op.id), MarketCheckpoint::BeforeBroadcast)?;
                self.broadcast(op, &tx)?;
                self.cp(turn, Some(&op.id), MarketCheckpoint::AfterBroadcast)?;
                Ok(Resolved::Rebroadcast)
            }
            Ok(_) => Err(self.unknown(op, "GOVERNED_RECEIPT_UNRESOLVED", json!({"txHash": hex32(&tx.tx_hash)}))),
        }
    }

    fn confirmation_json(&self, op: &MarketOperation, receipt: &Receipt, governance: Option<Value>) -> Value {
        let mut body = receipt_json(receipt);
        if let Some(governance) = governance {
            let sub = self.jr().op_view(&op.id).and_then(|view| view.last_submitted.as_ref()).expect("governed submission");
            body["authorizationDigest"] = sub["authorization"]["authorizationDigest"].clone();
            body["governance"] = governance;
        }
        body
    }

    fn execution_lookup(&self, op: &MarketOperation) -> Result<(Lookup, Option<Value>), SettleError> {
        use crate::port::governed::GovernedOutcome;
        if self.jr().governed_reservation(&op.id).is_none() {
            return Ok((self.port.lookup(&op.id).map_err(infra(Some(&op.id)))?, None));
        }
        match self.port.governed_outcome(op).map_err(infra(Some(&op.id)))? {
            GovernedOutcome::Confirmed { receipt, evidence } => Ok((Lookup::Confirmed(receipt), Some(evidence))),
            outcome => Ok((Lookup::Inconsistent(format!("{outcome:?}")), None)),
        }
    }

    fn broadcast(&mut self, op: &MarketOperation, tx: &SignedTx) -> Result<(), SettleError> {
        self.port.track_submission(&op.id, tx).map_err(infra(Some(&op.id)))?;
        match self.port.broadcast(tx, op) {
            Ok(()) => Ok(()),
            Err(error) => Err(self.unknown(op, "RPC_ERROR", json!({"broadcastError": error.to_string()}))),
        }
    }

    /// Record OUTCOME_UNKNOWN (when new) and fence the Turn: never a release.
    fn unknown(&mut self, op: &MarketOperation, reason: &'static str, last_lookup: Value) -> SettleError {
        let view = self.jr().op_view(&op.id).expect("registered");
        let body = json!({"unknownReason": reason, "lastLookup": last_lookup});
        let record = match view.state {
            State::Submitted => true,
            State::OutcomeUnknown => view.last_body != body,
            _ => false,
        };
        if record {
            if let Err(error) = self.j().transition(&op.id, State::OutcomeUnknown, body) {
                return SettleError::Journal(error);
            }
        }
        SettleError::OutcomeUnknown { op: op.id, reason }
    }

    fn resolve(&mut self, op: &MarketOperation, turn: u32, just_broadcast: bool) -> Result<Resolved, SettleError> {
        let view = self.jr().op_view(&op.id).expect("registered");
        let sub = view.last_submitted.clone().expect("a submitted operation has a submission record");
        match self.port.chain_view_id() {
            Err(error) => return Err(self.unknown(op, "RPC_ERROR", json!({"chainView": error.to_string()}))),
            Ok(id) if json!(hex32(&id)) != sub["chainViewId"] => {
                return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewMismatch,
                    "the node's chain view differs from the journaled submission (reset or reorg)"));
            }
            Ok(_) => {}
        }
        match self.port.lookup(&op.id) {
            Err(error) => Err(self.unknown(op, "RPC_ERROR", json!({"lookup": error.to_string()}))),
            Ok(Lookup::Confirmed(receipt)) => {
                self.cp(turn, Some(&op.id), MarketCheckpoint::AfterMined)?;
                if matches!(receipt.provenance(), Provenance::Chain(_)) && sub["recoveredByLookup"] == true && sub["txHash"].is_null() {
                    let op_id = op.id.hex();
                    let has_known_hash = self.jr().records().iter().any(|r| r.to == Some(State::Submitted)
                        && r.op_id.as_deref() == Some(op_id.as_str()) && !r.body["txHash"].is_null());
                    if !has_known_hash {
                        let view = sub["chainViewId"].as_str().expect("checked submission view");
                        self.record_adopted_submission(op, view, Some(&receipt))?;
                    }
                }
                self.confirm(op, receipt)?;
                Ok(Resolved::Confirmed)
            }
            Ok(Lookup::Pending) => Err(self.unknown(op, "TIMEOUT", json!({"lookup": "Pending"}))),
            Ok(Lookup::NotSeen) if just_broadcast || (sub["recoveredByLookup"] == true && sub["txHash"].is_null()) =>
                Err(self.unknown(op, "TIMEOUT", json!({"lookup": "NotSeen"}))),
            Ok(Lookup::NotSeen) => {
                // R4: this recovery pass saw consumed == false and nothing pending. Record that, then
                // rebroadcast the byte-identical transaction.
                let _ = self.unknown(op, "RESTART", json!({"lookup": "NotSeen"}));
                self.rebroadcast(op, turn, &sub)?;
                Ok(Resolved::Rebroadcast)
            }
            Ok(Lookup::Reverted(info)) => {
                if !info.proven_not_executable {
                    return Err(self.unknown(op, "TIMEOUT", json!({"lookup": "Reverted without proof"})));
                }
                let expired = info.selector.as_deref() == Some("Expired");
                if expired && !tx_from_journal(&sub).is_some_and(|tx| Some(tx.tx_hash) == info.tx_hash) {
                    return Err(self.unknown(op, "TIMEOUT", json!({"lookup": "Expiry lacks matching journaled transaction"})));
                }
                let class = if info.selector.is_some() && !expired { FailureClass::D } else { FailureClass::B };
                self.j().transition(&op.id, State::ConfirmedFailure, json!({
                    "failureClass": if class == FailureClass::D { "D" } else { "B" },
                    "revertSelector": info.selector, "evidence": {"lookup": "Reverted", "txHash": info.tx_hash.as_ref().map(hex32)},
                    "fenceProof": "nonce superseded, no pending tx, executor key exclusive",
                }))?;
                self.after_failure(op, turn, true)?;
                Ok(Resolved::Rebroadcast)
            }
            Ok(Lookup::Inconsistent(why)) => Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent, why)),
        }
    }

    fn rebroadcast(&mut self, op: &MarketOperation, turn: u32, sub: &Value) -> Result<(), SettleError> {
        let submissions = self.jr().op_view(&op.id).expect("registered").submissions;
        if submissions > MAX_RESUBMISSIONS {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::RetryExhausted, "retry budget exhausted"));
        }
        self.fence_view(Some(&op.id))?;
        let Some(tx) = tx_from_journal(sub) else {
            // Adopted by lookup, then the slot vanished: there are no bytes to rebroadcast.
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent,
                "an adopted operation disappeared from the chain and has no journaled transaction"));
        };
        self.check_pre_state(op)?;
        self.require_ordinal(op.ordinal - 1, Some(&op.id))?;
        self.check_shocks_before_signing(op)?;
        self.require_attempt_view(op, &tx)?;
        self.j().transition(&op.id, State::Submitted, submitted_body(submissions + 1, &tx))?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::BeforeBroadcast)?;
        self.broadcast(op, &tx)?;
        self.cp(turn, Some(&op.id), MarketCheckpoint::AfterBroadcast)
    }

    /// CONFIRMED_FAILURE: class D ends the attempt; class B fences the Turn when first seen
    /// (`fresh`) and is retried as the identical operation, within budget, on the next call.
    fn after_failure(&mut self, op: &MarketOperation, turn: u32, fresh: bool) -> Result<(), SettleError> {
        let view = self.jr().op_view(&op.id).expect("registered");
        let (class, submissions, selector) = (view.failure_class, view.submissions, view.last_body["revertSelector"].clone());
        if class != Some(FailureClass::B) {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ContractRejectedNativeValid,
                format!("a plan-valid operation reverted with {selector}")));
        }
        if view.last_submitted.as_ref().and_then(tx_from_journal).is_none() {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::UnjournaledSubmission,
                "an adopted operation reverted without a durable signed transaction to reconcile"));
        }
        if submissions > MAX_RESUBMISSIONS {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::RetryExhausted, "retry budget exhausted"));
        }
        if fresh {
            return Err(SettleError::Infrastructure { op: Some(op.id), detail: "infrastructure failure of a plan-valid operation".into() });
        }
        // Journal rule R4 (b)/(c): a fresh lookup at head shows the slot unconsumed and nothing pending,
        // then the pool still holds the planned pre-state. Only then is the identical operation re-signed.
        match self.port.lookup(&op.id).map_err(infra(Some(&op.id)))? {
            Lookup::NotSeen | Lookup::Reverted(crate::port::RevertInfo { proven_not_executable: true, .. }) => {}
            Lookup::Reverted(_) => return Err(self.unknown(op, "TIMEOUT", json!({"lookup": "Reverted without proof"}))),
            Lookup::Pending | Lookup::Confirmed(_) => {
                return Err(self.quarantine(Some(&op.id), QuarantineReason::UnjournaledSubmission,
                    "the slot is pending or consumed after a proven class B failure: no resubmission"));
            }
            Lookup::Inconsistent(why) => return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent, why)),
        }
        self.submit(op, turn, false)
    }

    fn check_provenance_policy(&mut self, op: &MarketOperation, receipt: &Receipt) -> Result<(), SettleError> {
        match (self.fixture_only, self.cfg.policy, receipt.provenance()) {
            (true, ProvenancePolicy::AllowTestDouble, Provenance::TestDouble { .. }) => Ok(()),
            (false, ProvenancePolicy::RequireChain, Provenance::Chain(chain)) => {
                if chain.matches_attempt(&self.cfg.identity) {
                    Ok(())
                } else {
                    Err(self.quarantine(Some(&op.id), QuarantineReason::ReceiptDivergence,
                        "receipt provenance differs from the authorized attempt, binding, chain or hook"))
                }
            }
            _ => Err(self.quarantine(Some(&op.id), QuarantineReason::ProvenanceRejected,
                format!("receipt provenance {:?} is not accepted by policy {:?} in fixture mode {}",
                    receipt.provenance(), self.cfg.policy, self.fixture_only))),
        }
    }

    fn check_transaction_owner(&mut self, op: &MarketOperation, hash: &str) -> Result<(), SettleError> {
        let op_id = op.id.hex();
        if self.jr().records().iter().any(|record| record.to == Some(State::Submitted)
            && record.body["txHash"].as_str() == Some(hash) && record.op_id.as_deref() != Some(op_id.as_str()))
        {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ReceiptDivergence,
                format!("receipt transaction {hash} belongs to another operation's journaled submission")));
        }
        Ok(())
    }

    fn check_receipt_provenance(&mut self, op: &MarketOperation, receipt: &Receipt) -> Result<(), SettleError> {
        self.check_provenance_policy(op, receipt)?;
        let Provenance::Chain(chain) = receipt.provenance() else { return Ok(()); };
        let op_id = op.id.hex();
        let tx_hash = hex32(chain.tx_hash());
        self.check_transaction_owner(op, &tx_hash)?;
        let view = hex32(chain.chain_view_id());
        let matching_submission = self.jr().records().iter().rev().find(|record| {
            record.to == Some(State::Submitted) && record.op_id.as_deref() == Some(op_id.as_str())
                && record.body["txHash"].as_str() == Some(tx_hash.as_str())
                && record.body["chainViewId"].as_str() == Some(view.as_str())
        });
        if let Some(submission) = matching_submission {
            if let Some(adopted) = submission.body.get("reconciledReceipt") {
                if adopted != &reconciled_receipt_json(&self.cfg.identity, receipt) {
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent,
                        "the receipt differs from the durably reconciled submission"));
                }
            }
            return Ok(());
        }
        let hash_matches = self.jr().records().iter().any(|record| record.to == Some(State::Submitted)
            && record.op_id.as_deref() == Some(op_id.as_str()) && record.body["txHash"].as_str() == Some(tx_hash.as_str()));
        if hash_matches {
            return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewMismatch,
                "the receipt was read from another chain view than the journaled submission"));
        }
        Err(self.quarantine(Some(&op.id), QuarantineReason::ReceiptDivergence,
            format!("receipt transaction {tx_hash} is not a journaled submission for {op_id}")))
    }

    fn verify_operation_receipt(&mut self, op: &MarketOperation, receipt: Receipt) -> Result<VerifiedReceipt, SettleError> {
        match verify_receipt(op, receipt) {
            Ok(receipt) => Ok(receipt),
            Err(ReceiptError::OtherPayload) => Err(self.quarantine(Some(&op.id), QuarantineReason::SlotConsumedByOtherPayload,
                "the slot was consumed by a different payload")),
            Err(error) => Err(self.quarantine(Some(&op.id), QuarantineReason::ReceiptDivergence, format!("{error:?}"))),
        }
    }

    fn confirm(&mut self, op: &MarketOperation, receipt: Receipt) -> Result<(), SettleError> {
        self.check_receipt_provenance(op, &receipt)?;
        let verified = self.verify_operation_receipt(op, receipt)?;
        self.j().transition(&op.id, State::ConfirmedSuccess, json!({"receipt": receipt_json(verified.receipt())}))?;
        Ok(())
    }

    /// G1 and G2 on the chain's shock logs, then the final reserve check, before anything is committed.
    /// A replay of an already committed Turn skips the reserve check: later Turns have moved the chain.
    fn pre_commit_gates(&mut self, turn: u32, plan: &TurnPlan, replay: bool) -> Result<(), SettleError> {
        let logs = self.port.shock_logs(turn..turn + 1).map_err(infra(None))?;
        let first_swap = self.jr().ops_of_turn(turn).iter().filter_map(|id| {
            let view = self.jr().op_view(id)?;
            (view.op["opType"] == 1).then(|| u64_field(&view.receipt.as_ref()?["position"])).flatten()
        }).min();
        let planned_shock = self.jr().ops_of_turn(turn).iter().find_map(|id| match &self.ops.get(id)?.body {
            OpBody::Shock(shock) => Some((shock.clone(), self.jr().op_view(id)?.receipt.clone())),
            OpBody::Swap(_) => None,
        });
        let scheduled = self.cfg.schedule.scheduled(turn);
        // G1 (exactly one log, equal to the schedule AND to the plan's SHOCK_APPLIED; zero-realized counts),
        // then the log must BE the confirmed shock receipt, then G2 (that position precedes the first swap).
        let gates = gate_g1_start(turn, scheduled, planned_shock.as_ref().map(|(plan, _)| plan), &logs)
            .and_then(|()| match &planned_shock {
                Some((plan, receipt)) => shock_log_is_the_receipt(turn, plan, receipt.as_ref(), &logs),
                None => Ok(()),
            })
            .and_then(|()| gate_g2_precommit(turn, scheduled, &logs, first_swap));
        if let Err(error) = gates {
            return Err(self.quarantine(None, QuarantineReason::ShockGateFailed, format!("{error:?}")));
        }
        if replay {
            return Ok(());
        }
        for pool in Pool::ALL {
            let expected = Reserves::from_json(&plan.output["state"]["pools"][pool.name()]).map_err(SettleError::Derive)?;
            let actual = self.port.reserves(pool).map_err(infra(None))?;
            if actual != expected {
                return Err(self.quarantine(None, QuarantineReason::ReserveDivergence,
                    format!("{} chain {actual:?} plan {expected:?} before commit", pool.name())));
            }
        }
        Ok(())
    }

    fn evidence(&mut self, ops: &[MarketOperation]) -> Result<ExecutionEvidence, SettleError> {
        if ops.is_empty() {
            // Nothing was settled: the Turn rests on the Engine alone and claims no execution.
            return Ok(if self.fixture_only { ExecutionEvidence::TestDouble } else { ExecutionEvidence::UniswapChain(Vec::new()) });
        }
        // Every receipt must still be read from the chain view each operation was submitted on: an
        // identical-looking receipt from a reset or different node is not the confirmed settlement.
        // Each submission must also be on the attempt's own chain view (the view its frames were sealed on).
        let current = json!(hex32(&self.port.chain_view_id().map_err(infra(None))?));
        let attempt = self.attempt_view();
        for op in ops {
            let submitted = self.jr().op_view(&op.id).and_then(|v| v.last_submitted.as_ref()).map(|s| s["chainViewId"].clone());
            if submitted.as_ref() != Some(&current) {
                return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewMismatch,
                    format!("chain view at commit {current} differs from the submission's {submitted:?}")));
            }
            if attempt.as_ref() != Some(&current) {
                return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewMismatch,
                    format!("the submission's chain view {current} is not the attempt's {attempt:?}")));
            }
        }
        let mut verified: Vec<VerifiedReceipt> = Vec::new();
        for op in ops {
            let (lookup, governance) = self.execution_lookup(op)?;
            match lookup {
                Lookup::Confirmed(receipt) => {
                    let verified_receipt = match verify_receipt(op, receipt) {
                        Ok(receipt) => receipt,
                        Err(error) => return Err(self.quarantine(Some(&op.id), QuarantineReason::ReceiptDivergence, format!("{error:?}"))),
                    };
                    let journaled = self.jr().op_view(&op.id).and_then(|view| view.receipt.as_ref()).map(normalized_receipt);
                    if journaled != Some(self.confirmation_json(op, verified_receipt.receipt(), governance)) {
                        return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent,
                            "the fresh receipt differs from the journaled confirmation"));
                    }
                    self.check_receipt_provenance(op, verified_receipt.receipt())?;
                    verified.push(verified_receipt);
                }
                other => {
                    return Err(self.quarantine(Some(&op.id), QuarantineReason::ChainViewInconsistent,
                        format!("a confirmed operation is not confirmed at commit: {other:?}")));
                }
            }
        }
        if !self.fixture_only && verified.iter().all(VerifiedReceipt::is_chain_execution) {
            let confirmed = verified.into_iter().map(ConfirmedReceipt::try_from_verified).collect::<Result<Vec<_>, _>>();
            return Ok(ExecutionEvidence::UniswapChain(confirmed.expect("chain provenance checked")));
        }
        let all_double = verified.iter().all(|v| matches!(v.receipt().provenance(), Provenance::TestDouble { .. }));
        if self.fixture_only && all_double {
            return Ok(ExecutionEvidence::TestDouble);
        }
        Err(self.quarantine(None, QuarantineReason::ProvenanceRejected, "mixed or unacceptable receipt provenance"))
    }

    /// Exactly-once application (journal spec section 6): the write-once Turn checkpoint is the
    /// single linearization point; the journal's TURN_COMMITTED and APPLIED follow from it.
    fn apply(&mut self, request: &Value, turn: u32, plan: &TurnPlan, ops: &[MarketOperation]) -> Result<CommittedTurn, SettleError> {
        self.cp(turn, None, MarketCheckpoint::BeforeApply)?;
        // The plan is recomputed from the sealed frames and must equal the journaled plan.
        let again = TurnPlan::new(turn, self.step(request)?).map_err(SettleError::Derive)?;
        if again.plan_digest != plan.plan_digest {
            return Err(self.quarantine(None, QuarantineReason::PlanDigestMismatch, "plan recomputed at commit differs"));
        }
        let evidence = self.evidence(ops)?;
        let attempt = self.cfg.identity.attempt_id;
        let application_id = sha256(&[b"market-app/v1", &attempt, &turn.to_be_bytes(), &plan.plan_digest]);
        let dir = self.jr().dir().join("turn");
        std::fs::create_dir_all(&dir)?;
        let name = format!("{turn:06}-{}.checkpoint", hex::encode(application_id));
        let bytes = canon(&json!({
            "v": "market-turn-checkpoint/v1", "turn": turn, "applicationId": hex32(&application_id),
            "planDigest": hex32(&plan.plan_digest), "stateDigest": plan.state_digest(), "output": plan.output,
        }));
        for entry in std::fs::read_dir(&dir)? {
            let other = entry?.file_name().to_string_lossy().to_string();
            if other.starts_with(&format!("{turn:06}-")) && other != name && !other.starts_with("txn-") {
                return Err(self.quarantine(None, QuarantineReason::ApplicationConflict, format!("{other} already applies this Turn")));
            }
        }
        let path = dir.join(&name);
        match storage::write_once(&path, bytes.as_bytes()) {
            Ok(()) => {}
            Err(error) if path.exists() => {
                if std::fs::read(&path)? != bytes.as_bytes() {
                    return Err(self.quarantine(None, QuarantineReason::ApplicationConflict,
                        format!("a different checkpoint exists under the same name: {error}")));
                }
            }
            Err(error) => return Err(error.into()),
        }
        self.cp(turn, None, MarketCheckpoint::AfterApplyBeforeJournal)?;
        let file_digest = hex32(&sha256(&[&std::fs::read(&path)?]));
        if self.jr().turn_record(RecordKind::TurnCommitted, turn).is_none() {
            self.j().append_turn(RecordKind::TurnCommitted, Some(turn), json!({
                "applicationId": hex32(&application_id), "stateDigest": plan.state_digest(),
                "planDigest": hex32(&plan.plan_digest),
                // Continuity of the next Turn: its prior state, its event cursor, and this publication.
                "committedStateSha256": hex32(&sha256(&[canon(&plan.output["state"]).as_bytes()])),
                "nextLastEventSequence": plan.events().last().map(|e| e["sequence"].clone())
                    .unwrap_or_else(|| request["lastEventSequence"].clone()),
                "checkpointSha256": file_digest,
            }))?;
        }
        for op in ops {
            if self.jr().op_view(&op.id).expect("registered").state == State::ConfirmedSuccess {
                self.j().transition(&op.id, State::Applied, json!({
                    "applicationId": hex32(&application_id), "turnCheckpointDigest": file_digest,
                    "nextStateDigest": plan.state_digest(),
                }))?;
            }
        }
        self.enter(TurnPhase::Committed);
        Ok(CommittedTurn {
            turn, output: plan.output.clone(), state_digest: plan.state_digest().to_string(),
            plan_digest: plan.plan_digest, application_id, op_ids: ops.iter().map(|o| o.id).collect(), evidence,
        })
    }

    /// G3: every scheduled slot of the committed Turns exactly once, none unscheduled, in order.
    /// Then the attempt is closed. Refused, with nothing written, while any Turn is sealed but not
    /// committed or any operation is not terminal (PREPARED, RESERVED, SUBMITTED, OUTCOME_UNKNOWN, or
    /// confirmed but unapplied): G3 never passes over an open slot and the attempt is not completed.
    pub fn finish(&mut self) -> Result<FinishReport, SettleError> {
        self.refuse_if_ended()?;
        self.validate_live_identity()?;
        let j = self.jr();
        let sealed = j.records().iter().filter(|r| r.kind == RecordKind::FramesSealed).filter_map(|r| r.turn);
        if let Some(open) = sealed.into_iter().find(|t| j.turn_record(RecordKind::TurnCommitted, *t).is_none()) {
            return Err(SettleError::Unfinished { turn: open, detail: "the Turn is sealed but not committed".into() });
        }
        let started = j.records().iter().filter(|r| r.kind == RecordKind::StartSealed).filter_map(|r| r.turn);
        if let Some(open) = started.into_iter().find(|t| j.turn_record(RecordKind::TurnCommitted, *t).is_none()) {
            return Err(SettleError::Unfinished { turn: open, detail: "the Turn's START is sealed but the Turn is not committed".into() });
        }
        let open_op = j.records().iter().filter(|r| r.to == Some(State::Prepared))
            .filter_map(|r| parse_hex32(r.op_id.as_deref()?).map(OperationId))
            .find_map(|id| j.op_view(&id).filter(|v| !v.state.is_terminal()).map(|v| (v.turn, v.state)));
        if let Some((turn, state)) = open_op {
            return Err(SettleError::Unfinished { turn, detail: format!("an operation is {}", state.name()) });
        }
        let Some(last) = j.last_committed_turn() else {
            // Nothing committed (a new attempt, or a journal recreated after loss): there is no committed
            // state to check the chain against, so the attempt is not completed.
            return Err(SettleError::Unfinished { turn: self.cfg.first_turn, detail: "no Turn has been committed".into() });
        };
        // Every committed Turn, with or without operations, must still hold its ledger publication.
        if let Some(turn) = j.unpublished_turn() {
            return Err(SettleError::Unfinished { turn,
                detail: format!("the Turn {turn} checkpoint is missing or differs from TURN_COMMITTED (replay Turn {turn})") });
        }
        // The committed Turns must still be on the attempt's chain view: a reset node may have lost them.
        // Unreachable: class B, nothing written. Different: quarantine (Fenced, never Completed).
        self.fence_view(None)?;
        // Every shock log of the attempt, over the whole Turn horizon: a log after the last committed
        // Turn is a shock the committed ledger does not contain.
        let logs = self.port.shock_logs(0..u32::MAX).map_err(infra(None))?;
        if let Some(stray) = logs.iter().find(|l| l.turn > last) {
            let detail = format!("a shock log of Turn {} exists after the last committed Turn {last}", stray.turn);
            return Err(self.quarantine(None, QuarantineReason::ShockGateFailed, detail));
        }
        let schedule = self.cfg.schedule.window(self.cfg.identity.first_turn, last);
        if let Err(error) = gate_g3_finish(&schedule, &logs) {
            return Err(self.quarantine(None, QuarantineReason::ShockGateFailed, format!("{error:?}")));
        }
        // G3 Final (custody spec section 9): the chain's reserves equal the last committed state.
        let expected = self.committed_pools(last)?;
        for (pool, expected) in Pool::ALL.into_iter().zip(expected) {
            let actual = self.port.reserves(pool).map_err(infra(None))?;
            if actual != expected {
                return Err(self.quarantine(None, QuarantineReason::ReserveDivergence,
                    format!("{} chain {actual:?} last committed Turn {last} {expected:?} at finish", pool.name())));
            }
        }
        let confirmed = self.jr().records().iter().filter(|r| r.to == Some(State::ConfirmedSuccess)).count() as u64;
        self.require_ordinal(confirmed, None)?;
        self.fence_view(None)?;
        self.j().append_turn(RecordKind::AttemptClosed, None, json!({"reasonCode": "FINISHED", "lastTurn": last}))?;
        Ok(FinishReport { shock_logs: logs.len(), last_turn: last })
    }

    /// The pools of the state committed by `turn`, read from its (digest-checked) checkpoint publication.
    fn committed_pools(&self, turn: u32) -> Result<[Reserves; 2], SettleError> {
        let record = self.jr().turn_record(RecordKind::TurnCommitted, turn).expect("committed");
        let app = record["applicationId"].as_str().unwrap_or("").trim_start_matches("0x");
        let path = self.jr().dir().join("turn").join(format!("{turn:06}-{app}.checkpoint"));
        let checkpoint: Value = serde_json::from_slice(&std::fs::read(path)?).map_err(|e| SettleError::Io(e.to_string()))?;
        let pool = |p: Pool| Reserves::from_json(&checkpoint["output"]["state"]["pools"][p.name()]).map_err(SettleError::Derive);
        Ok([pool(Pool::ALL[0])?, pool(Pool::ALL[1])?])
    }
}

/// The slot's `ShockApplied` log and the confirmed shock receipt are one event: same Turn, direction,
/// magnitude, quantities and log position. Any difference fails the shock gate.
fn shock_log_is_the_receipt(turn: u32, plan: &ShockOp, receipt: Option<&Value>, logs: &[ShockLog]) -> Result<(), ShockGateError> {
    let mismatch = |field| ShockGateError::Mismatch { turn, field };
    let log = logs.iter().find(|l| l.turn == turn).ok_or(ShockGateError::Omitted { turn })?;
    let receipt = receipt.ok_or_else(|| mismatch("receipt"))?;
    let qty = |value: u128, field: &str| json!(value.to_string()) == receipt[field];
    for (field, equal) in [
        ("turn", log.turn == plan.turn),
        ("direction", log.inject == plan.inject),
        ("magnitudePercent", log.magnitude_percent == plan.magnitude_percent),
        ("requestedQty", qty(log.requested, "requestedQty")),
        ("realizedQty", qty(log.realized, "realizedQty")),
        ("previousQty", qty(log.previous_qty, "previousQty")),
        ("newQty", qty(log.new_qty, "newQty")),
        ("position", u64_field(&receipt["position"]) == Some(log.position)),
    ] {
        if !equal {
            return Err(mismatch(field));
        }
    }
    Ok(())
}

impl From<ShockGateError> for SettleError {
    fn from(error: ShockGateError) -> Self {
        SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, op: None, detail: format!("{error:?}") }
    }
}
