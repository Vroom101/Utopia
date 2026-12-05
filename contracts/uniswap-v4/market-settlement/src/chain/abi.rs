//! ABI decoding for the final authority, custodian and hook interfaces.
//! The RPC adapter must check the emitting addresses and transaction/chain evidence before
//! combining these events into a receipt.

use agent_capital_identity::keccak256;

use crate::core::{Address, BindingV2, OperationId, Reserves, Word};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Layout,
    Topic,
    Range,
}

pub(super) fn words<const N: usize>(data: &[u8]) -> Result<[Word; N], DecodeError> {
    if data.len() != N * 32 {
        return Err(DecodeError::Layout);
    }
    Ok(std::array::from_fn(|i| data[i * 32..(i + 1) * 32].try_into().expect("word length")))
}

fn event<'a, const N: usize>(signature: &str, topics: &'a [Word]) -> Result<&'a [Word; N], DecodeError> {
    let topics: &[Word; N] = topics.try_into().map_err(|_| DecodeError::Layout)?;
    if topics.first() != Some(&keccak256(signature.as_bytes())) {
        return Err(DecodeError::Topic);
    }
    Ok(topics)
}

fn narrow<const N: usize>(word: Word) -> Result<[u8; N], DecodeError> {
    let (prefix, value) = word.split_at(32 - N);
    if prefix.iter().any(|&byte| byte != 0) {
        return Err(DecodeError::Range);
    }
    Ok(value.try_into().expect("suffix length"))
}

