//! Modified R1 commitments and the two explicitly selectable adapter wire formats.
use agent_capital_identity::binding::v2::word_u128;
use agent_capital_identity::{encode, keccak256, word_address, word_bool, word_i128, word_u64};
use serde_json::{json, Value};

use crate::core::{addr_hex, hex32, Address, Direction, MarketOperation, OpBody, Pool, PoolKey, Receipt, Word};
use crate::port::{key_words, swap_words, PortError, SignedTx};

const KEY: &str = "PoolKey(address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)";
const SWAP: &str = "OperationSwap(PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut)";
const OP: &str = "CustodianOp(OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 deadlineBlock,uint64 ordinal)";
const AUTH: &str = "EngineSwapAuthorizationV1(bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,uint64 signerEpoch,CustodianOp op)";
const REQUEST: &str = "EngineSwapRequestV1(bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 ordinal)";
const DOMAIN: &str = "EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)";

pub const REQUEST_SCHEME: &str = "ENGINE_SWAP_REQUEST_V1";
pub const AUTH_SCHEME: &str = "EngineSwapAuthorizationV1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterAbi { CanonicalCandidate, LegacyFixture }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarketMethod { BuyRaw, SellRaw, BuyPart, SellPart }

impl MarketMethod {
    pub fn for_swap(pool: Pool, direction: Direction) -> Self {
        match (pool, direction) {
            (Pool::Raw, Direction::Buy) => Self::BuyRaw,
            (Pool::Raw, Direction::Sell) => Self::SellRaw,
            (Pool::Part, Direction::Buy) => Self::BuyPart,
            (Pool::Part, Direction::Sell) => Self::SellPart,
        }
    }

    pub fn index(self) -> u8 { self as u8 }
    pub fn operation_type(self) -> Word {
        let name = ["BUYRAW", "SELLRAW", "BUYPART", "SELLPART"][usize::from(self.index())];
        keccak256(format!("PARTICLECS_U2_{name}").as_bytes())
    }

    pub fn selector(self, abi: AdapterAbi) -> [u8; 4] {
        const CANONICAL: [[u8; 4]; 4] = [
            [0x74, 0x9d, 0x5d, 0xce], [0x7f, 0xd5, 0x40, 0x83],
            [0x79, 0xaf, 0xa1, 0x35], [0x80, 0x34, 0x8b, 0x79],
        ];
        const LEGACY: [[u8; 4]; 4] = [
            [0x90, 0xbf, 0x7e, 0xe4], [0xe2, 0x09, 0xc3, 0x6e],
            [0x95, 0x79, 0xb8, 0xa8], [0xfe, 0x17, 0x5c, 0x0e],
        ];
        match abi {
            AdapterAbi::CanonicalCandidate => CANONICAL[usize::from(self.index())],
            AdapterAbi::LegacyFixture => LEGACY[usize::from(self.index())],
        }
    }
}

fn struct_hash(types: &[&str], fields: &[Word]) -> Word {
    let mut bytes = keccak256(types.concat().as_bytes()).to_vec();
    bytes.extend(encode(fields));
    keccak256(&bytes)
}

/// Full-width Solidity ABI words, in declaration order, for the two nested structs.
/// A request fixes these words before selecting a deadline or signing epoch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwapRequest {
    pub chain_id: Word,
    pub adapter: Address,
    pub attempt_id: Word,
    pub binding_digest: Word,
    pub account: Address,
    pub seat: u8,
    pub key: [Word; 5],
    pub swap: [Word; 8],
    pub expected: [Word; 4],
    pub ordinal: u64,
}

impl SwapRequest {
    pub(crate) fn from_journal(header: &Value, request: &Value, op: &Value) -> Option<Self> {
        let swap = &op["swap"];
        let key = &swap["key"];
        let tick: i32 = key["tickSpacing"].as_str()?.parse().ok()?;
        let fee = decimal_u64(&key["fee"])?;
        let input = decimal_u128(&op["expectedAmountIn"])?;
        if !(-(1 << 23)..(1 << 23)).contains(&tick) || fee >= 1 << 24 || input == 0
            || swap["amountSpecified"] != format!("-{input}") || key["hooks"] != header["hook"]
        {
            return None;
        }
        let mut negative = [0xff; 32];
        negative[16..].copy_from_slice(&input.wrapping_neg().to_be_bytes());
        Some(Self {
            chain_id: word_u64(decimal_u64(&header["chainId"])?),
            attempt_id: fixed(&header["attemptId"])?,
            binding_digest: fixed(&header["deploymentRecordDigest"])?,
            account: fixed(&request["governedAccount"])?,
            adapter: fixed(&request["adapter"])?,
            seat: request["seat"].as_u64()?.try_into().ok()?,
            key: [word_address(&fixed(&key["currency0"])?), word_address(&fixed(&key["currency1"])?),
                word_u64(fee), word_i128(tick.into()), word_address(&fixed(&key["hooks"])?)],
            swap: [word_u64(u32::try_from(decimal_u64(&swap["turn"])?).ok()?.into()),
                word_u64(u8::try_from(decimal_u64(&swap["seat"])?).ok()?.into()),
                word_u64(u32::try_from(decimal_u64(&swap["intentIndex"])?).ok()?.into()),
                fixed(&swap["logicalKey"])?, fixed(&swap["payloadCommitment"])?,
                word_bool(swap["zeroForOne"].as_bool()?), negative, word_u128(decimal_u128(&swap["minOut"])?)],
            expected: [word_u128(decimal_u128(&op["expectedPrevQty"])?), word_u128(decimal_u128(&op["expectedPrevMgc"])?),
                word_u128(input), word_u128(decimal_u128(&op["expectedAmountOut"])?)],
            ordinal: decimal_u64(&op["ordinal"])?,
        })
    }

