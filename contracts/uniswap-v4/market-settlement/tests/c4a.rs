mod common;

use common::*;
use market_settlement::chain::abi::{revert_selector, DecodeError, WrappedError};
use market_settlement::core::*;
use market_settlement::fixtures::swap;
use market_settlement::journal::{QuarantineReason, State};
use market_settlement::orchestrator::*;
use market_settlement::port::{ExecutionCall, SettlementPort};
use market_settlement::shocks::{ShockGateError, ShockSchedule};
use market_settlement::testchain::ShockTamper;

#[test]
fn r3_duplicate_shock_slots_are_rejected_before_admission_or_planning() {
    let drain = ScheduledShock { inject: false, magnitude_percent: 10 };
    let inject = ScheduledShock { inject: true, magnitude_percent: 5 };
    assert_eq!(ShockSchedule::from_entries(60, [(2, drain), (2, inject)]),
        Err(ShockGateError::Duplicated { turn: 2 }));
}

#[test]
fn a_pre_first_turn_leaf_remains_in_the_proof_and_is_ignored_by_completeness() {
    let w = world(10_000_000);
    let chain = chain_for(&w);
    let tmp = TempDir::new("first-turn-leaves");
    let sched = schedule(&[(1, false, 5), (2, false, 10)]);
    let cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone());
    let request = w.request(&[vec![]], Some(("drain", 10)));
    let plan = TurnPlan::new(2, native(&request)).unwrap();
    let op = derive_operations(&plan, sched.scheduled(2), &cfg.identity).unwrap().remove(0);
    let leaves = sched.leaves(&cfg.identity);
    let proof = sched.proof(&cfg.identity, 2).unwrap();
    assert_eq!(proof, vec![leaves[0]]);
    assert!(agent_capital_identity::merkle_verify(&proof, &cfg.identity.shock_schedule_root, &leaves[1]));
    let call = ExecutionCall::for_operation(&cfg.identity, &sched, &op, 101).unwrap();
    assert_eq!(call.deadline_block, 101);
    let calldata_word = |index: usize| &call.calldata[4 + index * 32..4 + (index + 1) * 32];
    let abi_u64 = agent_capital_identity::word_u64;
    assert_eq!(calldata_word(0), abi_u64(32));
    assert_eq!(calldata_word(3), op.id.0);
    assert_eq!(calldata_word(15), abi_u64(1));
    assert_eq!(calldata_word(16), abi_u64(101));
    assert_eq!(calldata_word(17), abi_u64(17 * 32));
    assert_eq!(calldata_word(18), abi_u64(1));
    assert_eq!(calldata_word(19), leaves[0]);
    assert_eq!(op.ordinal, 1);
    assert_eq!(op.turn(), cfg.identity.first_turn);
    let mut orch = Orchestrator::create(cfg, chain.clone()).unwrap();
    orch.run_turn(&request).unwrap();
    assert_eq!(chain.last_ordinal().unwrap(), 1);
    assert_eq!(orch.finish().unwrap().shock_logs, 1);
}

