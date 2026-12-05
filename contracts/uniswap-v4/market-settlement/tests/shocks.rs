mod common;
use agent_capital_identity as idr;
use common::*;
use market_settlement::core::*;
use market_settlement::port::ShockLog;
use market_settlement::shocks::*;
use std::collections::BTreeMap;

fn sched(entries: &[(u32, bool, u64)]) -> ShockSchedule {
    let map: BTreeMap<u32, ScheduledShock> =
        entries.iter().map(|(t, i, m)| (*t, ScheduledShock { inject: *i, magnitude_percent: *m })).collect();
    ShockSchedule::derive(6, &StaticDerivation(map))
}

fn log(turn: u32, inject: bool, magnitude: u64, realized: u128, position: u64) -> ShockLog {
    let previous = 4000u128;
    let requested = previous * u128::from(magnitude) / 100;
    ShockLog { turn, inject, magnitude_percent: magnitude, requested, realized, previous_qty: previous,
        new_qty: if inject { previous + realized } else { previous - realized }, position }
}

fn shock_op(turn: u32, inject: bool, magnitude: u64, realized: u128) -> ShockOp {
    let l = log(turn, inject, magnitude, realized, 0);
    ShockOp { turn, pool: Pool::Raw, inject, magnitude_percent: magnitude, requested: l.requested, realized,
        previous_qty: l.previous_qty, previous_mgc: 40_000_000, new_qty: l.new_qty }
}

#[test]
fn the_schedule_is_derived_per_turn_from_an_independent_derivation() {
    let s = sched(&[(2, false, 10), (5, true, 5)]);
    assert_eq!(s.count(), 2);
    assert_eq!(s.scheduled(2), Some(&ScheduledShock { inject: false, magnitude_percent: 10 }));
    assert_eq!(s.scheduled(3), None);
    assert_eq!(s.scheduled(5).unwrap().magnitude_percent, 5);
    assert_eq!(s.scheduled(99), None);
}

#[test]
fn the_root_equals_the_identity_crate_merkle_root_and_published_root_mismatch_refuses_start() {
    let id = identity(1);
    let s = sched(&[(2, false, 10), (5, true, 5), (6, false, 7)]);
    let leaves: Vec<idr::Word> = [(2, false, 10u64), (5, true, 5), (6, false, 7)].iter().map(|(t, i, m)| {
        idr::shock_leaf(&market_settlement::core::typehashes(), id.chain_id, &id.match_domain, &id.scenario_id, *t,
            &id.raw, *i, *m)
    }).collect();
    let root = s.root(&id).unwrap();
    assert_eq!(root, idr::merkle_root(&leaves));
    assert!(s.check_published_root(&id, &root).is_ok());
    assert_eq!(s.check_published_root(&id, &w(0xff)), Err(ShockGateError::RootMismatch));
    // a different schedule has a different root
    assert_ne!(sched(&[(2, false, 10), (5, true, 5)]).root(&id).unwrap(), root);
    assert!(sched(&[]).root(&id).is_none());
}

#[test]
fn g1_requires_exactly_one_matching_log_for_a_scheduled_slot() {
    let s = sched(&[(2, false, 10)]);
    let want = shock_op(2, false, 10, 400);
    assert_eq!(gate_g1_start(2, s.scheduled(2), Some(&want), &[log(2, false, 10, 400, 1)]), Ok(()));
    assert_eq!(gate_g1_start(2, s.scheduled(2), Some(&want), &[]), Err(ShockGateError::Omitted { turn: 2 }));
    assert_eq!(gate_g1_start(2, s.scheduled(2), Some(&want), &[log(2, false, 10, 400, 1), log(2, false, 10, 400, 2)]),
        Err(ShockGateError::Duplicated { turn: 2 }));
    assert!(matches!(gate_g1_start(2, s.scheduled(2), Some(&want), &[log(2, true, 10, 400, 1)]),
        Err(ShockGateError::Mismatch { turn: 2, .. })));
    assert!(matches!(gate_g1_start(2, s.scheduled(2), Some(&want), &[log(2, false, 10, 399, 1)]),
        Err(ShockGateError::Mismatch { turn: 2, .. })));
    // a log for another Turn does not fill the slot
    assert_eq!(gate_g1_start(2, s.scheduled(2), Some(&want), &[log(3, false, 10, 400, 1)]), Err(ShockGateError::Omitted { turn: 2 }));
}

