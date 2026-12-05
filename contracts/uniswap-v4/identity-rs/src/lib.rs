//! Canonical identity hashing. Only the Solidity `abi.encode` word layout and Keccak-256 are
//! implemented here: every field is one 32-byte big-endian word, preceded by the typehash.

use sha3::{Digest, Keccak256};

pub mod binding;

pub type Word = [u8; 32];

pub fn keccak256(data: &[u8]) -> Word {
    let mut hasher = Keccak256::new();
    hasher.update(data);
    hasher.finalize().into()
}

pub fn typehash(text: &str) -> Word {
    keccak256(text.as_bytes())
}

pub fn word_u64(value: u64) -> Word {
    let mut out = [0u8; 32];
    out[24..].copy_from_slice(&value.to_be_bytes());
    out
}

/// Two's complement `int256` from a signed 128-bit value.
pub fn word_i128(value: i128) -> Word {
    let mut out = if value < 0 { [0xffu8; 32] } else { [0u8; 32] };
    out[16..].copy_from_slice(&value.to_be_bytes());
    out
}

pub fn word_bool(value: bool) -> Word {
    word_u64(u64::from(value))
}

pub fn word_address(value: &[u8; 20]) -> Word {
    let mut out = [0u8; 32];
    out[12..].copy_from_slice(value);
    out
}

pub fn encode(words: &[Word]) -> Vec<u8> {
    words.iter().flat_map(|w| w.iter().copied()).collect()
}

fn hash_words(words: &[Word]) -> Word {
    keccak256(&encode(words))
}

pub const OP_SWAP: u64 = 1;
pub const OP_SHOCK: u64 = 2;

pub struct Typehashes {
    pub logical: Word,
    pub payload_swap: Word,
    pub logical_shock: Word,
    pub shock_payload: Word,
    pub shock_leaf: Word,
    pub logical_match: Word,
    pub attempt: Word,
    pub scenario: Word,
    pub match_domain: Word,
}

