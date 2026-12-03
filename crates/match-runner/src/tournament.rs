//! Local P20 Exhibition bridge. The RPC driver supplies independently read registry facts and
//! submits the coordinator's publisher intent on the same disposable chain.
use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::Path,
};

use serde_json::{Value, json};
use tournament_runner::{
    attempts::{AttemptOutcome, MatchExecutor, StageError},
    coordinator::{self, ChainPort, ChainView, Commitment, Coordinator, Finish, IntakeCall, Journal, Payload, SeasonPlan, Step},
    evidence::EvidenceStore,
    lifecycle::{Call, Refusal, Role, State},
    schedule::RetailSchedule,
};

use crate::{
    Economy, Result, RunDefinition, RunOutcome, RunnerError, agent_command,
    chain::ChainEvidence, evidence::{self, Files}, play::{self, MatchSetup},
    prepare_season, season::{self, Season}, util::{canon, dec, raw_sha, validated}, write_run,
};

struct LocalChain {
    view: ChainView,
    files: Files,
    commit: Option<([String; 4], String)>,
}

impl ChainPort for LocalChain {
    fn view(&mut self) -> std::result::Result<ChainView, String> {
        Ok(self.view.clone())
    }

    fn intake(&mut self, _: &IntakeCall) -> std::result::Result<(), String> {
        Err("the bounded bridge starts after registration and seeding".into())
    }

    fn send(&mut self, caller: Role, call: Call, payload: Option<Payload>) -> std::result::Result<(), Refusal> {
        match (caller, call, payload) {
            (Role::Publisher, Call::CommitQualification, Some(Payload::Qualification { digests, uri })) => {
                self.commit = Some((digests, uri));
                Ok(())
            }
            _ => Err(Refusal::InvalidState),
        }
    }

    fn qualification_inputs(&mut self) -> std::result::Result<Files, String> {
        Ok(std::mem::take(&mut self.files))
    }
}

struct NativeAttempts<'a> {
    season: &'a Season,
    expected: Vec<Value>,
    executable: &'a Path,
    bindings: BTreeMap<String, String>,
    capture_delivered: bool,
    latest: Option<(usize, u32, Files)>,
    summaries: Vec<Value>,
    delivered: Vec<(usize, play::Delivered)>,
}

impl NativeAttempts<'_> {
    fn play(&mut self, row: &Value, attempt: u32) -> Result<AttemptOutcome> {
        let index: usize = uint(row, "matchIndex")?;
        let row = coordinator::wire_rows(std::slice::from_ref(row)).pop().expect("one row");
        if self.expected.get(index) != Some(&row) || !(1..=3).contains(&attempt) {
            return Err(RunnerError::new("MATCH_BINDING", "attempt differs from the anchored Qualification schedule"));
        }
        let executable_sha = raw_sha(&fs::read(self.executable)?);
        let seats = row["seats"].as_array().expect("bound ordered Seats");
        if seats.iter().any(|seat| {
            self.bindings.get(text(seat, "artifactSha256")).map(String::as_str) != Some(&executable_sha)
        }) {
            return Err(RunnerError::new("MATCH_BINDING", "a Seat executable differs from its Artifact provenance"));
        }
        let commands = seats.iter().map(|_| agent_command(self.executable, None)).collect();
        let rules = &self.season.ruleset;
        let genesis = play::retail_genesis_sha(rules, text(&row, "scenarioSeed"), uint(&row, "tierId")?)?;
        let mut manifest = row;
        for (field, value) in [
            ("schemaVersion", json!("0.9")), ("seasonId", self.season.season["seasonId"].clone()),
            ("attempt", dec(attempt)), ("rulesetSha256", json!(self.season.ruleset_sha256)),
            ("runtimeConfigurationSha256", json!(self.season.runtime_sha256)), ("genesisStateSha256", json!(genesis)),
        ] {
            manifest[field] = value;
        }
        let folder = format!("matches/0-{index}/attempt-{attempt}");
        let played = match play::play(MatchSetup { rules, manifest: &manifest, commands, capture_delivered: self.capture_delivered }) {
            Ok(played) => played,
            Err(error) if error.code == "HOST_RESOURCE_EXHAUSTION" => {
                self.latest = Some((index, attempt, evidence::retail_voided_attempt(&manifest, error.code)?));
                return Ok(AttemptOutcome::InfraVoid(error.code.into()));
            }
            Err(error) => return Err(error),
        };
        let terminal: Vec<_> = played.final_marks.iter().zip(played.seats.iter()).map(|(mark, process)| {
            let state = &played.final_state["seats"][process.seat];
            json!({"seatId": dec(process.seat), "pid": process.pid, "profitMgc": mark["profitMgc"],
                "attempts": state["attemptsUsed"], "status": state["status"],
                "failure": process.failure_evidence.as_ref().map(evidence::failure_summary)})
        }).collect();
        let evaluated = &terminal[0];
        let result = json!({"stage": "0", "matchIndex": dec(index), "seatId": evaluated["seatId"],
            "profitMgc": evaluated["profitMgc"], "attempts": evaluated["attempts"]});
        self.latest = Some((index, attempt, evidence::match_files(&folder, &manifest, &played, true)?));
        self.delivered.extend(played.delivered.into_iter().map(|frame| (index, frame)));
        self.summaries.push(json!({"matchIndex": dec(index), "attempt": dec(attempt), "seats": terminal}));
        Ok(AttemptOutcome::Completed(result))
    }
}

