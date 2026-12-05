//! Writes `../test/vectors/binding_vectors.json` from the independent Rust implementation.
//! Run: `cargo run --locked --offline --example gen_binding_vectors > ../test/vectors/binding_vectors.json`.

use agent_capital_identity::binding::*;
use agent_capital_identity::{keccak256, Word};
use serde_json::{json, Value};

fn hex32(w: &Word) -> String {
    format!("0x{}", hex::encode(w))
}

fn hexa(a: &Address) -> String {
    format!("0x{}", hex::encode(a))
}

fn addr(n: u64) -> Address {
    let mut a = [0u8; 20];
    a[12..].copy_from_slice(&n.to_be_bytes());
    a
}

fn label(s: &str) -> Word {
    keccak256(s.as_bytes())
}

fn route_json(r: &Route) -> Value {
    json!([hexa(&r[0]), hexa(&r[1]), hexa(&r[2])])
}

fn main() {
    let mut binding_rows = Vec::new();
    for k in 0..4u64 {
        let seats: Vec<Address> = (0..6 + (k % 2)).map(|i| addr(0x5000 + i)).collect();
        let (router, manager, hook, vault, controller) = (addr(0x100 + k), addr(0x200), addr(0x300 + k), addr(0x400 + k), addr(0x500));
        let (gc, raw, part) = (addr(0x600 + k), addr(0x700 + k), addr(0x800 + k));
        let routes_hash = combine(
            &token_routes_hash(&canonical_routes(false, &router, &manager, &hook, &vault, &controller, &seats)),
            &token_routes_hash(&canonical_routes(true, &router, &manager, &hook, &vault, &controller, &seats)),
            &token_routes_hash(&canonical_routes(false, &router, &manager, &hook, &vault, &controller, &seats)),
        );
        let genesis_hash = combine(
            &gc_genesis_hash(&controller, &vault, 40_000_000, 43_200_000, 229_000_000),
            &token_genesis_hash(&controller, &vault, 4_000, 16_000),
            &token_genesis_hash(&controller, &vault, 1_500, 6_000),
        );
        let b = Binding {
            logical_match_id: label(&format!("logical {k}")),
            attempt: k as u32,
            attempt_id: label(&format!("attempt {k}")),
            scenario_id: label(&format!("scenario {k}")),
            ruleset_sha256: label("ruleset"),
            chain_id: 31337 + k,
            match_domain: label(&format!("domain {k}")),
            pool_manager: manager,
            hook,
            router,
            gc,
            raw,
            part,
            vault,
            controller,
            authority: addr(0x900),
            swap_operator: addr(0xa01),
            shock_operator: addr(0xa02),
            shock_schedule_root: label(&format!("root {k}")),
            seats_hash: seats_hash(&seats),
            routes_hash,
            genesis_hash,
        };
        binding_rows.push(json!({
            "logicalMatchId": hex32(&b.logical_match_id), "attempt": b.attempt, "attemptId": hex32(&b.attempt_id),
            "scenarioId": hex32(&b.scenario_id), "rulesetSha256": hex32(&b.ruleset_sha256), "chainId": b.chain_id.to_string(),
            "matchDomain": hex32(&b.match_domain), "poolManager": hexa(&b.pool_manager), "hook": hexa(&b.hook),
            "router": hexa(&b.router), "gc": hexa(&b.gc), "raw": hexa(&b.raw), "part": hexa(&b.part), "vault": hexa(&b.vault),
            "controller": hexa(&b.controller), "authority": hexa(&b.authority), "swapOperator": hexa(&b.swap_operator),
            "shockOperator": hexa(&b.shock_operator), "shockScheduleRoot": hexa_w(&b.shock_schedule_root),
            "seatsHash": hex32(&b.seats_hash), "routesHash": hex32(&b.routes_hash), "genesisHash": hex32(&b.genesis_hash),
            "expected": hex32(&binding_digest(&b)),
        }));
    }

    let mut seat_rows = Vec::new();
    for n in [1u64, 2, 6, 7] {
        let seats: Vec<Address> = (0..n).map(|i| addr(0x5000 + i)).collect();
        seat_rows.push(json!({"seats": seats.iter().map(hexa).collect::<Vec<_>>(), "expected": hex32(&seats_hash(&seats))}));
    }

    let mut route_rows = Vec::new();
    for (n, is_raw) in [(1u64, false), (6, false), (6, true), (7, true)] {
        let seats: Vec<Address> = (0..n).map(|i| addr(0x5000 + i)).collect();
        let (router, manager, hook, vault, controller) = (addr(0x101), addr(0x200), addr(0x301), addr(0x401), addr(0x500));
        let table = canonical_routes(is_raw, &router, &manager, &hook, &vault, &controller, &seats);
        route_rows.push(json!({
            "isRaw": is_raw, "router": hexa(&router), "manager": hexa(&manager), "hook": hexa(&hook), "vault": hexa(&vault),
            "controller": hexa(&controller), "seats": seats.iter().map(hexa).collect::<Vec<_>>(),
            "table": table.iter().map(route_json).collect::<Vec<_>>(), "expected": hex32(&token_routes_hash(&table)),
        }));
    }

    let (controller, vault) = (addr(0x500), addr(0x401));
    let genesis_rows: Vec<Value> = [(83_200_000u64, 229_000_000u64), (4_000, 16_000), (1_500, 6_000), (0, 10)]
        .iter()
        .map(|(seed, supply)| {
            json!({"controller": hexa(&controller), "vault": hexa(&vault), "seed": seed.to_string(), "supply": supply.to_string(),
                   "expected": hex32(&token_genesis_hash(&controller, &vault, *seed, *supply))})
        })
        .collect();

    // GC genesis binds each pool's mGC seed (F-1): the intended split, the same total split differently, and edges.
    let gc_genesis_rows: Vec<Value> = [
        (40_000_000u64, 43_200_000u64, 229_000_000u64),
        (45_000_000, 38_200_000, 229_000_000),
        (43_200_000, 40_000_000, 229_000_000),
        (0, 0, 10),
        (4, 6, 10),
    ]
    .iter()
    .map(|(raw_seed, part_seed, supply)| {
        json!({"controller": hexa(&controller), "vault": hexa(&vault), "rawSeed": raw_seed.to_string(),
               "partSeed": part_seed.to_string(), "supply": supply.to_string(),
               "expected": hex32(&gc_genesis_hash(&controller, &vault, *raw_seed, *part_seed, *supply))})
    })
    .collect();

    let combine_rows: Vec<Value> = (0..3u64)
        .map(|k| {
            let (g, r, p) = (label(&format!("gc {k}")), label(&format!("raw {k}")), label(&format!("part {k}")));
            json!({"gc": hex32(&g), "raw": hex32(&r), "part": hex32(&p), "expected": hex32(&combine(&g, &r, &p))})
        })
        .collect();

    let doc = json!({
        "version": 1,
        "generator": "identity-rs/examples/gen_binding_vectors.rs (independent Rust derivation; checked by identity-rs tests and test/U2CDeploymentAuthorization.t.sol)",
        "typehash": {"string": BINDING_TYPEHASH_V1_STRING, "hash": hex32(&binding_typehash())},
        "binding": binding_rows,
        "seatsHash": seat_rows,
        "routes": route_rows,
        "genesis": genesis_rows,
        "gcGenesis": gc_genesis_rows,
        "combine": combine_rows,
    });
    println!("{}", serde_json::to_string_pretty(&doc).unwrap());
}

fn hexa_w(w: &Word) -> String {
    hex32(w)
}