impl Typehashes {
    pub fn from_strings(get: impl Fn(&str) -> String) -> Self {
        let t = |name: &str| typehash(&get(name));
        Self {
            logical: t("LOGICAL_TYPEHASH"),
            payload_swap: t("PAYLOAD_TYPEHASH_SWAP"),
            logical_shock: t("LOGICAL_SHOCK_TYPEHASH"),
            shock_payload: t("SHOCK_PAYLOAD_TYPEHASH"),
            shock_leaf: t("SHOCK_LEAF_TYPEHASH"),
            logical_match: t("LOGICAL_MATCH_TYPEHASH_V1"),
            attempt: t("ATTEMPT_TYPEHASH_V1"),
            scenario: t("SCENARIO_TYPEHASH_V1"),
            match_domain: t("MATCH_DOMAIN_TYPEHASH_V1"),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn logical_swap_key(
    t: &Typehashes,
    chain_id: u64,
    hook: &[u8; 20],
    match_domain: &Word,
    scenario_id: &Word,
    turn: u32,
    seat: u8,
    intent_index: u32,
) -> Word {
    hash_words(&[
        t.logical,
        word_u64(chain_id),
        word_address(hook),
        *match_domain,
        *scenario_id,
        word_u64(turn.into()),
        word_u64(seat.into()),
        word_u64(intent_index.into()),
        word_u64(OP_SWAP),
    ])
}

#[allow(clippy::too_many_arguments)]
pub fn swap_payload(
    t: &Typehashes,
    logical_key: &Word,
    pool_id: &Word,
    zero_for_one: bool,
    amount_specified: i128,
    min_out: u64,
    payer: &[u8; 20],
    recipient: &[u8; 20],
) -> Word {
    hash_words(&[
        t.payload_swap,
        *logical_key,
        *pool_id,
        word_bool(zero_for_one),
        word_i128(amount_specified),
        word_u64(min_out),
        word_address(payer),
        word_address(recipient),
    ])
}

pub fn logical_shock_key(
    t: &Typehashes,
    chain_id: u64,
    hook: &[u8; 20],
    match_domain: &Word,
    scenario_id: &Word,
    turn: u32,
    pool_id: &Word,
) -> Word {
    hash_words(&[
        t.logical_shock,
        word_u64(chain_id),
        word_address(hook),
        *match_domain,
        *scenario_id,
        word_u64(turn.into()),
        *pool_id,
        word_u64(OP_SHOCK),
    ])
}

pub fn shock_payload(t: &Typehashes, logical_shock_key: &Word, inject: bool, magnitude_percent: u64) -> Word {
    hash_words(&[t.shock_payload, *logical_shock_key, word_bool(inject), word_u64(magnitude_percent)])
}

#[allow(clippy::too_many_arguments)]
pub fn shock_leaf(
    t: &Typehashes,
    chain_id: u64,
    match_domain: &Word,
    scenario_id: &Word,
    turn: u32,
    resource: &[u8; 20],
    inject: bool,
    magnitude_percent: u64,
) -> Word {
    hash_words(&[
        t.shock_leaf,
        word_u64(chain_id),
        *match_domain,
        *scenario_id,
        word_u64(turn.into()),
        word_address(resource),
        word_bool(inject),
        word_u64(magnitude_percent),
    ])
}

/// Sorted-pair parent: the two 32-byte values are ordered as big-endian integers before hashing.
pub fn merkle_pair(a: &Word, b: &Word) -> Word {
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    let mut data = Vec::with_capacity(64);
    data.extend_from_slice(low);
    data.extend_from_slice(high);
    keccak256(&data)
}

fn merkle_parent(level: &[Word]) -> Vec<Word> {
    level
        .chunks(2)
        .map(|pair| if pair.len() == 2 { merkle_pair(&pair[0], &pair[1]) } else { pair[0] })
        .collect()
}

/// Unpaired last nodes move up a level unchanged.
pub fn merkle_root(leaves: &[Word]) -> Word {
    assert!(!leaves.is_empty());
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        level = merkle_parent(&level);
    }
    level[0]
}

pub fn merkle_proof(leaves: &[Word], mut index: usize) -> Vec<Word> {
    let mut proof = Vec::new();
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        let sibling = index ^ 1;
        if sibling < level.len() {
            proof.push(level[sibling]);
        }
        index >>= 1;
        level = merkle_parent(&level);
    }
    proof
}

pub fn merkle_verify(proof: &[Word], root: &Word, leaf: &Word) -> bool {
    let mut node = *leaf;
    for sibling in proof {
        node = merkle_pair(&node, sibling);
    }
    node == *root
}

pub fn logical_match_id(t: &Typehashes, season_id: &Word, stage: u8, match_index: u32) -> Word {
    hash_words(&[t.logical_match, *season_id, word_u64(stage.into()), word_u64(match_index.into())])
}

pub fn attempt_id(t: &Typehashes, logical_match_id: &Word, attempt: u32) -> Word {
    hash_words(&[t.attempt, *logical_match_id, word_u64(attempt.into())])
}

pub fn scenario_id(t: &Typehashes, scenario_seed_commitment: &Word) -> Word {
    hash_words(&[t.scenario, *scenario_seed_commitment])
}

pub fn match_domain(t: &Typehashes, chain_id: u64, attempt_id: &Word, scenario_id: &Word, ruleset_sha256: &Word) -> Word {
    hash_words(&[t.match_domain, word_u64(chain_id), *attempt_id, *scenario_id, *ruleset_sha256])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn vectors() -> Value {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/vectors.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("vectors.json")).expect("valid json")
    }

    fn word(v: &Value) -> Word {
        let text = v.as_str().expect("hex string");
        let bytes = hex::decode(text.trim_start_matches("0x")).expect("hex");
        bytes.try_into().expect("32 bytes")
    }

    fn address(v: &Value) -> [u8; 20] {
        let bytes = hex::decode(v.as_str().expect("hex string").trim_start_matches("0x")).expect("hex");
        bytes.try_into().expect("20 bytes")
    }

    fn num(v: &Value) -> u64 {
        match v {
            Value::String(s) => s.parse().expect("decimal"),
            other => other.as_u64().expect("number"),
        }
    }

