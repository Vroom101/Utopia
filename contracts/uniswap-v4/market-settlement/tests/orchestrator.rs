//! Orchestrator behaviour around the unchanged Engine. TestChain is a TEST DOUBLE: nothing here is
//! Uniswap execution.
mod common;
use common::*;
use market_settlement::core::*;
use market_settlement::fixtures::*;
use market_settlement::journal::*;
use market_settlement::orchestrator::*;
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::{ShockTamper, TestChain};

fn one_buy() -> (World, serde_json::Value) {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    (w, req)
}

fn orchestrator(tmp: &TempDir, chain: &TestChain, policy: ProvenancePolicy, sched: ShockSchedule) -> Orchestrator<TestChain> {
    Orchestrator::new_for_tests(config(tmp.path(), policy, sched), chain.clone()).unwrap()
}

#[test]
fn the_turn_state_machine_follows_the_design_order() {
    use TurnPhase::*;
    let path = [TurnOpened, StartSettled, ObservationsDelivered, FramesSealed, PlanComputed, Settling, AllConfirmed, Committed];
    for pair in path.windows(2) {
        assert!(pair[0].can_advance(pair[1]), "{:?} -> {:?}", pair[0], pair[1]);
    }
    assert!(Committed.can_advance(TurnOpened), "the next Turn opens after a commit");
    assert!(TurnOpened.can_advance(FramesSealed), "single-plan mode skips the host-owned dry-step phases");
    for from in path {
        assert!(from.can_advance(Quarantined), "{from:?}");
    }
    assert!(!Settling.can_advance(Committed), "commit only after AllConfirmed");
    assert!(!PlanComputed.can_advance(AllConfirmed));
    assert!(!Quarantined.can_advance(TurnOpened) && !Quarantined.can_advance(Committed), "terminal");
}

#[test]
fn a_committed_turn_is_the_engines_own_output_and_the_chain_mirrors_it() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-basic");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let committed = orch.run_turn(&req).unwrap();
    let expected = native(&req);
    assert_eq!(committed.output.to_string(), expected.to_string(), "byte-identical to a native step");
    assert_eq!(committed.op_ids.len(), 1);
    assert_eq!(chain.execution_count(&committed.op_ids[0]), 1);
    assert_eq!(chain.reserves_of(Pool::Raw), Reserves::from_json(&expected["state"]["pools"]["RAW"]).unwrap());
    assert!(matches!(committed.evidence, ExecutionEvidence::TestDouble));
    assert!(!committed.evidence.claims_uniswap_execution());
    assert_eq!(states_of(&orch, &committed.op_ids[0]), vec!["PREPARED", "RESERVED", "SUBMITTED", "CONFIRMED_SUCCESS", "APPLIED"]);
    assert_eq!(orch.phase_log(), &[TurnPhase::TurnOpened, TurnPhase::FramesSealed, TurnPhase::PlanComputed,
        TurnPhase::Settling, TurnPhase::AllConfirmed, TurnPhase::Committed]);
    assert!(orch.journal().unwrap().turn_record(RecordKind::TurnCommitted, 2).is_some());
    assert_eq!(checkpoint_files(tmp.path(), 2), 1);
    verify_journal_dir(orch.journal().unwrap().dir()).unwrap();
}

#[test]
fn the_journal_records_tx_identity_before_the_receipt_and_reserves_a_null_finality_ref() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-journal");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let committed = orch.run_turn(&req).unwrap();
    let j = orch.journal().unwrap();
    let kinds: Vec<_> = j.records().iter().map(|r| (r.kind.name(), r.to.map(|s| s.name()))).collect();
    let submitted = kinds.iter().position(|k| k.1 == Some("SUBMITTED")).unwrap();
    let confirmed = kinds.iter().position(|k| k.1 == Some("CONFIRMED_SUCCESS")).unwrap();
    assert!(submitted < confirmed);
    let view = j.op_view(&committed.op_ids[0]).unwrap();
    let sub = view.last_submitted.as_ref().unwrap();
    for f in ["txHash", "nonce", "rawTx", "signer", "chainViewId"] {
        assert!(sub.get(f).is_some(), "{f}");
    }
    let receipt = view.receipt.as_ref().unwrap();
    assert_eq!(receipt["finalityRule"], "LOCAL_INSTANT");
    assert!(receipt["finality_ref"].is_null(), "no public-chain finality is claimed");
    assert_eq!(receipt["provenance"]["kind"], "TestDouble");
    let prepared = j.records().iter().find(|r| r.to == Some(State::Prepared)).unwrap();
    for f in ["planDigest", "planOpIndex", "prevStateDigest", "nextStateDigest"] {
        assert!(prepared.body.get(f).is_some(), "{f}");
    }
    assert_eq!(prepared.body["op"]["identityVersion"], "V1");
    assert_eq!(prepared.body["op"]["opId"], committed.op_ids[0].hex());
}

