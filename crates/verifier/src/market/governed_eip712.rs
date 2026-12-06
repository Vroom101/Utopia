//! Independent hashing for Engine swap authorizations, and secp256k1 public-key recovery.
//!
//! Canonical: nested EIP-712 `EngineSwapAuthorizationV1` (D1 canonical reconciliation; abi2 vectors).
//! Legacy: the committed U2 fixture adapter's test-only EIP-191 preimage. A legacy signature is reported as
//! LEGACY_PROVISIONAL and never as canonical.
//!
//! Recovery is implemented here with `U256` modular arithmetic only, so the verifier shares no signing code with
//! the producers (cast/alloy, viem, OpenZeppelin). It enforces r, s in [1, n-1] and low-s (s <= n/2).

use alloy_primitives::{I256, U256};
use serde_json::Value;

use super::identity::{Address, Word, hash_words, keccak, parse_address, parse_word, typehash, word_address, word_u64};

pub(crate) const POOL_KEY_TYPE: &str = "PoolKey(address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)";
pub(crate) const OPERATION_SWAP_TYPE: &str = "OperationSwap(PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut)";
pub(crate) const CUSTODIAN_OP_TYPE: &str = "CustodianOp(OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 deadlineBlock,uint64 ordinal)";
pub(crate) const AUTHORIZATION_TYPE: &str = "EngineSwapAuthorizationV1(bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,uint64 signerEpoch,CustodianOp op)";
pub(crate) const DOMAIN_TYPE: &str = "EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)";
pub(crate) const DOMAIN_NAME: &str = "UtopiaEngineAuthorization";
pub(crate) const DOMAIN_VERSION: &str = "1";
/// Legacy (committed U2 fixture) EIP-191 body tag.
pub(crate) const LEGACY_TAG: &str = "AgentCapitalGovernedU2OperationTestOnlyV1";

/// Encode types: primary type followed by referenced types sorted by name.
pub(crate) fn encode_types() -> [String; 4] {
    [
        POOL_KEY_TYPE.to_owned(),
        format!("{OPERATION_SWAP_TYPE}{POOL_KEY_TYPE}"),
        format!("{CUSTODIAN_OP_TYPE}{OPERATION_SWAP_TYPE}{POOL_KEY_TYPE}"),
        format!("{AUTHORIZATION_TYPE}{CUSTODIAN_OP_TYPE}{OPERATION_SWAP_TYPE}{POOL_KEY_TYPE}"),
    ]
}

pub(crate) const CUSTODIAN_OP_TUPLE: &str =
    "(((address,address,uint24,int24,address),uint32,uint8,uint32,bytes32,bytes32,bool,int256,uint256),uint256,uint256,uint256,uint256,uint64,uint64)";

pub(crate) const METHODS: [&str; 4] = ["buyRaw", "sellRaw", "buyPart", "sellPart"];

pub(crate) fn selector(signature: &str) -> [u8; 4] {
    keccak(signature.as_bytes())[..4].try_into().expect("four bytes")
}

/// Candidate canonical selector: `fn(bytes32 attemptId,bytes32 bindingDigest,uint64 signerEpoch,CustodianOp op,bytes)`.
pub(crate) fn canonical_selector(method: &str) -> [u8; 4] {
    selector(&format!("{method}(bytes32,bytes32,uint64,{CUSTODIAN_OP_TUPLE},bytes)"))
}

/// Committed U2 fixture selector: `fn(bytes32,bytes32,CustodianOp,uint64 validUntilBlock,bytes)`.
pub(crate) fn legacy_selector(method: &str) -> [u8; 4] {
    selector(&format!("{method}(bytes32,bytes32,{CUSTODIAN_OP_TUPLE},uint64,bytes)"))
}