pub(super) fn amount(value: Word) -> Result<u128, DecodeError> { Ok(u128::from_be_bytes(narrow(value)?)) }
pub(super) fn uint64(value: Word) -> Result<u64, DecodeError> { Ok(u64::from_be_bytes(narrow(value)?)) }
fn uint32(value: Word) -> Result<u32, DecodeError> { Ok(u32::from_be_bytes(narrow(value)?)) }
fn uint8(value: Word) -> Result<u8, DecodeError> { Ok(narrow::<1>(value)?[0]) }
fn boolean(value: Word) -> Result<bool, DecodeError> {
    match uint8(value)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(DecodeError::Range),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptView {
    pub status: u8,
    pub attempt: u32,
    pub first_turn: u32,
    pub chain_id: u64,
    pub logical_match_id: Word,
    pub binding_digest: Word,
    pub raw_pool_id: Word,
    pub journal_digest: Word,
    pub router: Address,
    pub hook: Address,
    pub vault: Address,
    pub controller: Address,
    pub pool_manager: Address,
    pub swap_operator: Address,
    pub shock_operator: Address,
}

impl AttemptView {
    pub fn decode(data: &[u8]) -> Result<Self, DecodeError> {
        let [status, attempt, first_turn, chain_id, logical_match_id, binding_digest, raw_pool_id, journal_digest,
            router, hook, vault, controller, pool_manager, swap_operator, shock_operator] = words(data)?;
        Ok(Self {
            status: uint8(status)?, attempt: uint32(attempt)?, first_turn: uint32(first_turn)?,
            chain_id: uint64(chain_id)?, logical_match_id, binding_digest, raw_pool_id, journal_digest,
            router: narrow(router)?, hook: narrow(hook)?, vault: narrow(vault)?, controller: narrow(controller)?,
            pool_manager: narrow(pool_manager)?, swap_operator: narrow(swap_operator)?, shock_operator: narrow(shock_operator)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    pub logical_key: OperationId,
    pub payload_commitment: Word,
    pub ordinal: u64,
    pub seat: u8,
    pub token_in: Address,
    pub amount_in: u128,
    pub token_out: Address,
    pub amount_out: u128,
}

impl Settled {
    pub const SIGNATURE: &str = "Settled(bytes32,bytes32,uint64,uint8,address,uint256,address,uint256)";

    pub fn decode(topics: &[Word], data: &[u8]) -> Result<Self, DecodeError> {
        let &[_, logical_key, payload_commitment, ordinal] = event(Self::SIGNATURE, topics)?;
        let [seat, token_in, amount_in, token_out, amount_out] = words(data)?;
        Ok(Self { logical_key: OperationId(logical_key), payload_commitment, ordinal: uint64(ordinal)?,
            seat: uint8(seat)?, token_in: narrow(token_in)?, amount_in: amount(amount_in)?,
            token_out: narrow(token_out)?, amount_out: amount(amount_out)? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShockSettled {
    pub attempt_id: Word,
    pub ordinal: u64,
    pub logical_key: OperationId,
    pub turn: u32,
    pub inject: bool,
    pub magnitude_percent: u128,
    pub previous: Reserves,
    pub next_qty: u128,
}

impl ShockSettled {
    pub const SIGNATURE: &str = "ShockSettled(bytes32,uint64,bytes32,uint32,bool,uint256,uint256,uint256,uint256)";

    pub fn decode(topics: &[Word], data: &[u8]) -> Result<Self, DecodeError> {
        let &[_, attempt_id, ordinal, logical_key] = event(Self::SIGNATURE, topics)?;
        let [turn, inject, magnitude, prev_qty, prev_mgc, next_qty] = words(data)?;
        Ok(Self { attempt_id, ordinal: uint64(ordinal)?, logical_key: OperationId(logical_key),
            turn: uint32(turn)?, inject: boolean(inject)?, magnitude_percent: amount(magnitude)?,
            previous: Reserves { qty: amount(prev_qty)?, mgc: amount(prev_mgc)? }, next_qty: amount(next_qty)? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShockOrdinalConsumed {
    pub ordinal: u64,
    pub logical_key: OperationId,
}

impl ShockOrdinalConsumed {
    pub const SIGNATURE: &str = "ShockOrdinalConsumed(uint64,bytes32)";

    pub fn decode(topics: &[Word], data: &[u8]) -> Result<Self, DecodeError> {
        let &[_, ordinal, logical_key] = event(Self::SIGNATURE, topics)?;
        words::<0>(data)?;
        Ok(Self { ordinal: uint64(ordinal)?, logical_key: OperationId(logical_key) })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShockApplied {
    pub pool_id: Word,
    pub logical_key: OperationId,
    pub payload_commitment: Word,
    pub turn: u32,
    pub inject: bool,
    pub magnitude_percent: u128,
    pub requested_qty: u128,
    pub realized_qty: u128,
    pub previous_qty: u128,
    pub new_qty: u128,
}

impl ShockApplied {
    pub const SIGNATURE: &str = "ShockApplied(bytes32,bytes32,bytes32,uint32,bool,uint256,uint256,uint256,uint256,uint256)";

    pub fn decode(topics: &[Word], data: &[u8]) -> Result<Self, DecodeError> {
        let &[_, pool_id, logical_key, payload_commitment] = event(Self::SIGNATURE, topics)?;
        let [turn, inject, magnitude, requested, realized, previous, new] = words(data)?;
        Ok(Self { pool_id, logical_key: OperationId(logical_key), payload_commitment,
            turn: uint32(turn)?, inject: boolean(inject)?, magnitude_percent: amount(magnitude)?,
            requested_qty: amount(requested)?, realized_qty: amount(realized)?,
            previous_qty: amount(previous)?, new_qty: amount(new)? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationSettled {
    pub logical_key: OperationId,
    pub payload_commitment: Word,
    pub turn: u32,
    pub seat: u8,
    pub intent_index: u32,
    pub amount_in: u128,
    pub amount_out: u128,
}

impl OperationSettled {
    pub const SIGNATURE: &str = "OperationSettled(bytes32,bytes32,uint32,uint8,uint32,uint256,uint256)";

    pub fn decode(topics: &[Word], data: &[u8]) -> Result<Self, DecodeError> {
        let &[_, logical_key, payload_commitment, turn] = event(Self::SIGNATURE, topics)?;
        let [seat, intent_index, amount_in, amount_out] = words(data)?;
        Ok(Self { logical_key: OperationId(logical_key), payload_commitment, turn: uint32(turn)?,
            seat: uint8(seat)?, intent_index: uint32(intent_index)?, amount_in: amount(amount_in)?,
            amount_out: amount(amount_out)? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrappedError<'a> {
    pub target: Address,
    pub call_selector: [u8; 4],
    pub reason: &'a [u8],
    pub details: &'a [u8],
}

impl<'a> WrappedError<'a> {
    pub const SIGNATURE: &str = "WrappedError(address,bytes4,bytes,bytes)";

    pub fn decode(revert: &'a [u8]) -> Result<Self, DecodeError> {
        if revert.get(..4) != Some(&keccak256(Self::SIGNATURE.as_bytes())[..4]) {
            return Err(DecodeError::Topic);
        }
        let args = &revert[4..];
        let [target, call_selector, reason_offset, details_offset] =
            words(args.get(..128).ok_or(DecodeError::Layout)?)?;
        let read_offset = |value| usize::try_from(uint64(value)?).map_err(|_| DecodeError::Range);
        let reason_offset = read_offset(reason_offset)?;
        let details_offset = read_offset(details_offset)?;
        if reason_offset != 128 || call_selector[4..].iter().any(|&b| b != 0) {
            return Err(DecodeError::Layout);
        }
        let read_bytes = |offset: usize| -> Result<(&[u8], usize), DecodeError> {
            let start = offset.checked_add(32).ok_or(DecodeError::Layout)?;
            let [length] = words(args.get(offset..start).ok_or(DecodeError::Layout)?)?;
            let length = read_offset(length)?;
            let end = start.checked_add(length).ok_or(DecodeError::Layout)?;
            let next = end.checked_add((32 - length % 32) % 32).ok_or(DecodeError::Layout)?;
            // The PoolManager copies revert data into memory without explicitly padding it.
            args.get(end..next).ok_or(DecodeError::Layout)?;
            Ok((&args[start..end], next))
        };
        let (reason, next) = read_bytes(reason_offset)?;
        if next != details_offset {
            return Err(DecodeError::Layout);
        }
        let (details, end) = read_bytes(details_offset)?;
        if end != args.len() {
            return Err(DecodeError::Layout);
        }
        Ok(Self { target: narrow(target)?, call_selector: call_selector[..4].try_into().unwrap(), reason, details })
    }
}

/// Return the innermost revert selector, following any valid Uniswap WrappedError envelopes.
pub fn revert_selector(mut data: &[u8]) -> Result<[u8; 4], DecodeError> {
    let wrapper = &keccak256(WrappedError::SIGNATURE.as_bytes())[..4];
    while data.get(..4) == Some(wrapper) {
        data = WrappedError::decode(data)?.reason;
    }
    data.get(..4).ok_or(DecodeError::Layout)?.try_into().map_err(|_| DecodeError::Layout)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptAdmitted {
    pub authorization: Word,
    pub digest: Word,
    pub binding: BindingV2,
}

impl AttemptAdmitted {
    pub const SIGNATURE: &str = "AttemptAdmitted(bytes32,bytes32,bytes32,bytes32,(bytes32,uint32,bytes32,bytes32,bytes32,uint256,bytes32,uint32,address,address,address,address,address,address,address,address,address,address,address,bytes32,bytes32,bytes32,uint256,uint256,uint256,uint256,uint256))";

    pub fn decode(topics: &[Word], data: &[u8]) -> Result<Self, DecodeError> {
        let &[_, event_match, event_attempt] = event(Self::SIGNATURE, topics)?;
        let [digest, authorization, logical_match_id, attempt, attempt_id, scenario_id, ruleset_sha256,
            chain_id, match_domain, first_turn, pool_manager, hook, router, gc, raw, part, vault, controller,
            authority, swap_operator, shock_operator, shock_schedule_root, seats_hash, routes_hash,
            raw_genesis_qty, raw_genesis_mgc, part_genesis_qty, part_genesis_mgc, gc_supply] = words(data)?;
        if (event_match, event_attempt) != (logical_match_id, attempt_id) {
            return Err(DecodeError::Layout);
        }
        Ok(Self { authorization, digest, binding: BindingV2 {
            logical_match_id, attempt: uint32(attempt)?, attempt_id, scenario_id, ruleset_sha256,
            chain_id: uint64(chain_id)?, match_domain, first_turn: uint32(first_turn)?,
            pool_manager: narrow(pool_manager)?, hook: narrow(hook)?, router: narrow(router)?,
            gc: narrow(gc)?, raw: narrow(raw)?, part: narrow(part)?, vault: narrow(vault)?,
            controller: narrow(controller)?, authority: narrow(authority)?, swap_operator: narrow(swap_operator)?,
            shock_operator: narrow(shock_operator)?, shock_schedule_root, seats_hash, routes_hash,
            raw_genesis_qty: amount(raw_genesis_qty)?, raw_genesis_mgc: amount(raw_genesis_mgc)?,
            part_genesis_qty: amount(part_genesis_qty)?, part_genesis_mgc: amount(part_genesis_mgc)?,
            gc_supply: amount(gc_supply)?,
        } })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomSwap {
    pub pool_id: Word,
    pub buy: bool,
    pub amount_in: u128,
    pub amount_out: u128,
    pub post: Reserves,
}

impl CustomSwap {
    pub const SIGNATURE: &str = "CustomSwap(bytes32,bool,uint256,uint256,uint256,uint256)";

    pub fn decode(topics: &[Word], data: &[u8]) -> Result<Self, DecodeError> {
        let &[_, pool_id] = event(Self::SIGNATURE, topics)?;
        let [buy, input, output, qty, mgc] = words(data)?;
        Ok(Self { pool_id, buy: boolean(buy)?, amount_in: amount(input)?, amount_out: amount(output)?,
            post: Reserves { qty: amount(qty)?, mgc: amount(mgc)? } })
    }
}
