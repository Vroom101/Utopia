//! ABI decoding of the admitted contracts' events and of the authority calldata the verifier checks.
//!
//! Event and function signatures follow `src/DeploymentAuthority.sol`, `src/SettlementCustodian.sol` and
//! `src/AgentCapitalMarketHook.sol`. Every decoder checks exact lengths and the range of every narrowed word.

use super::identity::{Address, BindingV2, PoolKey, Word, keccak};

pub(crate) const ATTEMPT_ADMITTED: &str = "AttemptAdmitted(bytes32,bytes32,bytes32,bytes32,(bytes32,uint32,bytes32,bytes32,bytes32,uint256,bytes32,uint32,address,address,address,address,address,address,address,address,address,address,address,bytes32,bytes32,bytes32,uint256,uint256,uint256,uint256,uint256))";
pub(crate) const ATTEMPT_COMPLETED: &str = "AttemptCompleted(bytes32,bytes32)";
pub(crate) const ATTEMPT_FENCED: &str = "AttemptFenced(bytes32,bytes32)";
pub(crate) const OPERATORS_ROTATED: &str = "OperatorsRotated(bytes32,address,address)";
pub(crate) const SHOCK_SETTLED: &str = "ShockSettled(bytes32,uint64,bytes32,uint32,bool,uint256,uint256,uint256,uint256)";
pub(crate) const SETTLED: &str = "Settled(bytes32,bytes32,uint64,uint8,address,uint256,address,uint256)";
pub(crate) const SHOCK_ORDINAL_CONSUMED: &str = "ShockOrdinalConsumed(uint64,bytes32)";
pub(crate) const SHOCK_APPLIED: &str =
    "ShockApplied(bytes32,bytes32,bytes32,uint32,bool,uint256,uint256,uint256,uint256,uint256)";
pub(crate) const OPERATION_SETTLED: &str = "OperationSettled(bytes32,bytes32,uint32,uint8,uint32,uint256,uint256)";
pub(crate) const CUSTOM_SWAP: &str = "CustomSwap(bytes32,bool,uint256,uint256,uint256,uint256)";

pub(crate) const EXECUTE_SWAP: &str = "executeSwap(bytes32,bytes32,(((address,address,uint24,int24,address),uint32,uint8,uint32,bytes32,bytes32,bool,int256,uint256),uint256,uint256,uint256,uint256,uint64,uint64))";
pub(crate) const EXECUTE_SHOCK: &str = "executeShock((bytes32,bytes32,bytes32,uint32,(address,address,uint24,int24,address),bool,uint256,uint256,uint256,uint256,uint64,uint64,bytes32[]))";
pub(crate) const ADMIT: &str = "admit((bytes32,uint32,bytes32,bytes32,bytes32,uint256,bytes32,uint32,address,address,address,address,address,address,address,address,address,address,address,bytes32,bytes32,bytes32,uint256,uint256,uint256,uint256,uint256),(bytes32,bytes32,uint8,uint32))";
pub(crate) const COMPLETE: &str = "complete(bytes32,bytes32)";
pub(crate) const FENCE: &str = "fence(bytes32,bytes32)";
pub(crate) const ROTATE_OPERATORS: &str = "rotateOperators(bytes32,address,address)";

pub(crate) fn topic(signature: &str) -> Word {
    keccak(signature.as_bytes())
}

pub(crate) fn selector(signature: &str) -> [u8; 4] {
    let hash = keccak(signature.as_bytes());
    [hash[0], hash[1], hash[2], hash[3]]
}

pub(crate) type Decoded<T> = Result<T, &'static str>;

pub(crate) fn words(data: &[u8]) -> Decoded<Vec<Word>> {
    if data.len() % 32 != 0 {
        return Err("ABI_LAYOUT");
    }
    Ok(data.chunks_exact(32).map(|chunk| chunk.try_into().expect("32-byte chunk")).collect())
}

fn narrow<const N: usize>(word: &Word) -> Decoded<[u8; N]> {
    let (prefix, value) = word.split_at(32 - N);
    if prefix.iter().any(|byte| *byte != 0) {
        return Err("ABI_RANGE");
    }
    Ok(value.try_into().expect("suffix length"))
}

pub(crate) fn uint128(word: &Word) -> Decoded<u128> {
    Ok(u128::from_be_bytes(narrow(word)?))
}

pub(crate) fn uint64(word: &Word) -> Decoded<u64> {
    Ok(u64::from_be_bytes(narrow(word)?))
}