#[test]
fn deadline_is_inclusive_for_swaps_and_shocks_and_expiry_retries_the_same_ordinal() {
    for (tag, shock) in [("swap", None), ("shock", Some(("drain", 10)))] {
        for elapsed in [15, 16] {
            let w = world(10_000_000);
            let chain = chain_for(&w);
            let tmp = TempDir::new(tag);
            let sched = if shock.is_some() { schedule(&[(2, false, 10)]) } else { schedule(&[]) };
            let cfg = || config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone());
            let intents = if shock.is_some() { vec![] } else { vec![swap("RAW", "buy", 100_400, 1)] };
            let request = w.request(&[intents], shock);
            let mut orch = Orchestrator::create(cfg(), chain.clone()).unwrap();
            let miner = chain.clone();
            orch.set_checkpoint(Box::new(move |e| {
                if e.point == MarketCheckpoint::BeforeBroadcast { miner.advance_blocks(elapsed); }
                false
            }));
            let result = orch.run_turn(&request);
            if elapsed == 15 {
                assert_eq!(chain.head_block().unwrap(), 16);
                assert_eq!(chain.last_ordinal().unwrap(), 1);
                result.unwrap();
                continue;
            }
            assert_eq!(result.unwrap_err().class(), "B");
            assert_eq!(chain.last_ordinal().unwrap(), 0);
            drop(orch);
            let mut orch = Orchestrator::resume(cfg(), chain.clone()).unwrap();
            let applied = orch.resume_turn(2).unwrap();
            assert_eq!(applied.turn, 2);
            assert_eq!(chain.last_ordinal().unwrap(), 1);
            let records = orch.journal().unwrap().records();
            let reserved: Vec<_> = records.iter().filter(|r| r.to == Some(State::Reserved)).collect();
            let submitted: Vec<_> = records.iter().filter(|r| r.to == Some(State::Submitted)).collect();
            assert_eq!(reserved.len(), 1);
            assert_eq!(reserved[0].body["ordinal"], "1");
            assert_eq!(submitted.len(), 2);
            assert_eq!(submitted[0].body["deadlineBlock"], "16");
            assert_eq!(submitted[1].body["deadlineBlock"], "33");
            assert_ne!(submitted[0].body["txHash"], submitted[1].body["txHash"]);
        }
    }
}

#[test]
fn missing_or_early_shocks_stop_before_signing() {
    for early in [false, true] {
        let w = world(10_000_000).with_pool(Pool::Raw, Reserves { qty: 2_000, mgc: 40_000_000 });
        let chain = chain_for(&w);
        let tmp = TempDir::new("invalid-shock-turn");
        let sched = if early { schedule(&[(3, false, 10)]) } else { schedule(&[(2, false, 10)]) };
        let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone());
        cfg.identity = market_settlement::fixtures::test_identity(&sched, 2, w.pools());
        if early {
            let mut future = w.clone();
            future.commit(&native(&w.request(&[vec![]], None)));
            let shock = TurnPlan::new(3, native(&future.request(&[vec![]], Some(("drain", 10))))).unwrap();
            let op = derive_operations(&shock, sched.scheduled(3), &cfg.identity).unwrap().remove(0);
            chain.inject_executed(&op, None);
            assert!(chain.consumed(&op.id));
        }
        let mut orch = Orchestrator::create(cfg, chain.clone()).unwrap();
        let result = orch.run_turn(&w.request(&[vec![swap("PART", "sell", 7, 0)]], None));
        assert!(matches!(result, Err(SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. })),
            "{early}: {result:?}");
        assert_eq!(chain.calls().sign, 0);
    }
}

#[test]
fn late_duplicate_and_out_of_order_history_stop_the_next_signature() {
    for tamper in [ShockTamper::Delay, ShockTamper::Duplicate, ShockTamper::ReversePositions, ShockTamper::Hide] {
        let mut w = world(10_000_000);
        let tmp = TempDir::new("invalid-shock-history");
        let chain = chain_for(&w);
        let cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[(2, false, 10), (3, true, 10)]));
        let mut orch = Orchestrator::create(cfg, chain.clone()).unwrap();
        for direction in ["drain", "inject"] {
            let request = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some((direction, 10)));
            w.commit(&orch.run_turn(&request).unwrap().output);
        }
        assert_eq!(chain.last_ordinal().unwrap(), 4);
        let before = chain.calls().sign;
        chain.tamper_shock_logs(tamper);
        let result = orch.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None));
        assert!(matches!(result, Err(SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. })),
            "{tamper:?}: {result:?}");
        assert_eq!(chain.calls().sign, before);
    }
}

