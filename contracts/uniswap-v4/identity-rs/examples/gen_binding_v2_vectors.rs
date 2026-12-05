// Writes `../test/vectors/binding_v2_vectors.json` (execution binding V2, authoritative) from the independent Rust
// implementation. Run from `identity-rs`:
// `cargo run --offline --locked --example gen_binding_v2_vectors -- ../test/vectors/binding_v2_vectors.json`
// (without an argument it prints the document). `tests/binding_v2_regen.rs` checks that the committed file is
// byte-identical to `document()`.

use agent_capital_identity::binding::v2::*;
use agent_capital_identity::binding::{canonical_routes, combine, seats_hash, token_routes_hash, Address, Route};
use agent_capital_identity::binding::BINDING_TYPEHASH_V1_STRING;
use agent_capital_identity::{keccak256, typehash, Word};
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

/// One binding with deployment `k` and the given genesis `(rawQty, rawMgc, partQty, partMgc, gcSupply)`.
fn binding(k: u64, first_turn: u32, genesis: (u128, u128, u128, u128, u128)) -> BindingV2 {
    let seats: Vec<Address> = (0..6 + (k % 2)).map(|i| addr(0x5000 + i)).collect();
    let (router, manager, hook, vault, controller) =
        (addr(0x100 + k), addr(0x200), addr(0x300 + k), addr(0x400 + k), addr(0x500));
    let routes = |is_raw| token_routes_hash(&canonical_routes(is_raw, &router, &manager, &hook, &vault, &controller, &seats));
    BindingV2 {
        logical_match_id: label(&format!("logical {k}")),
        attempt: k as u32,
        attempt_id: label(&format!("attempt {k}")),
        scenario_id: label(&format!("scenario {k}")),
        ruleset_sha256: label("ruleset"),
        chain_id: 31337 + k,
        match_domain: label(&format!("domain {k}")),
        first_turn,
        pool_manager: manager,
        hook,
        router,
        gc: addr(0x600 + k),
        raw: addr(0x700 + k),
        part: addr(0x800 + k),
        vault,
        controller,
        authority: addr(0x900),
        swap_operator: addr(0xa01),
        shock_operator: addr(0xa02),
        shock_schedule_root: label(&format!("root {k}")),
        seats_hash: seats_hash(&seats),
        routes_hash: combine(&routes(false), &routes(true), &routes(false)),
        raw_genesis_qty: genesis.0,
        raw_genesis_mgc: genesis.1,
        part_genesis_qty: genesis.2,
        part_genesis_mgc: genesis.3,
        gc_supply: genesis.4,
    }
}

fn row(note: &str, b: &BindingV2) -> Value {
    json!({
        "note": note,
        "logicalMatchId": hex32(&b.logical_match_id), "attempt": b.attempt.to_string(), "attemptId": hex32(&b.attempt_id),
        "scenarioId": hex32(&b.scenario_id), "rulesetSha256": hex32(&b.ruleset_sha256), "chainId": b.chain_id.to_string(),
        "matchDomain": hex32(&b.match_domain), "firstTurn": b.first_turn.to_string(), "poolManager": hexa(&b.pool_manager),
        "hook": hexa(&b.hook), "router": hexa(&b.router), "gc": hexa(&b.gc), "raw": hexa(&b.raw), "part": hexa(&b.part),
        "vault": hexa(&b.vault), "controller": hexa(&b.controller), "authority": hexa(&b.authority),
        "swapOperator": hexa(&b.swap_operator), "shockOperator": hexa(&b.shock_operator),
        "shockScheduleRoot": hex32(&b.shock_schedule_root), "seatsHash": hex32(&b.seats_hash),
        "routesHash": hex32(&b.routes_hash), "rawGenesisQty": b.raw_genesis_qty.to_string(),
        "rawGenesisMgc": b.raw_genesis_mgc.to_string(), "partGenesisQty": b.part_genesis_qty.to_string(),
        "partGenesisMgc": b.part_genesis_mgc.to_string(), "gcSupply": b.gc_supply.to_string(),
        "expected": hex32(&binding_digest_v2(b)),
        "derived": {
            "gcBackingMgc": gc_backing_mgc(b).expect("backing").to_string(),
            "gcGenesisHash": hex32(&gc_genesis_hash_v2(b).expect("gc genesis")),
            "rawGenesisHash": hex32(&raw_genesis_hash_v2(b).expect("raw genesis")),
            "partGenesisHash": hex32(&part_genesis_hash_v2(b).expect("part genesis")),
        },
    })
}