pub(crate) fn uint32(word: &Word) -> Decoded<u32> {
    Ok(u32::from_be_bytes(narrow(word)?))
}

pub(crate) fn uint8(word: &Word) -> Decoded<u8> {
    Ok(narrow::<1>(word)?[0])
}

pub(crate) fn boolean(word: &Word) -> Decoded<bool> {
    match uint8(word)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("ABI_RANGE"),
    }
}

pub(crate) fn address(word: &Word) -> Decoded<Address> {
    narrow(word)
}

/// `int24` tick spacing, sign-extended in its word.
fn int24(word: &Word) -> Decoded<i32> {
    let negative = word[29] & 0x80 != 0;
    let fill = if negative { 0xff } else { 0 };
    if word[..29].iter().any(|byte| *byte != fill) {
        return Err("ABI_RANGE");
    }
    Ok(i32::from_be_bytes([fill, word[29], word[30], word[31]]))
}

/// `int256` exact-input amount: must be negative and its magnitude must fit u128.
pub(crate) fn exact_input(word: &Word) -> Decoded<u128> {
    if word[..16].iter().any(|byte| *byte != 0xff) || word[16] & 0x80 == 0 {
        return Err("NOT_EXACT_INPUT");
    }
    let value = i128::from_be_bytes(word[16..].try_into().expect("16 bytes"));
    if value == i128::MIN {
        return Err("NOT_EXACT_INPUT");
    }
    Ok(value.unsigned_abs())
}

fn event<const T: usize>(signature: &str, topics: &[Word], data: &[u8], data_words: usize)
    -> Decoded<([Word; T], Vec<Word>)> {
    let topics: [Word; T] = topics.try_into().map_err(|_| "EVENT_LAYOUT")?;
    if topics[0] != topic(signature) {
        return Err("EVENT_TOPIC");
    }
    let body = words(data)?;
    if body.len() != data_words {
        return Err("EVENT_LAYOUT");
    }
    Ok((topics, body))
}

fn pool_key(words: &[Word]) -> Decoded<PoolKey> {
    Ok(PoolKey { currency0: address(&words[0])?, currency1: address(&words[1])?,
        fee: u32::from_be_bytes([0, narrow::<3>(&words[2])?[0], narrow::<3>(&words[2])?[1], narrow::<3>(&words[2])?[2]]),
        tick_spacing: int24(&words[3])?, hooks: address(&words[4])? })
}

pub(crate) fn binding(words: &[Word]) -> Decoded<BindingV2> {
    let w: &[Word; 27] = words.try_into().map_err(|_| "ABI_LAYOUT")?;
    Ok(BindingV2 {
        logical_match_id: w[0], attempt: uint32(&w[1])?, attempt_id: w[2], scenario_id: w[3], ruleset_sha256: w[4],
        chain_id: uint64(&w[5])?, match_domain: w[6], first_turn: uint32(&w[7])?, pool_manager: address(&w[8])?,
        hook: address(&w[9])?, router: address(&w[10])?, gc: address(&w[11])?, raw: address(&w[12])?,
        part: address(&w[13])?, vault: address(&w[14])?, controller: address(&w[15])?, authority: address(&w[16])?,
        swap_operator: address(&w[17])?, shock_operator: address(&w[18])?, shock_schedule_root: w[19],
        seats_hash: w[20], routes_hash: w[21], raw_genesis_qty: uint128(&w[22])?, raw_genesis_mgc: uint128(&w[23])?,
        part_genesis_qty: uint128(&w[24])?, part_genesis_mgc: uint128(&w[25])?, gc_supply: uint128(&w[26])?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AttemptAdmitted {
    pub logical_match_id: Word,
    pub attempt_id: Word,
    pub digest: Word,
    pub authorization: Word,
    pub binding: BindingV2,
}

impl AttemptAdmitted {
    pub(crate) fn decode(topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, logical_match_id, attempt_id], body) = event::<3>(ATTEMPT_ADMITTED, topics, data, 29)?;
        Ok(Self { logical_match_id, attempt_id, digest: body[0], authorization: body[1], binding: binding(&body[2..])? })
    }
}

/// `AttemptCompleted` and `AttemptFenced` share one layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AttemptClosed {
    pub attempt_id: Word,
    pub journal_digest: Word,
}

