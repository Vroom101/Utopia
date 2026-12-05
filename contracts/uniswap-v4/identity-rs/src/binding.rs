//! Execution binding V1 (U2-C section 3): digest, Seat hash, canonical token route tables and genesis hashes.
//! Mirrors `src/lib/ExecutionBindingV1.sol`. Only the `abi.encode` word layout and Keccak-256 are implemented.
//!
//! V1 (`Binding`, `binding_typehash`, `binding_digest`, `gc_genesis_hash`, `token_genesis_hash`) is HISTORICAL and
//! SUPERSEDED: its `genesisHash` meaning changed with the F-1 fix under the same type string, and admission accepts
//! only V2. The authoritative binding is [`v2`] (mirrors `src/lib/ExecutionBindingV2.sol`). The Seat hash, route
//! table and `combine` derivations are unchanged in V2 and shared.

use crate::{encode, keccak256, typehash, word_address, word_u64, Word};

pub type Address = [u8; 20];

pub const BINDING_TYPEHASH_V1_STRING: &str = "AgentCapitalExecutionBindingV1(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,bytes32 genesisHash)";

#[derive(Clone, Debug)]
pub struct Binding {
    pub logical_match_id: Word,
    pub attempt: u32,
    pub attempt_id: Word,
    pub scenario_id: Word,
    pub ruleset_sha256: Word,
    pub chain_id: u64,
    pub match_domain: Word,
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
    pub genesis_hash: Word,
}

/// `(caller, from, to)`: `transfer` is `(from, from, to)` and `transferFrom` is `(msg.sender, from, to)`.
pub type Route = [Address; 3];

pub fn binding_typehash() -> Word {
    typehash(BINDING_TYPEHASH_V1_STRING)
}

pub fn binding_digest(b: &Binding) -> Word {
    keccak256(&encode(&[
        binding_typehash(),
        b.logical_match_id,
        word_u64(b.attempt.into()),
        b.attempt_id,
        b.scenario_id,
        b.ruleset_sha256,
        word_u64(b.chain_id),
        b.match_domain,
        word_address(&b.pool_manager),
        word_address(&b.hook),
        word_address(&b.router),
        word_address(&b.gc),
        word_address(&b.raw),
        word_address(&b.part),
        word_address(&b.vault),
        word_address(&b.controller),
        word_address(&b.authority),
        word_address(&b.swap_operator),
        word_address(&b.shock_operator),
        b.shock_schedule_root,
        b.seats_hash,
        b.routes_hash,
        b.genesis_hash,
    ]))
}

/// `keccak256(uint256 count, seat_0, ..., seat_n-1)`, every address padded to one word.
pub fn seats_hash(seats: &[Address]) -> Word {
    let mut words = vec![word_u64(seats.len() as u64)];
    words.extend(seats.iter().map(word_address));
    keccak256(&encode(&words))
}

/// Canonical route table of one token, in order: input leg `(router, seat, manager)`, output leg
/// `(manager, manager, seat)`, funding `(vault, vault, seat)`, pull-back `(vault, seat, vault)`, seed
/// `(hook, controller, manager)`, and for RAW `(hook, vault, manager)` and `(manager, manager, vault)`.
pub fn canonical_routes(
    is_raw: bool,
    router: &Address,
    manager: &Address,
    hook: &Address,
    vault: &Address,
    controller: &Address,
    seats: &[Address],
) -> Vec<Route> {
    let mut out: Vec<Route> = Vec::new();
    out.extend(seats.iter().map(|s| [*router, *s, *manager]));
    out.extend(seats.iter().map(|s| [*manager, *manager, *s]));
    out.extend(seats.iter().map(|s| [*vault, *vault, *s]));
    out.extend(seats.iter().map(|s| [*vault, *s, *vault]));
    out.push([*hook, *controller, *manager]);
    if is_raw {
        out.push([*hook, *vault, *manager]);
        out.push([*manager, *manager, *vault]);
    }
    out
}

/// `keccak256(abi.encode(Route[]))`: offset, length, then three words per route.
pub fn token_routes_hash(routes: &[Route]) -> Word {
    let mut words = vec![word_u64(0x20), word_u64(routes.len() as u64)];
    for route in routes {
        words.extend(route.iter().map(word_address));
    }
    keccak256(&encode(&words))
}

