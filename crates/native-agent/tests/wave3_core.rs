//! Wave 3 core slice: SHA-256, integer AMM quotes, pinned P20 constants, strict INIT/OBSERVATION parsing.
//! Worked values were computed independently with Python big integers from the 0.9 formulas.
#[path = "../src/wave3/mod.rs"]
#[allow(dead_code)]
mod wave3;

use serde_json::{Value, json};
use wave3::amm::{self, Reject, Reserves};
use wave3::obs::{self, OutletKey, OutletStatus};
use wave3::rules::{self, POOL_RULES};
use wave3::sha256::sha256_hex;

const RAW0: Reserves = Reserves { qty: 4_000, cash: 40_000_000 };
const PART0: Reserves = Reserves { qty: 1_500, cash: 43_200_000 };

fn golden_ruleset() -> Value {
    serde_json::from_str(include_str!("../../../fixtures/golden/retail/ruleset-0.9.p20.json")).unwrap()
}
fn golden_init() -> Value {
    serde_json::from_str(include_str!("../../../fixtures/golden/retail/init-p20-byte-bound.json")).unwrap()
}
fn golden_observation_frame() -> Value {
    serde_json::from_str(include_str!("../../../fixtures/golden/retail/observation-p20-projection.json")).unwrap()
}

// ---- SHA-256 -------------------------------------------------------------------------------

