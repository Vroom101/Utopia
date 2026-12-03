//! The Season wrapper a Match is verified inside.
//!
//! The independent verifier checks a whole Qualification stage, never a lone Match: it recomputes
//! the Season commitment, the roster, the schedule and every Match the schedule names. The Runner
//! therefore builds the smallest Season it accepts: one Exhibition entrant, the committed Ruleset
//! and the five reference Baselines, whose Qualification stage has one Match per Tier. All chain
//! facts are synthetic by default. Supplied chain facts must bind to the locally built documents.

use std::collections::BTreeMap;

use alloy_primitives::{Address, U256};
use canonical_codec as codec;
use codec::{B256, RosterEntry, SeasonFields};
use serde_json::{Value, json};

use crate::chain::ChainEvidence;
use crate::evidence::Files;
use crate::Economy;
use crate::util::{Result, RunnerError, canon, dec, num, raw_sha, typed, typed_for, validated, validated_for};

pub const BASELINES: [&str; 5] = ["Producer", "Manufacturer", "Trader", "Adaptive", "BuyAndHold"];
const TIER_NAMES: [&str; 3] = ["Constrained", "Standard", "Expanded"];
const LOCK: &[u8] = include_bytes!("../../../Cargo.lock");
const AGENT_MANIFEST: &[u8] = include_bytes!("../../native-agent/Cargo.toml");
const AGENT_LIB: &[u8] = include_bytes!("../../native-agent/src/lib.rs");
const AGENT_MAIN: &[u8] = include_bytes!("../../native-agent/src/main.rs");
const REGISTRY: &str = "1111111111111111111111111111111111111111";

/// How the Agent executable was built, recorded in the build provenance sidecars.
#[derive(Clone, Debug)]
pub struct BuildFacts {
    pub compiler_version: String,
    pub target: String,
    pub profile: String,
}

/// One executable Seat occupant: a Submission or a reference Baseline.
#[derive(Clone, Debug)]
pub struct Occupant {
    /// The `kind`, `participantId`, `slot`, `artifactSha256` row (plus `baselineId` for Baselines).
    pub row: Value,
}

pub struct Season {
    /// Season documents, artifacts and build sidecars (everything except Match folders and manifests).
    pub files: Files,
    pub external: Vec<Value>,
    pub ruleset: Value,
    pub ruleset_sha256: String,
    pub runtime_sha256: String,
    /// The Season manifest as written to the bundle (the selected economy's tag).
    pub season: Value,
    /// The same chain facts in the frozen chain-evidence encoding (Revision 4 tag).
    pub chain_season: Value,
    pub economy: Economy,
    pub policy: Value,
    pub baselines: Value,
    pub roster: Value,
    pub occupants: Vec<Occupant>,
    pub master_seed: B256,
}

fn artifact_bytes(label: &str) -> Result<Vec<u8>> {
    let note = format!("AgentCapital local entrant: {label}\n");
    let entries = [
        codec::AcarEntry { path: "Cargo.lock", mode: 0, content: LOCK },
        codec::AcarEntry { path: "Cargo.toml", mode: 0, content: AGENT_MANIFEST },
        codec::AcarEntry { path: "ENTRANT.txt", mode: 0, content: note.as_bytes() },
        codec::AcarEntry { path: "src/lib.rs", mode: 0, content: AGENT_LIB },
        codec::AcarEntry { path: "src/main.rs", mode: 0, content: AGENT_MAIN },
    ];
    Ok(codec::encode_acar1(&entries)?)
}

fn source_manifest(label: &str, artifact: &str) -> String {
    raw_sha(format!("local-source-manifest:{label}:{artifact}").as_bytes())
}

fn b256(text: &str) -> Result<B256> {
    text.parse().map_err(|_| RunnerError::new("SCHEMA", format!("invalid 32-byte digest {text}")))
}

