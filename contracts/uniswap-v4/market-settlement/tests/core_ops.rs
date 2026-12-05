mod common;
use common::*;
use market_settlement::core::*;
use serde_json::Value;

fn vectors() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../identity-rs/vectors.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn word(v: &Value) -> Word {
    hex::decode(v.as_str().unwrap().trim_start_matches("0x")).unwrap().try_into().unwrap()
}

fn address(v: &Value) -> Address {
    hex::decode(v.as_str().unwrap().trim_start_matches("0x")).unwrap().try_into().unwrap()
}

fn num(v: &Value) -> u64 {
    match v {
        Value::String(s) => s.parse().unwrap(),
        other => other.as_u64().unwrap(),
    }
}

#[test]
fn typehash_strings_equal_the_shared_identity_vectors() {
    let root = vectors();
    for (name, entry) in root["typehashes"].as_object().unwrap() {
        assert_eq!(TYPEHASH_STRINGS.iter().find(|(n, _)| n == name).expect(name).1, entry["string"].as_str().unwrap());
    }
    assert_eq!(TYPEHASH_STRINGS.len(), root["typehashes"].as_object().unwrap().len());
}

#[test]
fn logical_swap_and_shock_keys_match_every_shared_vector() {
    let root = vectors();
    for (i, r) in root["logicalSwapKey"].as_array().unwrap().iter().enumerate() {
        let (mut binding, seats) = market_settlement::fixtures::test_binding(8);
        binding.chain_id = num(&r["chainId"]);
        binding.hook = address(&r["hook"]);
        binding.match_domain = word(&r["matchDomain"]);
        binding.scenario_id = word(&r["scenarioId"]);
        let id = DeploymentIdentity::new(binding, seats).unwrap();
        let key = logical_swap_id(&id, num(&r["turn"]) as u32, num(&r["seat"]) as u8, num(&r["intentIndex"]) as u32);
        assert_eq!(key.0, word(&r["expected"]), "swap row {i}");
    }
    for (i, r) in root["logicalShockKey"].as_array().unwrap().iter().enumerate() {
        let (mut binding, seats) = market_settlement::fixtures::test_binding(1);
        binding.chain_id = num(&r["chainId"]);
        binding.hook = address(&r["hook"]);
        binding.match_domain = word(&r["matchDomain"]);
        binding.scenario_id = word(&r["scenarioId"]);
        let id = DeploymentIdentity::new(binding, seats).unwrap();
        let key = logical_shock_id(&id, num(&r["turn"]) as u32, &word(&r["poolId"]));
        assert_eq!(key.0, word(&r["expected"]), "shock row {i}");
    }
}

#[test]
fn swap_and_shock_payload_commitments_match_the_shared_vectors() {
    let root = vectors();
    let mut checked = 0;
    for (i, r) in root["swapPayload"].as_array().unwrap().iter().enumerate() {
        let (payer, recipient) = (address(&r["payer"]), address(&r["recipient"]));
        if payer != recipient {
            continue; // the market only ever binds payer == recipient == the Seat account
        }
        let amount: i128 = r["amountSpecified"].as_str().unwrap().parse().unwrap();
        let commitment = swap_payload_commitment(
            &OperationId(word(&r["logicalKey"])), &word(&r["poolId"]), r["zeroForOne"].as_bool().unwrap(),
            amount, num(&r["minOut"]), &payer, &recipient);
        assert_eq!(commitment, word(&r["expected"]), "swap payload row {i}");
        checked += 1;
    }
    assert!(checked >= 4);
    for (i, r) in root["shockPayload"].as_array().unwrap().iter().enumerate() {
        let c = shock_payload_commitment(&OperationId(word(&r["logicalShockKey"])), r["inject"].as_bool().unwrap(),
            num(&r["magnitudePercent"]));
        assert_eq!(c, word(&r["expected"]), "shock payload row {i}");
    }
}

#[test]
fn buy_and_sell_are_exact_input_with_the_pool_direction_from_the_binding() {
    let id = identity(2);
    let plan = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("RAW", "buy", 100_400, 9)),
        swapped(2, 0, 0, "RAW", "buy", 100_400, 9, (4000, 40_000_000), (3991, 40_100_400)),
        collected(3, 1, 0, swap_intent("PART", "sell", 7, 0)),
        swapped(4, 1, 0, "PART", "sell", 7, 280_000, (1500, 43_200_000), (1507, 42_920_000)),
    ]);
    let ops = derive_operations(&plan, None, &id).unwrap();
    assert_eq!(ops.len(), 2);
    let OpBody::Swap(buy) = &ops[0].body else { panic!("swap") };
    assert_eq!(buy.amount_specified, -100_400, "negative amountSpecified means exact input");
    assert!(buy.zero_for_one, "GC is currency0 in the RAW binding, a buy spends GC");
    assert_eq!(buy.min_out, 9);
    assert_eq!((buy.payer, buy.recipient), ([0x50; 20], [0x50; 20]));
    let OpBody::Swap(sell) = &ops[1].body else { panic!("swap") };
    assert_eq!(sell.amount_specified, -7);
    assert!(sell.zero_for_one, "GC is currency1 in the PART binding, a sell spends the item (currency0)");
    assert_eq!(sell.payer, [0x51; 20]);
    assert_eq!(ops[0].id, logical_swap_id(&id, 2, 0, 0));
    assert_eq!(ops[1].id, logical_swap_id(&id, 2, 1, 0));
    assert_ne!(ops[0].payload_commitment, ops[1].payload_commitment);
}

