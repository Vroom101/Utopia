//! Independent re-implementation of the V1 operation and Match identities and of ExecutionBindingV2.
//!
//! Specification: `contracts/uniswap-v4/OPERATION_IDENTITY.md` and `src/lib/ExecutionBindingV2.sol`. Only the
//! Solidity `abi.encode` word layout and Keccak-256 are implemented here. Nothing is shared with the producer: the
//! tests read the published vector files at test time and compare every row.

pub(crate) type Word = [u8; 32];
pub(crate) type Address = [u8; 20];

pub(crate) const LOGICAL_MATCH_TYPE: &str = "AgentCapitalLogicalMatchV1(bytes32 seasonId,uint8 stage,uint32 matchIndex)";
pub(crate) const ATTEMPT_TYPE: &str = "AgentCapitalAttemptV1(bytes32 logicalMatchId,uint32 attempt)";
pub(crate) const SCENARIO_TYPE: &str = "AgentCapitalScenarioV1(bytes32 scenarioSeedCommitment)";
pub(crate) const MATCH_DOMAIN_TYPE: &str =
    "AgentCapitalMatchDomainV1(uint256 chainId,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256)";
pub(crate) const LOGICAL_SWAP_TYPE: &str = "AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)";
pub(crate) const SWAP_PAYLOAD_TYPE: &str = "AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)";
pub(crate) const LOGICAL_SHOCK_TYPE: &str = "AgentCapitalLogicalShockV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,bytes32 poolId,uint8 opType)";
pub(crate) const SHOCK_PAYLOAD_TYPE: &str =
    "AgentCapitalShockPayloadV1(bytes32 logicalShockKey,bool inject,uint256 magnitudePercent)";
pub(crate) const SHOCK_LEAF_TYPE: &str = "AgentCapitalShockLeafV1(uint256 chainId,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,address resource,bool inject,uint256 magnitudePercent)";
pub(crate) const BINDING_V2_TYPE: &str = "AgentCapitalExecutionBindingV2(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,uint32 firstTurn,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,uint256 rawGenesisQty,uint256 rawGenesisMgc,uint256 partGenesisQty,uint256 partGenesisMgc,uint256 gcSupply)";

const OP_SWAP: u64 = 1;
const OP_SHOCK: u64 = 2;
/// Native supplies of RAW and PART (constants of the V2 binding, not fields).
pub(crate) const RAW_SUPPLY: u128 = 16_000;
pub(crate) const PART_SUPPLY: u128 = 6_000;

pub(crate) fn keccak(data: &[u8]) -> Word {
    alloy_primitives::keccak256(data).0
}

pub(crate) fn typehash(text: &str) -> Word {
    keccak(text.as_bytes())
}

pub(crate) fn word_u64(value: u64) -> Word {
    word_u128(value.into())
}

pub(crate) fn word_u128(value: u128) -> Word {
    let mut word = [0; 32];
    word[16..].copy_from_slice(&value.to_be_bytes());
    word
}

/// Two's complement `int256` of a signed 128-bit value.
pub(crate) fn word_i128(value: i128) -> Word {
    let mut word = if value < 0 { [0xff; 32] } else { [0; 32] };
    word[16..].copy_from_slice(&value.to_be_bytes());
    word
}

pub(crate) fn word_bool(value: bool) -> Word {
    word_u64(value.into())
}

pub(crate) fn word_address(value: &Address) -> Word {
    let mut word = [0; 32];
    word[12..].copy_from_slice(value);
    word
}

pub(crate) fn hash_words(words: &[Word]) -> Word {
    keccak(&words.concat())
}

pub(crate) fn logical_match_id(season_id: &Word, stage: u8, match_index: u32) -> Word {
    hash_words(&[typehash(LOGICAL_MATCH_TYPE), *season_id, word_u64(stage.into()), word_u64(match_index.into())])
}

pub(crate) fn attempt_id(logical_match_id: &Word, attempt: u32) -> Word {
    hash_words(&[typehash(ATTEMPT_TYPE), *logical_match_id, word_u64(attempt.into())])
}