/// The synthetic target block hash for a Scenario id (the local stand-in for chain randomness).
pub fn target_block_hash(scenario: u32) -> String {
    raw_sha(format!("agentcapital-local-scenario-{scenario}").as_bytes())
}

pub fn build(ruleset: &Value, scenario: u32, exe_name: &str, exe: &[u8], facts: &BuildFacts,
    chain: Option<&ChainEvidence>, economy: Economy) -> Result<Season> {
    let retail = economy == Economy::V09;
    let ruleset = validated_for(retail, "ruleset", ruleset)?;
    let ruleset_sha256 = typed_for(retail, "ruleset", "RULESET", &ruleset)?;
    let runtime = validated_for(retail, "runtime-configuration", &ruleset["runtime"])?;
    let runtime_sha256 = typed_for(retail, "runtime-configuration", "RUNTIME_CONFIGURATION", &runtime)?;

    let mut files = Files::new();
    let mut external = Vec::new();
    let mut occupants = Vec::new();
    let mut baseline_rows = Vec::new();
    let mut roster_rows = Vec::new();
    let labels = std::iter::once("participant-1-slot-0".to_owned())
        .chain(BASELINES.iter().map(|id| format!("baseline-{id}")))
        .chain(std::iter::once("calibration-IDLE".to_owned()));
    let mut calibration_rows = Vec::new();
    for (position, label) in labels.enumerate() {
        let archive = artifact_bytes(&label)?;
        let artifact = hex::encode(codec::sha256_artifact(&archive)?);
        let source_manifest = source_manifest(&label, &artifact);
        let lock_sha = raw_sha(LOCK);
        let exe_sha = raw_sha(exe);
        files.insert(format!("artifacts/{artifact}.acar1"), archive);
        files.insert(format!("builds/{artifact}/{exe_name}"), exe.to_vec());
        let provenance = validated("native-build-provenance", &json!({
            "schemaVersion": "0.8", "sourceArtifactSha256": artifact, "sourceManifestSha256": source_manifest,
            "executableSha256": exe_sha, "cargoLockSha256": lock_sha,
            "compilerVersion": facts.compiler_version, "compilationTarget": facts.target,
            "buildProfile": facts.profile, "compilerFlags": [], "declaredBuildEnvironment": [],
            "runtimeConfigurationSha256": runtime_sha256, "entrypoint": exe_name, "buildOutcome": "SUCCEEDED",
        }))?;
        files.insert(format!("builds/{artifact}/native-build-provenance.json"), canon(&provenance)?);
        external.push(json!({"kind": "SOURCE_MANIFEST", "algorithm": "SHA-256", "sha256": source_manifest,
            "availability": "NOT_SUPPLIED", "contentVerification": "NOT_VERIFIED"}));
        external.push(json!({"kind": "NATIVE_EXECUTABLE", "algorithm": "SHA-256", "sha256": exe_sha,
            "path": format!("builds/{artifact}/{exe_name}"), "availability": "SUPPLIED",
            "contentVerification": "NOT_VERIFIED"}));
        if position == 0 {
            roster_rows.push(json!({"artifactSha256": artifact, "participantId": "1", "slot": "0",
                "sourceManifestSha256": source_manifest, "submissionSeq": "1"}));
            occupants.push(Occupant {
                row: json!({"kind": "0", "participantId": "1", "slot": "0", "submissionSeq": "1",
                    "artifactSha256": artifact}),
            });
        } else if position == BASELINES.len() + 1 {
            calibration_rows.push(json!({"artifactSha256": artifact, "baselineId": "IDLE"}));
        } else {
            let row = json!({"artifactSha256": artifact, "baselineId": BASELINES[position - 1], "kind": "1",
                "participantId": "0", "slot": "0"});
            baseline_rows.push(row.clone());
            occupants.push(Occupant { row });
        }
    }
    let baselines = validated("baseline-set", &json!({"schemaVersion": "0.8", "baselines": baseline_rows}))?;
    let roster = validated("roster", &json!({"schemaVersion": "0.8", "entries": roster_rows}))?;
    let policy = validated("schedule-policy", &json!({
        "schemaVersion": "0.8", "qualificationScenarios": "1", "qualificationEvaluatedSeats": ["0"],
        "finalScenarios": "1", "tiers": ["0", "1", "2"],
    }))?;
    let calibration = if retail {
        // An honestly unevaluated 0.9 report: no seed sets, empty metrics, no evidence rows.
        validated_for(true, "calibration-report", &json!({
            "schemaVersion": "0.9", "rulesetSha256": ruleset_sha256, "devEpoch": "0", "heldoutEpoch": "0",
            "heldoutRunCount": "0", "parameterChanges": [], "bankruptcyRate": [], "firstPlaceCredit": [],
            "invariantViolations": [], "meanReturnByTier": [], "perMatchReturns": [], "seatBiasMeasurements": [],
            "toolUsage": [], "tuningHistory": [], "suites": [],
            "calibrationBaselines": calibration_rows,
            "baselineArtifactSha256": baselines["baselines"].as_array().unwrap().iter()
                .map(|row| row["artifactSha256"].clone()).collect::<Vec<_>>(),
            "gates": [{"name": "retail independent verification", "status": "NOT_RUN"}],
            "npcWalletMetrics": [], "retailChannelMetrics": [], "retailCheckEvidence": [],
            "overallResult": "NOT_CALIBRATED", "runtimeConfiguration": runtime,
        }))?
    } else {
        // The calibration is not run; the report names one development seed set so its references resolve.
        let dev_seed = codec::derive_cal_dev_seed(0);
        let seed_set = validated("calibration-seed-set", &json!({
            "schemaVersion": "0.8", "calibrationSuiteId": "2", "calibrationEpoch": "0",
            "scenarios": [{"scenarioIndex": "0", "seed": hex::encode(codec::derive_scenario_seed(dev_seed, 2, 0))}],
        }))?;
        files.insert("calibration/2/calibration-seed-set.json".into(), canon(&seed_set)?);
        validated("calibration-report", &json!({
            "schemaVersion": "0.8", "rulesetSha256": ruleset_sha256, "devEpoch": "0", "heldoutEpoch": "0",
            "heldoutRunCount": "0", "parameterChanges": [], "bankruptcyRate": [], "firstPlaceCredit": [],
            "invariantViolations": [], "meanReturnByTier": [], "perMatchReturns": [], "seatBiasMeasurements": [],
            "toolUsage": [], "treasuryDepletion": [], "tuningHistory": [],
            "suites": [{"stage": "2", "scenarioIndices": ["0"], "tierIds": []}],
            "seedSetSha256": [{"calibrationSuiteId": "2", "calibrationEpoch": "0",
                "seedSetSha256": typed("calibration-seed-set", "CALIBRATION_SEED_SET", &seed_set)?}],
            "calibrationBaselines": calibration_rows,
            "baselineArtifactSha256": baselines["baselines"].as_array().unwrap().iter()
                .map(|row| row["artifactSha256"].clone()).collect::<Vec<_>>(),
            "gates": [{"name": "forecast value", "status": "NOT_RUN"}],
            "overallResult": "NOT_CALIBRATED", "runtimeConfiguration": runtime,
        }))?
    };
    let calibration_sha256 = typed_for(retail, "calibration-report", "CALIBRATION_REPORT", &calibration)?;
    let baseline_sha256 = typed("baseline-set", "BASELINE_SET", &baselines)?;
    let policy_sha256 = typed("schedule-policy", "SCHEDULE_POLICY", &policy)?;

    let (chain_season, master_seed) = if let Some(chain) = chain {
        let season = chain.bind(&roster, [
            ("rulesetSha256", &ruleset_sha256),
            ("calibrationReportSha256", &calibration_sha256),
            ("baselineSetSha256", &baseline_sha256),
            ("schedulePolicySha256", &policy_sha256),
        ])?;
        (season.clone(), chain.master_seed)
    } else {
        synthetic_manifest(scenario, &roster["entries"][0], &ruleset_sha256,
            &calibration_sha256, &baseline_sha256, &policy_sha256)?
    };
    // The frozen chain-evidence encoding keeps its Revision 4 tag. The bundle's Season manifest carries
    // the same chain facts under the selected economy's tag; no field value changes.
    let season = if retail { retail_season(&chain_season)? } else { chain_season.clone() };

    for (path, document) in [
        ("season-manifest.json", &season), ("roster.json", &roster), ("baseline-set.json", &baselines),
        ("ruleset.json", &ruleset), ("runtime-configuration.json", &runtime),
        ("calibration-report.json", &calibration), ("schedule-policy.json", &policy),
    ] {
        files.insert(path.to_owned(), canon(document)?);
    }
    Ok(Season {
        files, external, ruleset, ruleset_sha256, runtime_sha256, season, chain_season, economy, policy, baselines,
        roster, occupants, master_seed,
    })
}