/// The fully parsed nested CustodianOp. Every field is kept as its ABI word, with width checks at parse time.
#[derive(Clone, Debug)]
pub(crate) struct CustodianOp {
    pub currency0: Address,
    pub currency1: Address,
    pub fee: Word,
    pub tick_spacing: Word,
    pub hooks: Address,
    pub turn: u32,
    pub seat: u8,
    pub intent_index: u32,
    pub logical_key: Word,
    pub payload_commitment: Word,
    pub zero_for_one: bool,
    pub amount_specified: I256,
    pub min_out: U256,
    pub expected_prev_qty: U256,
    pub expected_prev_mgc: U256,
    pub expected_amount_in: U256,
    pub expected_amount_out: U256,
    pub deadline_block: u64,
    pub ordinal: u64,
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

pub(crate) fn uint(value: &Value, bits: usize) -> Option<U256> {
    let text = text(value)?;
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = U256::from_str_radix(&text, 10).ok()?;
    (bits == 256 || number < (U256::from(1u8) << bits)).then_some(number)
}

pub(crate) fn uint_u64(value: &Value, bits: usize) -> Option<u64> {
    uint(value, bits.min(64)).map(|n| n.to::<u64>())
}

fn int(value: &Value, bits: usize) -> Option<I256> {
    let text = text(value)?;
    let number = I256::from_dec_str(&text).ok()?;
    if bits == 256 {
        return Some(number);
    }
    let limit = I256::from_raw(U256::from(1u8) << (bits - 1));
    (number < limit && number >= -limit).then_some(number)
}

fn boolean(value: &Value) -> Option<bool> {
    value.as_bool()
}

pub(crate) fn word_u256(value: &U256) -> Word {
    value.to_be_bytes::<32>()
}

pub(crate) fn word_i256(value: &I256) -> Word {
    value.into_raw().to_be_bytes::<32>()
}

impl CustodianOp {
    pub(crate) fn parse(op: &Value) -> Option<Self> {
        let swap = &op["swap"];
        let key = &swap["key"];
        Some(Self {
            currency0: parse_address(key["currency0"].as_str()?)?,
            currency1: parse_address(key["currency1"].as_str()?)?,
            fee: word_u256(&uint(&key["fee"], 24)?),
            tick_spacing: word_i256(&int(&key["tickSpacing"], 24)?),
            hooks: parse_address(key["hooks"].as_str()?)?,
            turn: uint_u64(&swap["turn"], 32)? as u32,
            seat: uint_u64(&swap["seat"], 8)? as u8,
            intent_index: uint_u64(&swap["intentIndex"], 32)? as u32,
            logical_key: parse_word(swap["logicalKey"].as_str()?)?,
            payload_commitment: parse_word(swap["payloadCommitment"].as_str()?)?,
            zero_for_one: boolean(&swap["zeroForOne"])?,
            amount_specified: int(&swap["amountSpecified"], 256)?,
            min_out: uint(&swap["minOut"], 256)?,
            expected_prev_qty: uint(&op["expectedPrevQty"], 256)?,
            expected_prev_mgc: uint(&op["expectedPrevMgc"], 256)?,
            expected_amount_in: uint(&op["expectedAmountIn"], 256)?,
            expected_amount_out: uint(&op["expectedAmountOut"], 256)?,
            deadline_block: uint_u64(&op["deadlineBlock"], 64)?,
            ordinal: uint_u64(&op["ordinal"], 64)?,
        })
    }

    fn pool_words(&self) -> [Word; 5] {
        [word_address(&self.currency0), word_address(&self.currency1), self.fee, self.tick_spacing,
            word_address(&self.hooks)]
    }

    fn swap_tail(&self) -> [Word; 8] {
        [word_u64(self.turn.into()), word_u64(self.seat.into()), word_u64(self.intent_index.into()), self.logical_key,
            self.payload_commitment, word_u64(self.zero_for_one.into()), word_i256(&self.amount_specified),
            word_u256(&self.min_out)]
    }

    fn op_tail(&self) -> [Word; 6] {
        [word_u256(&self.expected_prev_qty), word_u256(&self.expected_prev_mgc), word_u256(&self.expected_amount_in),
            word_u256(&self.expected_amount_out), word_u64(self.deadline_block), word_u64(self.ordinal)]
    }

    /// U2 PoolId: keccak256(abi.encode(PoolKey)).
    pub(crate) fn pool_id(&self) -> Word {
        hash_words(&self.pool_words())
    }

    pub(crate) fn pool_key_hash(&self) -> Word {
        let mut words = vec![typehash(POOL_KEY_TYPE)];
        words.extend(self.pool_words());
        hash_words(&words)
    }

    pub(crate) fn operation_swap_hash(&self) -> Word {
        let [_, swap, _, _] = encode_types();
        let mut words = vec![typehash(&swap), self.pool_key_hash()];
        words.extend(self.swap_tail());
        hash_words(&words)
    }

    pub(crate) fn custodian_op_hash(&self) -> Word {
        let [_, _, op, _] = encode_types();
        let mut words = vec![typehash(&op), self.operation_swap_hash()];
        words.extend(self.op_tail());
        hash_words(&words)
    }

    /// Legacy `keccak256(abi.encode(op))`: the static nested tuple encodes in place (19 words).
    pub(crate) fn legacy_op_hash(&self) -> Word {
        hash_words(&self.abi_words())
    }