/// `scenarioSeedCommitment` is the raw 32-byte manifest `scenarioSeed` (profile correction of 23:05).
pub(crate) fn scenario_id(scenario_seed_commitment: &Word) -> Word {
    hash_words(&[typehash(SCENARIO_TYPE), *scenario_seed_commitment])
}

pub(crate) fn match_domain(chain_id: u64, attempt_id: &Word, scenario_id: &Word, ruleset_sha256: &Word) -> Word {
    hash_words(&[typehash(MATCH_DOMAIN_TYPE), word_u64(chain_id), *attempt_id, *scenario_id, *ruleset_sha256])
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn logical_swap_key(chain_id: u64, hook: &Address, match_domain: &Word, scenario_id: &Word, turn: u32,
    seat: u8, intent_index: u32) -> Word {
    hash_words(&[typehash(LOGICAL_SWAP_TYPE), word_u64(chain_id), word_address(hook), *match_domain, *scenario_id,
        word_u64(turn.into()), word_u64(seat.into()), word_u64(intent_index.into()), word_u64(OP_SWAP)])
}

/// `amount_specified` is the raw `int256` word (negative for exact input).
#[allow(clippy::too_many_arguments)]
pub(crate) fn swap_payload(logical_key: &Word, pool_id: &Word, zero_for_one: bool, amount_specified: &Word,
    min_out: &Word, payer: &Address, recipient: &Address) -> Word {
    hash_words(&[typehash(SWAP_PAYLOAD_TYPE), *logical_key, *pool_id, word_bool(zero_for_one), *amount_specified,
        *min_out, word_address(payer), word_address(recipient)])
}

pub(crate) fn logical_shock_key(chain_id: u64, hook: &Address, match_domain: &Word, scenario_id: &Word, turn: u32,
    pool_id: &Word) -> Word {
    hash_words(&[typehash(LOGICAL_SHOCK_TYPE), word_u64(chain_id), word_address(hook), *match_domain, *scenario_id,
        word_u64(turn.into()), *pool_id, word_u64(OP_SHOCK)])
}

pub(crate) fn shock_payload(logical_shock_key: &Word, inject: bool, magnitude_percent: u128) -> Word {
    hash_words(&[typehash(SHOCK_PAYLOAD_TYPE), *logical_shock_key, word_bool(inject), word_u128(magnitude_percent)])
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn shock_leaf(chain_id: u64, match_domain: &Word, scenario_id: &Word, turn: u32, resource: &Address,
    inject: bool, magnitude_percent: u128) -> Word {
    hash_words(&[typehash(SHOCK_LEAF_TYPE), word_u64(chain_id), *match_domain, *scenario_id, word_u64(turn.into()),
        word_address(resource), word_bool(inject), word_u128(magnitude_percent)])
}

/// Sorted pair: the two values are ordered as big-endian integers before hashing.
pub(crate) fn merkle_pair(a: &Word, b: &Word) -> Word {
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    keccak(&[low.as_slice(), high.as_slice()].concat())
}

fn merkle_parent(level: &[Word]) -> Vec<Word> {
    level.chunks(2).map(|pair| if let [a, b] = pair { merkle_pair(a, b) } else { pair[0] }).collect()
}

/// An unpaired last node moves up unchanged (odd-tail rule). `None` for an empty leaf list.
pub(crate) fn merkle_root(leaves: &[Word]) -> Option<Word> {
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        level = merkle_parent(&level);
    }
    level.first().copied()
}

#[cfg_attr(not(test), allow(dead_code))] // producer-side helper, exercised by the vector tests
pub(crate) fn merkle_proof(leaves: &[Word], mut index: usize) -> Vec<Word> {
    let mut proof = Vec::new();
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        if let Some(sibling) = level.get(index ^ 1) {
            proof.push(*sibling);
        }
        index >>= 1;
        level = merkle_parent(&level);
    }
    proof
}