/// Re-tag the chain's Season facts for a 0.9 bundle. Only `schemaVersion` of the Season and its
/// configuration change; the Season commitment covers neither.
fn retail_season(chain_season: &Value) -> Result<Value> {
    let mut season = chain_season.clone();
    season["schemaVersion"] = json!("0.9");
    season["config"]["schemaVersion"] = json!("0.9");
    validated_for(true, "season-manifest", &season)
}

fn synthetic_manifest(scenario: u32, entry: &Value, ruleset_sha256: &str, calibration_sha256: &str,
    baseline_sha256: &str, policy_sha256: &str) -> Result<(Value, B256)> {
    let roster_keccak = codec::keccak256(codec::encode_roster(1, vec![RosterEntry {
        participantId: 1, slot: 0, submissionSeq: 1,
        artifactSha256: b256(entry["artifactSha256"].as_str().unwrap())?,
        sourceManifestSha256: b256(entry["sourceManifestSha256"].as_str().unwrap())?,
    }])?);
    let commitment = codec::derive_season_commitment(SeasonFields {
        chainId: U256::from(31337u64), registryAddress: REGISTRY.parse::<Address>()
            .map_err(|_| RunnerError::new("SCHEMA", "registry address"))?,
        seasonId: 1, mode: 1, rulesetSha256: b256(ruleset_sha256)?,
        calibrationReportSha256: b256(calibration_sha256)?, rosterKeccak256: roster_keccak,
        schedulePolicySha256: b256(policy_sha256)?, baselineSetSha256: b256(baseline_sha256)?, targetBlock: 30,
    })?;
    let target_hash = target_block_hash(scenario);
    let master_seed = codec::derive_master_seed(commitment, b256(&target_hash)?);
    let season = validated("season-manifest", &json!({
        "schemaVersion": "0.8", "seasonId": "1", "chainId": "31337", "registryAddress": REGISTRY, "mode": "1",
        "config": {"schemaVersion": "0.8", "challengeWindow": "60", "confirmDepth": "1", "finalDuration": "200",
            "minParticipants": "1", "qualificationDuration": "200", "registrationDeadline": "100",
            "submissionDeadline": "200", "targetDistanceBlocks": "20"},
        "targetBlock": "30", "targetBlockHash": target_hash, "masterSeed": hex::encode(master_seed),
        "rulesetSha256": ruleset_sha256, "calibrationReportSha256": calibration_sha256,
        "rosterKeccak256": hex::encode(roster_keccak), "schedulePolicySha256": policy_sha256,
        "baselineSetSha256": baseline_sha256, "seasonCommitmentKeccak256": hex::encode(commitment),
    }))?;

    Ok((season, master_seed))
}

