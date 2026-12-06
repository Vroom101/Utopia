//! The settlement port: everything the orchestrator needs from a chain, and nothing else.
//!
//! The orchestrator never contains network code. The Anvil adapter implements this trait
//! over local JSON-RPC. `testchain::TestChain` is an in-memory test double.
//! Methods take `&self` so an adapter can hold its client behind interior mutability and so a chain
//! outlives a "crashed" orchestrator in the recovery tests.
use std::ops::Range;

use agent_capital_identity::{encode, keccak256, word_address, word_bool, word_i128, word_u64};
use agent_capital_identity::binding::v2::word_u128;

use crate::core::{Address, DeploymentIdentity, MarketOperation, OpBody, OperationId, Pool, PoolKey,
    Receipt, Reserves, SwapOp, Word};
use crate::shocks::ShockSchedule;

#[path = "governed.rs"]
pub mod governed;
use governed::{GovernedOutcome, GovernedSubmission, SwapRequest};

const SWAP_SIGNATURE: &str = "executeSwap(bytes32,bytes32,(((address,address,uint24,int24,address),uint32,uint8,uint32,bytes32,bytes32,bool,int256,uint256),uint256,uint256,uint256,uint256,uint64,uint64))";
const SHOCK_SIGNATURE: &str = "executeShock((bytes32,bytes32,bytes32,uint32,(address,address,uint24,int24,address),bool,uint256,uint256,uint256,uint256,uint64,uint64,bytes32[]))";

/// Fully authorized call sent to DeploymentAuthority. The port signs exactly this calldata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecutionCall {
    pub authority: Address,
    pub operator: Address,
    pub chain_id: u64,
    pub deadline_block: u64,
    pub calldata: Vec<u8>,
}

pub(crate) fn key_words(key: PoolKey) -> [Word; 5] {
    [
        word_address(&key.currency0), word_address(&key.currency1), word_u64(key.fee.into()),
        word_i128(key.tick_spacing.into()), word_address(&key.hooks),
    ]
}

pub(crate) fn swap_words(op: &MarketOperation, swap: &SwapOp, deadline: u64) -> [Word; 14] {
    [
        word_u64(swap.turn.into()), word_u64(swap.seat.into()), word_u64(swap.intent_index.into()),
        op.id.0, op.payload_commitment, word_bool(swap.zero_for_one), swap.amount_specified.abi_word(),
        word_u128(swap.min_out), word_u128(swap.previous.qty), word_u128(swap.previous.mgc),
        word_u128(swap.amount_in), word_u128(swap.expected_out), word_u64(deadline), word_u64(op.ordinal),
    ]
}