#[test]
fn economic_rejection_is_decided_by_the_engine_never_reaches_the_port_and_fee_is_charged_once() {
    let w = world(5_000);
    let req = w.request(&[vec![swap("RAW", "buy", 10_000, 0)]], None);
    let tmp = TempDir::new("orch-classa");
    let chain = chain_for(&w);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let committed = orch.run_turn(&req).unwrap();
    let expected = native(&req);
    assert_eq!(committed.output.to_string(), expected.to_string());
    assert!(committed.op_ids.is_empty());
    assert_eq!(count_events(&committed.output, "ACTION_REJECTED"), 1);
    assert_eq!(fee_transfers(&committed.output), 1, "the 1 GC action fee stays in the Rust ledger, charged once");
    let calls = chain.calls();
    assert_eq!((calls.sign, calls.broadcast, calls.preflight), (0, 0, 0), "class A never reaches the port");
    assert_eq!(chain.tx_count(), 0);
}

#[test]
fn no_fee_cash_charges_nothing_and_no_operation_exists() {
    let w = world(999);
    let req = w.request(&[vec![swap("RAW", "buy", 10, 0)]], None);
    let tmp = TempDir::new("orch-nofee");
    let chain = chain_for(&w);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let committed = orch.run_turn(&req).unwrap();
    assert_eq!(fee_transfers(&committed.output), 0);
    assert!(committed.op_ids.is_empty());
    assert_eq!(committed.output.to_string(), native(&req).to_string());
}

#[test]
fn native_reference_mode_never_touches_the_port_or_the_journal() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-native");
    let chain = chain_for(&world(10_000_000));
    let mut cfg = config(tmp.path(), ProvenancePolicy::RequireChain, schedule(&[]));
    cfg.mode = MarketMode::NativeReference;
    let mut orch = Orchestrator::new_for_tests(cfg, chain.clone()).unwrap();
    let committed = orch.run_turn(&req).unwrap();
    assert_eq!(committed.output.to_string(), native(&req).to_string());
    assert!(matches!(committed.evidence, ExecutionEvidence::NativeReference));
    assert!(!committed.evidence.claims_uniswap_execution());
    assert_eq!(chain.calls().total(), 0);
    assert!(orch.journal().is_none());
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0, "native mode writes nothing");
}

#[test]
fn production_policy_refuses_test_double_receipts_and_quarantines() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-policy");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::RequireChain, schedule(&[]));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ProvenanceRejected, .. }), "{err:?}");
    assert!(orch.journal().unwrap().is_quarantined());
    assert_eq!(checkpoint_files(tmp.path(), 2), 0, "nothing is committed on a refused provenance");
}

#[test]
fn class_b_infrastructure_failure_fences_the_turn_and_retries_the_identical_op() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-classb");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    chain.set_offline(true);
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Infrastructure { .. }), "{err:?}");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0, "the Turn is fenced: not committed");
    chain.set_offline(false);
    let committed = orch.run_turn(&req).unwrap();
    assert_eq!(chain.execution_count(&committed.op_ids[0]), 1);
    assert_eq!(committed.output.to_string(), native(&req).to_string(), "no Agent-visible rejection, native digest");
    let history = states_of(&orch, &committed.op_ids[0]);
    assert!(!history.contains(&"RELEASED") && !history.contains(&"QUARANTINED"), "{history:?}");
}

#[test]
fn class_b_revert_without_a_hook_selector_is_retried_with_the_same_op_id() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-oog");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    chain.revert_next(None);
    assert!(matches!(orch.run_turn(&req).unwrap_err(), SettleError::Infrastructure { .. }));
    let id = orch.journal().unwrap().ops_of_turn(2)[0];
    assert_eq!(orch.journal().unwrap().op_view(&id).unwrap().state, State::ConfirmedFailure);
    let committed = orch.run_turn(&req).unwrap();
    assert_eq!(committed.op_ids, vec![id]);
    assert_eq!(chain.execution_count(&id), 1, "one success");
    assert_eq!(orch.journal().unwrap().op_view(&id).unwrap().submissions, 2);
}