impl Season {
    /// Pre-seed inputs in the Anvil test's AGENTCAPITAL_SEASON_INPUTS format.
    pub fn registry_inputs(&self) -> Result<Value> {
        let entrant = &self.roster["entries"][0];
        let review = |artifact: &str, source: &str, approve| json!({
            "artifact": format!("0x{artifact}"),
            "source": format!("0x{source}"),
            "evidence": format!("0x{}", raw_sha(format!("local-review:{artifact}:{approve}").as_bytes())),
            "approve": approve,
        });
        let rejected_label = "participant-1-slot-1";
        let rejected = hex::encode(codec::sha256_artifact(&artifact_bytes(rejected_label)?)?);
        let mut inputs = json!({
            "artifacts": [
                review(entrant["artifactSha256"].as_str().unwrap(), entrant["sourceManifestSha256"].as_str().unwrap(), true),
                review(&rejected, &source_manifest(rejected_label, &rejected), false),
            ],
        });
        for key in ["rulesetSha256", "calibrationReportSha256", "schedulePolicySha256", "baselineSetSha256"] {
            inputs[key] = json!(format!("0x{}", self.season[key].as_str().expect("validated digest")));
        }
        Ok(inputs)
    }

    /// A scheduled Match row exactly as the verifier derives it (seat rotation, Seat and Baseline seeds).
    pub fn match_row(&self, stage: u8, scenario: u32, tier: u8, index: usize, rotation: usize, entrants: &[Value])
        -> Result<Value> {
        let scenario_seed = codec::derive_scenario_seed(self.master_seed, stage, scenario);
        let seed = codec::derive_match_seed(scenario_seed, tier, index as u32);
        let mut seats = vec![Value::Null; 6];
        for (position, entrant) in entrants.iter().enumerate() {
            let seat = (position + rotation) % 6;
            let mut row = entrant.clone();
            row["seatId"] = dec(seat);
            row["agentSeed"] = dec(hex::encode(codec::derive_agent_seed(seed, seat as u8)));
            if row["kind"] == "1" {
                let artifact = b256(row["artifactSha256"].as_str().unwrap())?;
                let baseline_seed = codec::derive_baseline_seed(scenario_seed, tier, seat as u8,
                    row["baselineId"].as_str().unwrap(), artifact, &self.baselines)?;
                row["baselineSeed"] = dec(hex::encode(baseline_seed));
            }
            seats[seat] = row;
        }
        let priority = match self.economy {
            Economy::V08 => 0,
            Economy::V09 => crate::RetailScenario::new(scenario_seed, &serde_json::to_vec(&self.ruleset)?)?.priority_base()?,
        };
        Ok(json!({"stage": dec(stage), "scenarioIndex": dec(scenario), "tierId": dec(tier), "matchIndex": dec(index),
            "priorityBaseSeat": dec(priority), "seats": seats, "scenarioSeed": hex::encode(scenario_seed),
            "matchSeed": hex::encode(seed)}))
    }