#[test]
fn sha256_matches_fips_known_answers() {
    assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    assert_eq!(
        sha256_hex(&vec![b'a'; 1_000_000]),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

// ---- AMM -----------------------------------------------------------------------------------

#[test]
fn exact_input_sell_quotes_floor_with_997_over_1000() {
    let raw = amm::sell(&POOL_RULES[0], RAW0, 80).unwrap();
    assert_eq!((raw.amount_in, raw.amount_out), (80, 782_006));
    assert_eq!(raw.next, Reserves { qty: 4_080, cash: 40_000_000 - 782_006 });
    let part = amm::sell(&POOL_RULES[1], PART0, 40).unwrap();
    assert_eq!(part.amount_out, 1_118_798);
    assert_eq!(amm::sell(&POOL_RULES[1], PART0, 24).unwrap().amount_out, 678_306);
    assert_eq!(amm::sell(&POOL_RULES[0], RAW0, 40).unwrap().amount_out, 394_863);
}

#[test]
fn inverse_ceiling_is_the_smallest_input_giving_the_target_output() {
    assert_eq!(amm::buy_input_ceiling(&POOL_RULES[0], RAW0, 80).unwrap(), 818_783);
    assert_eq!(amm::buy_input_ceiling(&POOL_RULES[1], PART0, 40).unwrap(), 1_187_124);
    assert_eq!(amm::buy_input_ceiling(&POOL_RULES[0], RAW0, 1).unwrap(), 10_033);
    // Exhaustive minimality over every legal RAW and PART lot at genesis.
    for (index, reserves) in [(0usize, RAW0), (1usize, PART0)] {
        for units in 1..=POOL_RULES[index].swap_qty_cap {
            let input = amm::buy_input_ceiling(&POOL_RULES[index], reserves, units).unwrap();
            let at = amm::buy(&POOL_RULES[index], reserves, input).unwrap();
            assert!(at.amount_out >= units, "pool {index} units {units}: {input} gives {}", at.amount_out);
            let below = amm::buy(&POOL_RULES[index], reserves, input - 1).map(|f| f.amount_out).unwrap_or(0);
            assert!(below < units, "pool {index} units {units}: {} is already enough", input - 1);
        }
    }
}

#[test]
fn buy_with_tolerance_is_validated_forward_and_never_exceeds_the_output_cap() {
    let fill = amm::buy_exact_units(&POOL_RULES[0], RAW0, 80, 100).unwrap();
    assert!(fill.amount_in >= 818_783 && fill.amount_in <= 826_971, "{fill:?}");
    assert_eq!(fill.amount_out, 80);
    assert!(amm::buy_exact_units(&POOL_RULES[1], PART0, 40, 100).unwrap().amount_out <= 40);
    // A 10% tolerance on a cap-sized lot would overshoot the 80-unit cap; the helper must fall back.
    let wide = amm::buy_exact_units(&POOL_RULES[0], RAW0, 80, 1_000).unwrap();
    assert_eq!(wide.amount_out, 80, "{wide:?}");
}

#[test]
fn caps_and_both_post_swap_reserve_legs_are_enforced_in_engine_order() {
    assert_eq!(amm::sell(&POOL_RULES[0], RAW0, 81), Err(Reject::QtyCap));
    assert_eq!(amm::sell(&POOL_RULES[0], RAW0, 0), Err(Reject::Params));
    assert_eq!(amm::buy(&POOL_RULES[0], RAW0, 1_000_001), Err(Reject::InputCap));
    // 1,000,000 mGC is within the input cap but buys 97 RAW, over the 80-unit output cap.
    assert_eq!(amm::buy(&POOL_RULES[0], RAW0, 1_000_000), Err(Reject::OutputQtyCap));
    // Zero output precedes every other pool check.
    assert_eq!(amm::sell(&POOL_RULES[0], Reserves { qty: 4_000, cash: 3 }, 1), Err(Reject::ZeroOutput));
    // Quantity legs: maximum (16,000) exceeded by a sell; minimum (1,000) broken by a buy.
    assert_eq!(amm::sell(&POOL_RULES[0], Reserves { qty: 16_000, cash: 100_000_000 }, 1), Err(Reject::ReserveBound));
    assert_eq!(amm::buy(&POOL_RULES[0], Reserves { qty: 1_001, cash: 40_000_000 }, 100_000),
        Err(Reject::ReserveBound));
    // Cash legs: a sell may not take PART cash below its 10,800,000 minimum (production bound, B01).
    assert_eq!(amm::sell(&POOL_RULES[1], Reserves { qty: 1_000, cash: 10_800_100 }, 40), Err(Reject::ReserveBound));
    // The same cash bound is exactly satisfied at the minimum itself (inclusive).
    let edge = Reserves { qty: 1_000, cash: 11_230_703 };
    assert_eq!(amm::sell(&POOL_RULES[1], edge, 40).unwrap().next.cash, 10_800_000);
    assert_eq!(amm::sell(&POOL_RULES[1], Reserves { cash: 11_230_702, ..edge }, 40), Err(Reject::ReserveBound));
    // The RAW cash maximum (160,000,000) breaks on a buy.
    assert_eq!(amm::buy(&POOL_RULES[0], Reserves { qty: 4_000, cash: 159_999_999 }, 100_000),
        Err(Reject::ReserveBound));
}

#[test]
fn inverse_rejects_a_target_that_drains_the_pool() {
    assert_eq!(amm::buy_input_ceiling(&POOL_RULES[0], Reserves { qty: 80, cash: 1_000_000 }, 80), Err(Reject::Params));
}

// ---- pinned P20 constants (guards, green by construction when the table is right) -----------

#[test]
fn pinned_constants_equal_the_golden_p20_ruleset() {
    let r = golden_ruleset();
    let n = |v: &Value| -> u128 { v.as_str().unwrap().parse().unwrap() };
    assert_eq!(n(&r["actionFeeMgc"]), rules::ACTION_FEE);
    assert_eq!(n(&r["match"]["startingCashMgc"]), rules::START_CASH);
    assert_eq!(n(&r["match"]["turns"]), u128::from(rules::TURNS));
    for (tier, name) in ["Constrained", "Standard", "Expanded"].iter().enumerate() {
        assert_eq!(n(&r["attemptBudgets"][name]), rules::ATTEMPTS[tier]);
    }
    for role in rules::Role::ALL {
        let p = &r["production"][role.name()];
        let x = role.rules();
        assert_eq!(n(&p["feePerUnitMgc"]), x.fee_per_unit, "{role:?}");
        assert_eq!(n(&p["durationTurns"]), u128::from(x.duration));
        assert_eq!(n(&p["capacityPerTurn"]), x.capacity);
        assert_eq!(n(&p["maxInFlight"]), x.in_flight);
        assert_eq!(n(&p["facilityCostMgc"]), x.facility_cost);
        assert_eq!(n(&p["upkeepMgc"]), x.upkeep);
        assert_eq!(n(&p["maxFacilities"]), x.max_facilities);
        assert_eq!(n(&p["inputsPerUnit"]["RAW"]), x.raw_in);
        assert_eq!(n(&p["inputsPerUnit"]["PART"]), x.part_in);
    }
    for (i, g) in ["RAW", "PART", "GOODS"].iter().enumerate() {
        assert_eq!(n(&r["holdingMgc"][g]), rules::HOLDING[i]);
        assert_eq!(n(&r["salvageMgc"][g]), rules::SALVAGE[i]);
    }
    for (i, p) in ["RAW", "PART"].iter().enumerate() {
        let a = &r["amm"]["pools"][p];
        let x = &POOL_RULES[i];
        assert_eq!(n(&a["swapQtyCap"]), x.swap_qty_cap);
        assert_eq!(n(&a["maxBuyInputMgc"]), x.max_buy_input);
        assert_eq!(n(&a["minReserveQty"]), x.min_qty);
        assert_eq!(n(&a["maxReserveQty"]), x.max_qty);
        assert_eq!(n(&a["minReserveMgc"]), x.min_cash);
        assert_eq!(n(&a["maxReserveMgc"]), x.max_cash);
    }
    assert_eq!(n(&r["amm"]["feeMultiplier"]), rules::FEE_MULTIPLIER);
    assert_eq!(n(&r["amm"]["feeDenominator"]), rules::FEE_DENOMINATOR);
    let retail = &r["npc"]["retail"];
    assert_eq!(n(&retail["storeConstructionMgc"]), rules::STORE_COST);
    assert_eq!(n(&retail["storeUpkeepMgc"]), rules::STORE_UPKEEP);
    assert_eq!(n(&retail["onlineSetupMgc"]), rules::ONLINE_SETUP);
    assert_eq!(n(&retail["onlineFulfilmentMgc"]), rules::ONLINE_FULFILMENT);
    assert_eq!(n(&retail["physicalTravelLimit"]), rules::TRAVEL_LIMIT);
    assert_eq!(n(&retail["storeLimitPerSeat"]), rules::STORES_MAX as u128);
    for channel in ["STORE", "ONLINE"] {
        let l = &retail["listing"][channel];
        assert_eq!(n(&l["minAskMgc"]), rules::ASK_MIN);
        assert_eq!(n(&l["maxAskMgc"]), rules::ASK_MAX);
        assert_eq!(n(&l["askTickMgc"]), rules::ASK_TICK);
        assert_eq!(n(&l["maxStockTargetQty"]), rules::TARGET_MAX);
    }
    assert_eq!(n(&r["turnCaps"]["economicIntents"]), rules::MAX_INTENTS as u128);
    assert_eq!(n(&r["turnCaps"]["agentMessages"]), rules::MAX_MESSAGES as u128);
    assert_eq!(n(&r["runtime"]["byteLimits"]["maxMessageBytes"]), rules::MAX_MESSAGE_BYTES as u128);
    assert_eq!(n(&r["runtime"]["byteLimits"]["maxTurnBytes"]), rules::MAX_TURN_BYTES as u128);
    assert_eq!(n(&r["runtime"]["byteLimits"]["maxMatchBytes"]), rules::MAX_MATCH_BYTES as u128);
    assert_eq!(r["forecastEnabled"], json!(false));
}

// ---- INIT ----------------------------------------------------------------------------------

#[test]
fn init_parses_the_golden_frame_and_pins_p20() {
    let init = obs::parse_init(&golden_init()).unwrap();
    assert_eq!((init.seat, init.tier, init.attempts, init.max_intents), (5, 2, 180, 3));
}

#[test]
fn init_fails_closed_on_anything_but_the_p20_candidate() {
    let mutate = |f: &dyn Fn(&mut Value)| {
        let mut frame = golden_init();
        f(&mut frame);
        obs::parse_init(&frame)
    };
    assert!(mutate(&|_| {}).is_ok(), "control: the unmodified frame parses");
    assert!(mutate(&|f| f["schemaVersion"] = json!("0.8")).is_err(), "0.8 INIT");
    assert!(mutate(&|f| f["forecastEnabled"] = json!(true)).is_err(), "forecast enabled");
    assert!(mutate(&|f| f["retailRules"]["storeConstructionMgc"] = json!("210001")).is_err(), "store cost");
    assert!(mutate(&|f| f["limits"]["attempts"] = json!("181")).is_err(), "attempts not a P20 budget");
    assert!(mutate(&|f| f["tierId"] = json!("0")).is_err(), "tier/attempt mismatch");
    assert!(mutate(&|f| f["limits"]["byteLimits"]["maxMessageBytes"] = json!("4096")).is_err(), "byte limit");
    assert!(mutate(&|f| f["limits"]["turnCaps"]["economicIntents"] = json!("2")).is_err(), "turn cap");
    assert!(mutate(&|f| f["seatId"] = json!("6")).is_err(), "seat");
    assert!(mutate(&|f| { f.as_object_mut().unwrap().remove("retailRules"); }).is_err(), "missing rules");
    assert!(mutate(&|f| f["type"] = json!("OBSERVATION")).is_err(), "wrong frame type");
}

// ---- OBSERVATION -----------------------------------------------------------------------------

#[test]
fn observation_parses_every_seat_visible_field_of_the_golden_turn_4_frame() {
    let frame = golden_observation_frame();
    let o = obs::parse_observation(frame["turn"].as_str().unwrap(), &frame["observation"]).unwrap();
    assert_eq!(o.turn, 4);
    assert_eq!(o.cash, 8_238_700);
    assert_eq!(o.inv, [1, 0, 0]);
    assert_eq!(o.warehouse, 0);
    assert_eq!(o.active, [0, 1, 0]);
    assert_eq!(o.pending, [0, 0, 0]);
    assert_eq!(o.capacity, [0, 24, 0]);
    assert_eq!(o.attempts, 172);
    assert_eq!(o.pools[0], Reserves { qty: 3_951, cash: 40_500_000 });
    assert_eq!(o.pools[1], PART0);
    assert_eq!(o.jobs.len(), 3);
    assert!(o.jobs.iter().all(|j| j.role == rules::Role::Manufacturer && j.quantity == 8 && j.completion == 5));
    assert_eq!(o.outlets.len(), 3);
    assert_eq!(o.outlets[0].key, OutletKey::Store(10));
    assert_eq!(o.outlets[2].key, OutletKey::Online);
    assert!(o.outlets.iter().all(|x| x.status == OutletStatus::Active && x.ask == 200_000 && x.target == 30));
    assert_eq!(o.outlets[0].location, Some((6, 10)));
    assert_eq!(o.outlets[2].location, None);
    assert_eq!(o.sites.len(), 12);
    assert_eq!((o.sites[8].id, o.sites[8].x, o.sites[8].y, o.sites[8].catchment), (8, 7, 9, 16));
    assert_eq!(o.residents, vec![21, 25, 32, 18]);
    assert_eq!(o.rivals.len(), 15);
    let sales = o.previous_sales.unwrap();
    assert_eq!(sales[0], obs::ChannelSales::default());
}

#[test]
fn observation_rejects_non_canonical_unknown_and_out_of_range_input() {
    let frame = golden_observation_frame();
    let parse = |f: &dyn Fn(&mut Value)| {
        let mut o = frame["observation"].clone();
        f(&mut o);
        obs::parse_observation("4", &o)
    };
    assert!(parse(&|_| {}).is_ok(), "control: the unmodified payload parses");
    assert!(parse(&|o| o["cashMgc"] = json!("08238700")).is_err(), "leading zero");
    assert!(parse(&|o| o["cashMgc"] = json!(8238700)).is_err(), "native number");
    assert!(parse(&|o| o["previousNpcResult"] = Value::Null).is_err(), "closed shape (0.8 field)");
    assert!(parse(&|o| o["schemaVersion"] = json!("0.8")).is_err(), "wrong version");
    assert!(parse(&|o| { o.as_object_mut().unwrap().remove("ownOutlets"); }).is_err(), "missing field");
    assert!(parse(&|o| o["seatStatuses"] = json!(["ACTIVE"])).is_err(), "seat statuses");
    assert!(obs::parse_observation("0", &frame["observation"]).is_err(), "turn 0");
    assert!(obs::parse_observation("61", &frame["observation"]).is_err(), "turn 61");
    assert!(obs::parse_observation("04", &frame["observation"]).is_err(), "non canonical turn");
}
