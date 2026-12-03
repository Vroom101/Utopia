use std::{cmp::Reverse, collections::{BTreeMap, BTreeSet}};

use crate::*;
#[cfg(test)]
#[path = "../../../tests/verifier/retail_bindings.rs"]
mod retail_binding_tests;

const TIERS: [&str; 3] = ["Constrained", "Standard", "Expanded"];

#[derive(Clone, Copy, Default)]
pub(crate) struct Score {
    pub profit: i128,
    pub attempts: u128,
}

#[derive(Clone)]
struct Standing {
    entrant: Value,
    tiers: [i128; 3],
    attempts: u128,
}

impl Standing {
    fn key(&self) -> (Reverse<i128>, Reverse<i128>, u128) {
        (Reverse(self.tiers.iter().sum()), Reverse(*self.tiers.iter().min().unwrap()), self.attempts)
    }

    fn row(&self, rank: Option<usize>) -> Value {
        let mut row = self.entrant.clone();
        row["tierScores"] = json!({TIERS[0]: decimal(self.tiers[0]), TIERS[1]: decimal(self.tiers[1]),
            TIERS[2]: decimal(self.tiers[2])});
        row["stageScore"] = decimal(self.tiers.iter().sum::<i128>());
        row["worstTier"] = decimal(self.tiers.iter().min().unwrap());
        row["toolAttempts"] = decimal(self.attempts);
        if let Some(rank) = rank {
            row["rank"] = decimal(rank);
        }
        row
    }
}

pub(crate) struct Schedule<'a> {
    pub season: &'a Value,
    pub ruleset: &'a Value,
    pub runtime_hash: &'a str,
    pub policy: &'a Value,
    pub baselines: &'a Value,
}