    /// The entrants seated in every Match: the Submission first, then the five Baselines.
    pub fn entrants(&self) -> Vec<Value> {
        self.occupants.iter().map(|occupant| occupant.row.clone()).collect()
    }

    /// The Qualification plan: one Scenario, one Match per Tier (the schedule policy fixes three Tiers).
    pub fn qualification_plan(&self) -> Result<Vec<Value>> {
        let tiers = self.policy["tiers"].as_array().unwrap();
        tiers.iter().enumerate()
            .map(|(index, tier)| self.match_row(0, 0, num(tier)? as u8, index, 0, &self.entrants()))
            .collect()
    }

    /// The Final matrix and roster, derived from the single finalist.
    pub fn final_stage(&self) -> Result<(Value, Value, Vec<Value>)> {
        let mut finalists = vec![self.occupants[0].row.clone()];
        finalists.extend(self.baselines["baselines"].as_array().unwrap().iter().take(5).cloned());
        let listed: Vec<Value> = finalists.iter().map(|row| {
            let mut row = row.clone();
            row.as_object_mut().unwrap().remove("submissionSeq");
            row
        }).collect();
        let roster = validated("final-roster", &json!({"schemaVersion": "0.8", "seasonId": self.season["seasonId"],
            "entrants": listed}))?;
        let mut plan = Vec::new();
        for tier in self.policy["tiers"].as_array().unwrap() {
            plan.push(self.match_row(1, 0, num(tier)? as u8, plan.len(), 0, &finalists)?);
        }
        let matrix = validated("final-matrix", &json!({"schemaVersion": "0.8", "seasonId": self.season["seasonId"], "matches": plan}))?;
        Ok((roster, matrix, finalists))
    }

