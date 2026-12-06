//! Settlement journal (`market-journal/v1`): one write-once, hash-chained file per record.
//!
//! The transition table of `U2_SETTLEMENT_JOURNAL_SPEC.md` section 3 is enforced by code: a record
//! that violates it is refused before anything is written. Nothing executable may leave the process
//! before its `SUBMITTED` record (raw transaction bytes included) is durable.
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::canon::{canon, hex32, parse_hex32, sha256};
use crate::core::{addr_hex, DeploymentIdentity, Direction, OperationId, Pool, Word};
use crate::port::governed::{account_signing_digest, decimal_u64, fixed, parse_bytes, result_hash,
    AdapterAbi, MarketMethod, SwapRequest, AUTH_SCHEME, REQUEST_SCHEME};
use crate::storage;

pub const VERSION: &str = "market-journal/v1";
/// Resubmissions of one operation beyond the first submission (journal rule R4 (e)).
pub const MAX_RESUBMISSIONS: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    Prepared,
    Reserved,
    Submitted,
    OutcomeUnknown,
    ConfirmedSuccess,
    ConfirmedFailure,
    Applied,
    Released,
    Quarantined,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Prepared => "PREPARED",
            State::Reserved => "RESERVED",
            State::Submitted => "SUBMITTED",
            State::OutcomeUnknown => "OUTCOME_UNKNOWN",
            State::ConfirmedSuccess => "CONFIRMED_SUCCESS",
            State::ConfirmedFailure => "CONFIRMED_FAILURE",
            State::Applied => "APPLIED",
            State::Released => "RELEASED",
            State::Quarantined => "QUARANTINED",
        }
    }

    pub fn from_name(name: &str) -> Option<State> {
        [State::Prepared, State::Reserved, State::Submitted, State::OutcomeUnknown, State::ConfirmedSuccess,
            State::ConfirmedFailure, State::Applied, State::Released, State::Quarantined]
            .into_iter().find(|s| s.name() == name)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, State::Applied | State::Released | State::Quarantined)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureClass {
    /// Infrastructure failure of a plan-valid operation.
    B,
    /// Unexpected contract rejection of a plan-valid operation.
    D,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuarantineReason {
    ReceiptDivergence,
    SlotConsumedByOtherPayload,
    UnjournaledSubmission,
    ChainViewMismatch,
    ChainViewInconsistent,
    ApplicationConflict,
    JournalCorrupt,
    ContractRejectedNativeValid,
    RetryExhausted,
    PlanDigestMismatch,
    ShockGateFailed,
    ReserveDivergence,
    ProvenanceRejected,
}

impl QuarantineReason {
    pub fn from_code(code: &str) -> Option<QuarantineReason> {
        use QuarantineReason::*;
        [ReceiptDivergence, SlotConsumedByOtherPayload, UnjournaledSubmission, ChainViewMismatch, ChainViewInconsistent,
            ApplicationConflict, JournalCorrupt, ContractRejectedNativeValid, RetryExhausted, PlanDigestMismatch,
            ShockGateFailed, ReserveDivergence, ProvenanceRejected].into_iter().find(|r| r.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            QuarantineReason::ReceiptDivergence => "RECEIPT_DIVERGENCE",
            QuarantineReason::SlotConsumedByOtherPayload => "SLOT_CONSUMED_BY_OTHER_PAYLOAD",
            QuarantineReason::UnjournaledSubmission => "UNJOURNALED_SUBMISSION",
            QuarantineReason::ChainViewMismatch => "CHAIN_VIEW_MISMATCH",
            QuarantineReason::ChainViewInconsistent => "CHAIN_VIEW_INCONSISTENT",
            QuarantineReason::ApplicationConflict => "APPLICATION_CONFLICT",
            QuarantineReason::JournalCorrupt => "JOURNAL_CORRUPT",
            QuarantineReason::ContractRejectedNativeValid => "CONTRACT_REJECTED_NATIVE_VALID",
            QuarantineReason::RetryExhausted => "RETRY_EXHAUSTED",
            QuarantineReason::PlanDigestMismatch => "PLAN_DIGEST_MISMATCH",
            QuarantineReason::ShockGateFailed => "SHOCK_GATE_FAILED",
            QuarantineReason::ReserveDivergence => "RESERVE_DIVERGENCE",
            QuarantineReason::ProvenanceRejected => "PROVENANCE_REJECTED",
        }
    }
}

/// State of the operation and of its attempt at the moment a transition is requested.
#[derive(Clone, Copy, Debug)]
pub struct TransitionContext {
    /// A `SUBMITTED` record exists for the operation.
    pub has_submitted: bool,
    /// The previous operation of the attempt is `CONFIRMED_SUCCESS` (or already `APPLIED`), or none exists.
    pub prev_confirmed: bool,
    /// Every other operation of the Turn is `CONFIRMED_SUCCESS` or `APPLIED`.
    pub turn_all_success: bool,
    pub failure_class: Option<FailureClass>,
    /// `SUBMITTED` records written so far for the operation.
    pub submissions: u32,
}

/// The transition table. Any pair not allowed here is forbidden.
pub fn check_transition(from: Option<State>, to: State, c: &TransitionContext) -> Result<(), &'static str> {
    use State::*;
    let Some(from) = from else {
        return if to == Prepared { Ok(()) } else { Err("the first record of an operation must be PREPARED") };
    };
    if from.is_terminal() {
        return Err("APPLIED, RELEASED and QUARANTINED are terminal");
    }
    match (from, to) {
        (_, Prepared) => Err("an operation is prepared once"),
        (Prepared, Reserved) if c.prev_confirmed => Ok(()),
        (Prepared, Reserved) => Err("one outstanding operation per attempt: the previous operation is not confirmed"),
        (Prepared | Reserved, Released) if !c.has_submitted => Ok(()),
        (Prepared | Reserved, Released) => Err("a submission exists: no release"),
        (Reserved, Submitted) => Ok(()),
        (Submitted | OutcomeUnknown, Submitted) if c.submissions <= MAX_RESUBMISSIONS => Ok(()),
        (Submitted | OutcomeUnknown, Submitted) => Err("retry budget exhausted"),
        (Submitted, OutcomeUnknown) | (OutcomeUnknown, OutcomeUnknown) => Ok(()),
        (Submitted | OutcomeUnknown, ConfirmedSuccess | ConfirmedFailure) => Ok(()),
        (ConfirmedFailure, Submitted) if c.failure_class == Some(FailureClass::B) && c.submissions <= MAX_RESUBMISSIONS => Ok(()),
        (ConfirmedFailure, Submitted) => Err("only a class B failure within budget may be retried"),
        (ConfirmedFailure, Released) if c.failure_class == Some(FailureClass::B) => Ok(()),
        (ConfirmedFailure, Released) => Err("a class D failure is never released"),
        (ConfirmedSuccess, Applied) if c.turn_all_success => Ok(()),
        (ConfirmedSuccess, Applied) => Err("every operation of the Turn must be confirmed before application"),
        (_, Quarantined) => Ok(()),
        (Submitted | OutcomeUnknown, Released) => Err("never release while the outcome is unknown"),
        (ConfirmedSuccess, _) => Err("a confirmed success is never released, resubmitted or re-run"),
        _ => Err("transition not in the table"),
    }
}