#[test]
fn rejected_intents_and_fee_events_produce_no_operation() {
    let id = identity(1);
    let plan = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("RAW", "buy", 5, 0)),
        collected(2, 0, 1, swap_intent("RAW", "sell", 5, u128::MAX / 4)),
        fee_transfer(3, 0),
        rejected(4, 0, 0, "INSUFFICIENT_BALANCE"),
        fee_transfer(5, 0),
        rejected(6, 0, 1, "SLIPPAGE"),
    ]);
    assert!(derive_operations(&plan, None, &id).unwrap().is_empty());
}

#[test]
fn operations_follow_plan_event_order_not_intent_order() {
    let id = identity(3);
    let plan = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("RAW", "buy", 10, 0)),
        collected(2, 2, 0, swap_intent("RAW", "buy", 20, 0)),
        // cyclic priority resolved Seat 2 before Seat 0
        swapped(3, 2, 0, "RAW", "buy", 20, 1, (100, 1000), (99, 1020)),
        swapped(4, 0, 0, "RAW", "buy", 10, 1, (99, 1020), (98, 1030)),
    ]);
    let ops = derive_operations(&plan, None, &id).unwrap();
    let seats: Vec<u8> = ops.iter().map(|o| match &o.body { OpBody::Swap(s) => s.seat, _ => 99 }).collect();
    assert_eq!(seats, vec![2, 0]);
    assert_eq!(ops.iter().map(|o| o.plan_index).collect::<Vec<_>>(), vec![0, 1]);
}

#[test]
fn swap_without_its_collected_intent_or_with_a_different_intent_is_an_inconsistent_plan() {
    let id = identity(1);
    let missing = plan_of(2, vec![swapped(1, 0, 0, "RAW", "buy", 10, 1, (100, 1000), (99, 1010))]);
    assert!(matches!(derive_operations(&missing, None, &id), Err(DeriveError::MissingIntent { .. })));
    let different = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("RAW", "buy", 11, 0)),
        swapped(2, 0, 0, "RAW", "buy", 10, 1, (100, 1000), (99, 1010)),
    ]);
    assert!(matches!(derive_operations(&different, None, &id), Err(DeriveError::IntentMismatch { .. })));
}

#[test]
fn a_duplicate_logical_operation_is_refused() {
    let id = identity(1);
    let plan = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("RAW", "buy", 10, 0)),
        swapped(2, 0, 0, "RAW", "buy", 10, 1, (100, 1000), (99, 1010)),
        swapped(3, 0, 0, "RAW", "buy", 10, 1, (99, 1010), (98, 1020)),
    ]);
    assert!(matches!(derive_operations(&plan, None, &id), Err(DeriveError::DuplicateOperation { .. })));
}

#[test]
fn shock_operation_requires_the_independent_schedule_and_matches_it() {
    let id = identity(1);
    let events = vec![shock_event(1, "DRAIN", 400, 400, 4000, 3600)];
    let plan = plan_of(2, events.clone());
    let sched = ScheduledShock { inject: false, magnitude_percent: 10 };
    let ops = derive_operations(&plan, Some(&sched), &id).unwrap();
    assert_eq!(ops.len(), 1);
    assert!(matches!(&ops[0].body, OpBody::Shock(s) if !s.inject && s.magnitude_percent == 10 && s.realized == 400));
    assert_eq!(ops[0].id, logical_shock_id(&id, 2, &id.pool(Pool::Raw).pool_id));
    // unscheduled shock in the plan
    assert!(matches!(derive_operations(&plan, None, &id), Err(DeriveError::UnscheduledShock)));
    // wrong direction or magnitude
    let wrong = ScheduledShock { inject: true, magnitude_percent: 10 };
    assert!(matches!(derive_operations(&plan, Some(&wrong), &id), Err(DeriveError::ShockMismatch { .. })));
    let wrong = ScheduledShock { inject: false, magnitude_percent: 5 };
    assert!(matches!(derive_operations(&plan, Some(&wrong), &id), Err(DeriveError::ShockMismatch { .. })));
    // scheduled but absent from the plan
    let empty = plan_of(2, vec![]);
    assert!(matches!(derive_operations(&empty, Some(&sched), &id), Err(DeriveError::MissingShock)));
}