    /// Stage 0 result: the Submission's profit per Tier, summed, ranked first.
    pub fn qualification_result(&self, tier_profits: &BTreeMap<u8, (i128, u128)>) -> Result<Value> {
        let mut tiers = [0i128; 3];
        let mut attempts = 0u128;
        for (tier, (profit, used)) in tier_profits {
            tiers[usize::from(*tier)] += profit;
            attempts += used;
        }
        let entry = &self.roster["entries"][0];
        validated("stage-result", &json!({
            "schemaVersion": "0.8", "seasonId": self.season["seasonId"], "stage": "0",
            "rankings": [{
                "kind": "0", "participantId": entry["participantId"], "slot": entry["slot"],
                "submissionSeq": entry["submissionSeq"], "artifactSha256": entry["artifactSha256"],
                "tierScores": {TIER_NAMES[0]: dec(tiers[0]), TIER_NAMES[1]: dec(tiers[1]), TIER_NAMES[2]: dec(tiers[2])},
                "stageScore": dec(tiers.iter().sum::<i128>()), "worstTier": dec(tiers.iter().min().unwrap()),
                "toolAttempts": dec(attempts), "rank": "1",
            }],
        }))
    }

    /// Synthetic chain evidence for a Qualification-committed Season (no chain is consulted).
    pub fn chain(&self, qualification_commitment: Value) -> Value {
        let roster = self.roster["entries"].clone();
        let close_hash = "5555555555555555555555555555555555555555555555555555555555555555";
        json!({
            "schemaVersion": "0.8", "season": self.chain_season, "roster": roster, "frozenBlock": "10",
            "seedFinalizedBlock": "31", "qualificationStartedBlock": "32", "qualificationStartedAt": "210",
            "registrations": [{"blockNumber": "5", "participantId": "1", "timestamp": "99"}],
            "submissions": [{"blockNumber": "9", "participantId": "1", "slot": "0", "timestamp": "199"}],
            "submissionClose": {
                "seasonId": "1", "callerAddress": "ffffffffffffffffffffffffffffffffffffffff",
                "transactionHash": close_hash, "blockHeight": "10",
                "blockHash": "6666666666666666666666666666666666666666666666666666666666666666",
                "blockTimestamp": "200", "submissionDeadline": "200",
                "previousState": "REGISTRATION_OPEN", "resultingState": "SUBMISSIONS_CLOSED",
                "receiptReference": {"transactionHash": close_hash, "logIndex": "7"},
            },
            "lifecycleState": "QUALIFICATION_COMMITTED", "qualificationCommitment": qualification_commitment,
            "resultsCommitment": null, "finalStartedBlock": null, "finalStartedAt": null,
            "finalizedBlock": null, "finalizedAt": null, "invalidityEvents": [], "cancellation": null,
        })
    }
}

/// `chain/receipts.json`: the receipt-derived subset of the chain evidence.
pub fn receipts(chain: &Value) -> Value {
    let keys = ["schemaVersion", "season", "roster", "frozenBlock", "seedFinalizedBlock",
        "qualificationStartedBlock", "qualificationStartedAt", "registrations", "submissions"];
    Value::Object(keys.into_iter().map(|key| (key.to_owned(), chain[key].clone())).collect())
}