/// The binding `routesHash` and `genesisHash`: three per-token hashes in the order GC, RAW, PART.
pub fn combine(gc: &Word, raw: &Word, part: &Word) -> Word {
    keccak256(&encode(&[*gc, *raw, *part]))
}

/// Genesis of GC: holders `[controller, controller, vault]`, amounts `[raw_seed, part_seed, supply - raw_seed - part_seed]`,
/// so the mGC seed of each pool is bound, not only their sum (review finding F-1).
/// `keccak256(abi.encode(address[] holders, uint256[] amounts))` with three holders.
pub fn gc_genesis_hash(controller: &Address, vault: &Address, raw_seed: u64, part_seed: u64, supply: u64) -> Word {
    keccak256(&encode(&[
        word_u64(0x40),
        word_u64(0xc0),
        word_u64(3),
        word_address(controller),
        word_address(controller),
        word_address(vault),
        word_u64(3),
        word_u64(raw_seed),
        word_u64(part_seed),
        word_u64(supply - raw_seed - part_seed),
    ]))
}

/// Genesis of RAW or PART: the controller holds the pool seed, the custodian holds the rest.
/// `keccak256(abi.encode(address[] holders, uint256[] amounts))` with two holders.
pub fn token_genesis_hash(controller: &Address, vault: &Address, seed: u64, supply: u64) -> Word {
    keccak256(&encode(&[
        word_u64(0x40),
        word_u64(0xa0),
        word_u64(2),
        word_address(controller),
        word_address(vault),
        word_u64(2),
        word_u64(seed),
        word_u64(supply - seed),
    ]))
}

/// Execution binding V2: the authoritative binding admitted by `DeploymentAuthority`. Computed here independently from
/// the canonical fields (own ABI-word encoding); no digest is copied from Solidity.
pub mod v2 {
    use super::Address;
    use crate::{encode, keccak256, typehash, word_address, word_u64, Word};

    pub const BINDING_TYPEHASH_V2_STRING: &str = "AgentCapitalExecutionBindingV2(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,uint32 firstTurn,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,uint256 rawGenesisQty,uint256 rawGenesisMgc,uint256 partGenesisQty,uint256 partGenesisMgc,uint256 gcSupply)";