impl AttemptClosed {
    pub(crate) fn decode(signature: &str, topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, attempt_id], body) = event::<2>(signature, topics, data, 1)?;
        Ok(Self { attempt_id, journal_digest: body[0] })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OperatorsRotated {
    pub attempt_id: Word,
    pub swap_operator: Address,
    pub shock_operator: Address,
}

impl OperatorsRotated {
    pub(crate) fn decode(topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, attempt_id], body) = event::<2>(OPERATORS_ROTATED, topics, data, 2)?;
        Ok(Self { attempt_id, swap_operator: address(&body[0])?, shock_operator: address(&body[1])? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settled {
    pub logical_key: Word,
    pub payload_commitment: Word,
    pub ordinal: u64,
    pub seat: u8,
    pub token_in: Address,
    pub amount_in: u128,
    pub token_out: Address,
    pub amount_out: u128,
}

impl Settled {
    pub(crate) fn decode(topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, logical_key, payload_commitment, ordinal], b) = event::<4>(SETTLED, topics, data, 5)?;
        Ok(Self { logical_key, payload_commitment, ordinal: uint64(&ordinal)?, seat: uint8(&b[0])?,
            token_in: address(&b[1])?, amount_in: uint128(&b[2])?, token_out: address(&b[3])?,
            amount_out: uint128(&b[4])? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShockSettled {
    pub attempt_id: Word,
    pub ordinal: u64,
    pub logical_key: Word,
    pub turn: u32,
    pub inject: bool,
    pub magnitude_percent: u128,
    pub prev_qty: u128,
    pub prev_mgc: u128,
    pub next_qty: u128,
}

impl ShockSettled {
    pub(crate) fn decode(topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, attempt_id, ordinal, logical_key], b) = event::<4>(SHOCK_SETTLED, topics, data, 6)?;
        Ok(Self { attempt_id, ordinal: uint64(&ordinal)?, logical_key, turn: uint32(&b[0])?, inject: boolean(&b[1])?,
            magnitude_percent: uint128(&b[2])?, prev_qty: uint128(&b[3])?, prev_mgc: uint128(&b[4])?,
            next_qty: uint128(&b[5])? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShockOrdinalConsumed {
    pub ordinal: u64,
    pub logical_key: Word,
}

impl ShockOrdinalConsumed {
    pub(crate) fn decode(topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, ordinal, logical_key], _) = event::<3>(SHOCK_ORDINAL_CONSUMED, topics, data, 0)?;
        Ok(Self { ordinal: uint64(&ordinal)?, logical_key })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShockApplied {
    pub pool_id: Word,
    pub logical_key: Word,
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
    pub(crate) fn decode(topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, pool_id, logical_key, payload_commitment], b) = event::<4>(SHOCK_APPLIED, topics, data, 7)?;
        Ok(Self { pool_id, logical_key, payload_commitment, turn: uint32(&b[0])?, inject: boolean(&b[1])?,
            magnitude_percent: uint128(&b[2])?, requested_qty: uint128(&b[3])?, realized_qty: uint128(&b[4])?,
            previous_qty: uint128(&b[5])?, new_qty: uint128(&b[6])? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OperationSettled {
    pub logical_key: Word,
    pub payload_commitment: Word,
    pub turn: u32,
    pub seat: u8,
    pub intent_index: u32,
    pub amount_in: u128,
    pub amount_out: u128,
}

impl OperationSettled {
    pub(crate) fn decode(topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, logical_key, payload_commitment, turn], b) = event::<4>(OPERATION_SETTLED, topics, data, 4)?;
        Ok(Self { logical_key, payload_commitment, turn: uint32(&turn)?, seat: uint8(&b[0])?,
            intent_index: uint32(&b[1])?, amount_in: uint128(&b[2])?, amount_out: uint128(&b[3])? })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CustomSwap {
    pub pool_id: Word,
    pub buy: bool,
    pub amount_in: u128,
    pub amount_out: u128,
    pub qty: u128,
    pub mgc: u128,
}

impl CustomSwap {
    pub(crate) fn decode(topics: &[Word], data: &[u8]) -> Decoded<Self> {
        let ([_, pool_id], b) = event::<2>(CUSTOM_SWAP, topics, data, 5)?;
        Ok(Self { pool_id, buy: boolean(&b[0])?, amount_in: uint128(&b[1])?, amount_out: uint128(&b[2])?,
            qty: uint128(&b[3])?, mgc: uint128(&b[4])? })
    }
}

/// Decoded `executeSwap(attemptId, bindingDigest, CustodianOp)`: a fully static 21-word argument list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SwapCall {
    pub attempt_id: Word,
    pub binding_digest: Word,
    pub key: PoolKey,
    pub turn: u32,
    pub seat: u8,
    pub intent_index: u32,
    pub logical_key: Word,
    pub payload_commitment: Word,
    pub zero_for_one: bool,
    /// Raw `int256` word, as committed.
    pub amount_specified: Word,
    pub amount_in: u128,
    pub min_out: Word,
    pub expected_prev_qty: u128,
    pub expected_prev_mgc: u128,
    pub expected_amount_in: u128,
    pub expected_amount_out: u128,
    pub deadline_block: u64,
    pub ordinal: u64,
}

impl SwapCall {
    pub(crate) fn decode(input: &[u8]) -> Decoded<Self> {
        if input.get(..4) != Some(&selector(EXECUTE_SWAP)) {
            return Err("CALLDATA_SELECTOR");
        }
        let w = words(&input[4..])?;
        if w.len() != 21 {
            return Err("CALLDATA_LAYOUT");
        }
        Ok(Self { attempt_id: w[0], binding_digest: w[1], key: pool_key(&w[2..7])?, turn: uint32(&w[7])?,
            seat: uint8(&w[8])?, intent_index: uint32(&w[9])?, logical_key: w[10], payload_commitment: w[11],
            zero_for_one: boolean(&w[12])?, amount_specified: w[13], amount_in: exact_input(&w[13])?,
            min_out: w[14], expected_prev_qty: uint128(&w[15])?, expected_prev_mgc: uint128(&w[16])?,
            expected_amount_in: uint128(&w[17])?, expected_amount_out: uint128(&w[18])?,
            deadline_block: uint64(&w[19])?, ordinal: uint64(&w[20])? })
    }
}

/// Decoded `executeShock(ShockOp)`: one offset word, a 17-word tuple head and the dynamic proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShockCall {
    pub attempt_id: Word,
    pub binding_digest: Word,
    pub logical_key: Word,
    pub turn: u32,
    pub key: PoolKey,
    pub inject: bool,
    pub magnitude_percent: u128,
    pub expected_prev_qty: u128,
    pub expected_prev_mgc: u128,
    pub expected_next_qty: u128,
    pub ordinal: u64,
    pub deadline_block: u64,
    pub proof: Vec<Word>,
}

impl ShockCall {
    pub(crate) fn decode(input: &[u8]) -> Decoded<Self> {
        if input.get(..4) != Some(&selector(EXECUTE_SHOCK)) {
            return Err("CALLDATA_SELECTOR");
        }
        let w = words(&input[4..])?;
        if w.len() < 19 || uint64(&w[0])? != 32 || uint64(&w[17])? != 17 * 32 {
            return Err("CALLDATA_LAYOUT");
        }
        let length = usize::try_from(uint64(&w[18])?).map_err(|_| "CALLDATA_LAYOUT")?;
        if w.len() != 19usize.checked_add(length).ok_or("CALLDATA_LAYOUT")? {
            return Err("CALLDATA_LAYOUT");
        }
        Ok(Self { attempt_id: w[1], binding_digest: w[2], logical_key: w[3], turn: uint32(&w[4])?,
            key: pool_key(&w[5..10])?, inject: boolean(&w[10])?, magnitude_percent: uint128(&w[11])?,
            expected_prev_qty: uint128(&w[12])?, expected_prev_mgc: uint128(&w[13])?,
            expected_next_qty: uint128(&w[14])?, ordinal: uint64(&w[15])?, deadline_block: uint64(&w[16])?,
            proof: w[19..].to_vec() })
    }
}

/// `complete(attemptId, journalDigest)` and `fence(...)`.
pub(crate) fn close_call(signature: &str, input: &[u8]) -> Decoded<(Word, Word)> {
    if input.get(..4) != Some(&selector(signature)) {
        return Err("CALLDATA_SELECTOR");
    }
    match words(&input[4..])?.as_slice() {
        [attempt, digest] => Ok((*attempt, *digest)),
        _ => Err("CALLDATA_LAYOUT"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::identity::{self, parse_address, parse_word};
    use serde_json::Value;

    fn evidence(relative: &str) -> Value {
        let path = format!("{}/../../docs/integrations/uniswap/evidence/U2_C4B_evidence/{relative}",
            env!("CARGO_MANIFEST_DIR"));
        serde_json::from_slice(&std::fs::read(path).expect("evidence file")).expect("evidence json")
    }

    fn hex_bytes(value: &Value) -> Vec<u8> {
        hex::decode(value.as_str().unwrap().strip_prefix("0x").unwrap()).unwrap()
    }

    fn topics(log: &Value) -> Vec<Word> {
        log["topics"].as_array().unwrap().iter().map(|t| parse_word(t.as_str().unwrap()).unwrap()).collect()
    }

    fn deployment(path: &str) -> (BindingV2, Word) {
        let manifest = evidence(path);
        let b = &manifest["binding"];
        let addr = |key: &str| parse_address(b[key].as_str().unwrap()).unwrap();
        let word = |key: &str| parse_word(b[key].as_str().unwrap()).unwrap();
        let int = |key: &str| match &b[key] { Value::String(s) => s.parse::<u128>().unwrap(), v => v.as_u64().unwrap().into() };
        let binding = BindingV2 { logical_match_id: word("logicalMatchId"), attempt: int("attempt") as u32,
            attempt_id: word("attemptId"), scenario_id: word("scenarioId"), ruleset_sha256: word("rulesetSha256"),
            chain_id: int("chainId") as u64, match_domain: word("matchDomain"), first_turn: int("firstTurn") as u32,
            pool_manager: addr("poolManager"), hook: addr("hook"), router: addr("router"), gc: addr("gc"),
            raw: addr("raw"), part: addr("part"), vault: addr("vault"), controller: addr("controller"),
            authority: addr("authority"), swap_operator: addr("swapOperator"), shock_operator: addr("shockOperator"),
            shock_schedule_root: word("shockScheduleRoot"), seats_hash: word("seatsHash"), routes_hash: word("routesHash"),
            raw_genesis_qty: int("rawGenesisQty"), raw_genesis_mgc: int("rawGenesisMgc"),
            part_genesis_qty: int("partGenesisQty"), part_genesis_mgc: int("partGenesisMgc"), gc_supply: int("gcSupply") };
        (binding, parse_word(manifest["bindingDigest"].as_str().unwrap()).unwrap())
    }

    #[test]
    fn real_admission_log_decodes_to_the_independently_recomputed_v2_digest() {
        let broadcast = evidence("run-53080/engine/engine-broadcast.json");
        let (expected_binding, expected_digest) = deployment("run-53080/engine/engine-deployment.json");
        let receipt = broadcast["receipts"].as_array().unwrap().iter()
            .find(|r| r["logs"].as_array().unwrap().iter().any(|l| l["topics"][0].as_str().unwrap()
                == identity::hex_word(&topic(ATTEMPT_ADMITTED)))).expect("admission receipt");
        let log = &receipt["logs"][0];
        let admitted = AttemptAdmitted::decode(&topics(log), &hex_bytes(&log["data"])).unwrap();
        assert_eq!(admitted.binding, expected_binding);
        assert_eq!(admitted.binding.digest(), expected_digest);
        assert_eq!(admitted.digest, expected_digest);
        assert_eq!(admitted.attempt_id, expected_binding.attempt_id);
        let seed = parse_word("0xb66f297a8127989795d04bb733e7c42b3d99a93369aae307d76c7b946bfc76ae").unwrap();
        assert_eq!(identity::scenario_id(&seed), admitted.binding.scenario_id);
        assert_eq!(identity::match_domain(31337, &admitted.binding.attempt_id, &admitted.binding.scenario_id,
            &admitted.binding.ruleset_sha256), admitted.binding.match_domain);
        // The admission calldata is the binding and the AuthRef.
        let tx = broadcast["transactions"].as_array().unwrap().iter()
            .find(|t| t["hash"] == receipt["transactionHash"]).unwrap();
        let input = hex_bytes(&tx["transaction"]["input"]);
        assert_eq!(input[..4], selector(ADMIT));
        assert_eq!(binding(&words(&input[4..4 + 27 * 32]).unwrap()).unwrap(), expected_binding);
        let auth = words(&input[4 + 27 * 32..]).unwrap();
        assert_eq!(auth.len(), 4);
        assert_eq!(identity::logical_match_id(&auth[1], uint8(&auth[2]).unwrap(), uint32(&auth[3]).unwrap()),
            expected_binding.logical_match_id);
        assert_eq!(identity::attempt_id(&expected_binding.logical_match_id, 0), expected_binding.attempt_id);
        // Pool ids from the binding equal the producer's manifest pool ids.
        let manifest = evidence("run-53080/engine/engine-deployment.json");
        assert_eq!(identity::hex_word(&expected_binding.pool_key(true).id()), manifest["rawPool"]["poolId"]);
        assert_eq!(identity::hex_word(&expected_binding.pool_key(false).id()), manifest["partPool"]["poolId"]);
        let seats: Vec<Address> = manifest["seats"].as_array().unwrap().iter()
            .map(|s| parse_address(s.as_str().unwrap()).unwrap()).collect();
        assert_eq!(identity::seats_hash(&seats), expected_binding.seats_hash);
    }

    #[test]
    fn real_shock_receipt_events_decode_and_join() {
        let op = evidence("run-53080/engine/drain-and-repeated-swaps-op-1.json");
        let (binding, _) = deployment("run-53080/engine/engine-deployment.json");
        let logs = op["receipt"]["logs"].as_array().unwrap();
        let find = |emitter: &Address, signature: &str| logs.iter().find(|l| {
            parse_address(l["address"].as_str().unwrap()).unwrap() == *emitter && topics(l)[0] == topic(signature)
        }).unwrap();
        let ordinal = find(&binding.vault, SHOCK_ORDINAL_CONSUMED);
        let ordinal = ShockOrdinalConsumed::decode(&topics(ordinal), &hex_bytes(&ordinal["data"])).unwrap();
        let applied = find(&binding.hook, SHOCK_APPLIED);
        let applied = ShockApplied::decode(&topics(applied), &hex_bytes(&applied["data"])).unwrap();
        let settled = find(&binding.authority, SHOCK_SETTLED);
        let settled = ShockSettled::decode(&topics(settled), &hex_bytes(&settled["data"])).unwrap();
        assert_eq!(ordinal.ordinal, 7);
        assert_eq!(settled.ordinal, 7);
        assert_eq!(settled.attempt_id, binding.attempt_id);
        let pool = binding.pool_key(true).id();
        assert_eq!(applied.pool_id, pool);
        let key = identity::logical_shock_key(31337, &binding.hook, &binding.match_domain, &binding.scenario_id,
            applied.turn, &pool);
        assert_eq!(applied.logical_key, key);
        assert_eq!(settled.logical_key, key);
        assert_eq!(ordinal.logical_key, key);
        assert_eq!(identity::hex_word(&key), op["logicalKey"]);
        assert_eq!(applied.payload_commitment, identity::shock_payload(&key, applied.inject, applied.magnitude_percent));
        assert_eq!((applied.inject, applied.magnitude_percent, applied.previous_qty, applied.new_qty,
            applied.realized_qty), (false, 10, 4392, 3953, 439));
        assert_eq!((settled.prev_qty, settled.prev_mgc, settled.next_qty), (4392, 40070134, 3953));
        assert!(ShockApplied::decode(&topics(find(&binding.vault, SHOCK_ORDINAL_CONSUMED)), &[]).is_err());
    }

    #[test]
    fn real_swap_receipt_events_decode_and_join() {
        let op = evidence("run-53080/engine/drain-and-repeated-swaps-op-2.json");
        let (binding, _) = deployment("run-53080/engine/engine-deployment.json");
        let logs = op["receipt"]["logs"].as_array().unwrap();
        let find = |emitter: &Address, signature: &str| logs.iter().find(|l| {
            parse_address(l["address"].as_str().unwrap()).unwrap() == *emitter && topics(l)[0] == topic(signature)
        }).unwrap();
        let hook = find(&binding.hook, OPERATION_SETTLED);
        let hook = OperationSettled::decode(&topics(hook), &hex_bytes(&hook["data"])).unwrap();
        let cash = find(&binding.vault, SETTLED);
        let cash = Settled::decode(&topics(cash), &hex_bytes(&cash["data"])).unwrap();
        let book = find(&binding.hook, CUSTOM_SWAP);
        let book = CustomSwap::decode(&topics(book), &hex_bytes(&book["data"])).unwrap();
        assert_eq!(hook.logical_key, cash.logical_key);
        assert_eq!(hook.payload_commitment, cash.payload_commitment);
        assert_eq!((hook.amount_in, hook.amount_out), (cash.amount_in, cash.amount_out));
        assert_eq!((book.amount_in, book.amount_out, book.qty, book.mgc), (100400, 9, 3944, 40170534));
        assert!(book.buy);
        assert_eq!(book.pool_id, binding.pool_key(true).id());
        let key = identity::logical_swap_key(31337, &binding.hook, &binding.match_domain, &binding.scenario_id,
            hook.turn, hook.seat, hook.intent_index);
        assert_eq!(key, hook.logical_key);
        let account = parse_address("0x0000000000000000000000000000000000005000").unwrap();
        let pool = binding.pool_key(true);
        let zero_for_one = pool.currency0 == binding.gc;
        assert_eq!(identity::swap_payload(&key, &pool.id(), zero_for_one, &identity::word_i128(-100400),
            &identity::word_u128(1), &account, &account), hook.payload_commitment);
        assert_eq!((cash.token_in, cash.token_out), (binding.gc, binding.raw));
    }

    #[test]
    fn real_swap_calldata_decodes_and_recomputes_its_commitments() {
        let unknown = evidence("run-32144/pending-outcome/pending-outcome-unknown.json");
        let (binding, digest) = deployment("run-32144/pending-outcome/pending-deployment.json");
        let call = SwapCall::decode(&hex_bytes(&unknown["transaction"]["input"])).unwrap();
        assert_eq!(call.attempt_id, binding.attempt_id);
        assert_eq!(call.binding_digest, digest);
        assert_eq!(call.ordinal, 1);
        let key = identity::logical_swap_key(31337, &binding.hook, &binding.match_domain, &binding.scenario_id,
            call.turn, call.seat, call.intent_index);
        assert_eq!(key, call.logical_key);
        assert_eq!(identity::hex_word(&key), unknown["logicalKey"]);
        let manifest = evidence("run-32144/pending-outcome/pending-deployment.json");
        let account = parse_address(manifest["seats"][usize::from(call.seat)].as_str().unwrap()).unwrap();
        assert!(call.key == binding.pool_key(true) || call.key == binding.pool_key(false));
        assert_eq!(identity::swap_payload(&key, &call.key.id(), call.zero_for_one, &call.amount_specified,
            &call.min_out, &account, &account), call.payload_commitment);
        assert_eq!(identity::hex_word(&call.payload_commitment), unknown["payloadCommitment"]);
        let mut truncated = hex_bytes(&unknown["transaction"]["input"]);
        truncated.pop();
        assert!(SwapCall::decode(&truncated).is_err());
    }

    #[test]
    fn shock_calldata_round_trip_and_strict_layout() {
        let (binding, digest) = deployment("run-53080/engine/engine-deployment.json");
        let key = binding.pool_key(true);
        let proof = [[7u8; 32], [9u8; 32]];
        let mut w: Vec<Word> = vec![identity::word_u64(32), binding.attempt_id, digest, [3; 32], identity::word_u64(9)];
        w.extend(key.words());
        w.extend([identity::word_bool(true), identity::word_u64(6), identity::word_u128(4000),
            identity::word_u128(40_000_000), identity::word_u128(4240), identity::word_u64(2), identity::word_u64(99),
            identity::word_u64(17 * 32), identity::word_u64(2)]);
        w.extend(proof);
        let mut input = selector(EXECUTE_SHOCK).to_vec();
        input.extend(w.concat());
        let call = ShockCall::decode(&input).unwrap();
        assert_eq!((call.turn, call.inject, call.magnitude_percent, call.ordinal, call.deadline_block), (9, true, 6, 2, 99));
        assert_eq!(call.key, key);
        assert_eq!(call.proof, proof.to_vec());
        input.extend([0u8; 32]);
        assert_eq!(ShockCall::decode(&input), Err("CALLDATA_LAYOUT"));
    }

    #[test]
    fn narrowing_and_signs_are_strict() {
        let mut word = identity::word_u64(2);
        assert_eq!(boolean(&word), Err("ABI_RANGE"));
        word = [0xff; 32];
        assert_eq!(uint128(&word), Err("ABI_RANGE"));
        assert_eq!(exact_input(&identity::word_i128(-5)), Ok(5));
        assert_eq!(exact_input(&identity::word_i128(5)), Err("NOT_EXACT_INPUT"));
        assert_eq!(exact_input(&identity::word_i128(0)), Err("NOT_EXACT_INPUT"));
        assert_eq!(int24(&identity::word_i128(-1)), Ok(-1));
        assert_eq!(int24(&identity::word_i128(1)), Ok(1));
    }
}