    pub fn for_operation(chain_id: u64, adapter: Address, attempt_id: Word, binding_digest: Word,
        account: Address, key: PoolKey, op: &MarketOperation) -> Result<Self, PortError>
    {
        let OpBody::Swap(swap) = &op.body else { return Err(rejected("expected a discretionary swap")); };
        let words = swap_words(op, swap, 0);
        Ok(Self {
            chain_id: word_u64(chain_id), adapter, attempt_id, binding_digest, account, seat: swap.seat,
            key: key_words(key), swap: words[..8].try_into().expect("swap words"),
            expected: words[8..12].try_into().expect("expected amount words"), ordinal: op.ordinal,
        })
    }

    pub fn pool_key_hash(&self) -> Word { struct_hash(&[KEY], &self.key) }

    pub fn swap_hash(&self) -> Word {
        let mut fields = vec![self.pool_key_hash()];
        fields.extend(self.swap);
        struct_hash(&[SWAP, KEY], &fields)
    }

    pub fn custodian_hash(&self, deadline: u64) -> Word {
        let mut fields = vec![self.swap_hash()];
        fields.extend(self.expected);
        fields.extend([word_u64(deadline), word_u64(self.ordinal)]);
        struct_hash(&[OP, SWAP, KEY], &fields)
    }

    fn identity_words(&self) -> [Word; 4] {
        [self.attempt_id, self.binding_digest, word_address(&self.account), word_u64(self.seat.into())]
    }

    pub fn digest(&self) -> Word {
        let mut fields = self.identity_words().to_vec();
        fields.push(self.swap_hash());
        fields.extend(self.expected);
        fields.push(word_u64(self.ordinal));
        struct_hash(&[REQUEST, SWAP, KEY], &fields)
    }

    pub fn domain_separator(&self) -> Word {
        struct_hash(&[DOMAIN], &[keccak256(b"UtopiaEngineAuthorization"), keccak256(b"1"), self.chain_id,
            word_address(&self.adapter)])
    }

    pub fn authorization_hash(&self, deadline: u64, epoch: u64) -> Word {
        let mut fields = self.identity_words().to_vec();
        fields.extend([word_u64(epoch), self.custodian_hash(deadline)]);
        struct_hash(&[AUTH, OP, SWAP, KEY], &fields)
    }

    pub fn authorization_digest(&self, deadline: u64, epoch: u64) -> Word {
        let mut preimage = vec![0x19, 0x01];
        preimage.extend(self.domain_separator());
        preimage.extend(self.authorization_hash(deadline, epoch));
        keccak256(&preimage)
    }

    fn custodian_words(&self, deadline: u64) -> Vec<Word> {
        let mut words = self.key.to_vec();
        words.extend(self.swap);
        words.extend(self.expected);
        words.extend([word_u64(deadline), word_u64(self.ordinal)]);
        words
    }

    pub fn legacy_digest(&self, method: MarketMethod, deadline: u64) -> Word {
        let domain = b"AgentCapitalGovernedU2OperationTestOnlyV1";
        let words = [word_u64(10 * 32), self.chain_id, word_address(&self.adapter), self.attempt_id,
            self.binding_digest, word_address(&self.account), word_u64(self.swap[1][31].into()),
            keccak256(&encode(&self.custodian_words(deadline))), word_u64(deadline), word_u64(method.index().into())];
        let mut preimage = encode(&words);
        append_bytes(&mut preimage, domain);
        let mut message = b"\x19Ethereum Signed Message:\n32".to_vec();
        message.extend(keccak256(&preimage));
        keccak256(&message)
    }