#[test]
fn class_c_unknown_outcome_fences_never_releases_and_resubmits_only_after_a_lookup() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-classc");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    chain.drop_next_broadcast();
    let err = orch.run_turn(&req).unwrap_err();
    let SettleError::OutcomeUnknown { op, .. } = err else { panic!("{err:?}") };
    assert_eq!(orch.journal().unwrap().op_view(&op).unwrap().state, State::OutcomeUnknown);
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
    let committed = orch.run_turn(&req).unwrap();
    assert_eq!(chain.execution_count(&op), 1);
    let view = orch.journal().unwrap().op_view(&op).unwrap();
    assert!(!view.history.contains(&State::Released));
    assert_eq!(view.submissions, 2);
    let hashes: Vec<_> = orch.journal().unwrap().records().iter()
        .filter(|r| r.to == Some(State::Submitted)).map(|r| r.body["txHash"].clone()).collect();
    assert_eq!(hashes[0], hashes[1], "the identical signed transaction is rebroadcast");
    assert_eq!(committed.output.to_string(), native(&req).to_string());
}

#[test]
fn class_d_contract_rejection_of_a_plan_valid_op_quarantines_with_no_fallback_or_rejection() {
    let (w, req) = one_buy();
    let tmp = TempDir::new("orch-classd");
    let chain = chain_for(&w);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    chain.revert_next(Some("SLIPPAGE"));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ContractRejectedNativeValid, .. }), "{err:?}");
    let j = orch.journal().unwrap();
    let id = j.ops_of_turn(2)[0];
    assert_eq!(j.op_view(&id).unwrap().state, State::Quarantined);
    assert_eq!(j.op_view(&id).unwrap().history, vec![State::Prepared, State::Reserved, State::Submitted,
        State::ConfirmedFailure, State::Quarantined]);
    assert!(j.is_closed());
    assert_eq!(checkpoint_files(tmp.path(), 2), 0, "no native fallback commit");
    assert_eq!(chain.execution_count(&id), 0);
    assert_eq!(chain.reserves_of(Pool::Raw), w.pools()[0], "chain unchanged");
    // the attempt is over: a further call is refused and nothing is retried
    assert!(matches!(orch.run_turn(&req).unwrap_err(), SettleError::Quarantined { .. }));
    assert_eq!(chain.tx_count(), 1);
}

#[test]
fn a_one_unit_difference_between_chain_and_plan_quarantines_as_receipt_divergence() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-diverge");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    chain.perturb_next_out(1);
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ReceiptDivergence, .. }), "{err:?}");
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
}

#[test]
fn a_preflight_revert_of_a_plan_valid_op_quarantines_before_any_transaction() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-preflight");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    chain.set_preflight_revert(Some("RESERVE_BOUND"));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ContractRejectedNativeValid, .. }), "{err:?}");
    assert_eq!(chain.calls().broadcast, 0);
    assert_eq!(chain.tx_count(), 0);
}

#[test]
fn chain_reserves_that_differ_from_the_engine_state_refuse_the_turn_before_any_tx() {
    let (w, req) = one_buy();
    let tmp = TempDir::new("orch-reserves");
    let [raw, part] = w.pools();
    let chain = TestChain::new(31337, identity(6).hook, Reserves { qty: raw.qty + 1, mgc: raw.mgc }, part);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ReserveDivergence, .. }), "{err:?}");
    assert_eq!(chain.tx_count(), 0);
}

#[test]
fn a_slot_already_consumed_before_submission_is_an_unjournaled_submission() {
    let (_, req) = one_buy();
    let tmp = TempDir::new("orch-unjournaled");
    let chain = chain_for(&world(10_000_000));
    let mut probe = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    probe.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::BeforeReserve));
    assert!(matches!(probe.run_turn(&req), Err(SettleError::Interrupted(_))));
    let id = probe.journal().unwrap().ops_of_turn(2)[0];
    let op = probe.prepared_op(&id).unwrap();
    drop(probe);
    chain.inject_executed(&op, None); // executor key misuse: executed outside the journal
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::UnjournaledSubmission, .. }), "{err:?}");
}

#[test]
fn a_different_request_for_an_already_sealed_turn_is_quarantined() {
    let (w, req) = one_buy();
    let tmp = TempDir::new("orch-sealed");
    let chain = chain_for(&w);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::BeforeReserve));
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(_))));
    drop(orch);
    let other = w.request(&[vec![swap("RAW", "buy", 100_000, 1)]], None);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    assert!(matches!(orch.run_turn(&other).unwrap_err(), SettleError::Quarantined { reason: QuarantineReason::PlanDigestMismatch, .. }));
}

#[test]
fn an_engine_error_is_not_a_rejection_and_does_not_quarantine() {
    let (_, mut req) = one_buy();
    req["agentInputs"] = serde_json::json!([]);
    req["agentInputPayloadBytes"] = serde_json::json!([]);
    let tmp = TempDir::new("orch-engine-err");
    let chain = chain_for(&world(10_000_000));
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    assert!(matches!(orch.run_turn(&req).unwrap_err(), SettleError::Engine { .. }));
    assert!(!orch.journal().unwrap().is_quarantined());
    assert_eq!(chain.tx_count(), 0);
}