#[test]
fn resume_fences_unjournaled_ordinal_even_if_book_reserves_are_unchanged() {
    let mut w = world(10_000_000).with_pool(Pool::Raw, Reserves { qty: 2_000, mgc: 40_000_000 });
    let chain = chain_for(&w);
    let tmp = TempDir::new("ordinal-ahead");
    let sched = schedule(&[(3, false, 10)]);
    let initial = w.pools();
    let cfg = || {
        let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, sched.clone());
        cfg.identity = market_settlement::fixtures::test_identity(&sched, 2, initial);
        cfg
    };
    let mut orch = Orchestrator::create(cfg(), chain.clone()).unwrap();
    w.commit(&orch.run_turn(&w.request(&[vec![]], None)).unwrap().output);
    drop(orch);
    let plan = TurnPlan::new(3, native(&w.request(&[vec![]], Some(("drain", 10))))).unwrap();
    let op = derive_operations(&plan, sched.scheduled(3), &cfg().identity).unwrap().remove(0);
    chain.inject_executed(&op, None);
    assert_eq!(chain.reserves_of(Pool::Raw), initial[0]);
    assert_eq!(chain.last_ordinal().unwrap(), 1);
    assert!(matches!(Orchestrator::resume(cfg(), chain.clone()),
        Err(SettleError::Quarantined { reason: QuarantineReason::UnjournaledSubmission, .. })));
    assert_eq!(chain.calls().sign, 0);
}

#[test]
fn wrapped_hook_errors_decode_without_accepting_malformed_offsets() {
    use agent_capital_identity::{encode, keccak256, word_address, word_u64};
    let target = [0x43; 20];
    let mut wrapped = keccak256(WrappedError::SIGNATURE.as_bytes())[..4].to_vec();
    let expired = keccak256(b"Expired()");
    let mut payload = [0; 32];
    payload[..4].copy_from_slice(&expired[..4]);
    wrapped.extend(encode(&[word_address(&target), [0; 32], word_u64(128), word_u64(192),
        word_u64(4), payload, word_u64(0)]));
    let decoded = WrappedError::decode(&wrapped).unwrap();
    assert_eq!(decoded.target, target);
    assert_eq!(revert_selector(&wrapped).unwrap(), &expired[..4]);
    wrapped[4 + 3 * 32 + 31] = 0;
    assert_eq!(revert_selector(&wrapped), Err(DecodeError::Layout));
}

#[test]
fn first_turn_genesis_is_checked_and_a_later_start_requires_contiguous_engine_replay() {
    use market_settlement::canon::parse_hex32;
    use market_settlement::engine_start::EngineStart;
    use market_settlement::fixtures::{p20_genesis_request, test_binding};
    use serde_json::json;

    let first = p20_genesis_request().unwrap();
    let (mut binding, seats) = test_binding(6);
    let state = &first["prevState"];
    let state_word = |field: &str| parse_hex32(&format!("0x{}", state[field].as_str().unwrap())).unwrap();
    binding.scenario_id = agent_capital_identity::scenario_id(&typehashes(), &state_word("scenarioSeed"));
    binding.ruleset_sha256 = state_word("rulesetSha256");
    let schedule = schedule(&[]);
    binding.first_turn = 1;
    let id = DeploymentIdentity::new(binding.clone(), seats.clone()).unwrap();
    EngineStart::verify(&id, &schedule, 1..=60, &[], &first).unwrap();
    assert!(EngineStart::verify(&id, &schedule, 2..=60, &[], &first).is_err());

    let result = native(&first);
    let mut second = first.clone();
    second["prevState"] = result["state"].clone();
    second["lastEventSequence"] = result["events"].as_array().unwrap().last().unwrap()["sequence"].clone();
    second["scenarioContext"]["turn"] = json!("2");
    for frame in second["agentInputs"].as_array_mut().unwrap() {
        frame["message"]["turn"] = json!("2");
    }
    binding.first_turn = 2;
    let id = DeploymentIdentity::new(binding, seats).unwrap();
    assert!(EngineStart::verify(&id, &schedule, 1..=60, &[], &second).is_err());
    EngineStart::verify(&id, &schedule, 1..=60, std::slice::from_ref(&first), &second).unwrap();
    second["prevState"]["pools"]["RAW"]["reserveQty"] = json!("3999");
    assert!(EngineStart::verify(&id, &schedule, 1..=60, &[first], &second).is_err());
}