#[test]
fn g1_and_g2_refuse_a_shock_log_in_an_unscheduled_turn() {
    let s = sched(&[(2, false, 10)]);
    assert_eq!(gate_g1_start(3, s.scheduled(3), None, &[log(3, false, 10, 400, 1)]), Err(ShockGateError::Unscheduled { turn: 3 }));
    assert_eq!(gate_g1_start(3, s.scheduled(3), None, &[]), Ok(()));
    assert_eq!(gate_g2_precommit(3, s.scheduled(3), &[log(3, true, 5, 1, 1)], None), Err(ShockGateError::Unscheduled { turn: 3 }));
}

#[test]
fn a_zero_realized_shock_consumes_its_slot() {
    let s = sched(&[(2, false, 5)]);
    let want = shock_op(2, false, 5, 0);
    assert_eq!(gate_g1_start(2, s.scheduled(2), Some(&want), &[log(2, false, 5, 0, 1)]), Ok(()), "the zero-realized log counts");
    assert_eq!(gate_g1_start(2, s.scheduled(2), Some(&want), &[]), Err(ShockGateError::Omitted { turn: 2 }), "absence is not zero");
    assert_eq!(gate_g3_finish(&s, &[log(2, false, 5, 0, 1)]), Ok(()));
}

#[test]
fn g2_detects_a_shock_applied_after_the_turns_first_swap() {
    let s = sched(&[(2, false, 10)]);
    assert_eq!(gate_g2_precommit(2, s.scheduled(2), &[log(2, false, 10, 400, 5)], Some(7)), Ok(()));
    assert_eq!(gate_g2_precommit(2, s.scheduled(2), &[log(2, false, 10, 400, 9)], Some(7)), Err(ShockGateError::Delayed { turn: 2 }));
    assert_eq!(gate_g2_precommit(2, s.scheduled(2), &[], Some(7)), Err(ShockGateError::Omitted { turn: 2 }));
}

#[test]
fn g2_refuses_a_shock_at_the_same_log_position_as_the_first_swap() {
    // Review R3 (R-6): "before" is strict; an equal position is Delayed. One below is the boundary that passes.
    let s = sched(&[(2, false, 10)]);
    assert_eq!(gate_g2_precommit(2, s.scheduled(2), &[log(2, false, 10, 400, 7)], Some(7)), Err(ShockGateError::Delayed { turn: 2 }));
    assert_eq!(gate_g2_precommit(2, s.scheduled(2), &[log(2, false, 10, 400, 6)], Some(7)), Ok(()));
}

#[test]
fn g3_detects_omitted_duplicated_unscheduled_and_out_of_order_shocks() {
    let s = sched(&[(2, false, 10), (4, true, 5)]);
    let ok = [log(2, false, 10, 400, 1), log(4, true, 5, 200, 9)];
    assert_eq!(gate_g3_finish(&s, &ok), Ok(()));
    assert_eq!(gate_g3_finish(&s, &ok[..1]), Err(ShockGateError::Omitted { turn: 4 }));
    assert_eq!(gate_g3_finish(&s, &[ok[0].clone(), ok[0].clone(), ok[1].clone()]), Err(ShockGateError::Duplicated { turn: 2 }));
    assert_eq!(gate_g3_finish(&s, &[ok[0].clone(), ok[1].clone(), log(5, true, 5, 1, 12)]), Err(ShockGateError::Unscheduled { turn: 5 }));
    let swapped = [log(2, false, 10, 400, 10), log(4, true, 5, 200, 3)];
    assert_eq!(gate_g3_finish(&s, &swapped), Err(ShockGateError::OutOfOrder { turn: 2 }));
    assert!(matches!(gate_g3_finish(&s, &[log(2, true, 10, 400, 1), ok[1].clone()]), Err(ShockGateError::Mismatch { turn: 2, .. })));
}

#[test]
fn a_valid_proof_for_every_present_shock_does_not_establish_completeness() {
    let id = identity(1);
    let s = sched(&[(2, false, 10), (4, true, 5), (6, false, 7)]);
    let ty = market_settlement::core::typehashes();
    let leaf = |t: u32, i: bool, m: u64| idr::shock_leaf(&ty, id.chain_id, &id.match_domain, &id.scenario_id, t, &id.raw, i, m);
    let leaves = [leaf(2, false, 10), leaf(4, true, 5), leaf(6, false, 7)];
    let root = idr::merkle_root(&leaves);
    assert_eq!(s.root(&id).unwrap(), root);
    // the chain shows only turns 2 and 6, and each has a perfectly valid proof
    for (i, l) in leaves.iter().enumerate() {
        assert!(idr::merkle_verify(&idr::merkle_proof(&leaves, i), &root, l));
    }
    let present = [log(2, false, 10, 400, 1), log(6, false, 7, 280, 9)];
    assert_eq!(gate_g3_finish(&s, &present), Err(ShockGateError::Omitted { turn: 4 }));
}