impl Schedule<'_> {
    fn match_row(&self, stage: u8, scenario_index: u32, tier: u8, index: u32, rotation: usize,
        entrants: &[Value]) -> Result<Value> {
        let master: codec::B256 = parsed(&self.season["masterSeed"])?;
        let scenario = codec::derive_scenario_seed(master, stage, scenario_index);
        let seed = codec::derive_match_seed(scenario, tier, index);
        let mut seats = vec![Value::Null; 6];
        for (index, entrant) in entrants.iter().enumerate() {
            let seat = (index + rotation) % 6;
            let mut row = entrant.clone();
            row["seatId"] = decimal(seat);
            row["agentSeed"] = decimal(hex::encode(codec::derive_agent_seed(seed, seat as u8)));
            if row["kind"] == "1" {
                let artifact = parsed(&row["artifactSha256"])?;
                let baseline_seed = codec::derive_baseline_seed(scenario, tier, seat as u8,
                    string(&row["baselineId"])?, artifact, self.baselines).map_err(|error| error.code)?;
                row["baselineSeed"] = decimal(hex::encode(baseline_seed));
            }
            seats[seat] = row;
        }
        let base = if self.ruleset["schemaVersion"] == "0.9" {
            crate::retail_scenario::priority_base(scenario)?
        } else { 0 };
        Ok(json!({"stage": decimal(stage), "scenarioIndex": decimal(scenario_index), "tierId": decimal(tier),
            "matchIndex": decimal(index), "priorityBaseSeat": decimal(base), "seats": seats,
            "scenarioSeed": hex::encode(scenario), "matchSeed": hex::encode(seed)}))
    }

    pub fn qualification(&self, entrants: &[Value]) -> Result<Vec<Value>> {
        let cycle = rows(&self.policy["qualificationEvaluatedSeats"])?;
        check(n(&self.policy["qualificationScenarios"])? == cycle.len() as u128, "WRONG_SCHEDULE")?;
        let mut plan = Vec::new();
        for entrant in entrants {
            let seats = std::iter::once(entrant.clone()).chain(rows(&self.baselines["baselines"])?.iter().cloned())
                .collect::<Vec<_>>();
            for (scenario, rotation) in cycle.iter().enumerate() {
                for tier in rows(&self.policy["tiers"])? {
                    plan.push(self.match_row(0, scenario as u32, number(tier)?, plan.len() as u32,
                        number(rotation)?, &seats)?);
                }
            }
        }
        Ok(plan)
    }

    pub fn finals(&self, entrants: &[Value]) -> Result<Vec<Value>> {
        let mut plan = Vec::new();
        for scenario in 0..number(&self.policy["finalScenarios"])? {
            for tier in rows(&self.policy["tiers"])? {
                plan.push(self.match_row(1, scenario, number(tier)?, plan.len() as u32,
                    (scenario % 6) as usize, entrants)?);
            }
        }
        Ok(plan)
    }

    pub fn replay(&self, bundle: &EvidenceFiles, files: &BTreeSet<String>, plan: &[Value], stage: u8)
        -> Result<Vec<[Score; 6]>> {
        let mut expected_paths = BTreeSet::new();
        let mut scores = Vec::with_capacity(plan.len());
        let retail = self.ruleset["schemaVersion"] == "0.9";
        for entry in plan {
            let mut accepted = None;
            let mut attempts = 0;
            for attempt in 1..=3 {
                let folder = format!("matches/{}-{}/attempt-{attempt}", stage, string(&entry["matchIndex"])?);
                let path = format!("{folder}/match-manifest.json");
                if !files.contains(&path) {
                    continue;
                }
                attempts += 1;
                check(attempt == attempts && accepted.is_none(), "UNACCOUNTED_INFRASTRUCTURE_RETRY")?;
                let manifest = if retail {
                    retail_document("match-manifest", file(bundle, &path)?)?
                } else {
                    document(bundle, &path, "match-manifest")?
                };
                if retail {
                    check(manifest["scenarioSeed"] == entry["scenarioSeed"], "SCENARIO_BINDING_MISMATCH")?;
                    check(manifest["priorityBaseSeat"] == entry["priorityBaseSeat"], "PRIORITY_BASE_MISMATCH")?;
                }
                check(manifest["seats"] == entry["seats"], "INCORRECT_ARTIFACT_REFERENCE")?;
                for (key, expected) in entry.as_object().ok_or("SCHEMA")? {
                    check(manifest[key] == *expected, "WRONG_MATCH_MANIFEST")?;
                }
                check(manifest["seasonId"] == self.season["seasonId"]
                    && manifest["rulesetSha256"] == self.season["rulesetSha256"]
                    && manifest["runtimeConfigurationSha256"] == self.runtime_hash
                    && manifest["attempt"] == decimal(attempt), "WRONG_MATCH_MANIFEST")?;
                expected_paths.insert(path);
                let trace_path = format!("{folder}/trace.jsonl");
                check(files.contains(&trace_path), "MISSING_EVIDENCE_FILE")?;
                let trace = trace::Trace::read(file(bundle, &trace_path)?, &manifest)?;
                let sidecar = |name| {
                    let path = format!("{folder}/{name}.json");
                    check(files.contains(&path), "MISSING_EVIDENCE_FILE")?;
                    let bytes = file(bundle, &path)?;
                    if retail {
                        return retail_document(name, bytes);
                    }
                    if name == "agent-inputs" {
                        codec::parse_json(bytes)
                    } else {
                        codec::validate_json(name, bytes)
                    }.map_err(|error| error.code)
                };
                if trace.voided() {
                    if retail {
                        for name in ["agent-inputs", "observation-sidecar", "byte-counter-sidecar"] {
                            if files.contains(&format!("{folder}/{name}.json")) {
                                sidecar(name)?;
                            }
                        }
                    }
                    continue;
                }
                accepted = Some(replay::run(self.ruleset, &manifest, trace,
                    &sidecar("agent-inputs")?, &sidecar("observation-sidecar")?, &sidecar("byte-counter-sidecar")?)?);
            }
            scores.push(accepted.ok_or("MISSING_MATCH")?);
        }
        let prefix = format!("matches/{stage}-");
        if retail {
            for path in files.iter().filter(|path| path.starts_with(&prefix)) {
                let (folder, _) = path.rsplit_once('/').ok_or("UNACCOUNTED_INFRASTRUCTURE_RETRY")?;
                check(expected_paths.contains(&format!("{folder}/match-manifest.json")), "UNACCOUNTED_INFRASTRUCTURE_RETRY")?;
            }
        }
        check(files.iter().all(|path| !path.starts_with(&prefix) || !path.ends_with("/match-manifest.json")
            || expected_paths.contains(path)), "UNEXPECTED_MATCH")?;
        Ok(scores)
    }
}

pub(crate) fn submission(row: &Value) -> Value {
    json!({"kind": "0", "participantId": row["participantId"], "slot": row["slot"],
        "submissionSeq": row["submissionSeq"], "artifactSha256": row["artifactSha256"]})
}

pub(crate) fn roster_row(entrant: &Value) -> Value {
    let mut row = entrant.clone();
    row.as_object_mut().expect("entrant object").remove("submissionSeq");
    row
}