    /// Native supplies of RAW and PART (constants, not binding fields).
    pub const RAW_SUPPLY: u128 = 16_000;
    pub const PART_SUPPLY: u128 = 6_000;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BindingV2 {
        pub logical_match_id: Word,
        pub attempt: u32,
        pub attempt_id: Word,
        pub scenario_id: Word,
        pub ruleset_sha256: Word,
        pub chain_id: u64,
        pub match_domain: Word,
        /// First Turn the attempt's journal may commit (non-zero).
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

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BindingError {
        /// The claimed typehash is not the V2 typehash (for example the V1 typehash).
        NotV2Typehash,
        /// The claimed digest is not the V2 digest of the binding (for example its V1 digest).
        DigestMismatch,
        /// The GC supply is smaller than the derived backing, or a resource seed exceeds its supply.
        GenesisUnderflow,
    }

    /// `uint256` word of an unsigned 128-bit value.
    pub fn word_u128(value: u128) -> Word {
        let mut out = [0u8; 32];
        out[16..].copy_from_slice(&value.to_be_bytes());
        out
    }

    pub fn binding_typehash_v2() -> Word {
        typehash(BINDING_TYPEHASH_V2_STRING)
    }

    /// `keccak256(abi.encode(TYPEHASH_V2, 27 field words))`.
    pub fn binding_digest_v2(b: &BindingV2) -> Word {
        keccak256(&encode(&[
            binding_typehash_v2(),
            b.logical_match_id,
            word_u64(b.attempt.into()),
            b.attempt_id,
            b.scenario_id,
            b.ruleset_sha256,
            word_u64(b.chain_id),
            b.match_domain,
            word_u64(b.first_turn.into()),
            word_address(&b.pool_manager),
            word_address(&b.hook),
            word_address(&b.router),
            word_address(&b.gc),
            word_address(&b.raw),
            word_address(&b.part),
            word_address(&b.vault),
            word_address(&b.controller),
            word_address(&b.authority),
            word_address(&b.swap_operator),
            word_address(&b.shock_operator),
            b.shock_schedule_root,
            b.seats_hash,
            b.routes_hash,
            word_u128(b.raw_genesis_qty),
            word_u128(b.raw_genesis_mgc),
            word_u128(b.part_genesis_qty),
            word_u128(b.part_genesis_mgc),
            word_u128(b.gc_supply),
        ]))
    }

    /// V2 verification path: the typehash must be V2.
    pub fn check_typehash_v2(claimed: &Word) -> Result<(), BindingError> {
        if *claimed == binding_typehash_v2() { Ok(()) } else { Err(BindingError::NotV2Typehash) }
    }

    /// V2 verification path: `claimed` must be the V2 digest recomputed from the canonical fields.
    pub fn verify_binding_digest_v2(b: &BindingV2, claimed: &Word) -> Result<(), BindingError> {
        if *claimed == binding_digest_v2(b) { Ok(()) } else { Err(BindingError::DigestMismatch) }
    }

    /// Aggregate GC backing at genesis, DERIVED from the two per-pool mGC obligations.
    pub fn gc_backing_mgc(b: &BindingV2) -> Option<u128> {
        b.raw_genesis_mgc.checked_add(b.part_genesis_mgc)
    }

    /// `keccak256(abi.encode(address[] holders, uint256[] amounts))`: offsets, then each dynamic array.
    fn allocation_hash(holders: &[Address], amounts: &[u128]) -> Word {
        let n = holders.len() as u64;
        let mut words = vec![word_u64(0x40), word_u64(0x40 + 0x20 * (n + 1)), word_u64(n)];
        words.extend(holders.iter().map(word_address));
        words.push(word_u64(amounts.len() as u64));
        words.extend(amounts.iter().map(|a| word_u128(*a)));
        keccak256(&encode(&words))
    }

    /// GC genesis: holders `[controller, controller, vault]`, amounts `[rawMgc, partMgc, supply - rawMgc - partMgc]`.
    pub fn gc_genesis_hash_v2(b: &BindingV2) -> Result<Word, BindingError> {
        let rest = b.gc_supply.checked_sub(gc_backing_mgc(b).ok_or(BindingError::GenesisUnderflow)?);
        let rest = rest.ok_or(BindingError::GenesisUnderflow)?;
        Ok(allocation_hash(&[b.controller, b.controller, b.vault], &[b.raw_genesis_mgc, b.part_genesis_mgc, rest]))
    }

    fn resource_genesis_hash(b: &BindingV2, seed: u128, supply: u128) -> Result<Word, BindingError> {
        let rest = supply.checked_sub(seed).ok_or(BindingError::GenesisUnderflow)?;
        Ok(allocation_hash(&[b.controller, b.vault], &[seed, rest]))
    }

    pub fn raw_genesis_hash_v2(b: &BindingV2) -> Result<Word, BindingError> {
        resource_genesis_hash(b, b.raw_genesis_qty, RAW_SUPPLY)
    }

    pub fn part_genesis_hash_v2(b: &BindingV2) -> Result<Word, BindingError> {
        resource_genesis_hash(b, b.part_genesis_qty, PART_SUPPLY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn vectors() -> Value {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../test/vectors/binding_vectors.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("binding_vectors.json")).expect("valid json")
    }

    fn word(v: &Value) -> Word {
        hex::decode(v.as_str().expect("hex").trim_start_matches("0x")).expect("hex").try_into().expect("32 bytes")
    }

    fn addr(v: &Value) -> Address {
        hex::decode(v.as_str().expect("hex").trim_start_matches("0x")).expect("hex").try_into().expect("20 bytes")
    }

    fn addrs(v: &Value) -> Vec<Address> {
        v.as_array().expect("array").iter().map(addr).collect()
    }

    fn num(v: &Value) -> u64 {
        match v {
            Value::String(s) => s.parse().expect("decimal"),
            other => other.as_u64().expect("number"),
        }
    }

    fn binding(r: &Value) -> Binding {
        Binding {
            logical_match_id: word(&r["logicalMatchId"]),
            attempt: num(&r["attempt"]) as u32,
            attempt_id: word(&r["attemptId"]),
            scenario_id: word(&r["scenarioId"]),
            ruleset_sha256: word(&r["rulesetSha256"]),
            chain_id: num(&r["chainId"]),
            match_domain: word(&r["matchDomain"]),
            pool_manager: addr(&r["poolManager"]),
            hook: addr(&r["hook"]),
            router: addr(&r["router"]),
            gc: addr(&r["gc"]),
            raw: addr(&r["raw"]),
            part: addr(&r["part"]),
            vault: addr(&r["vault"]),
            controller: addr(&r["controller"]),
            authority: addr(&r["authority"]),
            swap_operator: addr(&r["swapOperator"]),
            shock_operator: addr(&r["shockOperator"]),
            shock_schedule_root: word(&r["shockScheduleRoot"]),
            seats_hash: word(&r["seatsHash"]),
            routes_hash: word(&r["routesHash"]),
            genesis_hash: word(&r["genesisHash"]),
        }
    }

    #[test]
    fn binding_typehash_and_digest_vectors() {
        let root = vectors();
        assert_eq!(root["typehash"]["string"].as_str().unwrap(), BINDING_TYPEHASH_V1_STRING);
        assert_eq!(binding_typehash(), word(&root["typehash"]["hash"]));
        let rows = root["binding"].as_array().expect("binding rows");
        assert!(rows.len() >= 3);
        for (i, r) in rows.iter().enumerate() {
            assert_eq!(binding_digest(&binding(r)), word(&r["expected"]), "binding {i}");
        }
        // Every field changes the digest.
        let base = binding(&rows[0]);
        let digest = binding_digest(&base);
        let mut changed = base.clone();
        changed.attempt += 1;
        assert_ne!(binding_digest(&changed), digest);
        let mut changed = base.clone();
        changed.routes_hash[31] ^= 1;
        assert_ne!(binding_digest(&changed), digest);
        let mut changed = base;
        changed.swap_operator[19] ^= 1;
        assert_ne!(binding_digest(&changed), digest);
    }

    #[test]
    fn seats_hash_vectors() {
        let root = vectors();
        for (i, r) in root["seatsHash"].as_array().expect("rows").iter().enumerate() {
            assert_eq!(seats_hash(&addrs(&r["seats"])), word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn canonical_route_table_vectors() {
        let root = vectors();
        let rows = root["routes"].as_array().expect("rows");
        assert!(rows.len() >= 4);
        for (i, r) in rows.iter().enumerate() {
            let seats = addrs(&r["seats"]);
            let derived = canonical_routes(
                r["isRaw"].as_bool().unwrap(),
                &addr(&r["router"]),
                &addr(&r["manager"]),
                &addr(&r["hook"]),
                &addr(&r["vault"]),
                &addr(&r["controller"]),
                &seats,
            );
            let listed: Vec<Route> = r["table"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| {
                    let t = addrs(t);
                    [t[0], t[1], t[2]]
                })
                .collect();
            assert_eq!(derived, listed, "route order, row {i}");
            assert_eq!(token_routes_hash(&derived), word(&r["expected"]), "row {i}");
        }
    }

    #[test]
    fn genesis_and_combined_hash_vectors() {
        let root = vectors();
        for (i, r) in root["genesis"].as_array().expect("rows").iter().enumerate() {
            let actual = token_genesis_hash(&addr(&r["controller"]), &addr(&r["vault"]), num(&r["seed"]), num(&r["supply"]));
            assert_eq!(actual, word(&r["expected"]), "genesis {i}");
        }
        let gc_rows = root["gcGenesis"].as_array().expect("gcGenesis rows");
        assert!(gc_rows.len() >= 3);
        for (i, r) in gc_rows.iter().enumerate() {
            let actual = gc_genesis_hash(
                &addr(&r["controller"]),
                &addr(&r["vault"]),
                num(&r["rawSeed"]),
                num(&r["partSeed"]),
                num(&r["supply"]),
            );
            assert_eq!(actual, word(&r["expected"]), "gcGenesis {i}");
        }
        for (i, r) in root["combine"].as_array().expect("rows").iter().enumerate() {
            assert_eq!(combine(&word(&r["gc"]), &word(&r["raw"]), &word(&r["part"])), word(&r["expected"]), "combine {i}");
        }
    }

    /// F-1: two GC genesis states with the same total pool seed but a different per-pool split hash differently, and
    /// the GC genesis is not the two-holder hash of the sum.
    #[test]
    fn gc_genesis_binds_each_pool_seed() {
        let (controller, vault) = ([0x11u8; 20], [0x22u8; 20]);
        let intended = gc_genesis_hash(&controller, &vault, 40_000_000, 43_200_000, 229_000_000);
        let shifted = gc_genesis_hash(&controller, &vault, 45_000_000, 38_200_000, 229_000_000);
        assert_ne!(intended, shifted);
        assert_ne!(intended, token_genesis_hash(&controller, &vault, 83_200_000, 229_000_000));
    }
}

#[cfg(test)]
mod v2_tests {
    use super::v2::*;
    use super::{binding_digest, combine, gc_genesis_hash, token_genesis_hash, Binding, BINDING_TYPEHASH_V1_STRING};
    use crate::typehash;
    use serde_json::Value;

    fn vectors() -> Value {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../test/vectors/binding_v2_vectors.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("binding_v2_vectors.json")).expect("valid json")
    }

    fn word(v: &Value) -> crate::Word {
        hex::decode(v.as_str().expect("hex").trim_start_matches("0x")).expect("hex").try_into().expect("32 bytes")
    }

    fn addr(v: &Value) -> super::Address {
        hex::decode(v.as_str().expect("hex").trim_start_matches("0x")).expect("hex").try_into().expect("20 bytes")
    }

    fn num(v: &Value) -> u128 {
        v.as_str().expect("decimal string").parse().expect("decimal")
    }

    fn binding(r: &Value) -> BindingV2 {
        BindingV2 {
            logical_match_id: word(&r["logicalMatchId"]),
            attempt: num(&r["attempt"]) as u32,
            attempt_id: word(&r["attemptId"]),
            scenario_id: word(&r["scenarioId"]),
            ruleset_sha256: word(&r["rulesetSha256"]),
            chain_id: num(&r["chainId"]) as u64,
            match_domain: word(&r["matchDomain"]),
            first_turn: u32::try_from(num(&r["firstTurn"])).expect("u32"),
            pool_manager: addr(&r["poolManager"]),
            hook: addr(&r["hook"]),
            router: addr(&r["router"]),
            gc: addr(&r["gc"]),
            raw: addr(&r["raw"]),
            part: addr(&r["part"]),
            vault: addr(&r["vault"]),
            controller: addr(&r["controller"]),
            authority: addr(&r["authority"]),
            swap_operator: addr(&r["swapOperator"]),
            shock_operator: addr(&r["shockOperator"]),
            shock_schedule_root: word(&r["shockScheduleRoot"]),
            seats_hash: word(&r["seatsHash"]),
            routes_hash: word(&r["routesHash"]),
            raw_genesis_qty: num(&r["rawGenesisQty"]),
            raw_genesis_mgc: num(&r["rawGenesisMgc"]),
            part_genesis_qty: num(&r["partGenesisQty"]),
            part_genesis_mgc: num(&r["partGenesisMgc"]),
            gc_supply: num(&r["gcSupply"]),
        }
    }

    fn rows() -> Vec<Value> {
        vectors()["binding"].as_array().expect("binding rows").clone()
    }

    /// The V1 binding of the same deployment (F-1 genesis meaning), for the rejection tests.
    fn v1_of(b: &BindingV2) -> Binding {
        let n = |x: u128| u64::try_from(x).expect("u64");
        Binding {
            logical_match_id: b.logical_match_id,
            attempt: b.attempt,
            attempt_id: b.attempt_id,
            scenario_id: b.scenario_id,
            ruleset_sha256: b.ruleset_sha256,
            chain_id: b.chain_id,
            match_domain: b.match_domain,
            pool_manager: b.pool_manager,
            hook: b.hook,
            router: b.router,
            gc: b.gc,
            raw: b.raw,
            part: b.part,
            vault: b.vault,
            controller: b.controller,
            authority: b.authority,
            swap_operator: b.swap_operator,
            shock_operator: b.shock_operator,
            shock_schedule_root: b.shock_schedule_root,
            seats_hash: b.seats_hash,
            routes_hash: b.routes_hash,
            genesis_hash: combine(
                &gc_genesis_hash(&b.controller, &b.vault, n(b.raw_genesis_mgc), n(b.part_genesis_mgc), n(b.gc_supply)),
                &token_genesis_hash(&b.controller, &b.vault, n(b.raw_genesis_qty), 16_000),
                &token_genesis_hash(&b.controller, &b.vault, n(b.part_genesis_qty), 6_000),
            ),
        }
    }

    #[test]
    fn v2_typehash_and_digest_vectors() {
        let root = vectors();
        assert_eq!(root["typehash"]["string"].as_str().unwrap(), BINDING_TYPEHASH_V2_STRING);
        assert_eq!(binding_typehash_v2(), word(&root["typehash"]["hash"]));
        let rows = rows();
        assert!(rows.len() >= 3);
        for (i, r) in rows.iter().enumerate() {
            let b = binding(r);
            assert_eq!(binding_digest_v2(&b), word(&r["expected"]), "binding {i}");
            assert_eq!(verify_binding_digest_v2(&b, &word(&r["expected"])), Ok(()), "binding {i}");
        }
        // At least one row has a firstTurn different from the others, and row 3 differs from row 0 only in it.
        let turns: Vec<u128> = rows.iter().map(|r| num(&r["firstTurn"])).collect();
        assert!(turns.iter().any(|t| *t != turns[0]));
        let (r0, r3) = (binding(&rows[0]), binding(&rows[3]));
        assert_ne!(r0.first_turn, r3.first_turn);
        assert_eq!(BindingV2 { first_turn: r0.first_turn, ..r3.clone() }, r0);
        assert_ne!(binding_digest_v2(&r0), binding_digest_v2(&r3));
    }

    #[test]
    fn v2_derived_genesis_and_backing_vectors() {
        for (i, r) in rows().iter().enumerate() {
            let b = binding(r);
            let d = &r["derived"];
            assert_eq!(gc_backing_mgc(&b), Some(num(&d["gcBackingMgc"])), "backing {i}");
            assert_eq!(gc_genesis_hash_v2(&b), Ok(word(&d["gcGenesisHash"])), "gc {i}");
            assert_eq!(raw_genesis_hash_v2(&b), Ok(word(&d["rawGenesisHash"])), "raw {i}");
            assert_eq!(part_genesis_hash_v2(&b), Ok(word(&d["partGenesisHash"])), "part {i}");
        }
    }

    /// Aggregate backing = rawMgc + partMgc reconciles with the GC genesis allocation: the controller (both pool seeds)
    /// holds exactly the backing, the custodian the rest, and the independent V1 two-holder helpers agree.
    #[test]
    fn aggregate_backing_reconciles_with_the_gc_genesis_allocation() {
        for r in rows() {
            let b = binding(&r);
            let backing = gc_backing_mgc(&b).unwrap();
            assert_eq!(backing, b.raw_genesis_mgc + b.part_genesis_mgc);
            assert!(b.gc_supply >= backing);
            let v1_helper = gc_genesis_hash(
                &b.controller,
                &b.vault,
                b.raw_genesis_mgc as u64,
                b.part_genesis_mgc as u64,
                b.gc_supply as u64,
            );
            assert_eq!(gc_genesis_hash_v2(&b).unwrap(), v1_helper, "same three-holder allocation");
            // The aggregate as one holder entry is a different allocation: the per-pool split is what is bound.
            assert_ne!(
                gc_genesis_hash_v2(&b).unwrap(),
                token_genesis_hash(&b.controller, &b.vault, backing as u64, b.gc_supply as u64)
            );
        }
        // Moving mGC between pools keeps the backing and changes the GC genesis and the digest (rows 0 and 4).
        let rows = rows();
        let (r0, r4) = (binding(&rows[0]), binding(&rows[4]));
        assert_eq!(gc_backing_mgc(&r0), gc_backing_mgc(&r4));
        assert_ne!(gc_genesis_hash_v2(&r0), gc_genesis_hash_v2(&r4));
        assert_ne!(binding_digest_v2(&r0), binding_digest_v2(&r4));
        // A supply below the backing is refused, never wrapped.
        let short = BindingV2 { gc_supply: gc_backing_mgc(&r0).unwrap() - 1, ..r0.clone() };
        assert_eq!(gc_genesis_hash_v2(&short), Err(BindingError::GenesisUnderflow));
        let over = BindingV2 { raw_genesis_qty: RAW_SUPPLY + 1, ..r0 };
        assert_eq!(raw_genesis_hash_v2(&over), Err(BindingError::GenesisUnderflow));
    }

    #[test]
    fn every_genesis_field_gc_supply_and_first_turn_change_the_digest() {
        let base = binding(&rows()[0]);
        let digest = binding_digest_v2(&base);
        let variants = [
            BindingV2 { raw_genesis_qty: base.raw_genesis_qty + 1, ..base.clone() },
            BindingV2 { raw_genesis_mgc: base.raw_genesis_mgc + 1, ..base.clone() },
            BindingV2 { part_genesis_qty: base.part_genesis_qty + 1, ..base.clone() },
            BindingV2 { part_genesis_mgc: base.part_genesis_mgc + 1, ..base.clone() },
            BindingV2 { gc_supply: base.gc_supply + 1, ..base.clone() },
            BindingV2 { first_turn: base.first_turn + 1, ..base.clone() },
            BindingV2 { first_turn: u32::MAX, ..base.clone() },
            // swapping the RAW and PART quantities, or moving mGC between pools, is a different binding
            BindingV2 { raw_genesis_qty: base.part_genesis_qty, part_genesis_qty: base.raw_genesis_qty, ..base.clone() },
            BindingV2 { raw_genesis_mgc: base.raw_genesis_mgc + 1, part_genesis_mgc: base.part_genesis_mgc - 1, ..base.clone() },
        ];
        for (i, v) in variants.iter().enumerate() {
            assert_ne!(binding_digest_v2(v), digest, "variant {i}");
            assert_eq!(verify_binding_digest_v2(v, &digest), Err(BindingError::DigestMismatch), "variant {i}");
        }
    }

    #[test]
    fn v1_typehash_and_v1_digest_are_rejected_by_the_v2_path() {
        let root = vectors();
        let v1_hash = typehash(BINDING_TYPEHASH_V1_STRING);
        assert_eq!(word(&root["rejectedV1Typehash"]["hash"]), v1_hash);
        assert_eq!(check_typehash_v2(&v1_hash), Err(BindingError::NotV2Typehash));
        assert_eq!(check_typehash_v2(&binding_typehash_v2()), Ok(()));
        assert_ne!(v1_hash, binding_typehash_v2());
        for r in rows() {
            let b = binding(&r);
            if b.raw_genesis_qty > 16_000 {
                continue;
            }
            let v1 = binding_digest(&v1_of(&b));
            assert_ne!(v1, binding_digest_v2(&b));
            assert_eq!(verify_binding_digest_v2(&b, &v1), Err(BindingError::DigestMismatch));
        }
    }

    #[test]
    fn v2_seats_and_route_vectors() {
        let root = vectors();
        for (i, r) in root["seatsHash"].as_array().unwrap().iter().enumerate() {
            let seats: Vec<super::Address> = r["seats"].as_array().unwrap().iter().map(addr).collect();
            assert_eq!(super::seats_hash(&seats), word(&r["expected"]), "seats {i}");
        }
        for (i, r) in root["routes"].as_array().unwrap().iter().enumerate() {
            let seats: Vec<super::Address> = r["seats"].as_array().unwrap().iter().map(addr).collect();
            let table = super::canonical_routes(
                r["isRaw"].as_bool().unwrap(),
                &addr(&r["router"]),
                &addr(&r["manager"]),
                &addr(&r["hook"]),
                &addr(&r["vault"]),
                &addr(&r["controller"]),
                &seats,
            );
            assert_eq!(super::token_routes_hash(&table), word(&r["expected"]), "routes {i}");
        }
    }
}
