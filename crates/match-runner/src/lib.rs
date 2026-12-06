//! Match runner: plays one native-Agent Match from the committed Ruleset and records evidence the
//! independent verifier accepts and the replay viewer can play.
//!
//! Interface: [`run`] (define, play, assemble), [`write_run`] (lay out the evidence bundle),
//! [`verification_request`] (the verifier's input envelope for a written run) and [`to_replay`]
//! (replay-viewer input from a written run plus its verification report). The verifier is a
//! separate program; this crate never links it.

pub mod agreement;
mod chain;
mod evidence;
pub mod offline;
pub mod coordinator;
mod play;
mod replay;
#[cfg(test)]
mod retail_export_tests;
mod scenario;
mod retail_scenario;
#[cfg(test)]
mod retail_scenario_tests;
mod season;
mod state;
mod tournament;
mod util;
#[cfg(test)]
mod observation_agreement;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use agent_runtime::process::AgentCommand;
use canonical_codec as codec;
use serde_json::{Value, json};

pub use agreement::four_way_agreement;
pub use evidence::{match_files, trace as match_trace};
pub use play::{Delivered, MatchSetup, Played, RealStep, SeatReport, play, play_with, retail_genesis_sha};
pub use replay::{local::{CALIBRATION_REPORT_PATH, to_replay_local}, retail::to_replay_retail, to_replay};
pub use retail_scenario::RetailScenario;
pub use tournament::coordinate_qualification;
pub use util::{Result, RunnerError};

pub use evidence::Files;
use util::{canon, dec, num, typed, validated};

/// The committed candidate Ruleset (Schema Revision 4), as shipped in the repository fixtures.
pub const COMMITTED_RULESET: &str =
    include_str!("../../../tests/schema/fixtures/valid/ruleset--candidate.json");

/// The approved retail 0.9 Ruleset (P20, UNCALIBRATED), as frozen in the B0 golden package.
pub const RETAIL_RULESET: &str = include_str!("../../../fixtures/golden/retail/ruleset-0.9.p20.json");

/// The economy version of a run. It is chosen by the trusted host (the committed Ruleset and an explicit
/// anchor), never read from chain evidence or from an Artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Economy {
    V08,
    V09,
}

impl Economy {
    pub fn tag(self) -> &'static str {
        match self {
            Self::V08 => "0.8",
            Self::V09 => "0.9",
        }
    }

    pub fn parse(tag: &str) -> Result<Self> {
        match tag {
            "0.8" => Ok(Self::V08),
            "0.9" => Ok(Self::V09),
            _ => Err(RunnerError::new("ECONOMY_VERSION_MISMATCH", format!("unsupported economy version {tag:?}"))),
        }
    }
}

const ROLE_BY_SEAT_MOD: [&str; 3] = ["Producer", "Manufacturer", "Trader"];

/// Everything a run needs.
pub struct RunDefinition {
    pub ruleset: Value,
    /// The host's anchor. The Ruleset must carry the same `schemaVersion`.
    pub economy: Economy,
    /// Selects the synthetic target block hash, hence the Master seed and every Scenario seed.
    pub scenario: u32,
    pub agent_exe: PathBuf,
    /// Test-only fault injection per Seat, passed to the Agent as `AGENTCAPITAL_TEST_FAULT`.
    pub faults: BTreeMap<usize, String>,
    /// Record the exact Observation bytes written to every Agent pipe (requires the `delivered-capture` build).
    pub capture_delivered: bool,
}

impl RunDefinition {
    pub fn committed(agent_exe: impl Into<PathBuf>) -> Result<Self> {
        Ok(Self {
            ruleset: serde_json::from_str(COMMITTED_RULESET)?, economy: Economy::V08, scenario: 0,
            agent_exe: agent_exe.into(), faults: BTreeMap::new(), capture_delivered: false,
        })
    }

    /// A retail 0.9 run under the approved P20 Ruleset.
    pub fn retail(agent_exe: impl Into<PathBuf>) -> Result<Self> {
        Ok(Self {
            ruleset: serde_json::from_str(RETAIL_RULESET)?, economy: Economy::V09, scenario: 0,
            agent_exe: agent_exe.into(), faults: BTreeMap::new(), capture_delivered: false,
        })
    }
}

/// The finished run: evidence files by bundle-relative path, chain evidence and a human summary.
pub struct RunOutcome {
    pub files: Files,
    pub chain: Value,
    pub summary: Value,
    /// `(match index, frame)` for every Observation written to a pipe, when capture was requested.
    pub delivered: Vec<(usize, Delivered)>,
}