impl MatchExecutor for NativeAttempts<'_> {
    fn execute(&mut self, row: &Value, attempt: u32) -> std::result::Result<AttemptOutcome, StageError> {
        self.latest = None;
        self.play(row, attempt).map_err(|error| StageError::Execution(error.to_string()))
    }

    fn evidence(&self, stage: u8, index: u32, attempt: u32) -> Vec<(String, Vec<u8>)> {
        let Some((latest_index, latest_attempt, files)) = &self.latest else { return Vec::new() };
        if (stage, index as usize, attempt) != (0, *latest_index, *latest_attempt) {
            return Vec::new();
        }
        files.iter().map(|(path, bytes)| (path.rsplit('/').next().expect("file name").into(), bytes.clone())).collect()
    }
}

fn text<'a>(document: &'a Value, field: &str) -> &'a str {
    document[field].as_str().unwrap_or_default()
}

fn uint<T: std::str::FromStr>(document: &Value, field: &str) -> Result<T> {
    Ok(canonical_codec::parse_unsigned(text(document, field))?)
}

fn coord_error(error: impl std::fmt::Debug) -> RunnerError {
    RunnerError::new("EXHIBITION_COORDINATOR", format!("{error:?}"))
}

/// Play the three Qualification Matches, or retrieve the same journaled evidence after the
/// publisher committed it. The caller owns RPC access and sends the returned intent.
pub fn coordinate_qualification(definition: &RunDefinition, chain_bytes: &[u8], out: &Path) -> Result<Value> {
    let chain = ChainEvidence::read(chain_bytes)?;
    let facts = chain.document();
    let state = State::from_name(text(facts, "lifecycleState")).expect("validated Qualification state");
    if definition.economy != Economy::V09 || facts["season"]["chainId"] != "31337" || !definition.faults.is_empty() {
        return Err(RunnerError::new("EXHIBITION_SCOPE", "expected retail Qualification on disposable Anvil (chain 31337)"));
    }
    // Keep the same input image open through preparation and execution. On Windows deny write and delete sharing.
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let _image = options.open(&definition.agent_exe)?;
    let (season, _) = prepare_season(definition, Some(&chain))?;
    let config = &facts["season"]["config"];
    let qualification = &facts["qualificationCommitment"];
    let keys = ["qualificationResultSha256", "finalRosterKeccak256", "finalMatrixSha256", "evidenceManifestSha256"];
    let commitment = if qualification.is_null() {
        None
    } else {
        Some(Commitment {
            digests: keys.iter().map(|key| text(qualification, key).to_owned()).collect(),
            uri: text(qualification, "uri").to_owned(),
            block: uint(qualification, "blockNumber")?,
            timestamp: uint(qualification, "committedAt")?,
        })
    };
    let season_id = uint(&facts["season"], "seasonId")?;
    let started_at: u64 = uint(facts, "qualificationStartedAt")?;
    let stage_deadline = started_at.checked_add(uint(config, "qualificationDuration")?)
        .ok_or_else(|| RunnerError::new("EXHIBITION_SCOPE", "Qualification deadline exceeds u64"))?;
    let block = commitment.as_ref().map(|value| value.block).unwrap_or(uint(facts, "qualificationStartedBlock")?);
    let timestamp = commitment.as_ref().map(|value| value.timestamp).unwrap_or(started_at);
    let view = ChainView {
        chain_id: text(&facts["season"], "chainId").into(), registry_address: text(&facts["season"], "registryAddress").into(),
        season_id, exhibition: true, state, block, timestamp, target_block: uint(&facts["season"], "targetBlock")?,
        seed_finalized_block: uint(facts, "seedFinalizedBlock")?, finalized_block: None,
        submission_deadline: uint(config, "submissionDeadline")?, confirm_depth: uint(config, "confirmDepth")?,
        stage_deadline, challenge_window: uint(config, "challengeWindow")?,
        min_participants: 1, approved_participants: 1,
        master_seed: Some(text(&facts["season"], "masterSeed").into()),
        approved: facts["roster"].as_array().expect("validated roster").clone(), qualification: commitment,
        results: None, intake_applied: 0, invalidity_recorded: false,
    };
    let expected = season.qualification_plan()?;
    let mut bindings = BTreeMap::new();
    for seat in expected[0]["seats"].as_array().expect("bound ordered Seats") {
        let artifact = text(seat, "artifactSha256");
        let path = format!("builds/{artifact}/native-build-provenance.json");
        let provenance = canonical_codec::parse_json(&season.files[&path])?;
        bindings.insert(artifact.to_owned(), text(&provenance, "executableSha256").to_owned());
    }
    let executor = NativeAttempts { season: &season, expected, executable: &definition.agent_exe, bindings,
        capture_delivered: definition.capture_delivered, latest: None, summaries: Vec::new(), delivered: Vec::new() };
    let mut files = if state == State::Qualification { season.files.clone() } else { Files::new() };
    if state == State::Qualification {
        files.insert("chain/receipts.json".into(), canon(&validated("receipts", &season::receipts(facts))?)?);
    }
    let plan = SeasonPlan { season_id, policy: season.policy.clone(), baselines: season.baselines["baselines"].clone(),
        intake: Vec::new(), retail: Some(RetailSchedule::new(&canon(&season.ruleset)?, &season.ruleset_sha256)?) };
    let store = EvidenceStore::open(out.join("evidence-store")).map_err(coord_error)?;
    let journal = Journal::open(out.join("journal.json"), season_id).map_err(coord_error)?;
    let mut coordinator = Coordinator::new(LocalChain { view, files, commit: None }, executor, store, journal, plan);
    match coordinator.advance().map_err(coord_error)? {
        Step::Sent("commitQualification") => {
            let (digests, uri) = coordinator.chain.commit.take().expect("publisher intent");
            let inputs = keys.into_iter().zip(digests.iter()).map(|(key, digest)| (key.to_owned(), json!(digest))).collect();
            let summary = json!({"qualificationInputs": crate::chain::publisher_inputs(&Value::Object(inputs), &uri),
                "matches": coordinator.executor.summaries, "economyVersion": "0.9"});
            let mut files = coordinator.store.retrieve_bundle(&digests[3]).map_err(coord_error)?;
            files.insert("stages/qualification-evidence-manifest.json".into(),
                coordinator.store.retrieve_bundle_manifest(&digests[3]).map_err(coord_error)?);
            write_run(out, &RunOutcome { files, chain: facts.clone(), summary: summary.clone(), delivered: coordinator.executor.delivered })?;
            Ok(summary)
        }
        Step::Finished(Finish::QualificationCommitted) => {
            let digest = text(qualification, "evidenceManifestSha256");
            let mut files = coordinator.store.retrieve_bundle(digest).map_err(coord_error)?;
            files.insert("stages/qualification-evidence-manifest.json".into(),
                coordinator.store.retrieve_bundle_manifest(digest).map_err(coord_error)?);
            let summary = json!({"economyVersion": "0.9", "scope": "QUALIFICATION_ONLY", "matches": []});
            write_run(out, &RunOutcome { files, chain: facts.clone(), summary: summary.clone(), delivered: Vec::new() })?;
            Ok(summary)
        }
        other => Err(coord_error(other)),
    }
}