pub(crate) fn merkle_verify(proof: &[Word], root: &Word, leaf: &Word) -> bool {
    proof.iter().fold(*leaf, |node, sibling| merkle_pair(&node, sibling)) == *root
}

/// A v4 `PoolKey` of the market: currencies sorted, fee 0, tick spacing 1, the admitted hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PoolKey {
    pub currency0: Address,
    pub currency1: Address,
    pub fee: u32,
    pub tick_spacing: i32,
    pub hooks: Address,
}

impl PoolKey {
    pub(crate) fn market(gc: &Address, resource: &Address, hook: &Address) -> Self {
        let (currency0, currency1) = if gc < resource { (*gc, *resource) } else { (*resource, *gc) };
        Self { currency0, currency1, fee: 0, tick_spacing: 1, hooks: *hook }
    }

    pub(crate) fn words(&self) -> [Word; 5] {
        [word_address(&self.currency0), word_address(&self.currency1), word_u64(self.fee.into()),
            word_i128(self.tick_spacing.into()), word_address(&self.hooks)]
    }

    /// `PoolId = keccak256(abi.encode(PoolKey))`.
    pub(crate) fn id(&self) -> Word {
        hash_words(&self.words())
    }
}

/// ExecutionBindingV2: 27 fields in declaration order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BindingV2 {
    pub logical_match_id: Word,
    pub attempt: u32,
    pub attempt_id: Word,
    pub scenario_id: Word,
    pub ruleset_sha256: Word,
    pub chain_id: u64,
    pub match_domain: Word,
    pub first_turn: u32,
    pub pool_manager: Address,
    pub hook: Address,
    pub router: Address,
    pub gc: Address,
    pub raw: Address,
    pub part: Address,
    pub vault: Address,
    pub controller: Address,
    pub authority: Address,
    pub swap_operator: Address,
    pub shock_operator: Address,
    pub shock_schedule_root: Word,
    pub seats_hash: Word,
    pub routes_hash: Word,
    pub raw_genesis_qty: u128,
    pub raw_genesis_mgc: u128,
    pub part_genesis_qty: u128,
    pub part_genesis_mgc: u128,
    pub gc_supply: u128,
}

impl BindingV2 {
    pub(crate) fn words(&self) -> [Word; 27] {
        [self.logical_match_id, word_u64(self.attempt.into()), self.attempt_id, self.scenario_id,
            self.ruleset_sha256, word_u64(self.chain_id), self.match_domain, word_u64(self.first_turn.into()),
            word_address(&self.pool_manager), word_address(&self.hook), word_address(&self.router),
            word_address(&self.gc), word_address(&self.raw), word_address(&self.part), word_address(&self.vault),
            word_address(&self.controller), word_address(&self.authority), word_address(&self.swap_operator),
            word_address(&self.shock_operator), self.shock_schedule_root, self.seats_hash, self.routes_hash,
            word_u128(self.raw_genesis_qty), word_u128(self.raw_genesis_mgc), word_u128(self.part_genesis_qty),
            word_u128(self.part_genesis_mgc), word_u128(self.gc_supply)]
    }

    /// `keccak256(abi.encode(TYPEHASH_V2, b))`: the static struct is encoded in place.
    pub(crate) fn digest(&self) -> Word {
        let mut words = vec![typehash(BINDING_V2_TYPE)];
        words.extend(self.words());
        hash_words(&words)
    }