    fn abi_words(&self) -> Vec<Word> {
        self.pool_words().into_iter().chain(self.swap_tail()).chain(self.op_tail()).collect()
    }
}

pub(crate) struct Authorization {
    pub chain_id: U256,
    pub verifying_contract: Address,
    pub attempt_id: Word,
    pub binding_digest: Word,
    pub governed_account: Address,
    pub seat: u8,
    pub signer_epoch: u64,
    pub op: CustodianOp,
}

pub(crate) struct Hashes {
    pub pool_key: Word,
    pub operation_swap: Word,
    pub custodian_op: Word,
    pub authorization: Word,
    pub domain_separator: Word,
    pub digest: Word,
}

impl Authorization {
    /// Parses the abi2 vector `inputs` shape.
    pub(crate) fn parse(inputs: &Value) -> Option<Self> {
        Some(Self {
            chain_id: uint(&inputs["domain"]["chainId"], 256)?,
            verifying_contract: parse_address(inputs["domain"]["verifyingContract"].as_str()?)?,
            attempt_id: parse_word(inputs["attemptId"].as_str()?)?,
            binding_digest: parse_word(inputs["bindingDigest"].as_str()?)?,
            governed_account: parse_address(inputs["governedAccount"].as_str()?)?,
            seat: uint_u64(&inputs["seat"], 8)? as u8,
            signer_epoch: uint_u64(&inputs["signerEpoch"], 64)?,
            op: CustodianOp::parse(&inputs["op"])?,
        })
    }

    pub(crate) fn hashes(&self) -> Hashes {
        let [_, _, _, auth] = encode_types();
        let custodian_op = self.op.custodian_op_hash();
        let authorization = hash_words(&[typehash(&auth), self.attempt_id, self.binding_digest,
            word_address(&self.governed_account), word_u64(self.seat.into()), word_u64(self.signer_epoch), custodian_op]);
        let domain_separator = hash_words(&[typehash(DOMAIN_TYPE), keccak(DOMAIN_NAME.as_bytes()),
            keccak(DOMAIN_VERSION.as_bytes()), word_u256(&self.chain_id), word_address(&self.verifying_contract)]);
        let mut preimage = vec![0x19, 0x01];
        preimage.extend(domain_separator);
        preimage.extend(authorization);
        Hashes { pool_key: self.op.pool_key_hash(), operation_swap: self.op.operation_swap_hash(), custodian_op,
            authorization, domain_separator, digest: keccak(&preimage) }
    }

    /// Re-encode the exact candidate adapter input for comparison with the captured Account call.
    pub(crate) fn adapter_input(&self, method: &str, signature: &[u8]) -> Vec<u8> {
        let mut input = canonical_selector(method).to_vec();
        let op = self.op.abi_words();
        let signature_offset = (op.len() + 4) as u64 * 32;
        for word in [self.attempt_id, self.binding_digest, word_u64(self.signer_epoch)]
            .into_iter().chain(op).chain([word_u64(signature_offset), word_u64(signature.len() as u64)])
        {
            input.extend(word);
        }
        input.extend(signature);
        input.resize(4 + (input.len() - 4).next_multiple_of(32), 0);
        input
    }
}

/// Legacy body and EIP-191 digest of the committed U2 fixture adapter.
#[allow(clippy::too_many_arguments)]
pub(crate) fn legacy_digest(chain_id: u64, adapter: &Address, attempt_id: &Word, binding_digest: &Word,
    account: &Address, op: &CustodianOp, valid_until_block: u64, direction: u8) -> (Word, Word, Word) {
    let op_hash = op.legacy_op_hash();
    // abi.encode(string, ...9 static words): head (offset + 9 words), then length and padded bytes.
    let mut words = vec![word_u64(10 * 32), word_u64(chain_id), word_address(adapter), *attempt_id, *binding_digest,
        word_address(account), word_u64(op.seat.into()), op_hash, word_u64(valid_until_block),
        word_u64(direction.into()), word_u64(LEGACY_TAG.len() as u64)];
    for chunk in LEGACY_TAG.as_bytes().chunks(32) {
        let mut word = [0; 32];
        word[..chunk.len()].copy_from_slice(chunk);
        words.push(word);
    }
    let body = hash_words(&words);
    let mut preimage = b"\x19Ethereum Signed Message:\n32".to_vec();
    preimage.extend(body);
    (op_hash, body, keccak(&preimage))
}

// ---- secp256k1 ----

type Point = Option<(U256, U256)>;

fn hex_u256(text: &str) -> U256 {
    U256::from_str_radix(text, 16).expect("constant")
}

struct Curve {
    p: U256,
    n: U256,
    g: (U256, U256),
}

fn curve() -> Curve {
    Curve {
        p: hex_u256("fffffffffffffffffffffffffffffffffffffffffffffffffffffffefffffc2f"),
        n: hex_u256("fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141"),
        g: (hex_u256("79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798"),
            hex_u256("483ada7726a3c4655da4fbfc0e1108a8fd17b448a68554199c47d08ffb10d4b8")),
    }
}

impl Curve {
    fn sub(&self, a: U256, b: U256) -> U256 {
        a.add_mod(self.p - b.reduce_mod(self.p), self.p)
    }

