//! Owner follow-up: the contract-backed acceptance gate and the fenced-attempt funding rule.
//! TEST DOUBLE chain: nothing here is Uniswap execution.
mod common;
use common::*;
use market_settlement::core::*;
use market_settlement::fixtures::*;
use market_settlement::orchestrator::*;
use market_settlement::port::{Lookup, SettlementPort};
use market_settlement::testchain::TestChain;

fn one_buy() -> (World, serde_json::Value) {
    let w = world(10_000_000);
    let req = w.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    (w, req)
}

fn boot(tmp: &TempDir, chain: &TestChain) -> Orchestrator<TestChain> {
    Orchestrator::new_for_tests(config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[])), chain.clone()).unwrap()
}

// The positive gate case needs chain provenance, which only `market_settlement::chain` can mint:
// it lives in `chain::tests::chain_provenance_with_the_deployment_identity_passes_the_contract_backed_gate`.

#[test]
fn contract_backed_gate_refuses_test_double_native_and_empty_evidence() {
    assert_eq!(contract_backed_gate(&ExecutionEvidence::TestDouble), Err(GateRefusal::TestDouble));
    assert_eq!(contract_backed_gate(&ExecutionEvidence::NativeReference), Err(GateRefusal::NativeReference));
    assert_eq!(contract_backed_gate(&ExecutionEvidence::UniswapChain(Vec::new())), Err(GateRefusal::NoExecution));
}

#[test]
fn a_test_double_receipt_can_never_become_the_evidence_that_passes_the_gate() {
    // The only way into `UniswapChain` is a `ConfirmedReceipt`, and that type cannot be built from a
    // TestDouble receipt: the distinction is structural, not a flag.
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("gate-double"), chain_for(&w));
    let mut orch = boot(&tmp, &chain);
    let committed = orch.run_turn(&req).unwrap();
    assert!(matches!(committed.evidence, ExecutionEvidence::TestDouble));
    assert_eq!(contract_backed_gate(&committed.evidence), Err(GateRefusal::TestDouble));
    let op = orch.prepared_op(&committed.op_ids[0]).unwrap();
    let Lookup::Confirmed(receipt) = chain.lookup(&op.id).unwrap() else {
        panic!("TestChain did not return the settled receipt");
    };
    let verified = verify_receipt(&op, receipt).unwrap();
    assert!(matches!(ConfirmedReceipt::try_from_verified(verified), Err(ReceiptError::NotChainProvenance)));
}

#[test]
fn the_native_reference_turn_does_not_pass_the_gate() {
    let (w, req) = one_buy();
    let tmp = TempDir::new("gate-native");
    let mut cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
    cfg.mode = MarketMode::NativeReference;
    let committed = Orchestrator::new_for_tests(cfg, chain_for(&w)).unwrap().run_turn(&req).unwrap();
    assert_eq!(contract_backed_gate(&committed.evidence), Err(GateRefusal::NativeReference));
}

#[test]
fn an_active_attempt_has_spendable_backing_only_for_its_own_unapplied_reservations() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("fund-active"), chain_for(&w));
    let mut orch = boot(&tmp, &chain);
    assert_eq!((orch.attempt_status(), orch.spendable_backing()), (AttemptStatus::Active, 0));
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::AfterReserve));
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(_))));
    let id = orch.journal().unwrap().ops_of_turn(2)[0];
    let (_, reserved) = orch.prepared_op(&id).unwrap().reservation();
    assert_eq!(orch.attempt_status(), AttemptStatus::Active);
    assert_eq!(orch.spendable_backing(), reserved);
    assert_eq!(orch.fund_replacement([9; 32]), Err(FundingError::SourceStillActive));
    assert_eq!(orch.fund_replacement(identity(6).attempt_id), Err(FundingError::SameAttempt));
}

#[test]
fn reopening_an_attempt_uses_durable_reservations_and_excludes_them_after_fencing() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("fund-reopened"), chain_for(&w));
    let mut orch = boot(&tmp, &chain);
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::AfterReserve));
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(_))));
    let backing = orch.spendable_backing();
    assert!(backing > 0);
    drop(orch);

    let mut orch = boot(&tmp, &chain);
    assert_eq!((orch.attempt_status(), orch.spendable_backing()), (AttemptStatus::Active, backing));
    chain.revert_next(Some("SLIPPAGE"));
    assert!(matches!(orch.resume_turn(2), Err(SettleError::Quarantined { .. })));
    drop(orch);

    let orch = boot(&tmp, &chain);
    assert_eq!((orch.attempt_status(), orch.spendable_backing()), (AttemptStatus::Fenced, 0));
    assert_eq!(orch.fund_replacement([9; 32]), Err(FundingError::SourceFenced));
}

#[test]
fn a_fenced_attempt_has_no_spendable_backing_and_cannot_fund_a_replacement() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("fund-fenced"), chain_for(&w));
    let mut orch = boot(&tmp, &chain);
    orch.set_checkpoint(Box::new(|e| e.point == MarketCheckpoint::AfterReserve));
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Interrupted(_))));
    orch.set_checkpoint(Box::new(|_| false));
    chain.revert_next(Some("SLIPPAGE")); // class D: the attempt is quarantined and fenced
    assert!(matches!(orch.run_turn(&req), Err(SettleError::Quarantined { .. })));
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced);
    assert_eq!(orch.spendable_backing(), 0, "fenced backing is excluded from every spendable computation");
    assert_eq!(orch.fund_replacement([9; 32]), Err(FundingError::SourceFenced));
    // a replacement orchestrator on the same journal sees the same fence
    drop(orch);
    let again = boot(&tmp, &chain);
    assert_eq!((again.attempt_status(), again.spendable_backing()), (AttemptStatus::Fenced, 0));
}

#[test]
fn a_completed_attempt_has_no_spendable_backing_and_cannot_fund_a_replacement() {
    let (w, req) = one_buy();
    let (tmp, chain) = (TempDir::new("fund-completed"), chain_for(&w));
    let mut orch = boot(&tmp, &chain);
    orch.run_turn(&req).unwrap();
    orch.finish().unwrap();
    assert_eq!(orch.attempt_status(), AttemptStatus::Completed);
    assert_eq!(orch.spendable_backing(), 0);
    assert_eq!(orch.fund_replacement([9; 32]), Err(FundingError::SourceCompleted));
}

#[test]
fn spendable_backing_sums_active_attempts_only() {
    let backings = [
        AttemptBacking { attempt_id: [1; 32], status: AttemptStatus::Active, amount: 5 },
        AttemptBacking { attempt_id: [2; 32], status: AttemptStatus::Fenced, amount: 700 },
        AttemptBacking { attempt_id: [3; 32], status: AttemptStatus::Completed, amount: 90 },
        AttemptBacking { attempt_id: [4; 32], status: AttemptStatus::Active, amount: 8 },
    ];
    assert_eq!(spendable_total(&backings), 13);
}