    pub fn adapter_calldata(&self, abi: AdapterAbi, method: MarketMethod, deadline: u64, epoch: u64,
        signature: &[u8; 65]) -> Vec<u8>
    {
        let mut words = vec![self.attempt_id, self.binding_digest];
        if abi == AdapterAbi::CanonicalCandidate { words.push(word_u64(epoch)); }
        words.extend(self.custodian_words(deadline));
        if abi == AdapterAbi::LegacyFixture { words.push(word_u64(deadline)); }
        words.push(word_u64(((words.len() + 1) * 32) as u64));
        let mut call = method.selector(abi).to_vec();
        call.extend(encode(&words));
        append_bytes(&mut call, signature);
        call
    }

    pub fn reservation(&self) -> Value {
        json!({"scheme": REQUEST_SCHEME, "requestDigest": hex32(&self.digest()),
            "governedAccount": addr_hex(&self.account), "adapter": addr_hex(&self.adapter), "seat": self.seat})
    }

    pub fn custodian_json(&self, op: &MarketOperation, key: PoolKey, deadline: u64) -> Result<Value, PortError> {
        let OpBody::Swap(swap) = &op.body else { return Err(rejected("expected a discretionary swap")); };
        Ok(json!({
            "swap": {
                "key": {"currency0": addr_hex(&key.currency0), "currency1": addr_hex(&key.currency1),
                    "fee": key.fee.to_string(), "tickSpacing": key.tick_spacing.to_string(),
                    "hooks": addr_hex(&key.hooks)},
                "turn": swap.turn.to_string(), "seat": swap.seat.to_string(), "intentIndex": swap.intent_index.to_string(),
                "logicalKey": op.id.hex(), "payloadCommitment": hex32(&op.payload_commitment),
                "zeroForOne": swap.zero_for_one, "amountSpecified": format!("-{}", swap.amount_in),
                "minOut": swap.min_out.to_string()
            },
            "expectedPrevQty": swap.previous.qty.to_string(), "expectedPrevMgc": swap.previous.mgc.to_string(),
            "expectedAmountIn": swap.amount_in.to_string(), "expectedAmountOut": swap.expected_out.to_string(),
            "deadlineBlock": deadline.to_string(), "ordinal": op.ordinal.to_string()
        }))
    }
}

/// Write the length and padded payload of a dynamic ABI bytes value.
pub(crate) fn append_bytes(destination: &mut Vec<u8>, bytes: &[u8]) {
    destination.extend(word_u64(bytes.len() as u64));
    destination.extend(bytes);
    destination.resize(destination.len() + (32 - bytes.len() % 32) % 32, 0);
}

pub(crate) fn rejected(detail: impl Into<String>) -> PortError { PortError::Rejected(detail.into()) }

pub(crate) fn hex_bytes(bytes: &[u8]) -> String { format!("0x{}", hex::encode(bytes)) }

pub(crate) fn parse_bytes(value: &Value) -> Option<Vec<u8>> {
    let raw = value.as_str()?.strip_prefix("0x")?;
    hex::decode(raw).ok()
}

pub(crate) fn fixed<const N: usize>(value: &Value) -> Option<[u8; N]> {
    parse_bytes(value)?.try_into().ok()
}

pub(crate) fn decimal_u64(value: &Value) -> Option<u64> {
    let text = value.as_str()?;
    let number: u64 = text.parse().ok()?;
    (number.to_string() == text).then_some(number)
}

fn decimal_u128(value: &Value) -> Option<u128> {
    let text = value.as_str()?;
    let number: u128 = text.parse().ok()?;
    (number.to_string() == text).then_some(number)
}

pub(crate) fn word_as_u64(word: Word) -> Option<u64> {
    (word[..24] == [0_u8; 24]).then(|| u64::from_be_bytes(word[24..].try_into().expect("word tail")))
}

pub(crate) fn result_hash(bytes: &[u8]) -> Word {
    if bytes.is_empty() { [0; 32] } else { keccak256(bytes) }
}

/// BasicAccount's wallet signer signs the raw 32-byte generated message with EIP-191.
pub fn account_signing_digest(message: Word) -> Word {
    let mut input = b"\x19Ethereum Signed Message:\n32".to_vec();
    input.extend(message);
    keccak256(&input)
}

#[derive(Clone, Debug)]
pub struct GovernedSubmission {
    pub tx: SignedTx,
    pub authorization: Value,
    pub account_meta: Value,
}

#[derive(Clone, Debug)]
pub enum GovernedOutcome {
    Unseen,
    Unknown(String),
    ExpiredUnmined { tx_hash: Word, head: u64, broadcaster_nonce: u64 },
    RevokedUnmined { tx_hash: Word, head: u64, epoch: u64, broadcaster_nonce: u64 },
    Failed { tx_hash: Word, evidence: Value, selector: Option<String> },
    Confirmed { receipt: Receipt, evidence: Value },
}