    pub(crate) fn pool_key(&self, raw: bool) -> PoolKey {
        PoolKey::market(&self.gc, if raw { &self.raw } else { &self.part }, &self.hook)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn gc_backing_mgc(&self) -> Option<u128> {
        self.raw_genesis_mgc.checked_add(self.part_genesis_mgc)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn gc_genesis_hash(&self) -> Option<Word> {
        let rest = self.gc_supply.checked_sub(self.gc_backing_mgc()?)?;
        Some(allocation_hash(&[self.controller, self.controller, self.vault],
            &[self.raw_genesis_mgc, self.part_genesis_mgc, rest]))
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn resource_genesis_hash(&self, raw: bool) -> Option<Word> {
        let (seed, supply) = if raw { (self.raw_genesis_qty, RAW_SUPPLY) } else { (self.part_genesis_qty, PART_SUPPLY) };
        Some(allocation_hash(&[self.controller, self.vault], &[seed, supply.checked_sub(seed)?]))
    }
}

/// `keccak256(abi.encode(address[] holders, uint256[] amounts))`.
#[cfg_attr(not(test), allow(dead_code))]
fn allocation_hash(holders: &[Address], amounts: &[u128]) -> Word {
    let n = holders.len() as u64;
    let mut words = vec![word_u64(0x40), word_u64(0x40 + 0x20 * (n + 1)), word_u64(n)];
    words.extend(holders.iter().map(word_address));
    words.push(word_u64(amounts.len() as u64));
    words.extend(amounts.iter().map(|amount| word_u128(*amount)));
    hash_words(&words)
}

/// `keccak256(abi.encodePacked(uint256 n, address[] seats))`, every address padded to one word.
pub(crate) fn seats_hash(seats: &[Address]) -> Word {
    let mut words = vec![word_u64(seats.len() as u64)];
    words.extend(seats.iter().map(word_address));
    hash_words(&words)
}

/// `(caller, from, to)`.
pub(crate) type Route = [Address; 3];

pub(crate) fn canonical_routes(is_raw: bool, router: &Address, manager: &Address, hook: &Address, vault: &Address,
    controller: &Address, seats: &[Address]) -> Vec<Route> {
    let mut routes: Vec<Route> = Vec::new();
    routes.extend(seats.iter().map(|seat| [*router, *seat, *manager]));
    routes.extend(seats.iter().map(|seat| [*manager, *manager, *seat]));
    routes.extend(seats.iter().map(|seat| [*vault, *vault, *seat]));
    routes.extend(seats.iter().map(|seat| [*vault, *seat, *vault]));
    routes.push([*hook, *controller, *manager]);
    if is_raw {
        routes.push([*hook, *vault, *manager]);
        routes.push([*manager, *manager, *vault]);
    }
    routes
}

/// `keccak256(abi.encode(Route[]))`: offset, length, then three words per route.
pub(crate) fn token_routes_hash(routes: &[Route]) -> Word {
    let mut words = vec![word_u64(0x20), word_u64(routes.len() as u64)];
    for route in routes {
        words.extend(route.iter().map(word_address));
    }
    hash_words(&words)
}

pub(crate) fn combine(gc: &Word, raw: &Word, part: &Word) -> Word {
    hash_words(&[*gc, *raw, *part])
}

pub(crate) fn parse_word(text: &str) -> Option<Word> {
    let hex = text.strip_prefix("0x")?;
    if hex.len() != 64 {
        return None;
    }
    hex::decode(hex).ok()?.try_into().ok()
}

/// Accepts `0x` + 40 hex digits in either case (checksummed producer manifests).
pub(crate) fn parse_address(text: &str) -> Option<Address> {
    let hex = text.strip_prefix("0x")?;
    if hex.len() != 40 {
        return None;
    }
    hex::decode(hex).ok()?.try_into().ok()
}

pub(crate) fn hex_word(word: &Word) -> String {
    format!("0x{}", hex::encode(word))
}

pub(crate) fn hex_address(address: &Address) -> String {
    format!("0x{}", hex::encode(address))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn load(relative: &str) -> Value {
        let path = format!("{}/../../contracts/uniswap-v4/{relative}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_slice(&std::fs::read(path).expect("vector file")).expect("vector json")
    }

    fn word(value: &Value) -> Word {
        parse_word(value.as_str().expect("hex word")).expect("32-byte word")
    }

    fn address(value: &Value) -> Address {
        parse_address(value.as_str().expect("hex address")).expect("20-byte address")
    }

    fn num(value: &Value) -> u128 {
        match value {
            Value::String(text) => text.parse().expect("decimal"),
            other => other.as_u64().expect("integer").into(),
        }
    }

    fn rows<'a>(root: &'a Value, name: &str) -> &'a [Value] {
        let rows = root[name].as_array().unwrap_or_else(|| panic!("{name}"));
        assert!(!rows.is_empty(), "{name}");
        rows
    }

    #[test]
    fn typehash_strings_match_the_published_hashes_and_constants() {
        let root = load("identity-rs/vectors.json");
        let ours = [("LOGICAL_TYPEHASH", LOGICAL_SWAP_TYPE), ("PAYLOAD_TYPEHASH_SWAP", SWAP_PAYLOAD_TYPE),
            ("LOGICAL_SHOCK_TYPEHASH", LOGICAL_SHOCK_TYPE), ("SHOCK_PAYLOAD_TYPEHASH", SHOCK_PAYLOAD_TYPE),
            ("SHOCK_LEAF_TYPEHASH", SHOCK_LEAF_TYPE), ("LOGICAL_MATCH_TYPEHASH_V1", LOGICAL_MATCH_TYPE),
            ("ATTEMPT_TYPEHASH_V1", ATTEMPT_TYPE), ("SCENARIO_TYPEHASH_V1", SCENARIO_TYPE),
            ("MATCH_DOMAIN_TYPEHASH_V1", MATCH_DOMAIN_TYPE)];
        let table = root["typehashes"].as_object().unwrap();
        assert_eq!(table.len(), ours.len());
        for (name, text) in ours {
            assert_eq!(table[name]["string"], text, "{name}");
            assert_eq!(typehash(text), word(&table[name]["hash"]), "{name}");
        }
    }

    #[test]
    fn match_identity_vectors() {
        let root = load("identity-rs/vectors.json");
        for (i, r) in rows(&root, "logicalMatchId").iter().enumerate() {
            assert_eq!(logical_match_id(&word(&r["seasonId"]), num(&r["stage"]) as u8, num(&r["matchIndex"]) as u32),
                word(&r["expected"]), "logicalMatchId row {i}");
        }
        for (i, r) in rows(&root, "attemptId").iter().enumerate() {
            assert_eq!(attempt_id(&word(&r["logicalMatchId"]), num(&r["attempt"]) as u32), word(&r["expected"]),
                "attemptId row {i}");
        }
        for (i, r) in rows(&root, "scenarioId").iter().enumerate() {
            assert_eq!(scenario_id(&word(&r["scenarioSeedCommitment"])), word(&r["expected"]), "scenarioId row {i}");
        }
        for (i, r) in rows(&root, "matchDomain").iter().enumerate() {
            assert_eq!(match_domain(num(&r["chainId"]) as u64, &word(&r["attemptId"]), &word(&r["scenarioId"]),
                &word(&r["rulesetSha256"])), word(&r["expected"]), "matchDomain row {i}");
        }
    }

    #[test]
    fn operation_identity_vectors() {
        let root = load("identity-rs/vectors.json");
        for (i, r) in rows(&root, "logicalSwapKey").iter().enumerate() {
            assert_eq!(logical_swap_key(num(&r["chainId"]) as u64, &address(&r["hook"]), &word(&r["matchDomain"]),
                &word(&r["scenarioId"]), num(&r["turn"]) as u32, num(&r["seat"]) as u8, num(&r["intentIndex"]) as u32),
                word(&r["expected"]), "logicalSwapKey row {i}");
        }
        for (i, r) in rows(&root, "swapPayload").iter().enumerate() {
            let amount: i128 = r["amountSpecified"].as_str().unwrap().parse().unwrap();
            assert_eq!(swap_payload(&word(&r["logicalKey"]), &word(&r["poolId"]), r["zeroForOne"].as_bool().unwrap(),
                &word_i128(amount), &word_u128(num(&r["minOut"])), &address(&r["payer"]), &address(&r["recipient"])),
                word(&r["expected"]), "swapPayload row {i}");
        }
        for (i, r) in rows(&root, "logicalShockKey").iter().enumerate() {
            assert_eq!(logical_shock_key(num(&r["chainId"]) as u64, &address(&r["hook"]), &word(&r["matchDomain"]),
                &word(&r["scenarioId"]), num(&r["turn"]) as u32, &word(&r["poolId"])), word(&r["expected"]),
                "logicalShockKey row {i}");
        }
        for (i, r) in rows(&root, "shockPayload").iter().enumerate() {
            assert_eq!(shock_payload(&word(&r["logicalShockKey"]), r["inject"].as_bool().unwrap(),
                num(&r["magnitudePercent"])), word(&r["expected"]), "shockPayload row {i}");
        }
        for (i, r) in rows(&root, "shockLeaf").iter().enumerate() {
            assert_eq!(shock_leaf(num(&r["chainId"]) as u64, &word(&r["matchDomain"]), &word(&r["scenarioId"]),
                num(&r["turn"]) as u32, &address(&r["resource"]), r["inject"].as_bool().unwrap(),
                num(&r["magnitudePercent"])), word(&r["expected"]), "shockLeaf row {i}");
        }
    }

    #[test]
    fn merkle_vectors_sorted_pair_and_odd_tail() {
        let root = load("identity-rs/vectors.json");
        let m = &root["merkle"];
        let leaves: Vec<Word> = rows(m, "leaves").iter().map(word).collect();
        assert_eq!(leaves.len(), 4);
        for (i, leaf) in leaves.iter().enumerate() {
            assert_eq!(*leaf, word(&root["shockLeaf"][i]["expected"]), "leaf {i}");
        }
        assert_eq!(merkle_pair(&leaves[0], &leaves[1]), word(&m["n01"]));
        assert_eq!(merkle_pair(&leaves[1], &leaves[0]), word(&m["n01"]));
        assert_eq!(merkle_pair(&leaves[2], &leaves[3]), word(&m["n23"]));
        let expected_root = word(&m["root"]);
        assert_eq!(merkle_root(&leaves), Some(expected_root));
        for (i, leaf) in leaves.iter().enumerate() {
            let expected: Vec<Word> = m["proofs"][i].as_array().unwrap().iter().map(word).collect();
            let proof = merkle_proof(&leaves, i);
            assert_eq!(proof, expected, "proof {i}");
            assert!(merkle_verify(&proof, &expected_root, leaf));
        }
        assert!(!merkle_verify(&merkle_proof(&leaves, 0), &expected_root, &leaves[1]));
        let three = &leaves[..3];
        assert_eq!(merkle_root(three), Some(word(&m["threeLeafRoot"])));
        let proof = merkle_proof(three, 2);
        let expected: Vec<Word> = m["threeLeafProofForIndex2"].as_array().unwrap().iter().map(word).collect();
        assert_eq!(proof, expected);
        assert!(merkle_verify(&proof, &word(&m["threeLeafRoot"]), &three[2]));
        assert_eq!(merkle_root(&[]), None);
        assert_eq!(merkle_root(&leaves[..1]), Some(leaves[0]));
    }

    pub(crate) fn binding_from_json(r: &Value) -> BindingV2 {
        BindingV2 {
            logical_match_id: word(&r["logicalMatchId"]), attempt: num(&r["attempt"]) as u32,
            attempt_id: word(&r["attemptId"]), scenario_id: word(&r["scenarioId"]),
            ruleset_sha256: word(&r["rulesetSha256"]), chain_id: num(&r["chainId"]) as u64,
            match_domain: word(&r["matchDomain"]), first_turn: num(&r["firstTurn"]) as u32,
            pool_manager: address(&r["poolManager"]), hook: address(&r["hook"]), router: address(&r["router"]),
            gc: address(&r["gc"]), raw: address(&r["raw"]), part: address(&r["part"]), vault: address(&r["vault"]),
            controller: address(&r["controller"]), authority: address(&r["authority"]),
            swap_operator: address(&r["swapOperator"]), shock_operator: address(&r["shockOperator"]),
            shock_schedule_root: word(&r["shockScheduleRoot"]), seats_hash: word(&r["seatsHash"]),
            routes_hash: word(&r["routesHash"]), raw_genesis_qty: num(&r["rawGenesisQty"]),
            raw_genesis_mgc: num(&r["rawGenesisMgc"]), part_genesis_qty: num(&r["partGenesisQty"]),
            part_genesis_mgc: num(&r["partGenesisMgc"]), gc_supply: num(&r["gcSupply"]),
        }
    }

    #[test]
    fn binding_v2_vectors() {
        let root = load("test/vectors/binding_v2_vectors.json");
        assert_eq!(root["typehash"]["string"], BINDING_V2_TYPE);
        assert_eq!(typehash(BINDING_V2_TYPE), word(&root["typehash"]["hash"]));
        let rejected = root["rejectedV1Typehash"]["string"].as_str().unwrap();
        assert_eq!(typehash(rejected), word(&root["rejectedV1Typehash"]["hash"]));
        assert_ne!(typehash(rejected), typehash(BINDING_V2_TYPE));
        for (i, r) in rows(&root, "binding").iter().enumerate() {
            let binding = binding_from_json(r);
            assert_eq!(binding.digest(), word(&r["expected"]), "binding row {i}");
            let derived = &r["derived"];
            assert_eq!(binding.gc_backing_mgc(), Some(num(&derived["gcBackingMgc"])), "row {i}");
            assert_eq!(binding.gc_genesis_hash(), Some(word(&derived["gcGenesisHash"])), "row {i}");
            assert_eq!(binding.resource_genesis_hash(true), Some(word(&derived["rawGenesisHash"])), "row {i}");
            assert_eq!(binding.resource_genesis_hash(false), Some(word(&derived["partGenesisHash"])), "row {i}");
        }
        for (i, r) in rows(&root, "seatsHash").iter().enumerate() {
            let seats: Vec<Address> = r["seats"].as_array().unwrap().iter().map(address).collect();
            assert_eq!(seats_hash(&seats), word(&r["expected"]), "seatsHash row {i}");
        }
        for (i, r) in rows(&root, "routes").iter().enumerate() {
            let seats: Vec<Address> = r["seats"].as_array().unwrap().iter().map(address).collect();
            let table = canonical_routes(r["isRaw"].as_bool().unwrap(), &address(&r["router"]), &address(&r["manager"]),
                &address(&r["hook"]), &address(&r["vault"]), &address(&r["controller"]), &seats);
            let expected: Vec<Route> = r["table"].as_array().unwrap().iter()
                .map(|row| [address(&row[0]), address(&row[1]), address(&row[2])]).collect();
            assert_eq!(table, expected, "routes table row {i}");
            assert_eq!(token_routes_hash(&table), word(&r["expected"]), "routes hash row {i}");
        }
    }

    #[test]
    fn acceptance_seed_scenario_id_uses_the_raw_seed_commitment() {
        let seed = parse_word("0xb66f297a8127989795d04bb733e7c42b3d99a93369aae307d76c7b946bfc76ae").unwrap();
        assert_eq!(hex_word(&scenario_id(&seed)),
            "0x0f612c9df0ea1b7df0f9aacb84bd7e17a799ea932dec170724c07de6e0573e52");
    }

    #[test]
    fn identity_changes_with_every_match_field() {
        let season = word_u64(1);
        let base = logical_match_id(&season, 0, 0);
        assert_ne!(base, logical_match_id(&word_u64(2), 0, 0));
        assert_ne!(base, logical_match_id(&season, 1, 0));
        assert_ne!(base, logical_match_id(&season, 0, 1));
        let attempt = attempt_id(&base, 0);
        assert_ne!(attempt, attempt_id(&base, 1));
        let scenario = scenario_id(&[0xaa; 32]);
        let domain = match_domain(31337, &attempt, &scenario, &[0x88; 32]);
        assert_ne!(domain, match_domain(1, &attempt, &scenario, &[0x88; 32]));
        assert_ne!(domain, match_domain(31337, &attempt, &scenario_id(&[0xbb; 32]), &[0x88; 32]));
        assert_ne!(domain, match_domain(31337, &attempt, &scenario, &[0x99; 32]));
    }
}