// ---- shocks ----------------------------------------------------------------------------------------

fn shock_world() -> (World, serde_json::Value) {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1), swap("PART", "sell", 7, 0)]], Some(("drain", 10)));
    (w, req)
}

#[test]
fn a_scheduled_shock_is_settled_first_then_swaps_in_plan_order() {
    let (w, req) = shock_world();
    let tmp = TempDir::new("orch-shock");
    let chain = chain_for(&w);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[(2, false, 10)]));
    let committed = orch.run_turn(&req).unwrap();
    assert_eq!(committed.op_ids.len(), 3);
    let j = orch.journal().unwrap();
    assert!(j.op_view(&committed.op_ids[0]).unwrap().op["opType"] == 2, "the START shock is operation 0");
    assert_eq!(committed.output.to_string(), native(&req).to_string());
    let logs = chain.all_shock_logs();
    assert_eq!(logs.len(), 1);
    assert!(logs[0].position < chain.position_of(&committed.op_ids[1]).unwrap(), "shock precedes the first swap");
    assert_eq!(chain.reserves_of(Pool::Raw), Reserves::from_json(&committed.output["state"]["pools"]["RAW"]).unwrap());
}

#[test]
fn an_engine_shock_without_a_scheduled_slot_or_a_scheduled_slot_without_a_shock_is_quarantined() {
    let (w, req) = shock_world();
    let tmp = TempDir::new("orch-unsched");
    let chain = chain_for(&w);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let err = orch.run_turn(&req).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. }), "{err:?}");
    assert_eq!(chain.tx_count(), 0);

    let (w2, _) = one_buy();
    let no_shock = w2.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let tmp = TempDir::new("orch-omitted-input");
    let chain = chain_for(&w2);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[(2, false, 10)]));
    let err = orch.run_turn(&no_shock).unwrap_err();
    assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. }), "{err:?}");
}

#[test]
fn a_zero_realized_shock_still_consumes_its_slot_and_is_settled() {
    let w = World::new(&[SeatSetup { cash: 10_000_000, raw: 60, part: 30, goods: 0 }])
        .with_pool(Pool::Raw, Reserves { qty: 2000, mgc: 40_000_000 });
    let req = w.request(&[vec![]], Some(("drain", 5)));
    let tmp = TempDir::new("orch-zero");
    let chain = chain_for(&w);
    let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[(2, false, 5)]));
    cfg.identity = market_settlement::fixtures::test_identity(&cfg.schedule, 2, w.pools());
    let mut orch = Orchestrator::new_for_tests(cfg, chain.clone()).unwrap();
    let committed = orch.run_turn(&req).unwrap();
    assert_eq!(committed.op_ids.len(), 1);
    let logs = chain.all_shock_logs();
    assert_eq!((logs.len(), logs[0].realized), (1, 0));
    assert_eq!(chain.reserves_of(Pool::Raw).qty, 2000);
}

#[test]
fn omitted_duplicated_and_delayed_shock_logs_fail_the_gates_and_quarantine() {
    for (tamper, tag) in [(ShockTamper::Hide, "hide"), (ShockTamper::Duplicate, "dup"), (ShockTamper::Delay, "delay")] {
        let (w, req) = shock_world();
        let tmp = TempDir::new(tag);
        let chain = chain_for(&w);
        chain.tamper_shock_logs(tamper);
        let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[(2, false, 10)]));
        let err = orch.run_turn(&req).unwrap_err();
        assert!(matches!(err, SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. }), "{tag}: {err:?}");
        assert_eq!(checkpoint_files(tmp.path(), 2), 0, "{tag}");
    }
}

#[test]
fn finish_runs_g3_and_closes_the_attempt() {
    let (w, req) = shock_world();
    let tmp = TempDir::new("orch-finish");
    let chain = chain_for(&w);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[(2, false, 10)]));
    orch.run_turn(&req).unwrap();
    let report = orch.finish().unwrap();
    assert_eq!(report.shock_logs, 1);
    assert!(orch.journal().unwrap().is_closed());

    let tmp = TempDir::new("orch-finish-bad");
    let chain = chain_for(&w);
    let mut orch = orchestrator(&tmp, &chain, ProvenancePolicy::AllowTestDouble, schedule(&[(2, false, 10)]));
    orch.run_turn(&req).unwrap();
    chain.tamper_shock_logs(ShockTamper::Hide);
    assert!(matches!(orch.finish().unwrap_err(), SettleError::Quarantined { reason: QuarantineReason::ShockGateFailed, .. }));
}
