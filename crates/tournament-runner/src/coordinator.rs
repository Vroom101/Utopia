//! Bounded Season coordinator.
//!
//! The coordinator advances one frozen-ABI transition per [`Coordinator::advance`] call. It reaches the
//! chain only through [`ChainPort`], plays Matches only through [`MatchExecutor`], and never trusts a
//! recomputation over the journal: once a stage commitment is journaled, a restart resends exactly those
//! digests, and a different on-chain commitment is a terminal [`CoordinatorError::ReplacementRejected`].
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use canonical_codec::{encode_final_roster, keccak256, sha256_json};
use serde_json::{Value, json};

use crate::{
    attempts::{AttemptRecord, LedgerFault, MatchExecutor, StageError, audit_ledger, ledger_to_json},
    checkpoints::Checkpoints,
    evidence::{EvidenceError, EvidenceStore, raw_sha256_hex},
    lifecycle::{Call, Facts, Reason, Refusal, Role, State, check},
    schedule::{RetailSchedule, final_roster, final_schedule, qualification_result, qualification_schedule,
        rank_final, select_finalists},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Commitment {
    /// Qualification: result, final roster keccak, final matrix, evidence manifest.
    /// Results: result manifest, evidence manifest.
    pub digests: Vec<String>,
    pub uri: String,
    pub block: u64,
    pub timestamp: u64,
}

#[derive(Clone, Debug)]
pub struct ChainView {
    pub chain_id: String,
    pub registry_address: String,
    pub season_id: u64,
    pub exhibition: bool,
    pub state: State,
    pub block: u64,
    pub timestamp: u64,
    pub target_block: u64,
    pub seed_finalized_block: u64,
    pub finalized_block: Option<u64>,
    pub submission_deadline: u64,
    pub confirm_depth: u64,
    pub stage_deadline: u64,
    pub challenge_window: u64,
    pub min_participants: u32,
    pub approved_participants: u32,
    pub master_seed: Option<String>,
    /// Approved Submission rows (participantId, slot, submissionSeq, artifactSha256, sourceManifestSha256).
    pub approved: Vec<Value>,
    pub qualification: Option<Commitment>,
    pub results: Option<Commitment>,
    /// Number of plan intake calls the chain has already applied.
    pub intake_applied: usize,
    /// An `InvalidityRecorded` event or a cancellation by invalidity was observed.
    pub invalidity_recorded: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IntakeCall {
    Register { participant_id: u32, wallet: String },
    Submit { wallet: String, artifact: String, source: String },
    Review { participant_id: u32, slot: u8, approved: bool, evidence: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Payload {
    Qualification { digests: [String; 4], uri: String },
    Results { digests: [String; 2], uri: String },
    CancelEvidence(String),
    InvalidityEvidence(String),
}

pub trait ChainPort {
    fn view(&mut self) -> Result<ChainView, String>;
    fn intake(&mut self, call: &IntakeCall) -> Result<(), String>;
    fn send(&mut self, caller: Role, call: Call, payload: Option<Payload>) -> Result<(), Refusal>;
    /// A live adapter supplies exact anchored Season, roster, receipt, Ruleset, runtime,
    /// Baseline Set, calibration and artifact files. Model fixtures use an empty map.
    fn qualification_inputs(&mut self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        Ok(BTreeMap::new())
    }
}

pub struct SeasonPlan {
    pub season_id: u64,
    pub policy: Value,
    /// The five authenticated Baselines in fixed fill order.
    pub baselines: Value,
    pub intake: Vec<IntakeCall>,
    /// Ruleset-bound scheduler for retail Seasons. When absent the version-neutral scheduler is used.
    pub retail: Option<RetailSchedule>,
}

#[derive(Debug)]
pub enum CoordinatorError {
    Chain(String),
    Refused { call: &'static str, refusal: Refusal },
    Stage(StageError),
    Ledger(LedgerFault),
    Evidence(EvidenceError),
    Schedule(String),
    Journal(String),
    /// The chain holds a commitment that differs from the journaled one, or recomputation differs.
    ReplacementRejected(&'static str),
    /// A commitment exists on chain but this coordinator has no record of preparing it.
    CommitmentWithoutJournal(&'static str),
}

impl From<EvidenceError> for CoordinatorError {
    fn from(error: EvidenceError) -> Self {
        CoordinatorError::Evidence(error)
    }
}

impl From<StageError> for CoordinatorError {
    fn from(error: StageError) -> Self {
        Self::Stage(error)
    }
}

impl From<canonical_codec::CodecError> for CoordinatorError {
    fn from(error: canonical_codec::CodecError) -> Self {
        CoordinatorError::Schedule(format!("{}: {}", error.code, error.reason))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wait {
    SubmissionDeadline,
    SeedTargetBlock,
    Confirmations,
    ChallengeWindow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Finish {
    QualificationCommitted,
    Finalized,
    Cancelled,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    Sent(&'static str),
    Waiting(Wait),
    Finished(Finish),
}

pub struct Journal {
    path: PathBuf,
    pub value: Value,
}

impl Journal {
    pub fn open(path: impl Into<PathBuf>, season_id: u64) -> Result<Self, CoordinatorError> {
        let path = path.into();
        let value = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| CoordinatorError::Journal(e.to_string()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({"seasonId": season_id.to_string()}),
            Err(error) => return Err(CoordinatorError::Journal(error.to_string())),
        };
        if value["seasonId"] != json!(season_id.to_string()) {
            return Err(CoordinatorError::Journal("journal belongs to another Season".into()));
        }
        Ok(Self { path, value })
    }

    pub fn save(&self) -> Result<(), CoordinatorError> {
        let temp = self.path.with_extension("tmp");
        fs::write(&temp, self.value.to_string()).map_err(|e| CoordinatorError::Journal(e.to_string()))?;
        fs::rename(&temp, &self.path).map_err(|e| CoordinatorError::Journal(e.to_string()))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub struct Coordinator<C: ChainPort, E: MatchExecutor> {
    pub chain: C,
    pub executor: E,
    pub store: EvidenceStore,
    pub journal: Journal,
    pub plan: SeasonPlan,
}

fn typed(domain: &str, schema: &str, document: &Value) -> Result<String, CoordinatorError> {
    Ok(hex::encode(sha256_json(domain, schema, document.to_string().as_bytes())?))
}

/// Schedule rows as they appear on the wire: the derivation trace `seedInputs` is not part of the matrix.
pub fn wire_rows(rows: &[Value]) -> Vec<Value> {
    rows.iter()
        .map(|row| {
            let mut row = row.clone();
            row.as_object_mut().expect("schedule row").remove("seedInputs");
            row
        })
        .collect()
}

fn pretty(document: &Value) -> Vec<u8> {
    canonical_codec::canonicalize_json(document.to_string().as_bytes()).expect("a serde value is canonicalizable")
}

fn facts(view: &ChainView, caller: Role) -> Facts {
    Facts {
        state: view.state,
        caller,
        // The call lands in the next block.
        block: view.block + 1,
        timestamp: view.timestamp + 1,
        submission_deadline: view.submission_deadline,
        target_block: view.target_block,
        confirm_depth: view.confirm_depth,
        qualification_block: view.qualification.as_ref().map_or(0, |c| c.block),
        stage_deadline: view.stage_deadline,
        result_committed_at: view.results.as_ref().map_or(0, |c| c.timestamp),
        challenge_window: view.challenge_window,
        approved_participants: view.approved_participants,
        min_participants: view.min_participants,
        ranked: false,
    }
}

fn ledger_json(records: &[AttemptRecord]) -> Value {
    ledger_to_json(records)
}

impl<C: ChainPort, E: MatchExecutor> Coordinator<C, E> {
    pub fn new(chain: C, executor: E, store: EvidenceStore, journal: Journal, plan: SeasonPlan) -> Self {
        Self { chain, executor, store, journal, plan }
    }

    fn transact(&mut self, view: &ChainView, role: Role, call: Call, name: &'static str,
        payload: Option<Payload>) -> Result<Step, CoordinatorError> {
        // Early or late transitions are decided from the view before anything is sent.
        if let Err(refusal) = check(call, &facts(view, role)) {
            return Err(CoordinatorError::Refused { call: name, refusal });
        }
        self.chain.send(role, call, payload).map_err(|refusal| CoordinatorError::Refused { call: name, refusal })?;
        Ok(Step::Sent(name))
    }

    fn cancel(&mut self, view: &ChainView, role: Role, reason: Reason, evidence: Option<String>)
        -> Result<Step, CoordinatorError> {
        let call = Call::Cancel { reason, evidence_present: evidence.is_some() };
        let payload = evidence.map(Payload::CancelEvidence);
        self.transact(view, role, call, "cancel", payload)?;
        Ok(Step::Finished(Finish::Cancelled))
    }

    pub fn cancel_as_admin(&mut self, reason: Reason, files: &BTreeMap<String, Vec<u8>>)
        -> Result<Step, CoordinatorError> {
        let view = self.chain.view().map_err(CoordinatorError::Chain)?;
        self.bind_view(&view)?;
        let call = Call::Cancel { reason, evidence_present: !files.is_empty() };
        check(call, &facts(&view, Role::Admin))
            .map_err(|refusal| CoordinatorError::Refused { call: "cancel", refusal })?;
        let evidence = if files.is_empty() { None } else {
            Some(self.store.publish_versioned_bundle(files, self.version())?.0)
        };
        self.cancel(&view, Role::Admin, reason, evidence)
    }

    pub fn record_invalidity(&mut self, files: &BTreeMap<String, Vec<u8>>) -> Result<Step, CoordinatorError> {
        let view = self.chain.view().map_err(CoordinatorError::Chain)?;
        self.bind_view(&view)?;
        let call = Call::RecordInvalidity { evidence_present: !files.is_empty() };
        check(call, &facts(&view, Role::Admin))
            .map_err(|refusal| CoordinatorError::Refused { call: "recordInvalidity", refusal })?;
        let (digest, _) = self.store.publish_versioned_bundle(files, self.version())?;
        let view = self.chain.view().map_err(CoordinatorError::Chain)?;
        self.bind_view(&view)?;
        self.transact(&view, Role::Admin, call, "recordInvalidity", Some(Payload::InvalidityEvidence(digest)))
    }

    pub fn advance(&mut self) -> Result<Step, CoordinatorError> {
        let view = self.chain.view().map_err(CoordinatorError::Chain)?;
        self.bind_view(&view)?;
        match view.state {
            State::Created => self.transact(&view, Role::Admin, Call::OpenRegistration, "openRegistration", None),
            State::RegistrationOpen => self.registration(&view),
            State::SubmissionsClosed => self.transact(&view, Role::Admin, Call::Freeze, "freeze", None),
            State::Frozen => self.seed(&view),
            State::Seeded => {
                if view.block.saturating_add(1) < view.seed_finalized_block.saturating_add(view.confirm_depth) {
                    return Ok(Step::Waiting(Wait::Confirmations));
                }
                self.transact(&view, Role::Admin, Call::StartQualification, "startQualification", None)
            }
            State::Qualification => self.qualification(&view),
            State::QualificationCommitted => self.qualification_committed(&view),
            State::Final => self.final_stage(&view),
            State::ResultsCommitted => self.results_committed(&view),
            State::Finalized => {
                self.check_committed("qualification", view.qualification.as_ref())?;
                self.check_committed("final", view.results.as_ref())?;
                Ok(Step::Finished(Finish::Finalized))
            }
            State::Cancelled => Ok(Step::Finished(Finish::Cancelled)),
        }
    }

    fn bind_view(&mut self, view: &ChainView) -> Result<(), CoordinatorError> {
        if !view.exhibition || view.season_id != self.plan.season_id {
            return Err(CoordinatorError::Chain("expected the planned Exhibition Season".into()));
        }
        let chain = json!({"chainId": view.chain_id, "registryAddress": view.registry_address});
        let view_context = json!({"masterSeed": view.master_seed, "approved": view.approved,
            "policy": self.plan.policy, "baselines": self.plan.baselines, "version": self.version()});
        let seeded_context = raw_sha256_hex(&pretty(&view_context));
        if !self.journal.value["chain"].is_null() && self.journal.value["chain"] != chain {
            return Err(CoordinatorError::ReplacementRejected("chain"));
        }
        if !self.journal.value["seededContext"].is_null()
            && self.journal.value["seededContext"] != seeded_context {
            return Err(CoordinatorError::ReplacementRejected("seeded context"));
        }
        if self.journal.value["chain"].is_null()
            || (view.master_seed.is_some() && self.journal.value["seededContext"].is_null()) {
            self.journal.value["chain"] = chain;
            if view.master_seed.is_some() {
                self.journal.value["seededContext"] = json!(seeded_context);
            }
            self.journal.save()?;
        }
        Ok(())
    }

    fn registration(&mut self, view: &ChainView) -> Result<Step, CoordinatorError> {
        if let Some(call) = self.plan.intake.get(view.intake_applied) {
            self.chain.intake(call).map_err(CoordinatorError::Chain)?;
            return Ok(Step::Sent("intake"));
        }
        if facts(view, Role::Anyone).timestamp < view.submission_deadline {
            return Ok(Step::Waiting(Wait::SubmissionDeadline));
        }
        self.transact(view, Role::Anyone, Call::CloseSubmissions, "closeSubmissions", None)
    }

    fn seed(&mut self, view: &ChainView) -> Result<Step, CoordinatorError> {
        let next = view.block + 1;
        if next <= view.target_block {
            return Ok(Step::Waiting(Wait::SeedTargetBlock));
        }
        if next > view.target_block + crate::lifecycle::SEED_WINDOW {
            // The readable window is gone: the Season cannot be seeded. Anyone may cancel.
            return self.cancel(view, Role::Anyone, Reason::SeedWindowMissed, None);
        }
        self.transact(view, Role::Anyone, Call::FinalizeSeed, "finalizeSeed", None)
    }

    fn late(view: &ChainView) -> bool {
        view.timestamp + 1 > view.stage_deadline
    }

    fn baseline_set(&self) -> Value {
        json!({"schemaVersion": "0.8", "baselines": self.plan.baselines})
    }

    fn version(&self) -> &'static str {
        if self.plan.retail.is_some() { "0.9" } else { "0.8" }
    }

    fn schedule_document(&self, rows: Vec<Value>) -> Result<Value, CoordinatorError> {
        Ok(json!({"schemaVersion": "0.8", "seasonId": self.plan.season_id.to_string(),
            "schedulePolicySha256": typed("SCHEDULE_POLICY", "schedule-policy", &self.plan.policy)?,
            "schedulePolicyHashDomain": "AGENTCAPITAL_SCHEDULE_POLICY_V1", "matches": rows}))
    }

    fn schedule_rows(&self, op: &str, input: &Value) -> Result<Vec<Value>, CoordinatorError> {
        let schedule = match (&self.plan.retail, op) {
            (Some(retail), "qualification") => retail.qualification(input)?,
            (Some(retail), _) => retail.final_stage(input)?,
            (None, "qualification") => qualification_schedule(input)?,
            (None, _) => final_schedule(input)?,
        };
        Ok(schedule["matches"].as_array().expect("schedule rows").clone())
    }

    fn run_attempts(&mut self, stage: u8, rows: &[Value], records: &mut Vec<AttemptRecord>,
        files: &mut BTreeMap<String, Vec<u8>>) -> Result<Vec<Value>, CoordinatorError> {
        let context = json!({"chain": self.journal.value["chain"], "seasonId": self.journal.value["seasonId"],
            "seededContext": self.journal.value["seededContext"],
            "qualification": (stage == 1).then(|| &self.journal.value["qualification"])});
        let checkpoints = Checkpoints {
            directory: &self.journal.path().with_extension("attempts"),
            store: &self.store,
            context: &context,
        };
        checkpoints.run(&mut self.executor, stage, rows, records, files)
    }

    fn qualification(&mut self, view: &ChainView) -> Result<Step, CoordinatorError> {
        if Self::late(view) {
            return self.cancel(view, Role::Anyone, Reason::StageTimeout, None);
        }
        if self.journal.value["qualification"].is_null() {
            if let Some(step) = self.prepare_qualification(view)? {
                return Ok(step);
            }
        }
        // Execution takes time: the deadline is judged on a fresh view, never on the view from before the run.
        let fresh = self.chain.view().map_err(CoordinatorError::Chain)?;
        let view = &fresh;
        self.bind_view(view)?;
        if Self::late(view) {
            return self.cancel(view, Role::Anyone, Reason::StageTimeout, None);
        }
        let (digests, uri) = self.journaled_payload("qualification")?;
        let digests = digests.try_into().expect("four digests");
        self.transact(view, Role::Publisher, Call::CommitQualification, "commitQualification",
            Some(Payload::Qualification { digests, uri }))
    }

    /// Executes, assembles and journals the Qualification stage. `Some` means the stage ended early.
    fn prepare_qualification(&mut self, view: &ChainView) -> Result<Option<Step>, CoordinatorError> {
        if self.plan.policy["qualificationScenarios"] == "1" && view.approved.len() != 1 {
            return Err(CoordinatorError::Schedule("bounded Exhibition requires one approved Submission".into()));
        }
        let seed = view.master_seed.clone().ok_or_else(|| CoordinatorError::Chain("seed is not finalized".into()))?;
        let season = self.plan.season_id.to_string();
        let input = json!({"seasonId": season, "policy": self.plan.policy, "masterSeed": seed,
            "submissions": view.approved, "baselines": self.plan.baselines});
        let rows = self.schedule_rows("qualification", &input)?;
        let mut records = Vec::new();
        let mut attempt_files = BTreeMap::new();
        let selected = match self.run_attempts(0, &rows, &mut records, &mut attempt_files) {
            Ok(selected) => selected,
            Err(CoordinatorError::Stage(StageError::InfraRetryExhausted { stage, match_index })) => {
                return self.exhausted(stage, match_index, &records, attempt_files).map(Some);
            }
            Err(error) => return Err(error),
        };
        audit_ledger(0, rows.len(), &records).map_err(CoordinatorError::Ledger)?;
        let scoring = json!({"seasonId": season, "policy": self.plan.policy, "submissions": view.approved,
            "results": selected});
        let result = qualification_result(&scoring)?;
        let finalists = select_finalists(&scoring)?["finalists"].clone();
        let roster = final_roster(&json!({"seasonId": season, "finalists": finalists, "baselines": self.plan.baselines}))?;
        let final_input = json!({"policy": self.plan.policy, "masterSeed": seed, "roster": roster, "finalists": finalists});
        let final_rows = self.schedule_rows("final", &final_input)?;
        let matrix = json!({"schemaVersion": "0.8", "seasonId": season, "matches": wire_rows(&final_rows)});

        let result_digest = typed("STAGE_RESULT", "stage-result", &result)?;
        let roster_keccak = hex::encode(keccak256(encode_final_roster(&roster, &self.baseline_set())?));
        let matrix_digest = typed("SCHEDULE_MANIFEST", "final-matrix", &matrix)?;

        let mut files = self.chain.qualification_inputs().map_err(CoordinatorError::Chain)?;
        files.extend(attempt_files);
        files.insert("ledger/qualification-attempts.json".into(), pretty(&ledger_json(&records)));
        files.insert("stages/qualification-matrix.json".into(), pretty(&self.schedule_document(wire_rows(&rows))?));
        files.insert("stages/qualification-result.json".into(), pretty(&result));
        files.insert("stages/final-roster.json".into(), pretty(&roster));
        files.insert("stages/final-matrix.json".into(), pretty(&matrix));
        let (evidence_digest, manifest) = self.store.publish_versioned_bundle(&files, self.version())?;
        let uri = self.store.uri(&raw_sha256_hex(&manifest));

        self.journal.value["qualification"] = json!({
            "digests": {"result": result_digest, "finalRoster": roster_keccak, "finalMatrix": matrix_digest,
                "evidence": evidence_digest},
            "uri": uri,
        });
        self.journal.save()?;
        Ok(None)
    }

    /// Exhausted infrastructure retries are published as evidence and end the Season by cancellation.
    fn exhausted(&mut self, stage: u8, match_index: u32, records: &[AttemptRecord],
        mut files: BTreeMap<String, Vec<u8>>) -> Result<Step, CoordinatorError> {
        files.insert("ledger/exhausted-attempts.json".into(),
            pretty(&json!({"stage": stage, "exhaustedMatchIndex": match_index, "attempts": ledger_json(records)})));
        let (digest, _) = self.store.publish_bundle(&files)?;
        // The cancellation evidence is the typed Evidence Manifest digest of the retained attempts.
        let view = self.chain.view().map_err(CoordinatorError::Chain)?;
        self.bind_view(&view)?;
        self.cancel(&view, Role::Admin, Reason::InfraRetryExhausted, Some(digest))
    }

    fn journaled_digests(&self, stage: &str) -> Result<Vec<String>, CoordinatorError> {
        let record = &self.journal.value[stage];
        let keys: &[&str] = if stage == "qualification" {
            &["result", "finalRoster", "finalMatrix", "evidence"]
        } else {
            &["resultManifest", "evidence"]
        };
        keys.iter()
            .map(|k| record["digests"][k].as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or(CoordinatorError::CommitmentWithoutJournal(if stage == "qualification" { "qualification" } else { "final" }))
    }

    fn journaled_payload(&self, stage: &str) -> Result<(Vec<String>, String), CoordinatorError> {
        let digests = self.journaled_digests(stage)?;
        let uri = self.journal.value[stage]["uri"].as_str()
            .ok_or_else(|| CoordinatorError::Journal(format!("missing {stage} URI")))?;
        let manifest = self.store.retrieve_bundle_manifest(digests.last().expect("evidence digest"))?;
        if uri != self.store.uri(&raw_sha256_hex(&manifest)) {
            return Err(CoordinatorError::Journal(format!("wrong {stage} evidence URI")));
        }
        self.store.retrieve_bundle(digests.last().expect("evidence digest"))?;
        Ok((digests, uri.into()))
    }

    fn check_committed<'a>(&self, stage: &'static str, commitment: Option<&'a Commitment>)
        -> Result<&'a Commitment, CoordinatorError> {
        let commitment = commitment.ok_or_else(|| CoordinatorError::Chain(format!("missing {stage} commitment")))?;
        if commitment.digests != self.journaled_digests(stage)?
            || self.journal.value[stage]["uri"].as_str() != Some(commitment.uri.as_str()) {
            return Err(CoordinatorError::ReplacementRejected(stage));
        }
        self.journaled_payload(stage)?;
        Ok(commitment)
    }

    fn qualification_committed(&mut self, view: &ChainView) -> Result<Step, CoordinatorError> {
        let committed = self.check_committed("qualification", view.qualification.as_ref())?;
        if view.block + 1 < committed.block + view.confirm_depth {
            return Ok(Step::Waiting(Wait::Confirmations));
        }
        if self.plan.policy["qualificationScenarios"] == "1" {
            return Ok(Step::Finished(Finish::QualificationCommitted));
        }
        self.transact(view, Role::Publisher, Call::StartFinal, "startFinal", None)
    }

    fn final_stage(&mut self, view: &ChainView) -> Result<Step, CoordinatorError> {
        // A restart must still be bound to the committed Qualification artifacts.
        self.check_committed("qualification", view.qualification.as_ref())?;
        if Self::late(view) {
            return self.cancel(view, Role::Anyone, Reason::StageTimeout, None);
        }
        if self.journal.value["final"].is_null() {
            if let Some(step) = self.prepare_final(view)? {
                return Ok(step);
            }
        }
        let fresh = self.chain.view().map_err(CoordinatorError::Chain)?;
        let view = &fresh;
        self.bind_view(view)?;
        if Self::late(view) {
            return self.cancel(view, Role::Anyone, Reason::StageTimeout, None);
        }
        self.check_committed("qualification", view.qualification.as_ref())?;
        let (digests, uri) = self.journaled_payload("final")?;
        let digests: [String; 2] = digests.try_into().expect("two digests");
        self.transact(view, Role::Publisher, Call::CommitResults, "commitResults", Some(Payload::Results { digests, uri }))
    }

    fn prepare_final(&mut self, view: &ChainView) -> Result<Option<Step>, CoordinatorError> {
        let season = self.plan.season_id.to_string();
        let seed = view.master_seed.clone().ok_or_else(|| CoordinatorError::Chain("seed is not finalized".into()))?;
        let q = self.journal.value["qualification"].clone();
        let evidence = self.journaled_digests("qualification")?;
        let mut files = self.store.retrieve_bundle(&evidence[3])?;
        let roster = canonical_codec::parse_json(files.get("stages/final-roster.json").ok_or_else(|| {
            EvidenceError::Missing("stages/final-roster.json".into())
        })?)?;
        if hex::encode(keccak256(encode_final_roster(&roster, &self.baseline_set())?)) != evidence[1] {
            return Err(CoordinatorError::ReplacementRejected("finalRoster"));
        }
        let finalists: Vec<_> = roster["entrants"].as_array().expect("validated Final roster").iter()
            .filter(|row| row["kind"] == "0")
            .map(|row| view.approved.iter().find(|approved| approved["participantId"] == row["participantId"]
                && approved["slot"] == row["slot"] && approved["artifactSha256"] == row["artifactSha256"]).cloned()
                .ok_or(CoordinatorError::ReplacementRejected("finalist")))
            .collect::<Result<_, _>>()?;
        let input = json!({"policy": self.plan.policy, "masterSeed": seed, "roster": roster, "finalists": finalists});
        let rows = self.schedule_rows("final", &input)?;
        let matrix = json!({"schemaVersion": "0.8", "seasonId": season, "matches": wire_rows(&rows)});
        // Regenerating the matrix must reproduce the committed digest; anything else is a replacement.
        if typed("SCHEDULE_MANIFEST", "final-matrix", &matrix)? != q["digests"]["finalMatrix"].as_str().unwrap_or_default() {
            return Err(CoordinatorError::ReplacementRejected("finalMatrix"));
        }
        let mut records = Vec::new();
        let mut attempt_files = BTreeMap::new();
        let selected = match self.run_attempts(1, &rows, &mut records, &mut attempt_files) {
            Ok(selected) => selected,
            Err(CoordinatorError::Stage(StageError::InfraRetryExhausted { stage, match_index })) => {
                return self.exhausted(stage, match_index, &records, attempt_files).map(Some);
            }
            Err(error) => return Err(error),
        };
        audit_ledger(1, rows.len(), &records).map_err(CoordinatorError::Ledger)?;
        let ranking = rank_final(&json!({"policy": self.plan.policy, "roster": roster, "submissions": finalists,
            "results": selected}))?;
        let final_digest = typed("STAGE_RESULT", "stage-result", &ranking)?;
        let manifest = json!({"schemaVersion": self.version(), "seasonId": season,
            "qualificationResultSha256": q["digests"]["result"], "finalRosterKeccak256": q["digests"]["finalRoster"],
            "finalMatrixSha256": q["digests"]["finalMatrix"], "finalResultSha256": final_digest});
        let manifest_digest = if self.version() == "0.9" {
            hex::encode(sha256_json::retail("RESULT_MANIFEST", "result-manifest", &pretty(&manifest), "0.9")?)
        } else {
            typed("RESULT_MANIFEST", "result-manifest", &manifest)?
        };

        // Final evidence carries every Qualification file and the exact Qualification Evidence Manifest.
        let binding = self.store.retrieve_bundle_manifest(&evidence[3])?;
        let qualification = canonical_codec::parse_json(files.get("stages/qualification-matrix.json").ok_or_else(|| {
            EvidenceError::Missing("stages/qualification-matrix.json".into())
        })?)?;
        let mut combined = qualification["matches"].as_array().ok_or_else(|| {
            CoordinatorError::Schedule("Qualification schedule missing Match rows".into())
        })?.clone();
        combined.extend(wire_rows(&rows));
        files.insert("stages/qualification-evidence-manifest.json".into(), binding);
        files.extend(attempt_files);
        files.insert("ledger/final-attempts.json".into(), pretty(&ledger_json(&records)));
        files.insert("stages/final-result.json".into(), pretty(&ranking));
        files.insert("stages/result-manifest.json".into(), pretty(&manifest));
        files.insert("schedule-manifest.json".into(), pretty(&self.schedule_document(combined)?));
        let (evidence_digest, manifest_bytes) = self.store.publish_versioned_bundle(&files, self.version())?;
        let uri = self.store.uri(&raw_sha256_hex(&manifest_bytes));
        self.journal.value["final"] = json!({
            "digests": {"resultManifest": manifest_digest, "evidence": evidence_digest},
            "uri": uri,
        });
        self.journal.save()?;
        Ok(None)
    }

    fn results_committed(&mut self, view: &ChainView) -> Result<Step, CoordinatorError> {
        self.check_committed("qualification", view.qualification.as_ref())?;
        let committed = self.check_committed("final", view.results.as_ref())?;
        if facts(view, Role::Anyone).timestamp < committed.timestamp + view.challenge_window {
            return Ok(Step::Waiting(Wait::ChallengeWindow));
        }
        if view.block.saturating_add(1) < committed.block.saturating_add(view.confirm_depth) {
            return Ok(Step::Waiting(Wait::Confirmations));
        }
        self.transact(view, Role::Anyone, Call::Finalize, "finalize", None)
    }
}
