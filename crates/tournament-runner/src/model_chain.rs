//! In-memory model of the frozen registry for coordinator tests. It applies the guard model in
//! [`crate::lifecycle`] and is a test double only: its output is never chain evidence. Real-chain
//! behaviour is exercised on local Anvil by `contracts/anvil-tests/exhibition-lifecycle.mjs`.
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use serde_json::{Value, json};

use crate::{
    coordinator::{ChainPort, ChainView, Commitment, IntakeCall, Payload},
    lifecycle::{Call, Facts, Outcome, Reason, Refusal, Role, State, check},
};

#[derive(Clone, Debug)]
pub struct SubmissionRow {
    pub participant_id: u32,
    pub slot: u8,
    pub seq: u64,
    pub artifact: String,
    pub source: String,
    pub approved: Option<bool>,
}

#[derive(Debug)]
pub struct ModelState {
    pub season_id: u64,
    pub state: State,
    pub block: u64,
    pub timestamp: u64,
    pub target_block: u64,
    pub seed_finalized_block: u64,
    pub finalized_block: Option<u64>,
    pub target_distance: u64,
    pub submission_deadline: u64,
    pub confirm_depth: u64,
    pub qualification_duration: u64,
    pub final_duration: u64,
    pub challenge_window: u64,
    pub min_participants: u32,
    pub stage_deadline: u64,
    pub wallets: BTreeMap<String, u32>,
    pub submissions: Vec<SubmissionRow>,
    pub intake_applied: usize,
    pub master_seed: Option<String>,
    pub qualification: Option<Commitment>,
    pub results: Option<Commitment>,
    pub invalidity_recorded: bool,
    pub invalidity_evidence: Option<String>,
    pub cancellation: Option<(Reason, Role, Option<String>)>,
    /// Every accepted transition as `(caller, name)`, in order.
    pub accepted: Vec<(Role, &'static str)>,
    /// Every refused call as `(caller, name, refusal)`.
    pub refused: Vec<(Role, &'static str, Refusal)>,
}

#[derive(Clone)]
pub struct ModelChain(pub Rc<RefCell<ModelState>>);

fn call_name(call: Call) -> &'static str {
    match call {
        Call::OpenRegistration => "openRegistration",
        Call::CloseSubmissions => "closeSubmissions",
        Call::Freeze => "freeze",
        Call::FinalizeSeed => "finalizeSeed",
        Call::StartQualification => "startQualification",
        Call::CommitQualification => "commitQualification",
        Call::StartFinal => "startFinal",
        Call::CommitResults => "commitResults",
        Call::Finalize => "finalize",
        Call::Cancel { .. } => "cancel",
        Call::RecordInvalidity { .. } => "recordInvalidity",
    }
}

impl ModelChain {
    pub fn new(season_id: u64, submission_deadline: u64) -> Self {
        Self(Rc::new(RefCell::new(ModelState {
            season_id,
            state: State::Created,
            block: 100,
            timestamp: 1_000,
            target_block: 0,
            seed_finalized_block: 0,
            finalized_block: None,
            target_distance: 20,
            submission_deadline,
            confirm_depth: 2,
            qualification_duration: 100_000,
            final_duration: 100_000,
            challenge_window: 30,
            min_participants: 1,
            stage_deadline: 0,
            wallets: BTreeMap::new(),
            submissions: Vec::new(),
            intake_applied: 0,
            master_seed: None,
            qualification: None,
            results: None,
            invalidity_recorded: false,
            invalidity_evidence: None,
            cancellation: None,
            accepted: Vec::new(),
            refused: Vec::new(),
        })))
    }

    pub fn mine(&self, blocks: u64) {
        let mut state = self.0.borrow_mut();
        state.block += blocks;
        state.timestamp += blocks;
    }

    pub fn advance_time(&self, seconds: u64) {
        self.0.borrow_mut().timestamp += seconds;
    }

    pub fn state(&self) -> State {
        self.0.borrow().state
    }

    /// A direct administrative call from a test (a participant of the model with a chosen caller).
    pub fn call(&self, caller: Role, call: Call, payload: Option<Payload>) -> Result<(), Refusal> {
        self.clone().send(caller, call, payload)
    }

    fn approved_rows(state: &ModelState) -> Vec<Value> {
        let mut rows: Vec<_> = state.submissions.iter().filter(|s| s.approved == Some(true)).collect();
        rows.sort_by_key(|s| (s.participant_id, s.slot));
        rows.into_iter()
            .map(|s| json!({"participantId": s.participant_id.to_string(), "slot": s.slot.to_string(),
                "submissionSeq": s.seq.to_string(), "artifactSha256": s.artifact, "sourceManifestSha256": s.source}))
            .collect()
    }