pub(crate) fn qualification_result(entrants: &[Value], plan: &[Value], scores: &[[Score; 6]], season: &Value)
    -> Result<(Value, Vec<Value>)> {
    let mut standings = entrants.iter().cloned().map(|entrant| Standing { entrant, tiers: [0; 3], attempts: 0 })
        .collect::<Vec<_>>();
    for (index, (entry, score)) in plan.iter().zip(scores).enumerate() {
        let entrant = &mut standings[index / (plan.len() / entrants.len())];
        let seat = rows(&entry["seats"])?.iter().position(|row| row["kind"] == "0").ok_or("WRONG_SCHEDULE")?;
        add_score(entrant, number(&entry["tierId"])?, score[seat])?;
    }
    standings.sort_by_key(Standing::key);
    let result = result_rows(&standings, season, "0");
    let mut best = BTreeMap::new();
    for entry in standings {
        let participant: u32 = number(&entry.entrant["participantId"])?;
        let sequence: u64 = number(&entry.entrant["submissionSeq"])?;
        best.entry(participant).and_modify(|(key, seq, entrant)| {
            if (entry.key(), sequence) < (*key, *seq) {
                (*key, *seq, *entrant) = (entry.key(), sequence, entry.entrant.clone());
            }
        }).or_insert_with(|| (entry.key(), sequence, entry.entrant));
    }
    Ok((result, best.into_values().map(|(_, _, entrant)| entrant).collect()))
}

pub(crate) fn final_result(entrants: &[Value], plan: &[Value], scores: &[[Score; 6]], season: &Value)
    -> Result<Value> {
    let mut standings = entrants.iter().cloned().map(|entrant| Standing { entrant, tiers: [0; 3], attempts: 0 })
        .collect::<Vec<_>>();
    for (entry, scores) in plan.iter().zip(scores) {
        let rotation = number::<usize>(&entry["scenarioIndex"])? % 6;
        for (index, standing) in standings.iter_mut().enumerate() {
            add_score(standing, number(&entry["tierId"])?, scores[(index + rotation) % 6])?;
        }
    }
    standings.sort_by_key(|standing| (standing.entrant["kind"] == "1",
        if standing.entrant["kind"] == "0" { Some(standing.key()) } else { None }));
    Ok(result_rows(&standings, season, "1"))
}

fn add_score(standing: &mut Standing, tier: usize, score: Score) -> Result<()> {
    let tier = standing.tiers.get_mut(tier).ok_or("WRONG_SCHEDULE")?;
    *tier = tier.checked_add(score.profit).ok_or("ARITHMETIC")?;
    standing.attempts = standing.attempts.checked_add(score.attempts).ok_or("ARITHMETIC")?;
    Ok(())
}

fn result_rows(standings: &[Standing], season: &Value, stage: &str) -> Value {
    let mut previous = None;
    let mut rank = 0;
    let rankings = standings.iter().enumerate().map(|(position, standing)| {
        if standing.entrant["kind"] == "1" {
            return standing.row(None);
        }
        let key = standing.key();
        if previous != Some(key) {
            previous = Some(key);
            rank = position + 1;
        }
        standing.row(Some(rank))
    }).collect::<Vec<_>>();
    json!({"schemaVersion": "0.8", "seasonId": season["seasonId"], "stage": stage, "rankings": rankings})
}

pub(crate) fn tier_name(tier: usize) -> Result<&'static str> {
    TIERS.get(tier).copied().ok_or("WRONG_SCHEDULE")
}


#[cfg(test)]
mod tests {
    use super::*;

    fn frozen_set() -> Value {
        let rosters: Value =
            serde_json::from_str(include_str!("../../../fixtures/golden/final-roster.json")).unwrap();
        rosters["valid"][0]["baselineSet"].clone()
    }

    fn finals_with(entrants: &[Value], set: &Value) -> Result<Vec<Value>> {
        let season = json!({"masterSeed": hex::encode([7u8; 32])});
        let policy = json!({"finalScenarios": "1", "tiers": ["0"]});
        let schedule = Schedule { season: &season, ruleset: &Value::Null, runtime_hash: "", policy: &policy,
            baselines: set };
        schedule.finals(entrants)
    }

    fn entrants_from(set: &Value) -> Vec<Value> {
        let participant = json!({"kind": "0", "participantId": "1", "slot": "0",
            "artifactSha256": "00000000000000000000000000000000000000000000000000000000000000aa"});
        std::iter::once(participant).chain(set["baselines"].as_array().unwrap().iter().cloned()).collect()
    }

    #[test]
    fn schedule_accepts_frozen_baselines() {
        let set = frozen_set();
        assert_eq!(finals_with(&entrants_from(&set), &set).unwrap().len(), 1);
    }

    #[test]
    fn schedule_rejects_baseline_artifact_outside_frozen_set() {
        let set = frozen_set();
        let mut entrants = entrants_from(&set);
        entrants[2]["artifactSha256"] =
            json!("00000000000000000000000000000000000000000000000000000000000000ff");
        assert_eq!(finals_with(&entrants, &set).unwrap_err(), "BASELINE_ARTIFACT_UNKNOWN");
    }
}