    fn rows<'a>(root: &'a Value, name: &str) -> &'a Vec<Value> {
        let rows = root[name].as_array().unwrap_or_else(|| panic!("missing {name}"));
        assert!(rows.len() >= 6, "{name} needs at least six vectors");
        rows
    }

    fn typehashes(root: &Value) -> Typehashes {
        for (name, entry) in root["typehashes"].as_object().expect("typehashes") {
            // The stored hash must be the Keccak-256 of the stored string.
            assert_eq!(typehash(entry["string"].as_str().unwrap()), word(&entry["hash"]), "{name}");
        }
        Typehashes::from_strings(|name| root["typehashes"][name]["string"].as_str().expect("string").to_string())
    }

    #[test]
    fn logical_swap_key_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "logicalSwapKey").iter().enumerate() {
            let actual = logical_swap_key(
                &t,
                num(&r["chainId"]),
                &address(&r["hook"]),
                &word(&r["matchDomain"]),
                &word(&r["scenarioId"]),
                num(&r["turn"]) as u32,
                num(&r["seat"]) as u8,
                num(&r["intentIndex"]) as u32,
            );
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn swap_payload_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "swapPayload").iter().enumerate() {
            let amount: i128 = r["amountSpecified"].as_str().unwrap().parse().unwrap();
            let actual = swap_payload(
                &t,
                &word(&r["logicalKey"]),
                &word(&r["poolId"]),
                r["zeroForOne"].as_bool().unwrap(),
                amount,
                num(&r["minOut"]),
                &address(&r["payer"]),
                &address(&r["recipient"]),
            );
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn logical_shock_key_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "logicalShockKey").iter().enumerate() {
            let actual = logical_shock_key(
                &t,
                num(&r["chainId"]),
                &address(&r["hook"]),
                &word(&r["matchDomain"]),
                &word(&r["scenarioId"]),
                num(&r["turn"]) as u32,
                &word(&r["poolId"]),
            );
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn shock_payload_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "shockPayload").iter().enumerate() {
            let actual = shock_payload(
                &t,
                &word(&r["logicalShockKey"]),
                r["inject"].as_bool().unwrap(),
                num(&r["magnitudePercent"]),
            );
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn shock_leaf_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "shockLeaf").iter().enumerate() {
            let actual = shock_leaf(
                &t,
                num(&r["chainId"]),
                &word(&r["matchDomain"]),
                &word(&r["scenarioId"]),
                num(&r["turn"]) as u32,
                &address(&r["resource"]),
                r["inject"].as_bool().unwrap(),
                num(&r["magnitudePercent"]),
            );
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn merkle_worked_example() {
        let root = vectors();
        let m = &root["merkle"];
        let leaves: Vec<Word> = m["leaves"].as_array().unwrap().iter().map(word).collect();
        assert_eq!(leaves.len(), 4);
        for (i, leaf) in leaves.iter().enumerate() {
            assert_eq!(*leaf, word(&root["shockLeaf"][i]["expected"]));
        }
        assert_eq!(merkle_pair(&leaves[0], &leaves[1]), word(&m["n01"]));
        assert_eq!(merkle_pair(&leaves[2], &leaves[3]), word(&m["n23"]));
        let expected_root = word(&m["root"]);
        assert_eq!(merkle_root(&leaves), expected_root);
        for (i, leaf) in leaves.iter().enumerate() {
            let expected: Vec<Word> = m["proofs"][i].as_array().unwrap().iter().map(word).collect();
            let proof = merkle_proof(&leaves, i);
            assert_eq!(proof, expected, "proof {i}");
            assert!(merkle_verify(&proof, &expected_root, leaf));
        }
        assert!(!merkle_verify(&merkle_proof(&leaves, 0), &expected_root, &leaves[1]));
        let three = &leaves[..3];
        let three_root = word(&m["threeLeafRoot"]);
        assert_eq!(merkle_root(three), three_root);
        let proof = merkle_proof(three, 2);
        assert_eq!(proof, vec![word(&m["threeLeafProofForIndex2"][0])]);
        assert!(merkle_verify(&proof, &three_root, &three[2]));
    }

    #[test]
    fn logical_match_id_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "logicalMatchId").iter().enumerate() {
            let actual =
                logical_match_id(&t, &word(&r["seasonId"]), num(&r["stage"]) as u8, num(&r["matchIndex"]) as u32);
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn attempt_id_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "attemptId").iter().enumerate() {
            let actual = attempt_id(&t, &word(&r["logicalMatchId"]), num(&r["attempt"]) as u32);
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn scenario_id_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "scenarioId").iter().enumerate() {
            let actual = scenario_id(&t, &word(&r["scenarioSeedCommitment"]));
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn match_domain_vectors() {
        let root = vectors();
        let t = typehashes(&root);
        for (i, r) in rows(&root, "matchDomain").iter().enumerate() {
            let actual = match_domain(
                &t,
                num(&r["chainId"]),
                &word(&r["attemptId"]),
                &word(&r["scenarioId"]),
                &word(&r["rulesetSha256"]),
            );
            assert_eq!(actual, word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn recovery_rederives_same_domain_and_new_attempt_differs() {
        let root = vectors();
        let t = typehashes(&root);
        let season = word(&root["logicalMatchId"][0]["seasonId"]);
        let scenario = scenario_id(&t, &word(&root["scenarioId"][0]["scenarioSeedCommitment"]));
        let ruleset = word(&root["matchDomain"][0]["rulesetSha256"]);
        let logical = logical_match_id(&t, &season, 1, 0);
        let first = match_domain(&t, 1, &attempt_id(&t, &logical, 0), &scenario, &ruleset);
        let again = match_domain(&t, 1, &attempt_id(&t, &logical, 0), &scenario, &ruleset);
        let next = match_domain(&t, 1, &attempt_id(&t, &logical, 1), &scenario, &ruleset);
        assert_eq!(first, again);
        assert_ne!(first, next);
        assert_eq!(first, word(&root["matchDomain"][0]["expected"]));
    }

    #[test]
    fn every_identity_component_changes_the_derived_values() {
        let root = vectors();
        let t = typehashes(&root);
        let season = word(&root["logicalMatchId"][0]["seasonId"]);
        let other = word(&root["logicalMatchId"][3]["seasonId"]);
        let scenario = scenario_id(&t, &word(&root["scenarioId"][0]["scenarioSeedCommitment"]));
        let ruleset = word(&root["matchDomain"][0]["rulesetSha256"]);
        let domain = |chain: u64, season: &Word, stage: u8, index: u32, attempt: u32, scn: &Word, rules: &Word| {
            let logical = logical_match_id(&t, season, stage, index);
            match_domain(&t, chain, &attempt_id(&t, &logical, attempt), scn, rules)
        };
        let base = domain(1, &season, 1, 0, 0, &scenario, &ruleset);
        assert_eq!(base, domain(1, &season, 1, 0, 0, &scenario, &ruleset), "recovery keeps the domain");
        let changed = [
            domain(1, &other, 1, 0, 0, &scenario, &ruleset),
            domain(1, &season, 2, 0, 0, &scenario, &ruleset),
            domain(1, &season, 1, 1, 0, &scenario, &ruleset),
            domain(1, &season, 1, 0, 1, &scenario, &ruleset),
            domain(1, &season, 1, 0, 0, &scenario_id(&t, &[7u8; 32]), &ruleset),
            domain(1, &season, 1, 0, 0, &scenario, &[7u8; 32]),
            domain(2, &season, 1, 0, 0, &scenario, &ruleset),
        ];
        for (i, value) in changed.iter().enumerate() {
            assert_ne!(*value, base, "component {i}");
            for later in &changed[i + 1..] {
                assert_ne!(value, later);
            }
        }
        // Deployment domain: the hook address changes every hook-bound commitment.
        let hook_a = [0x11u8; 20];
        let hook_b = [0x66u8; 20];
        let pool = [0x33u8; 32];
        assert_ne!(
            logical_swap_key(&t, 1, &hook_a, &base, &scenario, 7, 2, 3),
            logical_swap_key(&t, 1, &hook_b, &base, &scenario, 7, 2, 3)
        );
        assert_ne!(
            logical_shock_key(&t, 1, &hook_a, &base, &scenario, 7, &pool),
            logical_shock_key(&t, 1, &hook_b, &base, &scenario, 7, &pool)
        );
        assert_ne!(
            logical_swap_key(&t, 1, &hook_a, &base, &scenario, 7, 2, 3),
            logical_swap_key(&t, 2, &hook_a, &base, &scenario, 7, 2, 3)
        );
    }
}