#[test]
fn r4_first_turn_outside_scenario_or_authorized_range_is_rejected() {
    use market_settlement::canon::parse_hex32;
    use market_settlement::engine_start::EngineStart;
    use market_settlement::fixtures::{p20_genesis_request, test_binding};
    let first = p20_genesis_request().unwrap();
    let (mut binding, seats) = test_binding(6);
    let state = &first["prevState"];
    let state_word = |field: &str| parse_hex32(&format!("0x{}", state[field].as_str().unwrap())).unwrap();
    binding.scenario_id = agent_capital_identity::scenario_id(&typehashes(), &state_word("scenarioSeed"));
    binding.ruleset_sha256 = state_word("rulesetSha256");
    binding.first_turn = 0;
    assert!(DeploymentIdentity::new(binding.clone(), seats.clone()).is_err());
    binding.first_turn = 61;
    let id = DeploymentIdentity::new(binding.clone(), seats.clone()).unwrap();
    assert!(EngineStart::verify(&id, &schedule(&[]), 1..=60, &[], &first).is_err());
    binding.first_turn = 1;
    let id = DeploymentIdentity::new(binding, seats).unwrap();
    assert!(EngineStart::verify(&id, &schedule(&[]), 2..=60, &[], &first).is_err());
    assert!(EngineStart::verify(&id, &schedule(&[]), 1..=61, &[], &first).is_err());
    assert!(EngineStart::verify(&id, &schedule(&[]), 1..=60, &[], &first).is_ok());
}

#[test]
fn integer_widths_reject_overflow_before_binding_or_operation_construction() {
    use market_settlement::manifest::decimal;
    use serde_json::json;
    const OVER_U128: &str = "340282366920938463463374607431768211456";
    for field in ["amount", "rawGenesisQty", "partGenesisMgc"] {
        assert!(decimal::<u128>(&json!(OVER_U128), field).is_err());
        assert_eq!(decimal::<u128>(&json!(u128::MAX.to_string()), field), Ok(u128::MAX));
    }
    for field in ["chainId", "ordinal", "deadlineBlock"] {
        assert!(decimal::<u64>(&json!("18446744073709551616"), field).is_err());
        assert_eq!(decimal::<u64>(&json!(u64::MAX.to_string()), field), Ok(u64::MAX));
    }
    for field in ["turn", "firstTurn"] {
        assert!(decimal::<u32>(&json!("4294967296"), field).is_err());
        assert_eq!(decimal::<u32>(&json!(u32::MAX.to_string()), field), Ok(u32::MAX));
    }
    assert!(Reserves::from_json(&json!({"reserveQty": OVER_U128, "reserveMgc": "1"})).is_err());
    let id = identity(1);
    let valid = plan_of(2, vec![
        collected(1, 0, 0, swap_intent("RAW", "buy", u128::MAX, u128::MAX)),
        swapped(2, 0, 0, "RAW", "buy", u128::MAX, 1, (100, u128::MAX), (99, 1010)),
    ]);
    let op = derive_operations_from(&valid, None, &id, u64::MAX - 1, 1000).unwrap().remove(0);
    assert_eq!(op.ordinal, u64::MAX);
    let OpBody::Swap(ref swap) = op.body else { panic!("expected swap"); };
    let mut encoded_max = [0xff; 32];
    encoded_max[16..].copy_from_slice(&1_u128.to_be_bytes());
    assert_eq!(swap.amount_specified.abi_word(), encoded_max);
    assert!(ExecutionCall::for_operation(&id, &schedule(&[]), &op, u64::MAX).is_ok());
    assert!(derive_operations_from(&valid, None, &id, u64::MAX, 1000).is_err());
    let mut event = swapped(2, 0, 0, "RAW", "buy", 10, 1, (100, 1000), (99, 1010));
    event["payload"]["amountOut"] = json!(OVER_U128);
    let invalid = plan_of(2, vec![collected(1, 0, 0, swap_intent("RAW", "buy", 10, 0)), event]);
    assert!(derive_operations(&invalid, None, &id).is_err());
}

