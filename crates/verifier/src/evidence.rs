use std::collections::BTreeSet;

use crate::*;

const QUAL_EVIDENCE: &str = "stages/qualification-evidence-manifest.json";
const FINAL_EVIDENCE: &str = "evidence-manifest.json";
const QUAL_RESULT: &str = "stages/qualification-result.json";
const FINAL_MATRIX: &str = "stages/final-matrix.json";
const FINAL_ROSTER: &str = "stages/final-roster.json";

pub struct Verification<'a> {
    bundle: &'a EvidenceFiles,
    pub anchored: bool,
    pub complete: bool,
    pub invalidated: bool,
    pub calibration: &'static str,
    pub references: Vec<Value>,
    retail: bool,
}

impl<'a> Verification<'a> {
    pub fn new(bundle: &'a EvidenceFiles, retail: bool) -> Self {
        Self { bundle, anchored: false, complete: false, invalidated: false, calibration: "NOT_CALIBRATED", references: Vec::new(), retail }
    }

    fn file(&self, path: &str) -> Result<&'a [u8]> {
        self.bundle.get(path).map(Vec::as_slice).ok_or("MISSING_EVIDENCE_FILE")
    }

    fn document(&self, path: &str, schema: &str) -> Result<Value> {
        let bytes = self.file(path)?;
        if self.retail_schema(schema) {
            retail_document(schema, bytes)
        } else {
            codec::validate_json(schema, bytes).map_err(|error| error.code)
        }
    }

    fn retail_schema(&self, schema: &str) -> bool {
        self.retail && matches!(schema, "evidence-manifest" | "result-manifest" | "season-manifest"
            | "ruleset" | "runtime-configuration" | "calibration-report")
    }

    fn digest(&self, value: &Value, domain: &str, schema: &str) -> Result<[u8; 32]> {
        if self.retail_schema(schema) { retail_digest(value, domain, schema) } else { digest(value, domain, schema) }
    }

    fn anchored_hash(&self, value: &Value, domain: &str, schema: &str, anchor: &Value) -> Result<()> {
        check(hex::encode(self.digest(value, domain, schema)?) == *anchor, "WRONG_COMMITMENT")
    }

    fn manifest(&self, path: &str, anchor: &Value) -> Result<(Value, BTreeSet<String>)> {
        let manifest = self.document(path, "evidence-manifest")?;
        self.anchored_hash(&manifest, "EVIDENCE_MANIFEST", "evidence-manifest", anchor)?;
        let mut files = BTreeSet::new();
        let mut previous = "";
        for row in rows(&manifest["files"])? {
            let path = string(&row["path"])?;
            check(relative_path(path) && path > previous && !matches!(path, FINAL_EVIDENCE | "publication-manifest.json"),
                "EVIDENCE_PATH_ORDER")?;
            check(raw(self.file(path)?) == row["sha256"], "EVIDENCE_FILE_HASH")?;
            files.insert(path.to_owned());
            previous = path;
        }
        Ok((manifest, files))
    }

    pub fn verify(&mut self, chain: &Value) -> Result<()> {
        codec::validate_json("chain-evidence", &serde_json::to_vec(chain).map_err(|_| "SCHEMA")?)
            .map_err(|error| error.code)?;
        lifecycle::verify(chain)?;
        self.invalidated = !rows(&chain["invalidityEvents"])?.is_empty();
        let qualification = &chain["qualificationCommitment"];
        let results = &chain["resultsCommitment"];
        let season = self.document("season-manifest.json", "season-manifest")?;
        // Scan actual ingress paths, including files omitted from the evidence manifest.
        check(!self.bundle.keys().any(|path| path == "offline-calibration" || path.starts_with("offline-calibration/")),
            "OFFLINE_EVIDENCE_IN_TOURNAMENT_BUNDLE")?;
        if self.retail {
            // Revision 4 chain evidence and receipts still encode their nested Season in
            // Revision 4. Compare every commitment field shared with the retail document.
            compare_chain_season(&season, &chain["season"])?;
        } else {
            check(season == chain["season"], "WRONG_COMMITMENT")?;
        }
        let (qual_manifest, qual_files) = self.manifest(QUAL_EVIDENCE, &qualification["evidenceManifestSha256"])?;
        let (manifest, files) = if results.is_null() {
            (qual_manifest.clone(), qual_files.clone())
        } else {
            let (manifest, files) = self.manifest(FINAL_EVIDENCE, &results["evidenceManifestSha256"])?;
            check(qual_files.is_subset(&files) && files.contains(QUAL_EVIDENCE), "WRONG_COMMITMENT")?;
            (manifest, files)
        };
        self.anchored = true;
        self.complete = true;
        for candidate in [&qual_manifest, &manifest] {
            for reference in candidate["externalReferences"].as_array().into_iter().flatten() {
                if reference.get("path").is_some() {
                    let path = string(&reference["path"])?;
                    check(!matches!(path, FINAL_EVIDENCE | "publication-manifest.json"), "EXTERNAL_PATH_PREDECESSOR")?;
                }
            }
        }
        for path in ["season-manifest.json", "chain/receipts.json", "roster.json", "baseline-set.json",
            "ruleset.json", "runtime-configuration.json", "calibration-report.json", "schedule-policy.json",
            "stages/qualification-matrix.json", QUAL_RESULT, FINAL_MATRIX, FINAL_ROSTER] {
            check(qual_files.contains(path), "MISSING_EVIDENCE_FILE")?;
        }
        let qual_plan = self.document("stages/qualification-matrix.json", "schedule-manifest")?;
        let final_plan = self.document(FINAL_MATRIX, "final-matrix")?;
        let qual_result = self.document(QUAL_RESULT, "stage-result")?;
        self.anchored_hash(&qual_result, "STAGE_RESULT", "stage-result", &qualification["qualificationResultSha256"])?;
        self.anchored_hash(&final_plan, "SCHEDULE_MANIFEST", "final-matrix", &qualification["finalMatrixSha256"])?;
        if !results.is_null() {
            for path in ["stages/final-result.json", "stages/result-manifest.json", "schedule-manifest.json"] {
                check(files.contains(path), "MISSING_EVIDENCE_FILE")?;
            }
            let result_manifest = self.document("stages/result-manifest.json", "result-manifest")?;
            self.anchored_hash(&result_manifest, "RESULT_MANIFEST", "result-manifest", &results["resultManifestSha256"])?;
        }
        for entry in rows(&qual_plan["matches"])? {
            let prefix = format!("matches/0-{}/", string(&entry["matchIndex"])?);
            check(qual_files.iter().any(|path| path.starts_with(&prefix) && path.ends_with("/match-manifest.json")), "MISSING_MATCH")?;
        }
        self.verify_documents(chain, &season, &qual_files, &files, &manifest)
    }

    fn verify_documents(&mut self, chain: &Value, season: &Value, qual_files: &BTreeSet<String>, files: &BTreeSet<String>, manifest: &Value) -> Result<()> {
        let receipts = self.document("chain/receipts.json", "receipts")?;
        let keys = ["schemaVersion", "season", "roster", "frozenBlock", "seedFinalizedBlock",
            "qualificationStartedBlock", "qualificationStartedAt", "registrations", "submissions"];
        let expected = Value::Object(keys.into_iter().map(|key| (key.to_owned(), chain[key].clone())).collect());
        check(receipts == expected, "WRONG_COMMITMENT")?;
        let roster = self.document("roster.json", "roster")?;
        let baselines = self.document("baseline-set.json", "baseline-set")?;
        let ruleset = self.document("ruleset.json", "ruleset")?;
        let runtime = self.document("runtime-configuration.json", "runtime-configuration")?;
        let policy = self.document("schedule-policy.json", "schedule-policy")?;
        let calibration = self.document("calibration-report.json", "calibration-report")?;
        let runtime_hash = hex::encode(self.digest(&runtime, "RUNTIME_CONFIGURATION", "runtime-configuration")?);
        check(roster["entries"] == chain["roster"] && ruleset["runtime"] == runtime, "WRONG_COMMITMENT")?;
        check(calibration["runtimeConfiguration"] == runtime && calibration["rulesetSha256"] == season["rulesetSha256"],
            if self.retail { "CALIBRATION_BINDING_MISMATCH" } else { "WRONG_COMMITMENT" })?;
        for (object, domain, schema, anchor) in [
            (&baselines, "BASELINE_SET", "baseline-set", "baselineSetSha256"),
            (&ruleset, "RULESET", "ruleset", "rulesetSha256"),
            (&policy, "SCHEDULE_POLICY", "schedule-policy", "schedulePolicySha256"),
            (&calibration, "CALIBRATION_REPORT", "calibration-report", "calibrationReportSha256"),
        ] {
            self.anchored_hash(object, domain, schema, &season[anchor])?;
        }
        // Ranked eligibility never follows the report's overallResult claim. A report whose gates, evidence or
        // bindings fail validation authorizes nothing.
        self.calibration = if self.retail {
            shared_schema::execute_retail(json!({"schemaVersion": "0.9", "op": "validateRulesetSemantics",
                "input": {"ruleset": ruleset}})).map_err(|error| error.code)?;
            verify_retail_calibration(self.bundle, qual_files, &calibration, &ruleset, string(&season["rulesetSha256"])?)?
        } else {
            calibration::validate(&calibration, &ruleset, string(&season["rulesetSha256"])?).unwrap_or("NOT_CALIBRATED")
        };
        let season_id = number(&season["seasonId"])?;
        let roster_rows = rows(&roster["entries"])?;
        let entries = roster_rows.iter().map(|row| Ok(codec::RosterEntry {
            participantId: number(&row["participantId"])?,
            slot: number(&row["slot"])?,
            submissionSeq: number(&row["submissionSeq"])?,
            artifactSha256: parsed(&row["artifactSha256"])?,
            sourceManifestSha256: parsed(&row["sourceManifestSha256"])?,
        })).collect::<Result<Vec<_>>>()?;
        let roster_hash = codec::keccak256(codec::encode_roster(season_id, entries).map_err(|e| e.code)?);
        check(hex::encode(roster_hash) == season["rosterKeccak256"], "WRONG_COMMITMENT")?;
        let commitment = codec::derive_season_commitment(codec::SeasonFields {
            chainId: parsed(&season["chainId"])?,
            registryAddress: parsed(&season["registryAddress"])?,
            seasonId: season_id,
            mode: number(&season["mode"])?,
            rulesetSha256: parsed(&season["rulesetSha256"])?,
            calibrationReportSha256: parsed(&season["calibrationReportSha256"])?,
            rosterKeccak256: roster_hash,
            schedulePolicySha256: parsed(&season["schedulePolicySha256"])?,
            baselineSetSha256: parsed(&season["baselineSetSha256"])?,
            targetBlock: number(&season["targetBlock"])?,
        }).map_err(|e| e.code)?;
        check(hex::encode(commitment) == season["seasonCommitmentKeccak256"]
            && hex::encode(codec::derive_master_seed(commitment, parsed(&season["targetBlockHash"])?)) == season["masterSeed"],
            "WRONG_COMMITMENT")?;
        self.verify_seed_sets(&calibration, season, qual_files)?;
        self.verify_artifacts(roster_rows, &baselines, &calibration, &runtime_hash, manifest, files)?;
        let schedule = schedule::Schedule {
            season, ruleset: &ruleset, runtime_hash: &runtime_hash, policy: &policy, baselines: &baselines,
        };
        let mut entrants = roster_rows.iter().map(schedule::submission).collect::<Vec<_>>();
        entrants.sort_by_key(|row| (
            number::<u32>(&row["participantId"]).expect("validated participant"),
            number::<u8>(&row["slot"]).expect("validated Slot"),
        ));
        let participants = entrants.iter().map(|row| row["participantId"].as_str()).collect::<BTreeSet<_>>().len();
        check((1..=6).contains(&participants) && participants as u128 >= n(&season["config"]["minParticipants"])?,
            "INSUFFICIENT_PARTICIPANTS")?;
        check(season["mode"] != "0" || (!self.retail && participants >= 3 && self.calibration == "CALIBRATION_PASSED"),
            "RANKED_SEASON_INELIGIBLE")?;
        for entry in roster_rows {
            let registrations = rows(&chain["registrations"])?;
            let submissions = rows(&chain["submissions"])?;
            check(registrations.iter().any(|row| row["participantId"] == entry["participantId"])
                && submissions.iter().any(|row| row["participantId"] == entry["participantId"] && row["slot"] == entry["slot"]),
                "INCORRECT_ARTIFACT_REFERENCE")?;
        }
        let qual_plan = schedule.qualification(&entrants)?;
        self.verify_schedule("stages/qualification-matrix.json", season, &qual_plan)?;
        let scores = schedule.replay(self.bundle, qual_files, &qual_plan, 0)?;
        let (qualification, mut finalists) = schedule::qualification_result(&entrants, &qual_plan, &scores, season)?;
        self.check_stage_result(QUAL_RESULT, &qualification)?;
        finalists.extend(rows(&baselines["baselines"])?.iter().take(6 - finalists.len()).cloned());
        let roster = self.document(FINAL_ROSTER, "final-roster")?;
        let preimage = codec::encode_final_roster(&roster, &baselines).map_err(|_| "WRONG_FINAL_ROSTER")?;
        check(hex::encode(codec::keccak256(preimage)) == chain["qualificationCommitment"]["finalRosterKeccak256"],
            "WRONG_COMMITMENT")?;
        let expected_roster = json!({"schemaVersion": "0.8", "seasonId": season["seasonId"],
            "entrants": finalists.iter().map(schedule::roster_row).collect::<Vec<_>>()});
        check_final_roster(&roster, &expected_roster)?;
        let matrix = self.document(FINAL_MATRIX, "final-matrix")?;
        let expected_count = n(&policy["finalScenarios"])? * rows(&policy["tiers"])?.len() as u128;
        check(rows(&matrix["matches"])?.len() as u128 == expected_count, "WRONG_FINAL_SCHEDULE")?;
        let final_plan = schedule.finals(&finalists)?;
        let expected_matrix = json!({"schemaVersion": "0.8", "seasonId": season["seasonId"], "matches": final_plan});
        check_final_matrix(self.retail, &matrix, &expected_matrix)?;
        if !chain["resultsCommitment"].is_null() {
            let mut combined = qual_plan;
            combined.extend(final_plan.iter().cloned());
            self.verify_schedule("schedule-manifest.json", season, &combined)?;
            let scores = schedule.replay(self.bundle, files, &final_plan, 1)?;
            let final_result = schedule::final_result(&finalists, &final_plan, &scores, season)?;
            self.check_stage_result("stages/final-result.json", &final_result)?;
            let anchors = &chain["qualificationCommitment"];
            let result = self.document("stages/result-manifest.json", "result-manifest")?;
            let expected = json!({"schemaVersion": if self.retail { "0.9" } else { "0.8" }, "seasonId": season["seasonId"],
                "qualificationResultSha256": anchors["qualificationResultSha256"],
                "finalRosterKeccak256": anchors["finalRosterKeccak256"], "finalMatrixSha256": anchors["finalMatrixSha256"],
                "finalResultSha256": hex::encode(digest(&final_result, "STAGE_RESULT", "stage-result")?)});
            check(expected == result, "WRONG_COMMITMENT")?;
        }
        Ok(())
    }

    // Stage results keep the existing 0.8 wire format under Ruleset 0.9 (interfaces/RETAIL_0_9_CONTRACT.md).
    fn check_stage_result(&self, path: &str, expected: &Value) -> Result<()> {
        check(*expected == self.document(path, "stage-result")?, if self.retail { "STAGE_SCORE_MISMATCH" } else { "WRONG_SCORE" })
    }

    fn verify_schedule(&self, path: &str, season: &Value, matches: &[Value]) -> Result<()> {
        let expected = json!({"schemaVersion": "0.8", "seasonId": season["seasonId"],
            "schedulePolicySha256": season["schedulePolicySha256"],
            "schedulePolicyHashDomain": "AGENTCAPITAL_SCHEDULE_POLICY_V1", "matches": matches});
        let actual = self.document(path, "schedule-manifest")?;
        if self.retail {
            check_retail_schedule_bindings(&actual, &expected)?;
        }
        check(expected == actual, "WRONG_SCHEDULE")
    }

    fn verify_seed_sets(&self, calibration: &Value, season: &Value, files: &BTreeSet<String>) -> Result<()> {
        for reference in calibration["seedSetSha256"].as_array().into_iter().flatten() {
            let suite: u8 = number(&reference["calibrationSuiteId"])?;
            let epoch = number(&reference["calibrationEpoch"])?;
            let path = format!("calibration/{suite}/calibration-seed-set.json");
            check(files.contains(&path), "MISSING_EVIDENCE_FILE")?;
            let set = self.document(&path, "calibration-seed-set")?;
            self.anchored_hash(&set, "CALIBRATION_SEED_SET", "calibration-seed-set", &reference["seedSetSha256"])?;
            check(set["calibrationSuiteId"] == reference["calibrationSuiteId"]
                && set["calibrationEpoch"] == reference["calibrationEpoch"], "CALIBRATION_SEED_SET")?;
            let master = match suite {
                2 => codec::derive_cal_dev_seed(epoch),
                3 => codec::derive_cal_heldout_seed(parsed(&season["rulesetSha256"])?, epoch),
                _ => return Err("CALIBRATION_SEED_SET"),
            };
            for row in rows(&set["scenarios"])? {
                check(hex::encode(codec::derive_scenario_seed(master, suite, number(&row["scenarioIndex"])?))
                    == row["seed"], "CALIBRATION_SEED_SET")?;
            }
        }
        Ok(())
    }

    fn verify_artifacts(&mut self, roster: &[Value], baselines: &Value, calibration: &Value, runtime: &str,
        manifest: &Value, files: &BTreeSet<String>) -> Result<()> {
        let mut executables = BTreeSet::new();
        for entrant in roster.iter().chain(rows(&baselines["baselines"])?)
            .chain(calibration["calibrationBaselines"].as_array().into_iter().flatten()) {
            let artifact = string(&entrant["artifactSha256"])?;
            let path = format!("artifacts/{artifact}.acar1");
            check(files.contains(&path), "INCORRECT_ARTIFACT_REFERENCE")?;
            let archive = self.file(&path)?;
            check(raw(archive) == artifact, "INCORRECT_ARTIFACT_REFERENCE")?;
            let entries = codec::decode_acar1(archive).map_err(|error| error.code)?;
            let folder = format!("builds/{artifact}");
            let sidecar = format!("{folder}/native-build-provenance.json");
            check(files.contains(&sidecar), "MISSING_BUILD_PROVENANCE")?;
            let provenance = self.document(&sidecar, "native-build-provenance")?;
            check(provenance["sourceArtifactSha256"] == artifact, "PROVENANCE_ARTIFACT_MISMATCH")?;
            check(provenance["buildOutcome"] != "FAILED", "FAILED_BUILD_SUBMISSION")?;
            check(provenance["runtimeConfigurationSha256"] == runtime, "PROVENANCE_RUNTIME_MISMATCH")?;
            if let Some(source) = entrant.get("sourceManifestSha256") {
                check(provenance["sourceManifestSha256"] == *source, "PROVENANCE_ARTIFACT_MISMATCH")?;
            }
            let lock = entries.iter().find(|entry| entry.path == "Cargo.lock").ok_or("PROVENANCE_LOCK_MISMATCH")?;
            check(raw(lock.content) == provenance["cargoLockSha256"], "PROVENANCE_LOCK_MISMATCH")?;
            let entrypoint = string(&provenance["entrypoint"])?;
            check(relative_path(entrypoint), "PROVENANCE_EXECUTABLE_MISMATCH")?;
            let executable = format!("{folder}/{entrypoint}");
            check(files.contains(&executable)
                && raw(self.file(&executable)?) == provenance["executableSha256"], "PROVENANCE_EXECUTABLE_MISMATCH")?;
            executables.insert(executable);
        }
        for entry in manifest["externalReferences"].as_array().into_iter().flatten() {
            let mut reference = entry.clone();
            let verified = if let Some(path) = entry.get("path") {
                let path = string(path)?;
                check(relative_path(path) && files.contains(path), "MISSING_EXTERNAL_EVIDENCE")?;
                check(raw(self.file(path)?) == entry["sha256"], "EXTERNAL_EVIDENCE_HASH")?;
                entry["kind"] == "NATIVE_EXECUTABLE" && executables.contains(path)
            } else { false };
            reference["contentVerification"] = json!(if verified { "VERIFIED" } else { "NOT_VERIFIED" });
            self.references.push(reference);
        }
        for entrant in roster {
            let sha = &entrant["sourceManifestSha256"];
            if !self.references.iter().any(|reference| reference["kind"] == "SOURCE_MANIFEST" && reference["sha256"] == *sha) {
                self.references.push(json!({"kind": "SOURCE_MANIFEST", "algorithm": "SHA-256",
                    "sha256": sha, "availability": "NOT_SUPPLIED", "contentVerification": "NOT_VERIFIED"}));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/verifier/retail_calibration.rs"]
mod retail_calibration_tests;
#[cfg(test)]
#[path = "../../../tests/verifier/retail_stage.rs"]
mod retail_stage_tests;

fn compare_chain_season(retail: &Value, chain: &Value) -> Result<()> {
    for (key, value) in retail.as_object().ok_or("SCHEMA")? {
        if key == "config" {
            for (key, value) in value.as_object().ok_or("SCHEMA")? {
                if key != "schemaVersion" {
                    check(*value == chain["config"][key], "WRONG_COMMITMENT")?;
                }
            }
        } else if key != "schemaVersion" {
            check(*value == chain[key], "WRONG_COMMITMENT")?;
        }
    }
    Ok(())
}

fn check_final_roster(roster: &Value, expected: &Value) -> Result<()> {
    if roster != expected {
        // A compatible Baseline list with a different approved Slot is a finalist selection fault.
        let recorded = rows(&roster["entrants"])?;
        let expected = rows(&expected["entrants"])?;
        let same_baselines = recorded.iter().filter(|row| row["kind"] == "1")
            .eq(expected.iter().filter(|row| row["kind"] == "1"));
        return Err(if same_baselines { "WRONG_FINALIST" } else { "WRONG_FINAL_ROSTER" });
    }
    Ok(())
}

fn check_final_matrix(retail: bool, actual: &Value, expected: &Value) -> Result<()> {
    if retail {
        check_retail_schedule_bindings(actual, expected)?;
    }
    check(expected == actual, "WRONG_FINAL_SCHEDULE")
}

fn check_retail_schedule_bindings(actual: &Value, expected: &Value) -> Result<()> {
    for (actual, expected) in rows(&actual["matches"])?.iter().zip(rows(&expected["matches"])?) {
        if actual["matchIndex"] == expected["matchIndex"] && actual["stage"] == expected["stage"] {
            check(actual["scenarioSeed"] == expected["scenarioSeed"], "SCENARIO_BINDING_MISMATCH")?;
            check(actual["priorityBaseSeat"] == expected["priorityBaseSeat"], "PRIORITY_BASE_MISMATCH")?;
        }
    }
    Ok(())
}

fn verify_retail_calibration(bundle: &EvidenceFiles, files: &BTreeSet<String>, report: &Value, ruleset: &Value,
    ruleset_hash: &str) -> Result<&'static str> {
    let status = calibration::validate_retail(report, ruleset, ruleset_hash)
        .map_err(|_| "CALIBRATION_BINDING_MISMATCH")?;
    for reference in rows(&report["retailCheckEvidence"])? {
        let expected = string(&reference["evidenceSha256"])?;
        let content = files.iter().find_map(|path| {
            bundle.get(path).filter(|bytes| raw(bytes) == expected)
        }).ok_or("CALIBRATION_BINDING_MISMATCH")?;
        check(!content.is_empty(), "CALIBRATION_BINDING_MISMATCH")?;
        // B0 binds exact bytes but specifies no artifact for this gate with Match coverage,
        // a Ruleset/runtime binding and outcomes. Such bytes cannot authorize an evaluated gate.
        return Err("CALIBRATION_BINDING_MISMATCH");
    }
    Ok(status)
}

fn raw(bytes: &[u8]) -> String {
    hex::encode(codec::sha256_raw(bytes))
}
