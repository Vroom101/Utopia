//! Core types: operation identity (compatible with `identity-rs`), operations derived from Engine plan
//! events, provenance, receipts and receipt equality.
use agent_capital_identity as identity;
use serde_json::{json, Value};

pub use crate::canon::hex32;
use crate::canon::{canon, sha256};

pub type Word = [u8; 32];
pub type Address = [u8; 20];

pub const IDENTITY_VERSION: &str = "V1";

/// The nine V1 typehash strings, frozen in `OPERATION_IDENTITY.md` and `identity-rs/vectors.json`.
pub const TYPEHASH_STRINGS: [(&str, &str); 9] = [
    ("LOGICAL_TYPEHASH", "AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)"),
    ("PAYLOAD_TYPEHASH_SWAP", "AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)"),
    ("LOGICAL_SHOCK_TYPEHASH", "AgentCapitalLogicalShockV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,bytes32 poolId,uint8 opType)"),
    ("SHOCK_PAYLOAD_TYPEHASH", "AgentCapitalShockPayloadV1(bytes32 logicalShockKey,bool inject,uint256 magnitudePercent)"),
    ("SHOCK_LEAF_TYPEHASH", "AgentCapitalShockLeafV1(uint256 chainId,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,address resource,bool inject,uint256 magnitudePercent)"),
    ("LOGICAL_MATCH_TYPEHASH_V1", "AgentCapitalLogicalMatchV1(bytes32 seasonId,uint8 stage,uint32 matchIndex)"),
    ("ATTEMPT_TYPEHASH_V1", "AgentCapitalAttemptV1(bytes32 logicalMatchId,uint32 attempt)"),
    ("SCENARIO_TYPEHASH_V1", "AgentCapitalScenarioV1(bytes32 scenarioSeedCommitment)"),
    ("MATCH_DOMAIN_TYPEHASH_V1", "AgentCapitalMatchDomainV1(uint256 chainId,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256)"),
];

pub fn typehashes() -> identity::Typehashes {
    identity::Typehashes::from_strings(|name| {
        TYPEHASH_STRINGS.iter().find(|(n, _)| *n == name).expect("typehash string").1.to_string()
    })
}

/// A swap or shock logical key. It is also the journal key and the on-chain consumption key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperationId(pub Word);