// The port perturbs exactly one observation while the TestChain still runs the unaltered operation.
struct StageReadback {
    chain: market_settlement::testchain::TestChain,
    fault: ReadbackFault,
}

#[derive(Clone, Copy)]
enum ReadbackFault { CurrentShockPosition, PreSignOrdinal, FinalReserves }

impl SettlementPort for StageReadback {
    fn is_test_double(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, market_settlement::port::PortError> { self.chain.chain_view_id() }
    fn head_block(&self) -> Result<u64, market_settlement::port::PortError> { self.chain.head_block() }
    fn last_ordinal(&self) -> Result<u64, market_settlement::port::PortError> {
        self.chain.last_ordinal().map(|ordinal| ordinal + u64::from(matches!(self.fault, ReadbackFault::PreSignOrdinal)))
    }
    fn reserves(&self, pool: Pool) -> Result<Reserves, market_settlement::port::PortError> {
        let mut reserves = self.chain.reserves(pool)?;
        if matches!(self.fault, ReadbackFault::FinalReserves) && pool == Pool::Part && self.chain.last_ordinal()? > 0 {
            reserves.mgc += 1;
        }
        Ok(reserves)
    }
    fn sign(&self, op: &MarketOperation, call: &ExecutionCall)
        -> Result<market_settlement::port::SignedTx, market_settlement::port::PortError>
    { self.chain.sign(op, call) }
    fn broadcast(&self, tx: &market_settlement::port::SignedTx, op: &MarketOperation)
        -> Result<(), market_settlement::port::PortError>
    { self.chain.broadcast(tx, op) }
    fn lookup(&self, id: &OperationId) -> Result<market_settlement::port::Lookup, market_settlement::port::PortError> {
        use market_settlement::port::Lookup;
        let found = self.chain.lookup(id)?;
        Ok(match found {
            Lookup::Confirmed(mut receipt) if matches!(self.fault, ReadbackFault::CurrentShockPosition)
                && *id == logical_shock_id(&identity(6), 3, &identity(6).pool(Pool::Raw).pool_id) =>
            {
                receipt.position = self.chain.all_shock_logs()[0].position;
                Lookup::Confirmed(receipt)
            }
            found => found,
        })
    }
    fn shock_logs(&self, turns: std::ops::Range<u32>)
        -> Result<Vec<market_settlement::port::ShockLog>, market_settlement::port::PortError>
    {
        let mut logs = self.chain.shock_logs(turns)?;
        if matches!(self.fault, ReadbackFault::CurrentShockPosition) {
            for log in logs.iter_mut().filter(|log| log.turn == 3) {
                log.position = self.chain.all_shock_logs()[0].position;
            }
        }
        Ok(logs)
    }
}

#[test]
fn mutation_m04_current_shock_position_must_follow_the_preceding_turn_before_signing() {
    let mut w = world(10_000_000);
    let chain = chain_for(&w);
    let tmp = TempDir::new("m04-current-shock");
    let cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[(2, false, 10), (3, true, 10)]));
    let port = StageReadback { chain: chain.clone(), fault: ReadbackFault::CurrentShockPosition };
    let mut orch = Orchestrator::create(cfg, port).unwrap();
    w.commit(&orch.run_turn(&w.request(&[vec![]], Some(("drain", 10)))).unwrap().output);
    assert_eq!(chain.calls().sign, 1);
    let error = orch.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some(("inject", 10)))).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, ref detail, .. }
        if detail == "OutOfOrder { turn: 3 }"), "{error:?}");
    assert_eq!(chain.calls().sign, 2, "the second shock settled and the swap never signed");
}