    fn approved_participants(state: &ModelState) -> u32 {
        let mut ids: Vec<_> = state.submissions.iter().filter(|s| s.approved == Some(true)).map(|s| s.participant_id).collect();
        ids.dedup();
        ids.sort_unstable();
        ids.dedup();
        ids.len() as u32
    }
}

impl ChainPort for ModelChain {
    fn view(&mut self) -> Result<ChainView, String> {
        let state = self.0.borrow();
        Ok(ChainView {
            chain_id: "31337".into(),
            registry_address: "00".repeat(20),
            season_id: state.season_id,
            exhibition: true,
            state: state.state,
            block: state.block,
            timestamp: state.timestamp,
            target_block: state.target_block,
            seed_finalized_block: state.seed_finalized_block,
            finalized_block: state.finalized_block,
            submission_deadline: state.submission_deadline,
            confirm_depth: state.confirm_depth,
            stage_deadline: state.stage_deadline,
            challenge_window: state.challenge_window,
            min_participants: state.min_participants,
            approved_participants: Self::approved_participants(&state),
            master_seed: state.master_seed.clone(),
            approved: Self::approved_rows(&state),
            qualification: state.qualification.clone(),
            results: state.results.clone(),
            intake_applied: state.intake_applied,
            invalidity_recorded: state.invalidity_recorded,
        })
    }

    fn intake(&mut self, call: &IntakeCall) -> Result<(), String> {
        let mut state = self.0.borrow_mut();
        if state.state != State::RegistrationOpen {
            return Err("intake requires REGISTRATION_OPEN".into());
        }
        state.block += 1;
        state.timestamp += 1;
        match call {
            IntakeCall::Register { participant_id, wallet } => {
                if state.wallets.insert(wallet.clone(), *participant_id).is_some() {
                    return Err("wallet already registered".into());
                }
            }
            IntakeCall::Submit { wallet, artifact, source } => {
                let participant_id = *state.wallets.get(wallet).ok_or("UnregisteredWallet")?;
                let slot = state.submissions.iter().filter(|s| s.participant_id == participant_id).count();
                if slot >= 3 || state.submissions.iter().any(|s| &s.artifact == artifact) {
                    return Err("NoFreeSlots or DuplicateArtifact".into());
                }
                let seq = state.submissions.len() as u64 + 1;
                state.submissions.push(SubmissionRow { participant_id, slot: slot as u8, seq,
                    artifact: artifact.clone(), source: source.clone(), approved: None });
            }
            IntakeCall::Review { participant_id, slot, approved, .. } => {
                let row = state.submissions.iter_mut()
                    .find(|s| s.participant_id == *participant_id && s.slot == *slot)
                    .ok_or("SubmissionNotFound")?;
                if row.approved.is_some() {
                    return Err("ReviewAlreadyDecided".into());
                }
                row.approved = Some(*approved);
            }
        }
        state.intake_applied += 1;
        Ok(())
    }

    fn send(&mut self, caller: Role, call: Call, payload: Option<Payload>) -> Result<(), Refusal> {
        let mut state = self.0.borrow_mut();
        let name = call_name(call);
        let facts = Facts {
            state: state.state,
            caller,
            block: state.block + 1,
            timestamp: state.timestamp + 1,
            submission_deadline: state.submission_deadline,
            target_block: state.target_block,
            confirm_depth: state.confirm_depth,
            qualification_block: state.qualification.as_ref().map_or(0, |c| c.block),
            stage_deadline: state.stage_deadline,
            result_committed_at: state.results.as_ref().map_or(0, |c| c.timestamp),
            challenge_window: state.challenge_window,
            approved_participants: Self::approved_participants(&state),
            min_participants: state.min_participants,
            ranked: false,
        };
        let outcome = match check(call, &facts) {
            Ok(outcome) => outcome,
            Err(refusal) => {
                state.refused.push((caller, name, refusal));
                return Err(refusal);
            }
        };
        state.block += 1;
        state.timestamp += 1;
        state.accepted.push((caller, name));
        match (call, outcome) {
            (Call::Freeze, _) => state.target_block = state.block + state.target_distance,
            (Call::FinalizeSeed, _) => {
                let seed = canonical_codec::sha256_raw(format!("model-seed-{}", state.target_block).as_bytes());
                state.master_seed = Some(hex::encode(seed));
                state.seed_finalized_block = state.block;
            }
            (Call::StartQualification, _) => state.stage_deadline = state.timestamp + state.qualification_duration,
            (Call::StartFinal, _) => state.stage_deadline = state.timestamp + state.final_duration,
            (Call::CommitQualification, _) => {
                if let Some(Payload::Qualification { digests, uri }) = payload {
                    state.qualification = Some(Commitment { digests: digests.to_vec(), uri,
                        block: state.block, timestamp: state.timestamp });
                }
            }
            (Call::CommitResults, _) => {
                if let Some(Payload::Results { digests, uri }) = payload {
                    state.results = Some(Commitment { digests: digests.to_vec(), uri,
                        block: state.block, timestamp: state.timestamp });
                }
            }
            (Call::Cancel { reason, .. }, _) => {
                let evidence = match payload { Some(Payload::CancelEvidence(e)) => Some(e), _ => None };
                state.cancellation = Some((reason, caller, evidence));
            }
            (Call::RecordInvalidity { .. }, _) => {
                state.invalidity_recorded = true;
                if let Some(Payload::InvalidityEvidence(evidence)) = payload {
                    state.invalidity_evidence = Some(evidence);
                }
            }
            (Call::Finalize, _) => state.finalized_block = Some(state.block),
            _ => {}
        }
        match outcome {
            Outcome::Moves(next) => state.state = next,
            Outcome::EventOnly => {}
        }
        Ok(())
    }
}