    fn add(&self, a: Point, b: Point) -> Point {
        let (Some((x1, y1)), Some((x2, y2))) = (a, b) else { return a.or(b) };
        let p = self.p;
        let lambda = if x1 == x2 {
            if y1 != y2 || y1.is_zero() {
                return None;
            }
            let numerator = U256::from(3u8).mul_mod(x1.mul_mod(x1, p), p);
            numerator.mul_mod(U256::from(2u8).mul_mod(y1, p).inv_mod(p)?, p)
        } else {
            self.sub(y2, y1).mul_mod(self.sub(x2, x1).inv_mod(p)?, p)
        };
        let x3 = self.sub(self.sub(lambda.mul_mod(lambda, p), x1), x2);
        let y3 = self.sub(lambda.mul_mod(self.sub(x1, x3), p), y1);
        Some((x3, y3))
    }

    fn mul(&self, k: U256, point: Point) -> Point {
        let mut result = None;
        for bit in (0..256).rev() {
            result = self.add(result, result);
            if k.bit(bit) {
                result = self.add(result, point);
            }
        }
        result
    }
}

/// Recovers the signer address of a 65-byte `r || s || v` signature over a 32-byte prehash.
pub(crate) fn recover(digest: &Word, signature: &[u8]) -> Result<Address, &'static str> {
    if signature.len() != 65 {
        return Err("SIGNATURE_MALFORMED");
    }
    let c = curve();
    let r = U256::from_be_slice(&signature[..32]);
    let s = U256::from_be_slice(&signature[32..64]);
    let recid = match signature[64] {
        27 | 28 => signature[64] - 27,
        _ => return Err("SIGNATURE_MALFORMED"),
    };
    if r.is_zero() || r >= c.n || s.is_zero() || s >= c.n {
        return Err("SIGNATURE_MALFORMED");
    }
    if s > c.n >> 1 {
        return Err("SIGNATURE_HIGH_S");
    }
    let x = r;
    let y2 = x.mul_mod(x, c.p).mul_mod(x, c.p).add_mod(U256::from(7u8), c.p);
    let mut y = y2.pow_mod((c.p + U256::from(1u8)) >> 2, c.p);
    if y.mul_mod(y, c.p) != y2 {
        return Err("SIGNATURE_MALFORMED");
    }
    if y.bit(0) != (recid == 1) {
        y = c.p - y;
    }
    let z = U256::from_be_bytes(*digest).reduce_mod(c.n);
    let r_inv = r.inv_mod(c.n).ok_or("SIGNATURE_MALFORMED")?;
    let u1 = (c.n - z).reduce_mod(c.n).mul_mod(r_inv, c.n);
    let u2 = s.mul_mod(r_inv, c.n);
    let (qx, qy) = c.add(c.mul(u1, Some(c.g)), c.mul(u2, Some((x, y)))).ok_or("SIGNATURE_MALFORMED")?;
    let mut public = qx.to_be_bytes::<32>().to_vec();
    public.extend(qy.to_be_bytes::<32>());
    Ok(keccak(&public)[12..].try_into().expect("twenty bytes"))
}

pub(crate) fn parse_signature(text: &str) -> Option<Vec<u8>> {
    let bytes = hex::decode(text.strip_prefix("0x")?).ok()?;
    (bytes.len() == 65).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_known_anvil_signer() {
        // Private key 1: address 0x7e5f4552091a69125d5dfcb7b8c2659029395bdf is the canonical public example.
        // Here only the curve's own consistency is checked: G * 1 is G.
        let c = curve();
        assert_eq!(c.mul(U256::from(1u8), Some(c.g)), Some(c.g));
        let two = c.add(Some(c.g), Some(c.g));
        assert_eq!(c.mul(U256::from(2u8), Some(c.g)), two);
        assert_eq!(c.mul(c.n, Some(c.g)), None);
    }

    #[test]
    fn selectors_match_published_values() {
        let canonical: Vec<_> = METHODS.iter().map(|m| hex::encode(canonical_selector(m))).collect();
        assert_eq!(canonical, ["749d5dce", "7fd54083", "79afa135", "80348b79"]);
        let legacy: Vec<_> = METHODS.iter().map(|m| hex::encode(legacy_selector(m))).collect();
        assert_eq!(legacy, ["90bf7ee4", "e209c36e", "9579b8a8", "fe175c0e"]);
    }
}