pub fn document() -> String {
    let base = (4_000, 40_000_000, 1_500, 43_200_000, 229_000_000);
    let rows = vec![
        row("fixture genesis (U2 AttemptFixture defaults), firstTurn 1", &binding(0, 1, base)),
        row("RAW at floor qty, PART at the qty maximum", &binding(1, 1, (2_000, 20_000_000, 6_000, 172_800_000, 250_000_000))),
        row("RAW at the maximum, PART at the minimum, empty GC buffer", &binding(2, 1, (16_000, 160_000_000, 375, 10_800_000, 170_800_000))),
        row("row 0 with firstTurn 2 (only firstTurn differs)", &binding(0, 2, base)),
        row("row 0 with 5,000,000 mGC moved from PART to RAW (same aggregate backing)", &binding(0, 1, (4_000, 45_000_000, 1_500, 38_200_000, 229_000_000))),
        row("row 0 with the RAW and PART quantities swapped", &binding(0, 1, (1_500, 40_000_000, 4_000, 43_200_000, 229_000_000))),
        row("row 0 with firstTurn u32::MAX", &binding(0, u32::MAX, base)),
    ];

    let seat_rows: Vec<Value> = [1u64, 2, 6, 7]
        .iter()
        .map(|n| {
            let seats: Vec<Address> = (0..*n).map(|i| addr(0x5000 + i)).collect();
            json!({"seats": seats.iter().map(hexa).collect::<Vec<_>>(), "expected": hex32(&seats_hash(&seats))})
        })
        .collect();

    let route_rows: Vec<Value> = [(1u64, false), (6, false), (6, true), (7, true)]
        .iter()
        .map(|(n, is_raw)| {
            let seats: Vec<Address> = (0..*n).map(|i| addr(0x5000 + i)).collect();
            let (router, manager, hook, vault, controller) = (addr(0x101), addr(0x200), addr(0x301), addr(0x401), addr(0x500));
            let table = canonical_routes(*is_raw, &router, &manager, &hook, &vault, &controller, &seats);
            json!({
                "isRaw": is_raw, "router": hexa(&router), "manager": hexa(&manager), "hook": hexa(&hook), "vault": hexa(&vault),
                "controller": hexa(&controller), "seats": seats.iter().map(hexa).collect::<Vec<_>>(),
                "table": table.iter().map(route_json).collect::<Vec<_>>(), "expected": hex32(&token_routes_hash(&table)),
            })
        })
        .collect();

    let doc = json!({
        "version": 2,
        "status": "AUTHORITATIVE execution binding V2 vectors. test/vectors/binding_vectors.json (V1, intermediate F-1 meaning) is SUPERSEDED and NON-AUTHORITATIVE.",
        "generator": "identity-rs/examples/gen_binding_v2_vectors.rs (independent Rust derivation; checked by identity-rs and test/U2CBindingV2.t.sol)",
        "typehash": {"string": BINDING_TYPEHASH_V2_STRING, "hash": hex32(&binding_typehash_v2())},
        "rejectedV1Typehash": {"string": BINDING_TYPEHASH_V1_STRING, "hash": hex32(&typehash(BINDING_TYPEHASH_V1_STRING))},
        "binding": rows,
        "seatsHash": seat_rows,
        "routes": route_rows,
    });
    format!("{}\n", serde_json::to_string_pretty(&doc).expect("json"))
}

#[allow(dead_code)]
fn main() {
    let text = document();
    match std::env::args().nth(1) {
        Some(path) => std::fs::write(path, text.as_bytes()).expect("write vectors"),
        None => print!("{text}"),
    }
}