impl OperationId {
    pub fn hex(&self) -> String {
        hex32(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pool {
    Raw,
    Part,
}

impl Pool {
    pub const ALL: [Pool; 2] = [Pool::Raw, Pool::Part];

    pub fn name(self) -> &'static str {
        match self {
            Pool::Raw => "RAW",
            Pool::Part => "PART",
        }
    }

    pub fn from_name(name: &str) -> Option<Pool> {
        match name {
            "RAW" => Some(Pool::Raw),
            "PART" => Some(Pool::Part),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Buy,
    Sell,
}

impl Direction {
    pub fn name(self) -> &'static str {
        match self {
            Direction::Buy => "buy",
            Direction::Sell => "sell",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserves {
    pub qty: u128,
    pub mgc: u128,
}

impl Reserves {
    pub fn to_json(self) -> Value {
        json!({"reserveQty": self.qty.to_string(), "reserveMgc": self.mgc.to_string()})
    }

    pub fn from_json(value: &Value) -> Result<Reserves, DeriveError> {
        Ok(Reserves { qty: dec(&value["reserveQty"])?, mgc: dec(&value["reserveMgc"])? })
    }
}

pub fn dec(value: &Value) -> Result<u128, DeriveError> {
    value
        .as_str()
        .and_then(|text| text.parse::<u128>().ok())
        .ok_or_else(|| DeriveError::Malformed(format!("expected a decimal string, found {value}")))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolBinding {
    pub pool_id: Word,
    /// Whether GC is currency0 of the pool. A buy spends GC and a sell spends the item.
    pub gc_is_currency0: bool,
}

/// A canonical U2 PoolKey. The constructor sorts the currencies as Uniswap requires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolKey {
    pub currency0: Address,
    pub currency1: Address,
    pub fee: u32,
    pub tick_spacing: i32,
    pub hooks: Address,
}

impl PoolKey {
    fn new(gc: Address, resource: Address, hooks: Address) -> Self {
        let [currency0, currency1] = if gc < resource { [gc, resource] } else { [resource, gc] };
        Self { currency0, currency1, fee: 0, tick_spacing: 1, hooks }
    }

    pub fn id(&self) -> Word {
        identity::keccak256(&identity::encode(&[
            identity::word_address(&self.currency0), identity::word_address(&self.currency1),
            identity::word_u64(self.fee.into()), identity::word_i128(self.tick_spacing.into()),
            identity::word_address(&self.hooks),
        ]))
    }
}

pub use identity::binding::v2::BindingV2;
use identity::binding::v2::binding_digest_v2;

/// Everything about one authorized attempt that the identities are bound to.
#[derive(Clone, Debug)]
pub struct DeploymentIdentity {
    binding: BindingV2,
    pub(crate) deployment_record_digest: Word,
    pub(crate) executor: Address,
    pools: [PoolBinding; 2],
    seat_accounts: Vec<Address>,
}

impl std::ops::Deref for DeploymentIdentity {
    type Target = BindingV2;

    fn deref(&self) -> &Self::Target {
        &self.binding
    }
}

impl DeploymentIdentity {
    pub fn new(binding: BindingV2, seat_accounts: Vec<Address>) -> Result<Self, DeriveError> {
        if binding.first_turn == 0 {
            return Err(DeriveError::Range("firstTurn must be nonzero".into()));
        }
        if identity::binding::seats_hash(&seat_accounts) != binding.seats_hash {
            return Err(DeriveError::Malformed("Seat registry does not match seatsHash".into()));
        }
        let pools = [binding.raw, binding.part].map(|resource| {
            let key = PoolKey::new(binding.gc, resource, binding.hook);
            PoolBinding { pool_id: key.id(), gc_is_currency0: key.currency0 == binding.gc }
        });
        Ok(Self {
            deployment_record_digest: binding_digest_v2(&binding),
            executor: binding.swap_operator,
            binding, pools, seat_accounts,
        })
    }

    pub fn binding(&self) -> &BindingV2 {
        &self.binding
    }

    pub fn deployment_record_digest(&self) -> Word {
        self.deployment_record_digest
    }

    pub fn pool(&self, pool: Pool) -> &PoolBinding {
        &self.pools[match pool { Pool::Raw => 0, Pool::Part => 1 }]
    }

    pub fn pool_key(&self, pool: Pool) -> PoolKey {
        PoolKey::new(self.gc, match pool { Pool::Raw => self.raw, Pool::Part => self.part }, self.hook)
    }

    pub fn genesis(&self) -> [Reserves; 2] {
        [
            Reserves { qty: self.raw_genesis_qty, mgc: self.raw_genesis_mgc },
            Reserves { qty: self.part_genesis_qty, mgc: self.part_genesis_mgc },
        ]
    }

    pub fn seat_accounts(&self) -> &[Address] {
        &self.seat_accounts
    }

    pub fn seat_account(&self, seat: u8) -> Result<Address, DeriveError> {
        self.seat_accounts.get(usize::from(seat)).copied().ok_or(DeriveError::UnknownSeat(seat))
    }

    /// The match domain is `MatchDomainV1(chainId, attemptId, scenarioId, rulesetSha256)`. Every logical key
    /// hashes the match domain, so this check is what binds the attempt id into every operation id.
    pub fn match_domain_is_derived(&self) -> bool {
        identity::match_domain(&typehashes(), self.chain_id, &self.attempt_id, &self.scenario_id, &self.ruleset_sha256)
            == self.match_domain
    }
}

pub fn logical_swap_id(id: &DeploymentIdentity, turn: u32, seat: u8, intent_index: u32) -> OperationId {
    OperationId(identity::logical_swap_key(
        &typehashes(), id.chain_id, &id.hook, &id.match_domain, &id.scenario_id, turn, seat, intent_index,
    ))
}

pub fn logical_shock_id(id: &DeploymentIdentity, turn: u32, pool_id: &Word) -> OperationId {
    OperationId(identity::logical_shock_key(
        &typehashes(), id.chain_id, &id.hook, &id.match_domain, &id.scenario_id, turn, pool_id,
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn swap_payload_commitment(
    key: &OperationId, pool_id: &Word, zero_for_one: bool, amount_specified: i128, min_out: u64,
    payer: &Address, recipient: &Address,
) -> Word {
    identity::swap_payload(&typehashes(), &key.0, pool_id, zero_for_one, amount_specified, min_out, payer, recipient)
}

fn exact_input_commitment(
    key: &OperationId, pool_id: &Word, zero_for_one: bool, amount_specified: ExactInput, min_out: u128,
    payer: &Address, recipient: &Address,
) -> Word {
    identity::keccak256(&identity::encode(&[
        typehashes().payload_swap, key.0, *pool_id, identity::word_bool(zero_for_one),
        amount_specified.abi_word(), identity::binding::v2::word_u128(min_out),
        identity::word_address(payer), identity::word_address(recipient),
    ]))
}

pub fn shock_payload_commitment(key: &OperationId, inject: bool, magnitude_percent: u64) -> Word {
    identity::shock_payload(&typehashes(), &key.0, inject, magnitude_percent)
}

/// A positive u128 amount represented as a negative Solidity int256 exact input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExactInput(u128);

impl ExactInput {
    pub fn abi_word(self) -> Word {
        let mut word = [0xff; 32];
        word[16..].copy_from_slice(&self.0.wrapping_neg().to_be_bytes());
        word
    }
}

impl std::fmt::Display for ExactInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "-{}", self.0)
    }
}

impl PartialEq<i128> for ExactInput {
    fn eq(&self, signed: &i128) -> bool {
        *signed < 0 && self.0 == signed.unsigned_abs()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwapOp {
    pub turn: u32,
    pub seat: u8,
    pub intent_index: u32,
    pub pool: Pool,
    pub direction: Direction,
    pub amount_in: u128,
    pub min_out: u128,
    pub payer: Address,
    pub recipient: Address,
    pub zero_for_one: bool,
    pub token_in: Address,
    pub token_out: Address,
    /// Always negative: only exact-input swaps exist in integrated mode.
    pub amount_specified: ExactInput,
    pub expected_out: u128,
    pub previous: Reserves,
    pub new: Reserves,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShockOp {
    pub turn: u32,
    pub pool: Pool,
    pub inject: bool,
    pub magnitude_percent: u64,
    pub requested: u128,
    pub realized: u128,
    pub previous_qty: u128,
    pub previous_mgc: u128,
    pub new_qty: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpBody {
    Swap(SwapOp),
    Shock(ShockOp),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarketOperation {
    pub id: OperationId,
    pub payload_commitment: Word,
    /// Position among the operations of the Turn, in plan order.
    pub plan_index: usize,
    pub ordinal: u64,
    pub body: OpBody,
}

impl MarketOperation {
    pub fn turn(&self) -> u32 {
        match &self.body {
            OpBody::Swap(s) => s.turn,
            OpBody::Shock(s) => s.turn,
        }
    }

    pub fn pool(&self) -> Pool {
        match &self.body {
            OpBody::Swap(s) => s.pool,
            OpBody::Shock(s) => s.pool,
        }
    }

    pub fn is_shock(&self) -> bool {
        matches!(self.body, OpBody::Shock(_))
    }

    /// Asset and amount encumbered for the operation (journal-only mark under the fixture Seat model).
    pub fn reservation(&self) -> (&'static str, u128) {
        match &self.body {
            OpBody::Swap(s) if s.direction == Direction::Buy => ("GC", s.amount_in),
            OpBody::Swap(s) => (s.pool.name(), s.amount_in),
            OpBody::Shock(s) if s.inject => ("RAW", s.realized),
            OpBody::Shock(_) => ("NONE", 0),
        }
    }

    pub fn to_json(&self) -> Value {
        let mut value = match &self.body {
            OpBody::Swap(s) => json!({
                "opType": identity::OP_SWAP, "turn": s.turn, "seat": s.seat, "intentIndex": s.intent_index,
                "pool": s.pool.name(), "direction": s.direction.name(), "zeroForOne": s.zero_for_one,
                "amountIn": s.amount_in.to_string(), "amountSpecified": s.amount_specified.to_string(),
                "minOut": s.min_out.to_string(), "payer": addr_hex(&s.payer),
                "recipient": addr_hex(&s.recipient),
                "expectedAmountIn": s.amount_in.to_string(), "expectedAmountOut": s.expected_out.to_string(),
                "expectedPreReserves": s.previous.to_json(), "expectedPostReserves": s.new.to_json(),
            }),
            OpBody::Shock(s) => json!({
                "opType": identity::OP_SHOCK, "turn": s.turn, "pool": s.pool.name(), "inject": s.inject,
                "magnitudePercent": s.magnitude_percent.to_string(),
                "expectedRequestedQty": s.requested.to_string(), "expectedRealizedQty": s.realized.to_string(),
                "expectedPreviousQty": s.previous_qty.to_string(), "expectedPreviousMgc": s.previous_mgc.to_string(),
                "expectedNewQty": s.new_qty.to_string(),
            }),
        };
        value["opId"] = json!(self.id.hex());
        value["payloadCommitment"] = json!(hex32(&self.payload_commitment));
        value["identityVersion"] = json!(IDENTITY_VERSION);
        value["planIndex"] = json!(self.plan_index);
        value
    }
}

pub fn addr_hex(address: &Address) -> String {
    format!("0x{}", hex::encode(address))
}

/// Parameters of one scheduled START shock, derived independently of the chain and of the Engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduledShock {
    pub inject: bool,
    pub magnitude_percent: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DeriveError {
    Malformed(String),
    MissingIntent { seat: usize, index: usize },
    IntentMismatch { seat: usize, index: usize, field: &'static str },
    DuplicateOperation { seat: usize, index: usize },
    UnscheduledShock,
    MissingShock,
    DuplicateShock,
    OutOfOrderShock,
    ShockMismatch { field: &'static str },
    Range(String),
    UnknownSeat(u8),
}

impl std::fmt::Display for DeriveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for DeriveError {}

/// The Engine's output for a Turn, taken as the single decision point for economics.
#[derive(Clone, Debug)]
pub struct TurnPlan {
    pub turn: u32,
    pub output: Value,
    pub plan_digest: Word,
}

impl TurnPlan {
    pub fn new(turn: u32, output: Value) -> Result<TurnPlan, DeriveError> {
        let events = output["events"].as_array().ok_or_else(|| DeriveError::Malformed("events".into()))?;
        let state_digest = output["stateDigest"].as_str().ok_or_else(|| DeriveError::Malformed("stateDigest".into()))?;
        let mut hasher_input: Vec<u8> = Vec::new();
        hasher_input.extend_from_slice(state_digest.as_bytes());
        for event in events {
            hasher_input.extend_from_slice(&sha256(&[canon(event).as_bytes()]));
        }
        let plan_digest = sha256(&[b"market-plan/v1", &hasher_input]);
        Ok(TurnPlan { turn, output, plan_digest })
    }

    pub fn events(&self) -> &[Value] {
        self.output["events"].as_array().map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn state_digest(&self) -> &str {
        self.output["stateDigest"].as_str().unwrap_or("")
    }
}

fn index(value: &Value) -> Result<usize, DeriveError> {
    dec(value).and_then(|n| usize::try_from(n).map_err(|_| DeriveError::Range("index".into())))
}

fn require_same(actual: &Value, expected: &Value, seat: usize, index: usize, field: &'static str)
    -> Result<(), DeriveError> {
    if actual == expected {
        Ok(())
    } else {
        Err(DeriveError::IntentMismatch { seat, index, field })
    }
}

/// Derive the ordered market operations from the Engine plan. Only `SWAP_EXECUTED`, `SHOCK_APPLIED`
/// and `INTENT_COLLECTED` events are consulted. The Engine's rejection precedence is never
/// re-implemented here: rejected intents and fee events simply have no `SWAP_EXECUTED` event.
pub fn derive_operations(plan: &TurnPlan, scheduled: Option<&ScheduledShock>, identity: &DeploymentIdentity)
    -> Result<Vec<MarketOperation>, DeriveError> {
    derive_operations_from(plan, scheduled, identity, 0, identity.raw_genesis_mgc)
}

/// Derive an attempt-wide sequence using the journal cursor and the Engine pre-Turn RAW mGC.
pub fn derive_operations_from(
    plan: &TurnPlan, scheduled: Option<&ScheduledShock>, identity: &DeploymentIdentity,
    committed: u64, raw_mgc: u128,
) -> Result<Vec<MarketOperation>, DeriveError> {
    use std::collections::BTreeMap;
    let ordinal = |index: usize| {
        u64::try_from(index).ok().and_then(|position| committed.checked_add(position))
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| DeriveError::Range("operation ordinal".into()))
    };
    let mut intents: BTreeMap<(usize, usize), &Value> = BTreeMap::new();
    for event in plan.events() {
        if event["type"] == "INTENT_COLLECTED" {
            let payload = &event["payload"];
            let key = (index(&payload["seat"])?, index(&payload["intentIndex"])?);
            if intents.insert(key, &payload["intent"]).is_some() {
                return Err(DeriveError::Malformed(format!("duplicate INTENT_COLLECTED {key:?}")));
            }
        }
    }
    let mut ops: Vec<MarketOperation> = Vec::new();
    let mut seen_swaps: Vec<(usize, usize)> = Vec::new();
    let mut shock_seen = false;
    for event in plan.events() {
        let payload = &event["payload"];
        match event["type"].as_str() {
            Some("SHOCK_APPLIED") => {
                if shock_seen {
                    return Err(DeriveError::DuplicateShock);
                }
                shock_seen = true;
                if !ops.is_empty() {
                    return Err(DeriveError::OutOfOrderShock);
                }
                let schedule = scheduled.ok_or(DeriveError::UnscheduledShock)?;
                let (previous, next) = (dec(&payload["previousReserveQty"])?, dec(&payload["newReserveQty"])?);
                let (requested, realized) = (dec(&payload["requestedQty"])?, dec(&payload["realizedQty"])?);
                let direction = if schedule.inject { "INJECT" } else { "DRAIN" };
                if payload["direction"] != direction {
                    return Err(DeriveError::ShockMismatch { field: "direction" });
                }
                let scaled = previous.checked_mul(u128::from(schedule.magnitude_percent))
                    .ok_or_else(|| DeriveError::Range("previousReserveQty * magnitudePercent".into()))?;
                if requested != scaled / 100 {
                    return Err(DeriveError::ShockMismatch { field: "magnitudePercent" });
                }
                let id = logical_shock_id(identity, plan.turn, &identity.pool(Pool::Raw).pool_id);
                ops.push(MarketOperation {
                    id,
                    payload_commitment: shock_payload_commitment(&id, schedule.inject, schedule.magnitude_percent),
                    plan_index: ops.len(),
                    ordinal: ordinal(ops.len())?,
                    body: OpBody::Shock(ShockOp {
                        turn: plan.turn, pool: Pool::Raw, inject: schedule.inject,
                        magnitude_percent: schedule.magnitude_percent, requested, realized,
                        previous_qty: previous, previous_mgc: raw_mgc, new_qty: next,
                    }),
                });
            }
            Some("SWAP_EXECUTED") => {
                let seat = index(&payload["seat"])?;
                let idx = index(&payload["intentIndex"])?;
                if seen_swaps.contains(&(seat, idx)) {
                    return Err(DeriveError::DuplicateOperation { seat, index: idx });
                }
                seen_swaps.push((seat, idx));
                let intent = intents.get(&(seat, idx)).ok_or(DeriveError::MissingIntent { seat, index: idx })?;
                require_same(&intent["type"], &json!("swap"), seat, idx, "type")?;
                require_same(&intent["pool"], &payload["pool"], seat, idx, "pool")?;
                require_same(&intent["direction"], &payload["direction"], seat, idx, "direction")?;
                require_same(&intent["amountIn"], &payload["amountIn"], seat, idx, "amountIn")?;
                let pool = payload["pool"].as_str().and_then(Pool::from_name)
                    .ok_or_else(|| DeriveError::Malformed("pool".into()))?;
                let direction = match payload["direction"].as_str() {
                    Some("buy") => Direction::Buy,
                    Some("sell") => Direction::Sell,
                    _ => return Err(DeriveError::Malformed("direction".into())),
                };
                let amount_in = dec(&payload["amountIn"])?;
                let min_out = dec(&intent["minOut"])?;
                if amount_in == 0 {
                    return Err(DeriveError::Range("exact input must be positive".into()));
                }
                let amount_specified = ExactInput(amount_in);
                let seat_u8 = u8::try_from(seat).map_err(|_| DeriveError::UnknownSeat(u8::MAX))?;
                let account = identity.seat_account(seat_u8)?;
                let intent_u32 = u32::try_from(idx).map_err(|_| DeriveError::Range("intentIndex".into()))?;
                let binding = identity.pool(pool);
                let zero_for_one = match direction {
                    Direction::Buy => binding.gc_is_currency0,
                    Direction::Sell => !binding.gc_is_currency0,
                };
                let key = identity.pool_key(pool);
                let (token_in, token_out) = if zero_for_one {
                    (key.currency0, key.currency1)
                } else {
                    (key.currency1, key.currency0)
                };
                let id = logical_swap_id(identity, plan.turn, seat_u8, intent_u32);
                if ops.iter().any(|op| op.id == id) {
                    return Err(DeriveError::DuplicateOperation { seat, index: idx });
                }
                ops.push(MarketOperation {
                    id,
                    payload_commitment: exact_input_commitment(
                        &id, &binding.pool_id, zero_for_one, amount_specified, min_out, &account, &account,
                    ),
                    plan_index: ops.len(),
                    ordinal: ordinal(ops.len())?,
                    body: OpBody::Swap(SwapOp {
                        turn: plan.turn, seat: seat_u8, intent_index: intent_u32, pool, direction, amount_in,
                        min_out, payer: account, recipient: account, zero_for_one, token_in, token_out, amount_specified,
                        expected_out: dec(&payload["amountOut"])?,
                        previous: Reserves::from_json(&payload["previousReserves"])?,
                        new: Reserves::from_json(&payload["newReserves"])?,
                    }),
                });
            }
            _ => {}
        }
    }
    if scheduled.is_some() && !shock_seen {
        return Err(DeriveError::MissingShock);
    }
    Ok(ops)
}

/// Where a receipt came from. Only `Chain` is evidence of Uniswap execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Provenance {
    Chain(ChainProvenance),
    Native,
    Simulation,
    TestDouble { label: &'static str },
}

/// Defined in `crate::chain`, where alone it can be minted (private fields, module-private constructor).
pub use crate::chain::ChainProvenance;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceiptBody {
    Swap { seat: u8, token_in: Address, token_out: Address, amount_in: u128, amount_out: u128, previous: Reserves, new: Reserves },
    Shock { requested: u128, realized: u128, previous_qty: u128, previous_mgc: u128, new_qty: u128 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiptMetadata {
    pub ordinal: u64,
    pub tx_index: u64,
    pub gas_used: u64,
}

/// What a port returns for a settled operation. Not yet compared with the plan.
/// Provenance is fixed when the port creates the receipt.
///
/// ```compile_fail,E0616
/// use market_settlement::core::{ChainProvenance, Provenance, Receipt};
/// fn relabel(receipt: &mut Receipt, chain: ChainProvenance) {
///     receipt.provenance = Provenance::Chain(chain);
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    provenance: Provenance,
    pub op_id: OperationId,
    pub payload_commitment: Word,
    /// Total order of settlement events (block and log order). Used by the shock gates.
    pub position: u64,
    pub body: ReceiptBody,
    pub metadata: ReceiptMetadata,
    /// Reserved for a public-chain addendum. Always `None` for a local chain; no finality is claimed.
    pub finality_ref: Option<String>,
}

impl Receipt {
    pub fn new(
        provenance: Provenance,
        op_id: OperationId,
        payload_commitment: Word,
        position: u64,
        body: ReceiptBody,
        metadata: ReceiptMetadata,
        finality_ref: Option<String>,
    ) -> Self {
        Self { provenance, op_id, payload_commitment, position, body, metadata, finality_ref }
    }

    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReceiptError {
    /// The commitment differs: the slot was consumed by a different payload.
    OtherPayload,
    /// Identity, kind or any number differs from the plan.
    Divergence(String),
    NotChainProvenance,
}

/// A receipt proven equal to the plan, of any provenance. Only `verify_receipt` builds one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedReceipt {
    receipt: Receipt,
}

impl VerifiedReceipt {
    pub fn receipt(&self) -> &Receipt {
        &self.receipt
    }

    pub fn is_chain_execution(&self) -> bool {
        matches!(self.receipt.provenance, Provenance::Chain(_))
    }
}

/// A verified receipt of an actual chain execution. `Native`, `Simulation` and `TestDouble`
/// provenance cannot be converted into one.
///
/// Native provenance does not type-check:
///
/// ```compile_fail
/// use market_settlement::core::*;
/// let verified: VerifiedReceipt = todo!();
/// let _ = ConfirmedReceipt::new(Provenance::Native, verified);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmedReceipt {
    verified: VerifiedReceipt,
    chain: ChainProvenance,
}

impl ConfirmedReceipt {
    pub fn new(chain: ChainProvenance, verified: VerifiedReceipt) -> Result<ConfirmedReceipt, ReceiptError> {
        if verified.receipt.provenance != Provenance::Chain(chain.clone()) {
            return Err(ReceiptError::NotChainProvenance);
        }
        Ok(ConfirmedReceipt { verified, chain })
    }

    pub fn try_from_verified(verified: VerifiedReceipt) -> Result<ConfirmedReceipt, ReceiptError> {
        match verified.receipt.provenance.clone() {
            Provenance::Chain(chain) => ConfirmedReceipt::new(chain, verified),
            _ => Err(ReceiptError::NotChainProvenance),
        }
    }

    pub fn chain(&self) -> &ChainProvenance {
        &self.chain
    }

    pub fn verified(&self) -> &VerifiedReceipt {
        &self.verified
    }
}

fn mismatch(field: &str) -> ReceiptError {
    ReceiptError::Divergence(field.to_string())
}

/// Receipt equality gate (journal spec 5.2): identity, commitment and every planned number.
pub fn verify_receipt(op: &MarketOperation, receipt: Receipt) -> Result<VerifiedReceipt, ReceiptError> {
    if receipt.op_id != op.id {
        return Err(mismatch("opId"));
    }
    if receipt.payload_commitment != op.payload_commitment {
        return Err(ReceiptError::OtherPayload);
    }
    if receipt.metadata.ordinal != op.ordinal {
        return Err(mismatch("ordinal"));
    }
    match (&op.body, &receipt.body) {
        (OpBody::Swap(s), ReceiptBody::Swap { seat, token_in, token_out, amount_in, amount_out, previous, new }) => {
            if (*seat, *token_in, *token_out) != (s.seat, s.token_in, s.token_out) {
                return Err(mismatch("seat or swap tokens"));
            }
            if *amount_in != s.amount_in {
                return Err(mismatch("amountIn"));
            }
            if *amount_out != s.expected_out {
                return Err(mismatch("amountOut"));
            }
            if *previous != s.previous {
                return Err(mismatch("previousReserves"));
            }
            if *new != s.new {
                return Err(mismatch("newReserves"));
            }
        }
        (OpBody::Shock(s), ReceiptBody::Shock { requested, realized, previous_qty, previous_mgc, new_qty }) => {
            if (*requested, *realized, *previous_qty, *previous_mgc, *new_qty)
                != (s.requested, s.realized, s.previous_qty, s.previous_mgc, s.new_qty) {
                return Err(mismatch("shock"));
            }
        }
        _ => return Err(mismatch("kind")),
    }
    if let Provenance::Chain(chain) = receipt.provenance() {
        if !chain.matches_operation(op) {
            return Err(mismatch("attested logical key, payload or ordinal"));
        }
    }
    Ok(VerifiedReceipt { receipt })
}