fn rustc_facts(exe: &Path) -> season::BuildFacts {
    let output = Command::new("rustc").arg("-vV").output().ok()
        .and_then(|output| String::from_utf8(output.stdout).ok()).unwrap_or_default();
    let field = |name: &str| output.lines().find_map(|line| line.strip_prefix(name)).map(|text| text.trim().to_owned());
    let normalized = exe.to_string_lossy().replace('\\', "/");
    season::BuildFacts {
        compiler_version: field("release: ").map(|release| format!("rustc {release}")).unwrap_or_else(|| "rustc unknown".into()),
        target: field("host: ").unwrap_or_else(|| format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)),
        profile: if normalized.contains("/release/") { "release" } else { "debug" }.into(),
    }
}

fn agent_command(exe: &Path, fault: Option<&String>) -> AgentCommand {
    let mut command = AgentCommand::new(exe);
    if cfg!(windows) {
        command = command.inherit_env("SystemRoot");
    }
    if let Some(fault) = fault {
        command = command.env("AGENTCAPITAL_TEST_FAULT", fault);
    }
    command
}

fn event_counts(events: &[Value]) -> Value {
    let mut counts: BTreeMap<&str, u64> = BTreeMap::new();
    for event in events {
        *counts.entry(event["type"].as_str().unwrap_or("?")).or_default() += 1;
    }
    json!(counts)
}

/// Play every scheduled Match with real Agent processes and assemble the complete bundle.
pub fn run(definition: &RunDefinition) -> Result<RunOutcome> {
    run_inner(definition, None)
}

/// Play Qualification against separately supplied registry facts. An unpublished stage emits
/// publisher inputs. A published stage must match those four digests before returning a bundle.
pub fn run_from_chain(definition: &RunDefinition, bytes: &[u8]) -> Result<RunOutcome> {
    let chain = chain::ChainEvidence::read(bytes)?;
    run_inner(definition, Some(&chain))
}

/// Produce the input commitments and Submission identities needed before the registry can seed.
pub fn season_inputs(definition: &RunDefinition) -> Result<Value> {
    prepare_season(definition, None)?.0.registry_inputs()
}

fn prepare_season(definition: &RunDefinition, chain: Option<&chain::ChainEvidence>) -> Result<(season::Season, String)> {
    let exe_bytes = std::fs::read(&definition.agent_exe)?;
    let exe_name = definition.agent_exe.file_name().and_then(|name| name.to_str())
        .ok_or_else(|| RunnerError::new("SETUP", "the Agent path has no file name"))?.to_owned();
    let facts = rustc_facts(&definition.agent_exe);
    if definition.ruleset["schemaVersion"] != definition.economy.tag() {
        return Err(RunnerError::new("ECONOMY_VERSION_MISMATCH", format!(
            "the host anchored economy {} but the Ruleset is tagged {}", definition.economy.tag(),
            definition.ruleset["schemaVersion"])));
    }
    let season = season::build(&definition.ruleset, definition.scenario, &exe_name, &exe_bytes, &facts, chain,
        definition.economy)?;
    Ok((season, exe_name))
}

