//! Shock scheduling and completeness gates (design A section 6.5, identity doc "Shock completeness").
//!
//! The schedule is derived independently of the chain (trait `ScheduleDerivation`, implemented by the
//! host from the seed and Ruleset, or by `StaticDerivation` in tests). A valid Merkle proof only shows
//! that a shock was scheduled. It does not show that the schedule is complete: omitted, delayed,
//! duplicated and out-of-order shocks are detected here, from logs, never from proofs.
use std::collections::BTreeMap;

use agent_capital_identity as identity;

use crate::core::{typehashes, DeploymentIdentity, ScheduledShock, ShockOp, Word};
use crate::port::ShockLog;

pub trait ScheduleDerivation {
    /// The RAW shock scheduled for the START of `turn`, if any.
    fn shock_for_turn(&self, turn: u32) -> Option<ScheduledShock>;
}

pub struct StaticDerivation(pub BTreeMap<u32, ScheduledShock>);

impl ScheduleDerivation for StaticDerivation {
    fn shock_for_turn(&self, turn: u32) -> Option<ScheduledShock> {
        self.0.get(&turn).copied()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShockSchedule {
    first_turn: u32,
    slots: Vec<Option<ScheduledShock>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShockGateError {
    /// A scheduled slot has no shock log.
    Omitted { turn: u32 },
    /// More than one shock log for one slot.
    Duplicated { turn: u32 },
    /// A shock log in a Turn that has no scheduled shock.
    Unscheduled { turn: u32 },
    /// The log differs from the schedule or from the plan.
    Mismatch { turn: u32, field: &'static str },
    /// The shock was applied after the first swap of its Turn.
    Delayed { turn: u32 },
    /// Shocks appear on chain in a different order than the schedule, or two share one log position.
    OutOfOrder { turn: u32 },
    RootMismatch,
    InvalidRange { first_turn: u32, last_turn: u32 },
    CountMismatch { expected: usize, found: usize },
}

impl ShockSchedule {
    /// Construct a schedule from uncollapsed entries, rejecting duplicate or out-of-range slots.
    pub fn from_entries(turns: u32, entries: impl IntoIterator<Item = (u32, ScheduledShock)>)
        -> Result<Self, ShockGateError>
    {
        let mut slots = BTreeMap::new();
        for (turn, shock) in entries {
            if turn == 0 || turn > turns {
                return Err(ShockGateError::Unscheduled { turn });
            }
            if slots.insert(turn, shock).is_some() {
                return Err(ShockGateError::Duplicated { turn });
            }
        }
        if turns == 0 || u16::try_from(turns).is_err() {
            return Err(ShockGateError::InvalidRange { first_turn: 1, last_turn: turns });
        }
        Ok(Self::derive(turns, &StaticDerivation(slots)))
    }

    /// Derive slots for Turns `1..=turns` from an independent derivation.
    pub fn derive(turns: u32, derivation: &dyn ScheduleDerivation) -> ShockSchedule {
        Self::derive_from(1, turns, derivation)
    }

    /// Derive the provided range. Use a range covering all published leaves when obtaining proofs.
    pub fn derive_from(first_turn: u32, turns: u32, derivation: &dyn ScheduleDerivation) -> Self {
        assert!(first_turn > 0, "Turn numbers start at one");
        Self { first_turn, slots: (first_turn..=turns).map(|t| derivation.shock_for_turn(t)).collect() }
    }

    pub fn truncate(&self, turns: u32) -> Self {
        self.window(self.first_turn, turns)
    }

    /// Restrict completeness checks to this window. Merkle proofs use the original schedule.
    pub fn window(&self, first_turn: u32, last_turn: u32) -> Self {
        let first_turn = first_turn.max(self.first_turn);
        let last_turn = last_turn.min(self.turns());
        let slots = (first_turn..=last_turn).map(|t| self.scheduled(t).copied()).collect();
        Self { first_turn, slots }
    }

    pub fn turns(&self) -> u32 {
        (self.first_turn - 1) + self.slots.len() as u32
    }

    pub fn contains_turn(&self, turn: u32) -> bool {
        (self.first_turn..=self.turns()).contains(&turn)
    }

    pub fn scheduled(&self, turn: u32) -> Option<&ScheduledShock> {
        let i = turn.checked_sub(self.first_turn)? as usize;
        self.slots.get(i)?.as_ref()
    }

    pub fn count(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    pub fn leaves(&self, id: &DeploymentIdentity) -> Vec<Word> {
        let ty = typehashes();
        self.slots.iter().enumerate().filter_map(|(i, s)| {
            s.map(|s| identity::shock_leaf(&ty, id.chain_id, &id.match_domain, &id.scenario_id, i as u32 + self.first_turn,
                &id.raw, s.inject, s.magnitude_percent))
        }).collect()
    }

    pub fn proof(&self, id: &DeploymentIdentity, turn: u32) -> Result<Vec<Word>, ShockGateError> {
        let shock = self.scheduled(turn).ok_or(ShockGateError::Unscheduled { turn })?;
        let leaf = identity::shock_leaf(&typehashes(), id.chain_id, &id.match_domain, &id.scenario_id,
            turn, &id.raw, shock.inject, shock.magnitude_percent);
        let leaves = self.leaves(id);
        if identity::merkle_root(&leaves) != id.shock_schedule_root {
            return Err(ShockGateError::RootMismatch);
        }
        let index = leaves.iter().position(|candidate| *candidate == leaf).expect("derived schedule leaf");
        Ok(identity::merkle_proof(&leaves, index))
    }

    /// Merkle root over the scheduled leaves, `None` when nothing is scheduled.
    pub fn root(&self, id: &DeploymentIdentity) -> Option<Word> {
        let leaves = self.leaves(id);
        if leaves.is_empty() { None } else { Some(identity::merkle_root(&leaves)) }
    }

    /// On-chain commitment of a schedule. The hook requires a nonzero root even with no leaves.
    pub fn commitment(&self, id: &DeploymentIdentity) -> Word {
        self.root(id).unwrap_or_else(|| identity::keccak256(b"U2 empty shock schedule"))
    }

    /// Refuse to start unless the independently derived root equals the published one.
    pub fn check_published_root(&self, id: &DeploymentIdentity, published: &Word) -> Result<(), ShockGateError> {
        if self.commitment(id) == *published { Ok(()) } else { Err(ShockGateError::RootMismatch) }
    }
}

fn matches_schedule(turn: u32, scheduled: &ScheduledShock, log: &ShockLog) -> Result<(), ShockGateError> {
    if log.inject != scheduled.inject {
        return Err(ShockGateError::Mismatch { turn, field: "direction" });
    }
    if log.magnitude_percent != scheduled.magnitude_percent {
        return Err(ShockGateError::Mismatch { turn, field: "magnitudePercent" });
    }
    Ok(())
}

fn matches_plan(turn: u32, plan: &ShockOp, log: &ShockLog) -> Result<(), ShockGateError> {
    for (field, equal) in [
        ("requestedQty", log.requested == plan.requested),
        ("realizedQty", log.realized == plan.realized),
        ("previousQty", log.previous_qty == plan.previous_qty),
        ("newQty", log.new_qty == plan.new_qty),
    ] {
        if !equal {
            return Err(ShockGateError::Mismatch { turn, field });
        }
    }
    Ok(())
}

/// Exactly the logs of one slot, validated against the schedule.
fn slot_log<'a>(turn: u32, scheduled: Option<&ScheduledShock>, logs: &'a [ShockLog]) -> Result<Option<&'a ShockLog>, ShockGateError> {
    let mine: Vec<&ShockLog> = logs.iter().filter(|l| l.turn == turn).collect();
    match (scheduled, mine.len()) {
        (None, 0) => Ok(None),
        (None, _) => Err(ShockGateError::Unscheduled { turn }),
        (Some(_), 0) => Err(ShockGateError::Omitted { turn }),
        (Some(s), 1) => matches_schedule(turn, s, mine[0]).map(|_| Some(mine[0])),
        (Some(_), _) => Err(ShockGateError::Duplicated { turn }),
    }
}

/// G1, before observations are delivered: a scheduled slot needs exactly one confirmed log equal to
/// the plan's `SHOCK_APPLIED` payload (a zero-realized shock still consumes the slot); an
/// unscheduled Turn needs none.
pub fn gate_g1_start(turn: u32, scheduled: Option<&ScheduledShock>, plan: Option<&ShockOp>, logs: &[ShockLog])
    -> Result<(), ShockGateError> {
    if let (Some(log), Some(plan)) = (slot_log(turn, scheduled, logs)?, plan) {
        matches_plan(turn, plan, log)?;
    }
    Ok(())
}

/// G2, before commit: the slot is filled as in G1, and the shock is STRICTLY before the first swap of its
/// Turn (an equal log position is not "before").
pub fn gate_g2_precommit(turn: u32, scheduled: Option<&ScheduledShock>, logs: &[ShockLog], first_swap_position: Option<u64>)
    -> Result<(), ShockGateError> {
    if let (Some(log), Some(swap)) = (slot_log(turn, scheduled, logs)?, first_swap_position) {
        if log.position >= swap {
            return Err(ShockGateError::Delayed { turn });
        }
    }
    Ok(())
}

/// G3, at the end of the Match: every scheduled slot exactly once, none unscheduled, in schedule order
/// at strictly increasing log positions.
pub fn gate_g3_finish(schedule: &ShockSchedule, logs: &[ShockLog]) -> Result<(), ShockGateError> {
    for turn in schedule.first_turn..=schedule.turns() {
        slot_log(turn, schedule.scheduled(turn), logs)?;
    }
    if let Some(stray) = logs.iter().find(|l| l.turn < schedule.first_turn || l.turn > schedule.turns()) {
        return Err(ShockGateError::Unscheduled { turn: stray.turn });
    }
    let mut by_position: Vec<&ShockLog> = logs.iter().collect();
    by_position.sort_by_key(|l| l.position);
    for pair in by_position.windows(2) {
        // Strictly increasing: two shocks cannot share one log position.
        if pair[1].turn < pair[0].turn || pair[1].position == pair[0].position {
            return Err(ShockGateError::OutOfOrder { turn: pair[1].turn });
        }
    }
    if logs.len() != schedule.count() {
        return Err(ShockGateError::CountMismatch { expected: schedule.count(), found: logs.len() });
    }
    Ok(())
}