impl GovernedOutcome {
    pub(crate) fn renewal_evidence(&self, hash: Word) -> Option<Value> {
        match self {
            Self::ExpiredUnmined { tx_hash, head, broadcaster_nonce } if *tx_hash == hash =>
                Some(json!({"kind": "ExpiredUnmined", "txHash": hex32(tx_hash), "headBlock": head.to_string(),
                    "broadcasterNonce": broadcaster_nonce.to_string()})),
            Self::RevokedUnmined { tx_hash, head, epoch, broadcaster_nonce } if *tx_hash == hash =>
                Some(json!({"kind": "RevokedUnmined", "txHash": hex32(tx_hash), "headBlock": head.to_string(),
                    "revokedEpoch": epoch.to_string(), "broadcasterNonce": broadcaster_nonce.to_string()})),
            _ => None,
        }
    }
}

/// Correlation fields fixed by the signed Account meta transaction.
#[derive(Clone, Copy, Debug)]
pub struct AccountCall {
    pub account: Address,
    pub operator: Address,
    pub adapter: Address,
    pub selector: [u8; 4],
    pub operation_type: Word,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountResult {
    pub ledger_id: Word,
    pub status: u8,
    pub result_hash: Word,
    pub result: Vec<u8>,
}

/// Decode the two official BasicAccount terminal events. Receipt/block provenance is
/// checked by the transport before calling this decoder.
pub fn account_result(call: AccountCall, logs: &[Value]) -> Result<AccountResult, PortError> {
    let transaction = hex32(&keccak256(b"TransactionEvent(uint256,bytes4,uint8,address,address,bytes32,bytes32)"));
    let execution = hex32(&keccak256(b"TxExecutionResult(uint256,bytes)"));
    let emitter = addr_hex(&call.account);
    let mut terminal = None;
    let mut selector = [0; 32];
    selector[..4].copy_from_slice(&call.selector);
    for log in logs.iter().filter(|log| log["address"] == emitter && log["topics"][0] == transaction) {
        let topics = log["topics"].as_array().ok_or_else(|| rejected("invalid Account event topics"))?;
        let bytes = parse_bytes(&log["data"]).ok_or_else(|| rejected("invalid Account event data"))?;
        let [status, target, kind, hash] = <[Word; 4]>::try_from(
            bytes.chunks_exact(32).map(|chunk| chunk.try_into().expect("ABI word")).collect::<Vec<_>>()
        ).map_err(|_| rejected("invalid Account event words"))?;
        if topics.len() != 4 || bytes.len() != 128 {
            return Err(rejected("invalid Account event layout"));
        }
        match word_as_u64(status) {
            Some(0 | 1) => continue, // New or pending ledger state.
            Some(5 | 6) => {}
            _ => return Err(rejected("unexpected Account execution status")),
        }
        let ledger_id = fixed(&topics[1]).filter(|id| *id != [0; 32])
            .ok_or_else(|| rejected("missing assigned Account ledger ID"))?;
        if fixed(&topics[2]) != Some(selector) || fixed(&topics[3]) != Some(word_address(&call.operator))
            || target != word_address(&call.adapter) || kind != call.operation_type || terminal.is_some()
        {
            return Err(rejected("unexpected or duplicate terminal Account event"));
        }
        terminal = Some((ledger_id, status[31], hash));
    }
    let (ledger_id, status, expected_hash) = terminal.ok_or_else(|| rejected("missing terminal Account event"))?;
    let mut results = logs.iter().filter(|log| log["address"] == emitter && log["topics"][0] == execution);
    let log = results.next().ok_or_else(|| rejected("missing Account execution result"))?;
    if results.next().is_some() || log["topics"].as_array().map(Vec::len) != Some(2)
        || fixed(&log["topics"][1]) != Some(ledger_id)
    {
        return Err(rejected("mismatched or duplicate Account execution result"));
    }
    let bytes = parse_bytes(&log["data"]).ok_or_else(|| rejected("invalid Account execution result"))?;
    let result = abi_bytes(&bytes).ok_or_else(|| rejected("invalid Account result encoding"))?.to_vec();
    if result_hash(&result) != expected_hash { return Err(rejected("Account resultHash differs from its bytes")); }
    Ok(AccountResult { ledger_id, status, result_hash: expected_hash, result })
}

pub(crate) fn abi_bytes(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.get(..32)? != word_u64(32) { return None; }
    let length = usize::try_from(word_as_u64(bytes.get(32..64)?.try_into().ok()?)?).ok()?;
    let end = 64_usize.checked_add(length)?;
    let padding = bytes.get(end..)?;
    if padding.len() != (32 - length % 32) % 32 || padding.iter().any(|byte| *byte != 0) { return None; }
    bytes.get(64..end)
}

pub(crate) fn amount_result(input: u128, output: u128) -> Vec<u8> {
    encode(&[word_u128(input), word_u128(output)])
}