fn run_inner(definition: &RunDefinition, imported_chain: Option<&chain::ChainEvidence>) -> Result<RunOutcome> {
    let (season, exe_name) = prepare_season(definition, imported_chain)?;
    let starting_cash = num(&season.ruleset["match"]["startingCashMgc"])?;
    let retail = season.economy == Economy::V09;

    let mut files = season.files.clone();
    let plan = season.qualification_plan()?;
    let mut profits = BTreeMap::new();
    let mut summaries = Vec::new();
    let mut delivered = Vec::new();
    for (index, row) in plan.iter().enumerate() {
        let tier = num(&row["tierId"])? as u8;
        let genesis = if retail {
            play::retail_genesis_sha(&season.ruleset, row["scenarioSeed"].as_str().unwrap_or_default(), tier)?
        } else {
            typed("game-state", "STATE", &state::genesis(&season.ruleset, tier, 0)?)?
        };
        let mut manifest = row.clone();
        for (key, value) in [("schemaVersion", json!(season.economy.tag())), ("seasonId", season.season["seasonId"].clone()),
            ("attempt", json!("1")), ("rulesetSha256", json!(season.ruleset_sha256)),
            ("runtimeConfigurationSha256", json!(season.runtime_sha256)), ("genesisStateSha256", json!(genesis))] {
            manifest[key] = value;
        }
        let commands = (0..6).map(|seat| agent_command(&definition.agent_exe, definition.faults.get(&seat))).collect();
        let played = play::play(play::MatchSetup {
            rules: &season.ruleset, manifest: &manifest, commands, capture_delivered: definition.capture_delivered,
        })?;
        debug_assert_eq!(played.genesis_sha256, genesis);
        delivered.extend(played.delivered.iter().cloned().map(|frame| (index, frame)));
        files.extend(evidence::match_files(&evidence::match_folder(0, index), &manifest, &played, retail)?);

        let mark = &played.final_marks[0];
        let profit: i128 = mark["profitMgc"].as_str().unwrap_or("0").parse()
            .map_err(|_| RunnerError::new("SCHEMA", "profitMgc"))?;
        profits.insert(tier, (profit, num(&played.final_state["seats"][0]["attemptsUsed"])?));
        summaries.push(json!({
            "matchIndex": dec(index), "tierId": dec(tier), "scenarioSeed": manifest["scenarioSeed"],
            "startingCashMgc": dec(starting_cash),
            "seats": played.seats.iter().map(|seat| json!({
                "seat": seat.seat, "role": ROLE_BY_SEAT_MOD[seat.seat % 3], "pid": seat.pid,
                "finalStatus": if retail {
                    played.final_state["seats"][seat.seat]["status"].as_str().expect("validated retail Seat status")
                } else {
                    seat.final_status.as_str()
                },
                "failure": seat.failure_evidence.as_ref().map(|failure| failure.code),
                "failureTurn": seat.failure_evidence.as_ref().map(|failure| failure.turn),
                "failureEvidence": seat.failure_evidence.as_ref().map(evidence::failure_summary),
                "acceptedFrames": seat.accepted_frames, "exitCode": seat.exit_code, "killedByHost": seat.killed,
            })).collect::<Vec<_>>(),
            "scores": played.final_marks,
            "eventCounts": event_counts(&played.events),
            "evidenceGaps": played.gaps,
        }));
    }

    // Stage documents, anchored by the chain's Qualification commitment.
    let result = season.qualification_result(&profits)?;
    let (final_roster, final_matrix, _) = season.final_stage()?;
    let matrix = validated("schedule-manifest", &json!({
        "schemaVersion": "0.8", "seasonId": season.season["seasonId"],
        "schedulePolicySha256": season.season["schedulePolicySha256"],
        "schedulePolicyHashDomain": "AGENTCAPITAL_SCHEDULE_POLICY_V1", "matches": plan,
    }))?;
    files.insert("stages/qualification-matrix.json".into(), canon(&matrix)?);
    files.insert("stages/qualification-result.json".into(), canon(&result)?);
    files.insert("stages/final-roster.json".into(), canon(&final_roster)?);
    files.insert("stages/final-matrix.json".into(), canon(&final_matrix)?);
    let synthetic = imported_chain.is_none().then(|| season.chain(Value::Null));
    let chain_facts = imported_chain.map(chain::ChainEvidence::document).or(synthetic.as_ref()).expect("Season has chain facts");
    files.insert("chain/receipts.json".into(), canon(&validated("receipts", &season::receipts(chain_facts))?)?);

    let manifest = evidence::evidence_manifest(&files, season.external.clone(), retail)?;
    let final_roster_keccak = codec::keccak256(codec::encode_final_roster(&final_roster, &season.baselines)?);
    let mut qualification = json!({
        "qualificationResultSha256": typed("stage-result", "STAGE_RESULT", &result)?,
        "finalRosterKeccak256": hex::encode(final_roster_keccak),
        "finalMatrixSha256": typed("final-matrix", "SCHEDULE_MANIFEST", &final_matrix)?,
        "evidenceManifestSha256": util::typed_for(retail, "evidence-manifest", "EVIDENCE_MANIFEST", &manifest)?,
    });
    let uri = chain_facts["qualificationCommitment"]["uri"].as_str().unwrap_or(chain::QUALIFICATION_URI);
    let qualification_inputs = chain::publisher_inputs(&qualification, uri);
    let (chain, note) = if let Some(imported) = imported_chain {
        imported.verify_qualification(&qualification)?;
        let note = if chain_facts["qualificationCommitment"].is_null() {
            "Local EXHIBITION Qualification draft. The registry commitment is pending."
        } else {
            "Local EXHIBITION Qualification bundle built from supplied registry facts and published commitments."
        };
        (chain_facts.clone(), note)
    } else {
        qualification["blockNumber"] = dec(33);
        qualification["committedAt"] = dec(410);
        qualification["uri"] = json!(uri);
        (validated("chain-evidence", &season.chain(qualification))?,
            "Season and chain facts are synthetic and local; only the Matches are executed.")
    };
    files.insert("stages/qualification-evidence-manifest.json".into(), canon(&manifest)?);

    let mut summary = json!({
        "scenario": definition.scenario, "agentBinary": exe_name, "matches": summaries,
        "qualificationInputs": qualification_inputs, "note": note,
    });
    if retail {
        summary["economyVersion"] = json!(season.economy.tag());
    }
    Ok(RunOutcome { files, chain, summary, delivered })
}