impl ExecutionCall {
    pub fn for_operation(id: &DeploymentIdentity, schedule: &ShockSchedule, op: &MarketOperation,
        deadline_block: u64) -> Result<Self, PortError>
    {
        if op.turn() < id.first_turn || op.ordinal == 0 {
            return Err(PortError::Rejected("operation precedes firstTurn or has no ordinal".into()));
        }
        let mut words = Vec::new();
        let (signature, operator) = match &op.body {
            OpBody::Swap(swap) => {
                words.extend([id.attempt_id, id.deployment_record_digest()]);
                words.extend(key_words(id.pool_key(swap.pool)));
                words.extend(swap_words(op, swap, deadline_block));
                (SWAP_SIGNATURE, id.swap_operator)
            }
            OpBody::Shock(shock) => {
                if shock.pool != Pool::Raw || !schedule.scheduled(shock.turn).is_some_and(
                    |slot| (slot.inject, slot.magnitude_percent) == (shock.inject, shock.magnitude_percent))
                {
                    return Err(PortError::Rejected("shock differs from its RAW schedule slot".into()));
                }
                let proof = schedule.proof(id, shock.turn).map_err(|e| PortError::Rejected(format!("{e:?}")))?;
                // Offset to the dynamic ShockOp tuple, followed by its 17-word head and proof.
                words.extend([word_u64(32), id.attempt_id, id.deployment_record_digest(), op.id.0,
                    word_u64(shock.turn.into())]);
                words.extend(key_words(id.pool_key(Pool::Raw)));
                words.extend([word_bool(shock.inject), word_u64(shock.magnitude_percent),
                    word_u128(shock.previous_qty), word_u128(shock.previous_mgc), word_u128(shock.new_qty),
                    word_u64(op.ordinal), word_u64(deadline_block), word_u64(17 * 32), word_u64(proof.len() as u64)]);
                words.extend(proof);
                (SHOCK_SIGNATURE, id.shock_operator)
            }
        };
        let mut calldata = keccak256(signature.as_bytes())[..4].to_vec();
        calldata.extend(encode(&words));
        Ok(Self { authority: id.authority, operator, chain_id: id.chain_id, deadline_block, calldata })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortError {
    /// Infrastructure: node unreachable, timeout. The operation may or may not have reached the chain.
    Unavailable(String),
    /// The node refused the request before accepting any transaction.
    Rejected(String),
}

impl std::fmt::Display for PortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for PortError {}

/// A signed transaction. Its identity, nonce and raw bytes are journaled BEFORE it is broadcast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedTx {
    pub signer: Address,
    pub nonce: u64,
    pub tx_hash: Word,
    pub raw_tx: Vec<u8>,
    pub max_fee_per_gas: u128,
    pub gas_limit: u64,
    pub deadline_block: u64,
    pub chain_view_id: Word,
}

/// Result of the optional `eth_call` style preflight. It is never execution evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preflight {
    NotSupported,
    Agrees,
    /// The simulation reverted with a decoded hook error name.
    Reverted { selector: String },
    /// The simulation succeeded but differs from the plan.
    Differs(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevertInfo {
    pub tx_hash: Option<Word>,
    /// Decoded hook error (`SLIPPAGE`, `RESERVE_BOUND`, ...). `None` for an infrastructure revert
    /// (out of gas, underpriced, nonce too low).
    pub selector: Option<String>,
    /// Journal spec 5.3: `consumed == false`, every recorded tx has status 0 or a superseded nonce,
    /// nothing pending, and the executor key is exclusive.
    pub proven_not_executable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    NotSeen,
    Pending,
    Confirmed(Receipt),
    Reverted(RevertInfo),
    Inconsistent(String),
}

/// One `ShockApplied` log of the chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShockLog {
    pub turn: u32,
    pub inject: bool,
    pub magnitude_percent: u64,
    pub requested: u128,
    pub realized: u128,
    pub previous_qty: u128,
    pub new_qty: u128,
    /// Total order of settlement events (block and log order).
    pub position: u64,
}

pub trait SettlementPort {
    /// Governed swaps require both a reservation commitment and a signed Account submission.
    fn governs_swaps(&self) -> bool { false }
    fn governed_request(&self, _op: &MarketOperation) -> Result<SwapRequest, PortError> {
        Err(PortError::Rejected("governed swaps are unavailable".into()))
    }
    fn prepare_governed(&self, _op: &MarketOperation, _request: &SwapRequest, _deadline: u64)
        -> Result<GovernedSubmission, PortError>
    {
        Err(PortError::Rejected("governed signing is unavailable".into()))
    }
    fn track_governed_submission(&self, _id: &OperationId, _tx: &SignedTx, _body: &serde_json::Value)
        -> Result<(), PortError>
    {
        Err(PortError::Rejected("governed tracking is unavailable".into()))
    }
    fn governed_outcome(&self, _op: &MarketOperation) -> Result<GovernedOutcome, PortError> {
        Err(PortError::Rejected("governed reconciliation is unavailable".into()))
    }
    /// Explicitly opt into fixture execution. This capability permits the fixture start-state
    /// bypass only when chain receipts and contract-backed evidence are disabled.
    fn is_test_double(&self) -> bool { false }
    /// Bind this port to the authorized deployment before opening its journal.
    fn validate_identity(&self, _id: &DeploymentIdentity) -> Result<(), PortError> { Ok(()) }
    /// Verified admission evidence persisted alongside the existing journal header.
    fn identity_evidence(&self) -> Option<serde_json::Value> { None }
    /// Supply the planned operation for receipt equality, including on recovery.
    fn track_operation(&self, _op: &MarketOperation) -> Result<(), PortError> { Ok(()) }
    /// Supply every durably submitted transaction before recovery looks it up.
    fn track_submission(&self, _id: &OperationId, _tx: &SignedTx) -> Result<(), PortError> { Ok(()) }
    /// Recognize the exact durable transaction on recovery, before its sealed plan is replayed.
    fn has_mined_submission(&self, _id: &OperationId, _ordinal: u64) -> Result<bool, PortError> { Ok(false) }
    /// Identifier of the chain view (genesis hash). A change means a node reset: quarantine.
    fn chain_view_id(&self) -> Result<Word, PortError>;
    /// Current custodian ordinal, shared across both operation types.
    fn last_ordinal(&self) -> Result<u64, PortError>;
    /// Highest mined block, used to choose an inclusive transaction deadline.
    fn head_block(&self) -> Result<u64, PortError>;
    /// Current book reserves of a pool.
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError>;
    /// Optional simulation of the exact operation. Must consume no key and no nonce.
    fn preflight(&self, _op: &MarketOperation, _call: &ExecutionCall) -> Result<Preflight, PortError> {
        Ok(Preflight::NotSupported)
    }
    /// Sign the operation (no broadcast). `submit` of the design is `sign` then `broadcast`; the two
    /// are split so the orchestrator can make the transaction identity durable first.
    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError>;
    /// Broadcast exactly the journaled transaction. Rebroadcasting identical bytes is allowed.
    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError>;
    /// Lookup by operation id: consumption flag, settlement log, receipts of recorded txs and nonce.
    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError>;
    /// `ShockApplied` logs for the half-open range of Turns, in chain order.
    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError>;
}