#[test]
fn mutation_m12_final_reserve_drift_blocks_application_even_with_a_matching_receipt() {
    let w = world(10_000_000);
    let chain = chain_for(&w);
    let tmp = TempDir::new("m12-final-reserve");
    let cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let port = StageReadback { chain: chain.clone(), fault: ReadbackFault::FinalReserves };
    let mut orch = Orchestrator::create(cfg, port).unwrap();
    let error = orch.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None)).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::ReserveDivergence, ref detail, .. }
        if detail.starts_with("PART chain ") && detail.contains("before commit")), "{error:?}");
    assert_eq!(chain.last_ordinal().unwrap(), 1);
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

#[test]
fn mutation_m20_ordinal_drift_is_refused_before_preflight_or_signing() {
    let w = world(10_000_000);
    let chain = chain_for(&w);
    let tmp = TempDir::new("m20-before-sign");
    let cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let port = StageReadback { chain: chain.clone(), fault: ReadbackFault::PreSignOrdinal };
    let mut orch = Orchestrator::create(cfg, port).unwrap();
    let error = orch.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None)).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::UnjournaledSubmission, op: Some(_), .. }),
        "{error:?}");
    assert_eq!((chain.calls().preflight, chain.calls().sign, chain.calls().broadcast), (0, 0, 0));
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

#[test]
fn mutation_m13_first_turn_reserves_must_match_binding_even_when_port_matches_engine() {
    let w = world(10_000_000);
    let chain = chain_for(&w);
    let tmp = TempDir::new("m13-first-genesis");
    let schedule = schedule(&[]);
    let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule.clone());
    let mut published = w.pools();
    published[0].mgc += 1;
    cfg.identity = market_settlement::fixtures::test_identity(&schedule, 2, published);
    let mut orch = Orchestrator::create(cfg, chain.clone()).unwrap();
    let error = orch.run_turn(&w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None)).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::ReserveDivergence, ref detail, .. }
        if detail == "Engine start reserves differ from the V2 genesis reserves"), "{error:?}");
    assert_eq!(chain.calls().sign, 0);
}

#[test]
fn mutation_m14_verified_engine_start_rejects_an_altered_first_turn_request() {
    use market_settlement::canon::parse_hex32;
    use market_settlement::engine_start::EngineStart;
    use market_settlement::fixtures::{p20_genesis_request, test_binding};
    use market_settlement::testchain::TestChain;
    use serde_json::json;

    let first = p20_genesis_request().unwrap();
    let (mut binding, seats) = test_binding(6);
    let state_word = |field: &str| parse_hex32(&format!("0x{}", first["prevState"][field].as_str().unwrap())).unwrap();
    binding.scenario_id = agent_capital_identity::scenario_id(&typehashes(), &state_word("scenarioSeed"));
    binding.ruleset_sha256 = state_word("rulesetSha256");
    binding.match_domain = agent_capital_identity::match_domain(&typehashes(), binding.chain_id, &binding.attempt_id,
        &binding.scenario_id, &binding.ruleset_sha256);
    binding.first_turn = 1;
    let identity = DeploymentIdentity::new(binding, seats).unwrap();
    let schedule = schedule(&[]);
    let start = EngineStart::verify(&identity, &schedule, 1..=60, &[], &first).unwrap();
    let [raw, part] = identity.genesis();
    let chain = TestChain::new(identity.chain_id, identity.hook, raw, part);
    let tmp = TempDir::new("m14-first-state");
    let cfg = Config { engine_start: Some(start), identity, first_turn: 1,
        ..config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule) };
    let mut altered = first;
    let cash = |seat: usize| dec(&altered["prevState"]["seats"][seat]["cashMgc"]).unwrap();
    let (a, b) = (cash(0), cash(1));
    altered["prevState"]["seats"][0]["cashMgc"] = json!((a + 1).to_string());
    altered["prevState"]["seats"][1]["cashMgc"] = json!((b - 1).to_string());
    let mut orch = Orchestrator::create(cfg, chain.clone()).unwrap();
    assert!(matches!(orch.run_turn(&altered), Err(SettleError::ExecutionAuthorization(ref detail))
        if detail.contains("verified Engine state and event cursor")));
    assert_eq!(checkpoint_files(tmp.path(), 1), 0);
}