/// Lay a run out as `<out>/bundle/**`, `<out>/chain-evidence.json` and `<out>/run-summary.json`.
/// Bundle and chain bytes are a pure function of the definition and the Agent executable; the
/// summary carries the non-deterministic process ids and stays outside the bundle.
pub fn write_run(out: &Path, outcome: &RunOutcome) -> Result<()> {
    for (path, bytes) in &outcome.files {
        let target = out.join("bundle").join(path);
        std::fs::create_dir_all(target.parent().expect("bundle files have a parent"))?;
        std::fs::write(target, bytes)?;
    }
    std::fs::write(out.join("chain-evidence.json"), canon(&outcome.chain)?)?;
    std::fs::write(out.join("run-summary.json"), serde_json::to_vec_pretty(&outcome.summary)?)?;
    if !outcome.delivered.is_empty() {
        std::fs::write(out.join("delivered-observations.jsonl"), delivered_lines(&outcome.delivered)?)?;
    }
    Ok(())
}

/// One line per Observation frame written to a live Agent pipe; `frame` is the exact UTF-8 JSON text.
pub(crate) fn delivered_lines(delivered: &[(usize, Delivered)]) -> Result<Vec<u8>> {
    let mut lines = Vec::new();
    for (index, frame) in delivered {
        let text = std::str::from_utf8(&frame.bytes)
            .map_err(|_| RunnerError::new("SETUP", "a delivered frame is not UTF-8"))?;
        lines.extend(serde_json::to_vec(&json!({"match": dec(index), "turn": dec(frame.turn),
            "seat": dec(frame.seat), "frameSha256": util::raw_sha(&frame.bytes), "frame": text}))?);
        lines.push(10u8);
    }
    Ok(lines)
}

fn read_tree(root: &Path, dir: &Path, files: &mut Files) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            read_tree(root, &path, files)?;
        } else {
            let relative = path.strip_prefix(root).expect("under root").to_string_lossy().replace('\\', "/");
            files.insert(relative, std::fs::read(&path)?);
        }
    }
    Ok(())
}

pub(crate) fn read_bundle(run_dir: &Path) -> Result<Files> {
    let mut files = Files::new();
    let root = run_dir.join("bundle");
    read_tree(&root, &root, &mut files)?;
    Ok(files)
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let word = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for shift in [18, 12, 6, 0] {
            out.push(ALPHABET[(word >> shift & 63) as usize] as char);
        }
        let padding = 3 - chunk.len();
        for _ in 0..padding {
            out.pop();
        }
        out.push_str(&"=".repeat(padding));
    }
    out
}

/// The verifier's `verifyEvidence` request for a written run.
pub fn verification_request(run_dir: &Path) -> Result<Value> {
    let bundle: serde_json::Map<String, Value> = read_bundle(run_dir)?.into_iter()
        .map(|(path, bytes)| (path, Value::String(base64(&bytes)))).collect();
    let chain = codec::parse_json(&std::fs::read(run_dir.join("chain-evidence.json"))?)?;
    let retail = codec::parse_json(&std::fs::read(run_dir.join("bundle/ruleset.json"))?)?["schemaVersion"] == "0.9";
    Ok(json!({"schemaVersion": if retail { "0.9" } else { "0.8" }, "op": "verifyEvidence",
        "input": {"bundle": bundle, "chain": chain}}))
}

/// Retail replay for one Match of a retail `run` bundle, anchored to that run's own evidence manifest.
///
/// The manifest digest is derived from the same bundle, so this is an exhibition export: it proves internal
/// consistency of the run and the supplied independent verification report, not an externally authenticated
/// Season commitment. The caller supplies the verifier's report; this function never claims a verdict.
pub fn to_replay_retail_from_run(run_dir: &Path, match_index: usize, report: &Value) -> Result<Value> {
    let manifest = codec::parse_json(&std::fs::read(run_dir.join("bundle/stages/qualification-evidence-manifest.json"))?)?;
    let anchor = util::typed_for(true, "evidence-manifest", "EVIDENCE_MANIFEST", &manifest)?;
    to_replay_retail(run_dir, 0, match_index, &manifest, &anchor, report)
}