/// Body fields that must exist (value may be `null`) when an operation enters `state`.
pub fn required_fields(state: State) -> &'static [&'static str] {
    match state {
        State::Prepared => &["op", "planDigest", "planOpIndex", "prevStateDigest", "nextStateDigest"],
        State::Reserved => &["reservedAsset", "reservedAmount", "expectedReserveRevision", "fundingRef", "authorizationRef"],
        State::Submitted => &["submissionSeq", "signer", "nonce", "txHash", "rawTx", "maxFeePerGas", "gasLimit", "chainViewId"],
        State::OutcomeUnknown => &["unknownReason", "lastLookup"],
        State::ConfirmedSuccess => &["receipt"],
        State::ConfirmedFailure => &["failureClass", "revertSelector", "evidence", "fenceProof"],
        State::Applied => &["applicationId", "turnCheckpointDigest", "nextStateDigest"],
        State::Released => &["releaseProof"],
        State::Quarantined => &["reasonCode", "evidence"],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RecordKind {
    AttemptOpen,
    FramesSealed,
    PlanComputed,
    OpTransition,
    TurnCommitted,
    AttemptClosed,
    /// U4 START gate: the Turn's START phase (the Engine's all-WAIT dry step) is sealed before any Agent frame.
    /// Its shock, if scheduled, is the only operation of the Turn that may exist before FRAMES_SEALED.
    StartSealed,
}

impl RecordKind {
    pub fn name(self) -> &'static str {
        match self {
            RecordKind::AttemptOpen => "ATTEMPT_OPEN",
            RecordKind::FramesSealed => "FRAMES_SEALED",
            RecordKind::PlanComputed => "PLAN_COMPUTED",
            RecordKind::OpTransition => "OP_TRANSITION",
            RecordKind::TurnCommitted => "TURN_COMMITTED",
            RecordKind::AttemptClosed => "ATTEMPT_CLOSED",
            RecordKind::StartSealed => "START_SEALED",
        }
    }

    fn from_name(name: &str) -> Option<RecordKind> {
        [RecordKind::AttemptOpen, RecordKind::FramesSealed, RecordKind::PlanComputed, RecordKind::OpTransition,
            RecordKind::TurnCommitted, RecordKind::AttemptClosed, RecordKind::StartSealed].into_iter().find(|k| k.name() == name)
    }

    fn required(self) -> &'static [&'static str] {
        match self {
            RecordKind::AttemptOpen => &["journalVersion", "logicalMatchId", "attemptId", "matchDomain", "scenarioId",
                "rulesetSha256", "chainId", "hook", "router", "executor", "deploymentRecordDigest"],
            RecordKind::StartSealed => &["dryInputSha256", "prevStateDigest", "startDigest", "chainViewId", "shockOpId"],
            RecordKind::FramesSealed => &["inputSha256", "frames"],
            RecordKind::PlanComputed => &["planDigest"],
            RecordKind::TurnCommitted => &["applicationId", "stateDigest", "planDigest"],
            RecordKind::AttemptClosed => &["reasonCode"],
            RecordKind::OpTransition => &[],
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum JournalError {
    IllegalTransition { op: String, from: Option<State>, to: State, reason: &'static str },
    MissingField { kind: &'static str, field: &'static str },
    DuplicateOperation(String),
    UnknownOperation(String),
    DuplicateTurnRecord { kind: &'static str, turn: u32 },
    MissingTurnRecord { kind: &'static str, turn: u32 },
    /// TURN_COMMITTED while an operation of the Turn is neither CONFIRMED_SUCCESS nor APPLIED.
    UnsettledTurn { turn: u32, op: String },
    /// FRAMES_SEALED or TURN_COMMITTED for a Turn that is not the last committed Turn + 1.
    TurnOutOfOrder { turn: u32, last: u32 },
    /// The first sealed or committed Turn differs from the `firstTurn` ATTEMPT_OPEN declared.
    FirstTurnMismatch { turn: u32, first: u32 },
    /// START gate ordering: START_SEALED after the Turn's FRAMES_SEALED or TURN_COMMITTED, or FRAMES_SEALED
    /// before the shock START_SEALED names is confirmed.
    StartOrder { turn: u32, reason: &'static str },
    /// `Journal::create`: the attempt already has records or other durable artifacts.
    AlreadyExists,
    /// `Journal::open_existing`: the attempt has no journal (missing directory or no record).
    Missing,
    AttemptClosed,
    Quarantined,
    LockHeld,
    Corrupt(String),
    UnknownVersion(String),
    Io(String),
}

impl From<std::io::Error> for JournalError {
    fn from(error: std::io::Error) -> Self {
        JournalError::Io(error.to_string())
    }
}

impl std::fmt::Display for JournalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for JournalError {}

/// Fields fixed at `ATTEMPT_OPEN`: match, attempt and deployment identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptHeader {
    pub logical_match_id: Word,
    pub attempt_id: Word,
    pub match_domain: Word,
    pub scenario_id: Word,
    pub ruleset_sha256: Word,
    pub chain_id: u64,
    pub hook: [u8; 20],
    pub router: [u8; 20],
    pub executor: [u8; 20],
    pub deployment_record_digest: Word,
    /// The first Turn the attempt plays (`firstTurn`, a decimal string in ATTEMPT_OPEN). When declared,
    /// the journal accepts no other Turn as its first TURN_COMMITTED. The orchestrator always declares it;
    /// `None` (no field) is kept for journal-level tests and journals written before the field existed.
    pub first_turn: Option<u32>,
}

impl AttemptHeader {
    pub fn from_identity(id: &DeploymentIdentity) -> AttemptHeader {
        AttemptHeader {
            logical_match_id: id.logical_match_id, attempt_id: id.attempt_id, match_domain: id.match_domain,
            scenario_id: id.scenario_id, ruleset_sha256: id.ruleset_sha256, chain_id: id.chain_id, hook: id.hook,
            router: id.router, executor: id.executor, deployment_record_digest: id.deployment_record_digest,
            first_turn: None,
        }
    }

    pub fn with_first_turn(mut self, turn: u32) -> AttemptHeader {
        self.first_turn = Some(turn);
        self
    }

    fn body(&self) -> Value {
        let mut body = self.identity_body();
        if let Some(turn) = self.first_turn {
            body["firstTurn"] = json!(turn.to_string());
        }
        body
    }

    fn identity_body(&self) -> Value {
        json!({
            "journalVersion": VERSION, "logicalMatchId": hex32(&self.logical_match_id),
            "attemptId": hex32(&self.attempt_id), "matchDomain": hex32(&self.match_domain),
            "scenarioId": hex32(&self.scenario_id), "rulesetSha256": hex32(&self.ruleset_sha256),
            "chainId": self.chain_id.to_string(), "hook": addr_hex(&self.hook), "router": addr_hex(&self.router),
            "executor": addr_hex(&self.executor), "deploymentRecordDigest": hex32(&self.deployment_record_digest),
        })
    }
}

fn genesis_prev(attempt_id: &Word, deployment_digest: &Word) -> String {
    hex32(&sha256(&[VERSION.as_bytes(), attempt_id, deployment_digest]))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub v: String,
    pub seq: u64,
    pub prev_hash: String,
    pub record_hash: String,
    pub kind: RecordKind,
    pub attempt_id: String,
    pub op_id: Option<String>,
    pub turn: Option<u32>,
    pub from: Option<State>,
    pub to: Option<State>,
    pub wall_time_utc: String,
    pub body: Value,
}

impl Record {
    fn unhashed(&self) -> Value {
        json!({
            "v": self.v, "seq": self.seq, "prevHash": self.prev_hash, "kind": self.kind.name(),
            "attemptId": self.attempt_id, "opId": self.op_id, "turn": self.turn,
            "from": self.from.map(State::name), "to": self.to.map(State::name),
            "wallTimeUtc": self.wall_time_utc, "body": self.body,
        })
    }

    pub fn compute_hash(&self) -> String {
        hex32(&sha256(&[canon(&self.unhashed()).as_bytes()]))
    }

    pub fn to_json(&self) -> Value {
        let mut value = self.unhashed();
        value["recordHash"] = json!(self.record_hash);
        value
    }

    fn from_json(value: &Value) -> Option<Record> {
        let state = |key: &str| -> Option<Option<State>> {
            match value.get(key)? {
                Value::Null => Some(None),
                Value::String(text) => State::from_name(text).map(Some),
                _ => None,
            }
        };
        let turn = match value.get("turn")? {
            Value::Null => None,
            value => Some(u32::try_from(value.as_u64()?).ok()?),
        };
        Some(Record {
            v: value["v"].as_str()?.to_string(),
            seq: value["seq"].as_u64()?,
            prev_hash: value["prevHash"].as_str()?.to_string(),
            record_hash: value["recordHash"].as_str()?.to_string(),
            kind: RecordKind::from_name(value["kind"].as_str()?)?,
            attempt_id: value["attemptId"].as_str()?.to_string(),
            op_id: value["opId"].as_str().map(str::to_string),
            turn,
            from: state("from")?,
            to: state("to")?,
            wall_time_utc: value["wallTimeUtc"].as_str()?.to_string(),
            body: value["body"].clone(),
        })
    }
}

/// Per-operation view derived from the records.
#[derive(Clone, Debug)]
pub struct OpView {
    pub state: State,
    pub turn: u32,
    pub pool: String,
    pub op: Value,
    pub has_submitted: bool,
    pub submissions: u32,
    pub failure_class: Option<FailureClass>,
    pub last_body: Value,
    pub last_submitted: Option<Value>,
    pub receipt: Option<Value>,
    pub history: Vec<State>,
}

#[derive(Clone, Default)]
struct Model {
    ops: BTreeMap<OperationId, OpView>,
    attempt_header: Value,
    governed_reservations: BTreeMap<OperationId, Value>,
    order: Vec<OperationId>,
    turn_records: BTreeMap<(RecordKind, u32), Value>,
    closed: bool,
    quarantined: bool,
    /// A fencing record exists: an operation QUARANTINED, or ATTEMPT_CLOSED with a reason other than FINISHED.
    fenced: bool,
    /// `firstTurn` declared by ATTEMPT_OPEN, if any (journals written before the field have none).
    first_turn: Option<u32>,
    last_hash: String,
    next_seq: u64,
}

fn require(kind: &'static str, body: &Value, fields: &[&'static str]) -> Result<(), JournalError> {
    for field in fields {
        if body.get(*field).is_none() {
            return Err(JournalError::MissingField { kind, field });
        }
    }
    Ok(())
}

fn op_key(id: &str) -> Result<OperationId, JournalError> {
    parse_hex32(id).map(OperationId).ok_or_else(|| JournalError::Corrupt(format!("bad operation id {id}")))
}

fn check_governed_transition(header: &Value, reservation: Option<&Value>, view: Option<&OpView>, rec: &Record)
    -> Result<(), &'static str>
{
    let body = &rec.body;
    // Older v1 journals treated authorizationRef as opaque. Only the versioned
    // Engine request activates the governed transition checks.
    if rec.to == Some(State::Reserved) && body["authorizationRef"]["scheme"] == REQUEST_SCHEME {
        let request = &body["authorizationRef"];
        let plan = &view.expect("checked existing operation").op;
        if fixed::<32>(&request["requestDigest"]).is_none()
            || fixed::<20>(&request["governedAccount"]).is_none() || fixed::<20>(&request["adapter"]).is_none()
            || plan["opType"].as_u64() != Some(agent_capital_identity::OP_SWAP)
            || !request["seat"].as_u64().is_some_and(|seat| seat < 16 && Some(seat) == plan["seat"].as_u64())
            || decimal_u64(&body["ordinal"]).filter(|o| *o > 0).is_none()
        {
            return Err("invalid governed request commitment");
        }
    }
    let Some(reservation) = reservation else {
        if rec.to == Some(State::Submitted) && (body.get("authorization").is_some() || body.get("accountMeta").is_some()) {
            return Err("direct reservation cannot carry governed submission material");
        }
        return Ok(());
    };
    let request = &reservation["authorizationRef"];
    let view = view.expect("reserved operation exists");
    if rec.to == Some(State::Submitted) {
        let auth = &body["authorization"];
        let meta = &body["accountMeta"];
        let op = &auth["custodianOp"];
        let swap = &op["swap"];
        let plan = &view.op;
        let raw = parse_bytes(&body["rawTx"]).filter(|bytes| !bytes.is_empty()).ok_or("missing governed outer bytes")?;
        if auth["scheme"] != AUTH_SCHEME || auth["requestDigest"] != request["requestDigest"]
            || !matches!(auth["abi"].as_str(), Some("ABI_PENDING" | "LEGACY_EIP191_FIXTURE"))
            || auth["deadlineBlock"] != body["deadlineBlock"] || decimal_u64(&auth["deadlineBlock"]).is_none()
            || auth["deadlineBlock"] != op["deadlineBlock"]
            || fixed::<20>(&auth["signer"]).filter(|signer| *signer != [0; 20]).is_none()
            || decimal_u64(&auth["signerEpoch"]).filter(|epoch| *epoch > 0).is_none()
            || auth.get("renewalOf").is_none()
            || meta["account"] != request["governedAccount"] || meta["target"] != request["adapter"]
            || meta["signedTxId"] != "0" || meta["handlerSelector"] != "0xde0df793"
            || decimal_u64(&meta["nonce"]).is_none() || decimal_u64(&meta["deadline"]).is_none()
            || !fixed(&meta["message"]).is_some_and(|message| fixed(&meta["digest"]) == Some(account_signing_digest(message)))
            || fixed::<65>(&meta["signature"]).is_none()
            || fixed::<20>(&meta["operator"]).is_none() || fixed::<4>(&meta["selector"]).is_none()
            || fixed::<32>(&meta["operationType"]).is_none()
            || !parse_bytes(&meta["signedBytes"]).is_some_and(|bytes| bytes.starts_with(&[0xde, 0x0d, 0xf7, 0x93]))
            || Some(agent_capital_identity::keccak256(&raw)) != fixed(&body["txHash"])
            || fixed::<32>(&body["chainViewId"]).is_none() || fixed::<20>(&body["signer"]).is_none()
            || decimal_u64(&body["nonce"]).is_none()
            || decimal_u64(&body["gasLimit"]).filter(|gas| *gas > 0).is_none()
            || body["maxFeePerGas"].as_str().and_then(|fee| fee.parse::<u128>().ok()).is_none()
            || op["ordinal"] != reservation["ordinal"]
            || swap["logicalKey"] != plan["opId"] || swap["payloadCommitment"] != plan["payloadCommitment"]
            || swap["zeroForOne"] != plan["zeroForOne"] || swap["minOut"] != plan["minOut"]
            || swap["amountSpecified"] != plan["amountSpecified"]
            || op["expectedAmountIn"] != plan["expectedAmountIn"] || op["expectedAmountOut"] != plan["expectedAmountOut"]
            || op["expectedPrevQty"] != plan["expectedPreReserves"]["reserveQty"]
            || op["expectedPrevMgc"] != plan["expectedPreReserves"]["reserveMgc"]
            || decimal_u64(&swap["seat"]) != plan["seat"].as_u64()
            || decimal_u64(&swap["turn"]) != plan["turn"].as_u64()
            || decimal_u64(&swap["intentIndex"]) != plan["intentIndex"].as_u64()
        {
            return Err("governed submission differs from its reservation, plan, or signed material");
        }
        let request_data = SwapRequest::from_journal(header, request, op).ok_or("invalid governed CustodianOp encoding")?;
        let method = MarketMethod::for_swap(
            match plan["pool"].as_str() {
                Some("RAW") => Pool::Raw,
                Some("PART") => Pool::Part,
                _ => return Err("invalid planned governed pool"),
            },
            match plan["direction"].as_str() {
                Some("buy") => Direction::Buy,
                Some("sell") => Direction::Sell,
                _ => return Err("invalid planned governed direction"),
            },
        );
        let deadline = decimal_u64(&auth["deadlineBlock"]).expect("validated deadline");
        let epoch = decimal_u64(&auth["signerEpoch"]).expect("validated epoch");
        let (abi, digest) = if auth["abi"] == "ABI_PENDING" {
            (AdapterAbi::CanonicalCandidate, request_data.authorization_digest(deadline, epoch))
        } else {
            if epoch != 1 { return Err("legacy fixture signer has no epoch rotation"); }
            (AdapterAbi::LegacyFixture, request_data.legacy_digest(method, deadline))
        };
        let signature = fixed::<65>(&auth["signature"]).ok_or("missing Engine signature")?;
        if request["requestDigest"] != hex32(&request_data.digest()) || auth["authorizationDigest"] != hex32(&digest)
            || fixed(&meta["selector"]) != Some(method.selector(abi))
            || fixed(&meta["operationType"]) != Some(method.operation_type())
            || parse_bytes(&meta["adapterCalldata"]) != Some(request_data.adapter_calldata(abi, method, deadline, epoch, &signature))
        {
            return Err("governed digest or adapter calldata differs from the reserved request");
        }
        if let Some(previous) = &view.last_submitted {
            let old = &previous["authorization"];
            if body["rawTx"] == previous["rawTx"] {
                for key in ["authorization", "accountMeta", "txHash", "chainViewId", "signer", "nonce",
                    "deadlineBlock", "gasLimit", "maxFeePerGas"]
                {
                    if body[key] != previous[key] { return Err("governed rebroadcast changed signed material"); }
                }
            } else {
                let mut fixed_op = op.clone();
                fixed_op["deadlineBlock"] = old["deadlineBlock"].clone();
                if view.state != State::ConfirmedFailure || view.failure_class != Some(FailureClass::B)
                    || (view.last_body["evidence"]["kind"] == "RevokedUnmined" && auth["signerEpoch"] == old["signerEpoch"])
                    || auth["renewalOf"] != old["authorizationDigest"] || fixed_op != old["custodianOp"]
                    || auth["abi"] != old["abi"] || body["chainViewId"] != previous["chainViewId"]
                    || auth["authorizationDigest"] == old["authorizationDigest"]
                {
                    return Err("governed renewal needs reconciled expiry or revocation and the identical economic request");
                }
            }
        } else if !auth["renewalOf"].is_null() {
            return Err("the first authorization has no predecessor");
        }
    }
    if rec.to == Some(State::ConfirmedSuccess) {
        let submitted = view.last_submitted.as_ref().expect("failure/success requires a submission");
        let receipt = &body["receipt"];
        let governance = &receipt["governance"];
        if receipt["authorizationDigest"] != submitted["authorization"]["authorizationDigest"]
            || (receipt["provenance"]["kind"] == "Chain" && receipt["txHash"] != submitted["txHash"])
            || !governed_terminal(submitted, governance, 5)
            || governance["adapterEvent"]["address"] != submitted["accountMeta"]["target"]
        {
            return Err("governed confirmation requires the matching completed Account and adapter evidence");
        }
    }
    if rec.to == Some(State::ConfirmedFailure) && body["failureClass"] == "B" {
        let submitted = view.last_submitted.as_ref().expect("failure requires a submission");
        let evidence = &body["evidence"];
        let invalidated = match evidence["kind"].as_str() {
            Some("ExpiredUnmined") => decimal_u64(&evidence["headBlock"]).zip(decimal_u64(&submitted["deadlineBlock"]))
                .is_some_and(|(head, deadline)| head > deadline),
            Some("RevokedUnmined") => decimal_u64(&evidence["headBlock"]).is_some()
                && submitted["authorization"]["abi"] == "ABI_PENDING"
                && evidence["revokedEpoch"] == submitted["authorization"]["signerEpoch"],
            _ => false,
        };
        if !invalidated || evidence["txHash"] != submitted["txHash"]
            || !decimal_u64(&evidence["broadcasterNonce"]).zip(decimal_u64(&submitted["nonce"]))
                .is_some_and(|(current, signed)| current > signed)
        {
            return Err("governed class B failure requires reconciled expiry or revocation and a superseded outer nonce");
        }
    }
    if rec.to == Some(State::ConfirmedFailure) && body["failureClass"] == "D" {
        let submitted = view.last_submitted.as_ref().expect("failure requires a submission");
        let evidence = &body["evidence"];
        let failed = match evidence["kind"].as_str() {
            Some("InnerFailed") => governed_terminal(submitted, evidence, 6),
            Some("OuterRevert") => evidence["txHash"] == submitted["txHash"]
                && evidence["metaDigest"] == submitted["accountMeta"]["digest"] && evidence["outerStatus"] == 0
                && evidence["accountNonceSpent"] == false
                && decimal_u64(&evidence["accountNonceBefore"]).is_some()
                && evidence["accountNonceBefore"] == evidence["accountNonceAfter"],
            _ => false,
        };
        if !failed { return Err("governed class D failure requires a matching canonical outer or inner failure"); }
    }
    Ok(())
}

fn governed_terminal(submitted: &Value, evidence: &Value, status: u8) -> bool {
    evidence["txHash"] == submitted["txHash"] && evidence["metaDigest"] == submitted["accountMeta"]["digest"]
        && evidence["outerStatus"] == 1 && evidence["status"] == status && evidence["accountNonceSpent"] == true
        && evidence["accountNonceBefore"] == submitted["accountMeta"]["nonce"]
        && decimal_u64(&evidence["accountNonceBefore"]).and_then(|nonce| nonce.checked_add(1))
            == decimal_u64(&evidence["accountNonceAfter"])
        && fixed::<32>(&evidence["ledgerId"]).is_some_and(|id| id != [0; 32])
        && parse_bytes(&evidence["result"]).is_some_and(|bytes| fixed(&evidence["resultHash"]) == Some(result_hash(&bytes)))
}

/// ATTEMPT_OPEN's optional `firstTurn` (a canonical decimal string).
fn declared_first_turn(body: &Value) -> Result<Option<u32>, JournalError> {
    match body.get("firstTurn") {
        None => Ok(None),
        Some(value) => value.as_str()
            .and_then(|text| text.parse::<u32>().ok().filter(|turn| turn.to_string() == text))
            .map(Some)
            .ok_or_else(|| JournalError::Corrupt("ATTEMPT_OPEN firstTurn must be a canonical decimal u32 string".into())),
    }
}

fn settled(state: State) -> bool {
    matches!(state, State::ConfirmedSuccess | State::Applied)
}

impl Model {
    fn last_committed(&self) -> Option<u32> {
        self.turn_records.keys().filter(|(kind, _)| *kind == RecordKind::TurnCommitted).map(|(_, turn)| *turn).max()
    }

    fn open_turn(&self) -> Option<u32> {
        self.turn_records.keys().find_map(|&(kind, turn)| {
            (kind == RecordKind::FramesSealed && !self.turn_records.contains_key(&(RecordKind::TurnCommitted, turn)))
                .then_some(turn)
        })
    }

    /// A Turn whose START is sealed but which is not yet committed.
    fn open_start(&self) -> Option<u32> {
        self.turn_records.keys().find_map(|&(kind, turn)| {
            (kind == RecordKind::StartSealed && !self.turn_records.contains_key(&(RecordKind::TurnCommitted, turn)))
                .then_some(turn)
        })
    }

    /// The shock operation START_SEALED(turn) names: `None` without START_SEALED or for an unscheduled Turn.
    fn start_shock(&self, turn: u32) -> Option<OperationId> {
        let start = self.turn_records.get(&(RecordKind::StartSealed, turn))?;
        start["shockOpId"].as_str().and_then(|id| op_key(id).ok())
    }

    fn check_next_turn(&self, turn: u32) -> Result<(), JournalError> {
        match (self.last_committed(), self.first_turn) {
            (Some(last), _) if last.checked_add(1) != Some(turn) => Err(JournalError::TurnOutOfOrder { turn, last }),
            (None, Some(first)) if turn != first => Err(JournalError::FirstTurnMismatch { turn, first }),
            _ => Ok(()),
        }
    }

    fn check_finished(&self) -> Result<(), JournalError> {
        if self.quarantined || self.fenced {
            return Err(JournalError::Quarantined);
        }
        if self.last_committed().is_none() {
            return Err(JournalError::Corrupt("FINISHED requires a committed Turn".into()));
        }
        if let Some(turn) = self.open_turn().or_else(|| self.open_start()) {
            return Err(JournalError::MissingTurnRecord { kind: "TURN_COMMITTED", turn });
        }
        if let Some((op, view)) = self.ops.iter().find(|(_, view)| !matches!(view.state, State::Applied | State::Released)) {
            return Err(JournalError::UnsettledTurn { turn: view.turn, op: op.hex() });
        }
        Ok(())
    }

    fn context(&self, id: &OperationId, view: Option<&OpView>, turn: u32) -> TransitionContext {
        let position = self.order.iter().position(|o| o == id).unwrap_or(self.order.len());
        let prev_confirmed = position == 0 || settled(self.ops[&self.order[position - 1]].state);
        let turn_all_success = self.order.iter().filter(|o| *o != id)
            .all(|o| self.ops[o].turn != turn || settled(self.ops[o].state));
        TransitionContext {
            has_submitted: view.map(|v| v.has_submitted).unwrap_or(false),
            prev_confirmed,
            turn_all_success,
            failure_class: view.and_then(|v| v.failure_class),
            submissions: view.map(|v| v.submissions).unwrap_or(0),
        }
    }

    fn check(&self, rec: &Record) -> Result<(), JournalError> {
        if rec.seq != self.next_seq {
            return Err(JournalError::Corrupt(format!("sequence gap: expected {} found {}", self.next_seq, rec.seq)));
        }
        if rec.prev_hash != self.last_hash {
            return Err(JournalError::Corrupt(format!("hash chain broken at seq {}", rec.seq)));
        }
        if (rec.seq == 0) != (rec.kind == RecordKind::AttemptOpen) {
            return Err(JournalError::Corrupt("ATTEMPT_OPEN must be, and only be, the first record".into()));
        }
        // Envelope fields belong to their kind (A-3), as the writer produces them: `opId`, `from` and `to` only
        // on OP_TRANSITION; `turn` only on START_SEALED, FRAMES_SEALED, PLAN_COMPUTED and TURN_COMMITTED (required there).
        let op_fields = rec.op_id.is_some() || rec.from.is_some() || rec.to.is_some();
        let turn_kind = matches!(rec.kind, RecordKind::StartSealed | RecordKind::FramesSealed | RecordKind::PlanComputed
            | RecordKind::TurnCommitted);
        if (rec.kind != RecordKind::OpTransition && op_fields) || (!turn_kind && rec.turn.is_some()) {
            return Err(JournalError::Corrupt(format!(
                "{} at seq {} carries an envelope field of another record kind", rec.kind.name(), rec.seq)));
        }
        if self.closed {
            return Err(JournalError::AttemptClosed);
        }
        let kind_name = rec.kind.name();
        match rec.kind {
            RecordKind::AttemptOpen => {
                require(kind_name, &rec.body, rec.kind.required())?;
                declared_first_turn(&rec.body).map(|_| ())
            }
            RecordKind::AttemptClosed => {
                require(kind_name, &rec.body, rec.kind.required())?;
                if rec.body["reasonCode"] == "FINISHED" {
                    self.check_finished()?;
                }
                Ok(())
            }
            RecordKind::StartSealed => {
                // An economic record: refused once the attempt is quarantined or fenced (A-2).
                if self.quarantined || self.fenced {
                    return Err(JournalError::Quarantined);
                }
                require(kind_name, &rec.body, rec.kind.required())?;
                let turn = rec.turn.ok_or(JournalError::MissingField { kind: kind_name, field: "turn" })?;
                if !rec.body["shockOpId"].is_null() && rec.body["shockOpId"].as_str().and_then(parse_hex32).is_none() {
                    return Err(JournalError::Corrupt(format!("START_SEALED at seq {} has a malformed shockOpId", rec.seq)));
                }
                if self.turn_records.contains_key(&(rec.kind, turn)) {
                    return Err(JournalError::DuplicateTurnRecord { kind: kind_name, turn });
                }
                // START precedes the Turn's Agent frames and can never reopen a committed Turn.
                if self.turn_records.contains_key(&(RecordKind::TurnCommitted, turn)) {
                    return Err(JournalError::StartOrder { turn, reason: "START_SEALED after the Turn's TURN_COMMITTED" });
                }
                if self.turn_records.contains_key(&(RecordKind::FramesSealed, turn)) {
                    return Err(JournalError::StartOrder { turn, reason: "START_SEALED after the Turn's FRAMES_SEALED" });
                }
                // Allowed only where FRAMES_SEALED(turn) would be: no other Turn open, the next Turn.
                if let Some(open) = self.open_turn() {
                    return Err(JournalError::MissingTurnRecord { kind: "TURN_COMMITTED", turn: open });
                }
                self.check_next_turn(turn)
            }
            RecordKind::FramesSealed | RecordKind::PlanComputed | RecordKind::TurnCommitted => {
                if self.quarantined {
                    return Err(JournalError::Quarantined);
                }
                require(kind_name, &rec.body, rec.kind.required())?;
                let turn = rec.turn.ok_or(JournalError::MissingField { kind: kind_name, field: "turn" })?;
                if self.turn_records.contains_key(&(rec.kind, turn)) {
                    return Err(JournalError::DuplicateTurnRecord { kind: kind_name, turn });
                }
                if rec.kind == RecordKind::FramesSealed {
                    self.check_next_turn(turn)?;
                    if let Some(open) = self.open_turn() {
                        return Err(JournalError::MissingTurnRecord { kind: "TURN_COMMITTED", turn: open });
                    }
                    // START gate: the shock START_SEALED names is confirmed before any Agent frame is sealed.
                    if let Some(shock) = self.start_shock(turn) {
                        if !self.ops.get(&shock).is_some_and(|view| settled(view.state)) {
                            return Err(JournalError::StartOrder { turn,
                                reason: "FRAMES_SEALED before the START shock is CONFIRMED_SUCCESS" });
                        }
                    }
                } else if !self.turn_records.contains_key(&(RecordKind::FramesSealed, turn)) {
                    return Err(JournalError::MissingTurnRecord { kind: "FRAMES_SEALED", turn });
                }
                if rec.kind == RecordKind::TurnCommitted {
                    // A commit closes a sealed, planned Turn whose every operation is settled, and continues
                    // the committed Turns without a gap.
                    if !self.turn_records.contains_key(&(RecordKind::PlanComputed, turn)) {
                        return Err(JournalError::MissingTurnRecord { kind: "PLAN_COMPUTED", turn });
                    }
                    self.check_next_turn(turn)?;
                    if let Some(open) = self.order.iter().find(|o| self.ops[*o].turn == turn && !settled(self.ops[*o].state)) {
                        return Err(JournalError::UnsettledTurn { turn, op: open.hex() });
                    }
                    // A-1: the commit names its checkpoint publication (`checkpointSha256`, a string).
                    if !rec.body["checkpointSha256"].is_string() {
                        return Err(JournalError::MissingField { kind: kind_name, field: "checkpointSha256" });
                    }
                }
                Ok(())
            }
            RecordKind::OpTransition => {
                let to = rec.to.ok_or(JournalError::MissingField { kind: kind_name, field: "to" })?;
                let id_text = rec.op_id.as_deref().ok_or(JournalError::MissingField { kind: kind_name, field: "opId" })?;
                let id = op_key(id_text)?;
                if self.quarantined && to != State::Quarantined {
                    return Err(JournalError::Quarantined);
                }
                let view = self.ops.get(&id);
                if rec.from != view.map(|v| v.state) {
                    return Err(JournalError::Corrupt(format!("record from-state disagrees with the journal at seq {}", rec.seq)));
                }
                if to == State::Prepared && view.is_some() {
                    return Err(JournalError::DuplicateOperation(id_text.to_string()));
                }
                if to != State::Prepared && view.is_none() {
                    return Err(JournalError::UnknownOperation(id_text.to_string()));
                }
                require(to.name(), &rec.body, required_fields(to))?;
                let turn = match view {
                    Some(v) => v.turn,
                    None => {
                        if rec.body["op"]["opId"].as_str() != Some(id_text) {
                            return Err(JournalError::MissingField { kind: "PREPARED", field: "op.opId" });
                        }
                        let turn = rec.body["op"]["turn"].as_u64().and_then(|turn| u32::try_from(turn).ok())
                            .ok_or(JournalError::MissingField { kind: "PREPARED", field: "op.turn" })?;
                        // A new operation belongs to a sealed, planned Turn that is not yet committed.
                        if self.turn_records.contains_key(&(RecordKind::TurnCommitted, turn)) {
                            return Err(JournalError::IllegalTransition { op: id_text.to_string(), from: None, to,
                                reason: "the operation's Turn is already committed" });
                        }
                        let illegal = |reason| JournalError::IllegalTransition { op: id_text.to_string(), from: None, to, reason };
                        let start = self.turn_records.get(&(RecordKind::StartSealed, turn));
                        let first_of_turn = !self.ops.values().any(|view| view.turn == turn);
                        let is_shock = rec.body["op"]["opType"].as_u64() == Some(agent_capital_identity::OP_SHOCK);
                        match self.start_shock(turn) {
                            // START gate: the named shock is the Turn's first operation and the only one that
                            // may be registered under START_SEALED alone (before FRAMES_SEALED and PLAN_COMPUTED).
                            Some(named) if named == id => {
                                if !first_of_turn {
                                    return Err(illegal("the shock START_SEALED names must be the Turn's first operation"));
                                }
                                if !is_shock {
                                    return Err(illegal("START_SEALED names an operation that is not a shock"));
                                }
                            }
                            Some(_) if first_of_turn => {
                                return Err(illegal("START_SEALED names another operation as the Turn's first"));
                            }
                            _ => {
                                for kind in [RecordKind::FramesSealed, RecordKind::PlanComputed] {
                                    if !self.turn_records.contains_key(&(kind, turn)) {
                                        return Err(JournalError::MissingTurnRecord { kind: kind.name(), turn });
                                    }
                                }
                                if is_shock && start.is_some() {
                                    return Err(illegal("a shock of a Turn whose START_SEALED names none or another"));
                                }
                            }
                        }
                        turn
                    }
                };
                let ctx = self.context(&id, view, turn);
                check_transition(rec.from, to, &ctx).map_err(|reason| JournalError::IllegalTransition {
                    op: id_text.to_string(), from: rec.from, to, reason,
                })?;
                check_governed_transition(&self.attempt_header, self.governed_reservations.get(&id), view, rec)
                    .map_err(|reason| JournalError::IllegalTransition {
                        op: id_text.to_string(), from: rec.from, to, reason,
                    })?;
                // APPLIED follows from the Turn's publication: the Turn's TURN_COMMITTED must already be
                // journaled, for the same application and the same checkpoint file digest.
                if to == State::Applied {
                    let committed = self.turn_records.get(&(RecordKind::TurnCommitted, turn));
                    let bound = committed.is_some_and(|c| c["applicationId"] == rec.body["applicationId"]
                        && !c["checkpointSha256"].is_null() && c["checkpointSha256"] == rec.body["turnCheckpointDigest"]);
                    if !bound {
                        return Err(JournalError::IllegalTransition { op: id_text.to_string(), from: rec.from, to,
                            reason: "APPLIED needs the Turn's TURN_COMMITTED with the same applicationId and checkpoint digest" });
                    }
                }
                Ok(())
            }
        }
    }

    fn commit(&mut self, rec: &Record) {
        self.last_hash = rec.record_hash.clone();
        self.next_seq = rec.seq + 1;
        if fence_body(rec.kind, rec.to, &rec.body).is_some() {
            self.fenced = true;
        }
        match rec.kind {
            RecordKind::AttemptOpen => {
                self.first_turn = declared_first_turn(&rec.body).ok().flatten();
                self.attempt_header = rec.body.clone();
            }
            RecordKind::AttemptClosed => self.closed = true,
            RecordKind::StartSealed | RecordKind::FramesSealed | RecordKind::PlanComputed | RecordKind::TurnCommitted => {
                self.turn_records.insert((rec.kind, rec.turn.unwrap_or(0)), rec.body.clone());
            }
            RecordKind::OpTransition => {
                let to = rec.to.expect("checked");
                let id = op_key(rec.op_id.as_deref().expect("checked")).expect("checked");
                if to == State::Prepared {
                    self.order.push(id);
                    self.ops.insert(id, OpView {
                        state: State::Prepared, turn: rec.body["op"]["turn"].as_u64().unwrap_or(0) as u32,
                        pool: rec.body["op"]["pool"].as_str().unwrap_or("").to_string(), op: rec.body["op"].clone(),
                        has_submitted: false, submissions: 0, failure_class: None, last_body: rec.body.clone(),
                        last_submitted: None, receipt: None, history: vec![State::Prepared],
                    });
                    return;
                }
                let view = self.ops.get_mut(&id).expect("checked");
                view.state = to;
                view.history.push(to);
                view.last_body = rec.body.clone();
                match to {
                    State::Reserved if rec.body["authorizationRef"]["scheme"] == REQUEST_SCHEME => {
                        self.governed_reservations.insert(id, rec.body.clone());
                    }
                    State::Submitted => {
                        view.has_submitted = true;
                        view.submissions += 1;
                        view.last_submitted = Some(rec.body.clone());
                    }
                    State::ConfirmedFailure => {
                        view.failure_class = match rec.body["failureClass"].as_str() {
                            Some("B") => Some(FailureClass::B),
                            _ => Some(FailureClass::D),
                        };
                    }
                    State::ConfirmedSuccess => view.receipt = Some(rec.body["receipt"].clone()),
                    State::Quarantined => self.quarantined = true,
                    _ => {}
                }
            }
        }
    }
}

/// Which Turns `check_publications` covers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Publications {
    /// Turns with an APPLIED operation (reload: a missing zero-operation checkpoint stays recoverable by
    /// replaying the Turn, which republishes the identical file).
    Applied,
    /// Every Turn with TURN_COMMITTED (the strict verifier and `finish`).
    Committed,
}

fn publication_ok(dir: &Path, turn: u32, committed: &Value) -> bool {
    let app = committed["applicationId"].as_str().unwrap_or("").trim_start_matches("0x");
    let path = dir.join("turn").join(format!("{turn:06}-{app}.checkpoint"));
    let published = std::fs::read(&path).ok().map(|bytes| json!(hex32(&sha256(&[&bytes]))));
    !committed["checkpointSha256"].is_null() && published.as_ref() == Some(&committed["checkpointSha256"])
}

/// Every covered Turn must still hold its publication: the checkpoint file named by TURN_COMMITTED's
/// `applicationId`, with the digest TURN_COMMITTED recorded. Missing or different is `Corrupt`: the
/// journal is refused, never accepted silently.
fn check_publications(dir: &Path, model: &Model, scope: Publications) -> Result<(), JournalError> {
    let applied: std::collections::BTreeSet<u32> =
        model.ops.values().filter(|v| v.state == State::Applied).map(|v| v.turn).collect();
    for turn in &applied {
        let committed = model.turn_records.get(&(RecordKind::TurnCommitted, *turn))
            .ok_or_else(|| JournalError::Corrupt(format!("Turn {turn} is APPLIED without TURN_COMMITTED")))?;
        if !publication_ok(dir, *turn, committed) {
            return Err(JournalError::Corrupt(format!(
                "Turn {turn} is APPLIED but its checkpoint publication is missing or differs from TURN_COMMITTED")));
        }
    }
    if scope == Publications::Committed {
        if let Some(turn) = first_unpublished(dir, model) {
            return Err(JournalError::Corrupt(format!(
                "Turn {turn} is committed but its checkpoint publication is missing or differs from TURN_COMMITTED")));
        }
    }
    Ok(())
}

fn first_unpublished(dir: &Path, model: &Model) -> Option<u32> {
    model.turn_records.iter().filter(|((kind, _), _)| *kind == RecordKind::TurnCommitted)
        .find(|((_, turn), committed)| !publication_ok(dir, *turn, committed)).map(|((_, turn), _)| *turn)
}

/// Write-once marker of an attempt fence (R-3). It is written before the first record that fences the
/// attempt (an operation QUARANTINED, or ATTEMPT_CLOSED with a reason other than FINISHED), so a torn
/// tail cannot silently undo the fence: on reload a marker without a fencing record restores
/// ATTEMPT_CLOSED from it, and the strict verifier refuses such a journal.
pub const FENCE_MARKER: &str = "attempt.fenced";

fn fence_body(kind: RecordKind, to: Option<State>, body: &Value) -> Option<Value> {
    let fences = match kind {
        RecordKind::OpTransition => to == Some(State::Quarantined),
        RecordKind::AttemptClosed => body["reasonCode"] != "FINISHED",
        _ => false,
    };
    fences.then(|| json!({"reasonCode": body["reasonCode"], "evidence": body["evidence"]}))
}

fn read_fence_marker(dir: &Path) -> Result<Option<Value>, JournalError> {
    match std::fs::read(dir.join(FENCE_MARKER)) {
        Ok(bytes) => {
            let marker: Value = serde_json::from_slice(&bytes)
                .map_err(|_| JournalError::Corrupt(format!("{FENCE_MARKER} is unparsable")))?;
            if !matches!(marker["reasonCode"].as_str(), Some(code) if !code.is_empty() && code != "FINISHED") {
                return Err(JournalError::Corrupt(format!("{FENCE_MARKER} requires a fencing reasonCode")));
            }
            Ok(Some(marker))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn wall_time() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn record_path(dir: &Path, seq: u64) -> PathBuf {
    dir.join(format!("{seq:010}.rec"))
}

fn list_records(dir: &Path) -> Result<Vec<(u64, PathBuf)>, JournalError> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(stem) = name.strip_suffix(".rec") {
            let seq: u64 = stem.parse().map_err(|_| JournalError::Corrupt(format!("unexpected file {name}")))?;
            out.push((seq, entry.path()));
        }
    }
    out.sort();
    Ok(out)
}

fn has_attempt_artifacts(dir: &Path) -> Result<bool, JournalError> {
    match std::fs::symlink_metadata(dir.join(FENCE_MARKER)) {
        Ok(_) => return Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    for subdir in ["turn", "evidence", "quarantine"] {
        let entries = match std::fs::read_dir(dir.join(subdir)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir()
                && (subdir != "turn" || entry.path().extension().is_some_and(|ext| ext == "checkpoint"))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

enum Read {
    Ok(Record),
    /// Unparsable or its hash does not verify: a torn or tampered write.
    Torn,
}

fn read_record(path: &Path) -> Result<Read, JournalError> {
    let bytes = std::fs::read(path)?;
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else { return Ok(Read::Torn) };
    let rec = Record::from_json(&value)
        .ok_or_else(|| JournalError::Corrupt(format!("{} has an invalid record envelope", path.display())))?;
    // A parsable record of another format version is never treated as torn: fail closed.
    if rec.v != VERSION {
        return Err(JournalError::UnknownVersion(rec.v));
    }
    if bytes != canon(&rec.to_json()).as_bytes() {
        return Err(JournalError::Corrupt(format!("{} is not a canonical record", path.display())));
    }
    if rec.record_hash != rec.compute_hash() {
        return Ok(Read::Torn);
    }
    Ok(Read::Ok(rec))
}

pub struct VerifyReport {
    pub records: usize,
    pub operations: usize,
    pub last_hash: String,
}

/// Independent checker: verifies versions, gapless sequence, hash chain and every transition,
/// strictly (any defect is `Corrupt`, including a torn tail). Takes no lock and writes nothing.
pub fn verify_journal_dir(dir: &Path) -> Result<VerifyReport, JournalError> {
    let files = list_records(dir)?;
    let mut model = Model::default();
    for (i, (seq, path)) in files.iter().enumerate() {
        if *seq != i as u64 {
            return Err(JournalError::Corrupt(format!("missing record {i}")));
        }
        let rec = match read_record(path)? {
            Read::Ok(rec) => rec,
            Read::Torn => return Err(JournalError::Corrupt(format!("record {seq} is unparsable or its hash fails"))),
        };
        if i == 0 {
            let field = |name: &str| parse_hex32(rec.body[name].as_str().unwrap_or(""))
                .ok_or_else(|| JournalError::Corrupt("header".into()));
            model.last_hash = genesis_prev(&field("attemptId")?, &field("deploymentRecordDigest")?);
        }
        model.check(&rec)?;
        model.commit(&rec);
    }
    check_publications(dir, &model, Publications::Committed)?;
    // A FINISHED close is not a fence: a marker needs an operation QUARANTINED or a non-FINISHED close.
    if read_fence_marker(dir)?.is_some() && !model.fenced {
        return Err(JournalError::Corrupt(format!("{FENCE_MARKER} exists but the journal does not record the fence")));
    }
    Ok(VerifyReport { records: files.len(), operations: model.order.len(), last_hash: model.last_hash })
}

pub struct Journal {
    dir: PathBuf,
    header: AttemptHeader,
    model: Model,
    records: Vec<Record>,
    /// `FENCE_MARKER` exists (found on open, or written by this process).
    marker: bool,
    // Held for the life of the journal: the OS releases it when the process (or handle) goes away.
    _lock: File,
}

/// How `Journal::open_mode` treats a missing or an existing journal.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenMode {
    /// Create or reopen (`open_for_tests` only; cannot tell a new attempt from a lost journal).
    Any,
    /// A new attempt: refused if records or other durable artifacts are present.
    Create,
    /// Recovery: refused if the attempt has no journal.
    Existing,
}

impl Journal {
    /// TEST AND FIXTURE ONLY. Open the journal of one attempt, creating it if it does not exist. This cannot
    /// tell a new attempt from a lost journal, so it is not part of the production API: production callers
    /// use `create` for a new attempt and `open_existing` for recovery.
    #[doc(hidden)]
    pub fn open_for_tests(root: &Path, header: &AttemptHeader) -> Result<Journal, JournalError> {
        Journal::open_mode(root, header, OpenMode::Any)
    }

    /// Create the journal of a NEW attempt. Refused (`AlreadyExists`) if records, checkpoints, evidence,
    /// quarantine files or a fence marker survive. Total loss still requires an external anchor.
    pub fn create(root: &Path, header: &AttemptHeader) -> Result<Journal, JournalError> {
        Journal::open_mode(root, header, OpenMode::Create)
    }

    /// Reopen the journal of an attempt that has started. Refused (`Missing`) if the directory does not
    /// exist or holds no record: a lost journal is never silently recreated. Leftover temporary files are
    /// deleted. A torn tail record is moved to `quarantine/` and treated as lost (a fence survives it through
    /// `FENCE_MARKER`); any other defect fails closed.
    pub fn open_existing(root: &Path, header: &AttemptHeader) -> Result<Journal, JournalError> {
        Journal::open_mode(root, header, OpenMode::Existing)
    }

    fn open_mode(root: &Path, header: &AttemptHeader, mode: OpenMode) -> Result<Journal, JournalError> {
        let dir = root.join(hex::encode(header.attempt_id));
        match mode {
            OpenMode::Existing if !dir.is_dir() => return Err(JournalError::Missing),
            OpenMode::Create if dir.is_dir() && !list_records(&dir)?.is_empty() => return Err(JournalError::AlreadyExists),
            _ => {}
        }
        std::fs::create_dir_all(dir.join("quarantine"))?;
        std::fs::create_dir_all(dir.join("evidence"))?;
        let lock = File::options().create(true).truncate(false).write(true).open(dir.join("owner.lock"))?;
        lock.try_lock().map_err(|_| JournalError::LockHeld)?;
        let files = list_records(&dir)?;
        if mode == OpenMode::Create && (!files.is_empty() || has_attempt_artifacts(&dir)?) {
            return Err(JournalError::AlreadyExists);
        }
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with("txn-") {
                std::fs::remove_file(entry.path())?;
            }
        }
        let mut journal = Journal {
            dir, header: header.clone(), model: Model::default(), records: Vec::new(), marker: false, _lock: lock,
        };
        journal.model.last_hash = genesis_prev(&header.attempt_id, &header.deployment_record_digest);
        let count = files.len();
        for (i, (seq, path)) in files.into_iter().enumerate() {
            if seq != i as u64 {
                return Err(JournalError::Corrupt(format!("missing record {i}")));
            }
            let rec = match read_record(&path)? {
                Read::Ok(rec) => rec,
                Read::Torn if i + 1 == count => {
                    let aside = journal.dir.join("quarantine").join(path.file_name().expect("file name"));
                    std::fs::rename(&path, aside)?;
                    break;
                }
                Read::Torn => return Err(JournalError::Corrupt(format!("record {seq} is unparsable or its hash fails"))),
            };
            if i == 0 && rec.body != header.body() {
                let mut identity_only = rec.body.clone();
                if let Some(fields) = identity_only.as_object_mut() {
                    fields.remove("firstTurn");
                }
                return Err(JournalError::Corrupt(if identity_only == header.identity_body() {
                    "the journal declares another firstTurn than the configuration".into()
                } else {
                    "the journal belongs to another attempt or deployment".into()
                }));
            }
            journal.model.check(&rec)?;
            journal.model.commit(&rec);
            journal.records.push(rec);
        }
        // A-1: a FINISHED journal can never replay a Turn, so reload then covers every committed Turn, like
        // the strict verifier. An open or fenced journal keeps the replay exemption for zero-operation Turns.
        let scope = if journal.model.closed && !journal.model.fenced { Publications::Committed } else { Publications::Applied };
        check_publications(&journal.dir, &journal.model, scope)?;
        if journal.records.is_empty() {
            if mode == OpenMode::Existing {
                return Err(JournalError::Missing);
            }
            journal.write(RecordKind::AttemptOpen, None, None, None, None, header.body())?;
        }
        // A fence whose record was lost to a torn tail is restored from its marker: never undone. A FINISHED
        // close is not a fencing record: such a closed journal cannot take a record, so the marker alone keeps
        // the attempt fenced (`is_fenced`) and the strict verifier refuses the directory.
        if let Some(marker) = read_fence_marker(&journal.dir)? {
            journal.marker = true;
            if !journal.model.fenced && !journal.model.closed {
                journal.write(RecordKind::AttemptClosed, None, None, None, None, json!({
                    "reasonCode": marker["reasonCode"], "evidence": marker["evidence"], "restoredFrom": FENCE_MARKER,
                }))?;
            }
        }
        Ok(journal)
    }

    /// The highest committed Turn, if any.
    pub fn last_committed_turn(&self) -> Option<u32> {
        self.model.last_committed()
    }

    /// The first committed Turn whose checkpoint publication is missing or differs from TURN_COMMITTED.
    pub fn unpublished_turn(&self) -> Option<u32> {
        first_unpublished(&self.dir, &self.model)
    }

    fn write(&mut self, kind: RecordKind, op: Option<&OperationId>, turn: Option<u32>, from: Option<State>,
        to: Option<State>, body: Value) -> Result<&Record, JournalError> {
        let mut rec = Record {
            v: VERSION.into(), seq: self.model.next_seq, prev_hash: self.model.last_hash.clone(),
            record_hash: String::new(), kind, attempt_id: hex32(&self.header.attempt_id),
            op_id: op.map(OperationId::hex), turn, from, to, wall_time_utc: wall_time(), body,
        };
        rec.record_hash = rec.compute_hash();
        // The record is validated first and written second: a refused record leaves no trace.
        self.model.check(&rec)?;
        let fencing = fence_body(rec.kind, rec.to, &rec.body);
        // A-2: a fenced handle (fencing record, or marker written by this handle or found on disk) takes only
        // fencing records: an operation QUARANTINED or a non-FINISHED ATTEMPT_CLOSED.
        if fencing.is_none() && self.is_fenced() {
            return Err(JournalError::Quarantined);
        }
        // A-1: FINISHED needs the publication of every committed Turn, zero-operation Turns included.
        if rec.kind == RecordKind::AttemptClosed && rec.body["reasonCode"] == "FINISHED" {
            if let Some(turn) = first_unpublished(&self.dir, &self.model) {
                return Err(JournalError::Corrupt(format!(
                    "Turn {turn} is committed but its checkpoint publication is missing or differs from TURN_COMMITTED")));
            }
        }
        if let Some(fence) = fencing {
            // The fence marker is durable before the fencing record (first fence wins; write-once).
            match storage::write_once(&self.dir.join(FENCE_MARKER), canon(&fence).as_bytes()) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists || self.dir.join(FENCE_MARKER).is_file() => {}
                Err(error) => return Err(error.into()),
            }
            self.marker = true;
        }
        storage::write_once(&record_path(&self.dir, rec.seq), canon(&rec.to_json()).as_bytes())?;
        self.model.commit(&rec);
        self.records.push(rec);
        Ok(self.records.last().expect("just pushed"))
    }

    pub fn append_turn(&mut self, kind: RecordKind, turn: Option<u32>, body: Value) -> Result<&Record, JournalError> {
        self.write(kind, None, turn, None, None, body)
    }

    pub fn transition(&mut self, op: &OperationId, to: State, body: Value) -> Result<&Record, JournalError> {
        let from = self.model.ops.get(op).map(|v| v.state);
        self.write(RecordKind::OpTransition, Some(op), None, from, Some(to), body)
    }

    pub fn records(&self) -> &[Record] {
        &self.records
    }

    pub fn op_view(&self, op: &OperationId) -> Option<&OpView> {
        self.model.ops.get(op)
    }

    pub(crate) fn governed_reservation(&self, id: &OperationId) -> Option<&Value> {
        self.model.governed_reservations.get(id).map(|record| &record["authorizationRef"])
    }

    /// Seal a local signing attempt before invoking any key. A crash during signing
    /// leaves a fence even if no SUBMITTED record could be written.
    pub(crate) fn begin_governed_signing(&self, id: &OperationId, sequence: u32, intent: &Value)
        -> std::io::Result<()>
    {
        let path = self.evidence_dir().join(format!("governed-{}-{sequence}-signing.json", id.hex()));
        storage::write_once(&path, canon(intent).as_bytes())
    }

    /// Operations of one Turn in plan order.
    pub fn ops_of_turn(&self, turn: u32) -> Vec<OperationId> {
        self.model.order.iter().filter(|o| self.model.ops[o].turn == turn).copied().collect()
    }

    pub fn turn_record(&self, kind: RecordKind, turn: u32) -> Option<&Value> {
        self.model.turn_records.get(&(kind, turn))
    }

    /// Operations confirmed or applied on the pool so far: the journal-side per-pool ordinal.
    pub fn settled_on_pool(&self, pool: &str) -> usize {
        self.model.ops.values().filter(|v| v.pool == pool && settled(v.state)).count()
    }

    pub fn is_quarantined(&self) -> bool {
        self.model.quarantined
    }

    pub fn is_closed(&self) -> bool {
        self.model.closed
    }

    /// The attempt is fenced: a fencing record exists (an operation QUARANTINED, or ATTEMPT_CLOSED with a
    /// reason other than FINISHED), or `FENCE_MARKER` exists. A marker always wins over a FINISHED close.
    pub fn is_fenced(&self) -> bool {
        self.model.fenced || self.marker
            || !std::fs::symlink_metadata(self.dir.join(FENCE_MARKER))
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    }

    /// `firstTurn` declared by ATTEMPT_OPEN, if any.
    pub fn first_turn(&self) -> Option<u32> {
        self.model.first_turn
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn evidence_dir(&self) -> PathBuf {
        self.dir.join("evidence")
    }

    /// Records concatenated in sequence order, the `market-journal.v1.jsonl` sidecar.
    pub fn export_jsonl(&self) -> String {
        self.records.iter().map(|r| canon(&r.to_json())).collect::<Vec<_>>().join("\n")
    }
}