#[test]
fn zero_realized_shock_still_yields_an_operation() {
    let id = identity(1);
    let plan = plan_of(2, vec![shock_event(1, "DRAIN", 100, 0, 2000, 2000)]);
    let sched = ScheduledShock { inject: false, magnitude_percent: 5 };
    let ops = derive_operations(&plan, Some(&sched), &id).unwrap();
    assert!(matches!(&ops[0].body, OpBody::Shock(s) if s.realized == 0 && s.requested == 100));
}

#[test]
fn no_non_chain_provenance_can_become_a_confirmed_receipt() {
    // Chain provenance itself can only be minted inside `market_settlement::chain` (see the
    // compile_fail doctests there and `chain::tests` for the positive case).
    let id = identity(1);
    let plan = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("RAW", "buy", 10, 0)),
        swapped(2, 0, 0, "RAW", "buy", 10, 1, (100, 1000), (99, 1010)),
    ]);
    let op = &derive_operations(&plan, None, &id).unwrap()[0];
    let receipt = |provenance| Receipt::new(
        provenance, op.id, op.payload_commitment, 1,
        ReceiptBody::Swap { seat: 0, token_in: id.gc, token_out: id.raw, amount_in: 10, amount_out: 1,
            previous: Reserves { qty: 100, mgc: 1000 }, new: Reserves { qty: 99, mgc: 1010 } },
        ReceiptMetadata { ordinal: 1, tx_index: 0, gas_used: 0 },
        None,
    );
    for provenance in [Provenance::Native, Provenance::Simulation, Provenance::TestDouble { label: "x" }] {
        let verified = verify_receipt(op, receipt(provenance)).unwrap();
        assert!(!verified.is_chain_execution());
        assert!(matches!(ConfirmedReceipt::try_from_verified(verified), Err(ReceiptError::NotChainProvenance)));
    }
}

#[test]
fn receipt_equality_covers_every_planned_number() {
    let id = identity(1);
    let plan = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("RAW", "buy", 10, 0)),
        swapped(2, 0, 0, "RAW", "buy", 10, 1, (100, 1000), (99, 1010)),
    ]);
    let op = &derive_operations(&plan, None, &id).unwrap()[0];
    let good = || Receipt::new(
        Provenance::Native, op.id, op.payload_commitment, 1,
        ReceiptBody::Swap { seat: 0, token_in: id.gc, token_out: id.raw, amount_in: 10, amount_out: 1,
            previous: Reserves { qty: 100, mgc: 1000 }, new: Reserves { qty: 99, mgc: 1010 } },
        ReceiptMetadata { ordinal: 1, tx_index: 0, gas_used: 0 },
        None,
    );
    assert!(verify_receipt(op, good()).is_ok());
    let mut r = good();
    r.body = ReceiptBody::Swap { seat: 0, token_in: id.gc, token_out: id.raw, amount_in: 10, amount_out: 2, previous: Reserves { qty: 100, mgc: 1000 }, new: Reserves { qty: 99, mgc: 1010 } };
    assert!(matches!(verify_receipt(op, r), Err(ReceiptError::Divergence(_))));
    let mut r = good();
    r.body = ReceiptBody::Swap { seat: 0, token_in: id.gc, token_out: id.raw, amount_in: 10, amount_out: 1, previous: Reserves { qty: 100, mgc: 1001 }, new: Reserves { qty: 99, mgc: 1010 } };
    assert!(matches!(verify_receipt(op, r), Err(ReceiptError::Divergence(_))));
    let mut r = good();
    r.body = ReceiptBody::Swap { seat: 0, token_in: id.gc, token_out: id.raw, amount_in: 10, amount_out: 1, previous: Reserves { qty: 100, mgc: 1000 }, new: Reserves { qty: 98, mgc: 1010 } };
    assert!(matches!(verify_receipt(op, r), Err(ReceiptError::Divergence(_))));
    let mut r = good();
    r.payload_commitment = w(9);
    assert!(matches!(verify_receipt(op, r), Err(ReceiptError::OtherPayload)));
    let mut r = good();
    r.op_id = OperationId(w(9));
    assert!(matches!(verify_receipt(op, r), Err(ReceiptError::Divergence(_))));
}

#[test]
fn mutation_m15_a_valid_shock_event_after_a_swap_is_refused() {
    let plan = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("PART", "buy", 100_400, 1)),
        swapped(2, 0, 0, "PART", "buy", 100_400, 3, (1500, 43_200_000), (1497, 43_300_400)),
        shock_event(3, "DRAIN", 400, 400, 4000, 3600),
    ]);
    let scheduled = ScheduledShock { inject: false, magnitude_percent: 10 };
    assert!(matches!(derive_operations(&plan, Some(&scheduled), &identity(1)), Err(DeriveError::OutOfOrderShock)));
}
