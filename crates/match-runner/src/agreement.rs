//! Four-way Observation agreement for a written run.
//!
//! Sources compared for every (Match, Turn, Seat):
//! 1. the exact frame bytes the host wrote to the live Agent pipe (`delivered-observations.jsonl`, produced
//!    by a `delivered-capture` build),
//! 2. the Engine's `OBSERVATION_ISSUED` commitment in the recorded trace,
//! 3. the captured `observation-sidecar.json` row,
//! 4. the independent verifier's verdict, obtained only through its public request/response entry point.
//!    The verifier rebuilds every Observation from its own replay state and rejects a sidecar row that
//!    differs (`OBSERVATION_MISMATCH`); a clean report therefore stands for an independent reconstruction
//!    that agrees with the sidecar. This function never copies verifier logic.
//!
//! Coverage: an Observation must exist for every Seat and Turn in which the recorded lifecycle leaves the Seat
//! active. A recorded `RUNTIME_FAILURE` or `BANKRUPTCY` ends delivery from the following Turn.
//! Nothing is ever manufactured: absent Observations stay absent and are reported as justified absences.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value, json};

use crate::util::{Result, RunnerError, dec, num, typed_for};

const SEATS: usize = 6;
const HOST_FRAME_CAP: usize = 4678;

type Key = (u16, usize);

struct MatchData {
    delivered: BTreeMap<Key, (Value, String)>,
    engine: BTreeMap<Key, String>,
    sidecar: BTreeMap<Key, Value>,
    terminal: BTreeMap<usize, (u16, u128, String)>,
}

fn parse<T: std::str::FromStr>(value: &Value) -> Result<T> {
    value.as_str().and_then(|text| text.parse().ok())
        .ok_or_else(|| RunnerError::new("SCHEMA", format!("expected a decimal string, found {value}")))
}

/// Compare the sources of a written run. `report` is the verifier's response for its bundle. `None` is only for
/// Match-level cases the Season-level verifier cannot take (the table then names the verifier as not consulted
/// and reports `AGREE_THREE_WAY`).
pub fn four_way_agreement(run_dir: &Path, report: Option<&Value>) -> Result<Value> {
    let files = crate::read_bundle(run_dir)?;
    let ruleset = files.get("ruleset.json").ok_or_else(|| RunnerError::new("SETUP", "bundle has no ruleset.json"))?;
    let ruleset = canonical_codec::parse_json(ruleset)?;
    let retail = ruleset["schemaVersion"] == "0.9";
    let turns: u16 = parse(&ruleset["match"]["turns"])?;
    let delivered_text = std::fs::read_to_string(run_dir.join("delivered-observations.jsonl")).map_err(|_| RunnerError::new(
        "SETUP", "delivered-observations.jsonl is missing: the run was not captured by a delivered-capture build"))?;
    let verdict = report.map_or(&Value::Null, |report| &report["output"]);
    let mut violations: Vec<Value> = Vec::new();
    if let Some(report) = report {
        let verified = report["ok"] == true && verdict["transitions"] == "TRACE_VERIFIED"
            && verdict["commitment"] == "COMMITMENT_VERIFIED" && verdict["evidence"] == "COMPLETE"
            && verdict["failedChecks"] == json!([]);
        if !verified {
            violations.push(json!({"kind": "VERIFIER_REJECTED", "report": report}));
        }
    }

    let mut delivered: BTreeMap<usize, BTreeMap<Key, (Value, String)>> = BTreeMap::new();
    let mut max_frame = 0usize;
    for line in delivered_text.lines() {
        let row = canonical_codec::parse_json(line.as_bytes())?;
        let (index, seat, turn): (usize, usize, u16) = (parse(&row["match"])?, parse(&row["seat"])?, parse(&row["turn"])?);
        let text = row["frame"].as_str().ok_or_else(|| RunnerError::new("SCHEMA", "delivered frame text"))?;
        let bytes = text.as_bytes();
        max_frame = max_frame.max(bytes.len());
        if bytes.len() > HOST_FRAME_CAP && retail {
            violations.push(json!({"kind": "FRAME_OVER_HOST_CAP", "match": index, "turn": turn, "seat": seat, "bytes": bytes.len()}));
        }
        if row["frameSha256"] != crate::util::raw_sha(bytes) {
            violations.push(json!({"kind": "CAPTURE_DIGEST", "match": index, "turn": turn, "seat": seat}));
        }
        let frame = if retail { canonical_codec::validate_json::retail_anchored("runtime-message", bytes, "0.9")? }
            else { canonical_codec::validate_json("runtime-message", bytes)? };
        if frame["type"] != "OBSERVATION" || frame["turn"] != dec(turn) {
            violations.push(json!({"kind": "FRAME_NOT_THE_TURN_OBSERVATION", "match": index, "turn": turn, "seat": seat}));
        }
        let digest = typed_for(retail, "observation", "OBSERVATION", &frame["observation"])?;
        if delivered.entry(index).or_default().insert((turn, seat), (frame["observation"].clone(), digest)).is_some() {
            violations.push(json!({"kind": "DUPLICATE_DELIVERY", "match": index, "turn": turn, "seat": seat}));
        }
    }

    let mut matches = Vec::new();
    let mut totals = [0usize; 5];
    for index in 0.. {
        let folder = format!("matches/0-{index}/attempt-1");
        let Some(trace) = files.get(&format!("{folder}/trace.jsonl")) else { break };
        let sidecar = canonical_codec::parse_json(files.get(&format!("{folder}/observation-sidecar.json"))
            .ok_or_else(|| RunnerError::new("SETUP", "observation sidecar missing"))?)?;
        let mut data = MatchData {
            delivered: delivered.remove(&index).unwrap_or_default(), engine: BTreeMap::new(),
            sidecar: BTreeMap::new(), terminal: BTreeMap::new(),
        };
        let recorded_turns = trace_turns(&mut data, trace, &sidecar, retail, index, &mut violations)?;
        if recorded_turns != turns {
            violations.push(json!({"kind": "TRACE_TURN_COUNT", "match": index,
                "expected": turns, "recorded": recorded_turns}));
        }
        let (expected, justified, agreeing) = classify(&data, turns, index, &mut violations);
        let delivered_count = data.delivered.len();
        for (position, value) in [expected, delivered_count, data.engine.len(), data.sidecar.len(), justified].into_iter().enumerate() {
            totals[position] += value;
        }
        let seats: Vec<Value> = (0..SEATS).map(|seat| json!({
            "seat": seat,
            "expected": (1..=turns).filter(|turn| expected_for(&data, *turn, seat)).count(),
            "delivered": data.delivered.keys().filter(|(_, s)| *s == seat).count(),
            "lifecycleEnd": data.terminal.get(&seat).map(|(turn, sequence, kind)| json!({"event": kind, "turn": turn, "sequence": sequence})),
        })).collect();
        matches.push(json!({
            "match": index, "turns": turns, "expectedObservations": expected, "deliveredFrames": delivered_count,
            "engineCommitments": data.engine.len(), "sidecarRows": data.sidecar.len(), "justifiedAbsences": justified,
            "fullyAgreeing": agreeing, "seats": seats,
        }));
    }
    if matches.is_empty() {
        violations.push(json!({"kind": "NO_MATCHES"}));
    }
    for (index, left) in delivered {
        if !left.is_empty() {
            violations.push(json!({"kind": "DELIVERY_WITHOUT_MATCH", "match": index, "frames": left.len()}));
        }
    }
    Ok(json!({
        "economyVersion": if retail { "0.9" } else { "0.8" },
        "sources": ["delivered pipe bytes", "Engine OBSERVATION_ISSUED commitment", "observation sidecar",
            "independent verifier verdict (public entry point)"],
        "verifier": if report.is_none() { json!("NOT_CONSULTED") } else { json!({"transitions": verdict["transitions"], "commitment": verdict["commitment"],
            "evidence": verdict["evidence"], "execution": verdict["execution"], "failedChecks": verdict["failedChecks"]}) },
        "matches": matches, "maxDeliveredFrameBytes": max_frame, "hostFrameCapBytes": HOST_FRAME_CAP,
        "totals": {"expected": totals[0], "delivered": totals[1], "engine": totals[2], "sidecar": totals[3],
            "justifiedAbsences": totals[4]},
        "violations": violations,
        "agreement": match (violations.is_empty(), report.is_some()) {
            (true, true) => "AGREE", (true, false) => "AGREE_THREE_WAY", (false, _) => "DISAGREE",
        },
    }))
}

fn expected_for(data: &MatchData, turn: u16, seat: usize) -> bool {
    // Runtime failure in COLLECT and bankruptcy in settlement both follow OBSERVE.
    data.terminal.get(&seat).is_none_or(|(end_turn, _, _)| turn <= *end_turn)
}

fn trace_turns(data: &mut MatchData, trace: &[u8], sidecar: &Value, retail: bool, index: usize,
    violations: &mut Vec<Value>) -> Result<u16> {
    let mut turns = 0;
    for line in std::str::from_utf8(trace).map_err(|_| RunnerError::new("SCHEMA", "trace is not UTF-8"))?.lines() {
        let record = canonical_codec::parse_json(line.as_bytes())?;
        if record["type"] != "EVENT" {
            continue;
        }
        let event = &record["event"];
        let (turn, sequence): (u16, u128) = (parse(&event["turn"])?, num(&event["sequence"])?);
        turns = turns.max(turn);
        match event["type"].as_str().unwrap_or_default() {
            "OBSERVATION_ISSUED" => {
                let seat: usize = parse(&event["payload"]["seat"])?;
                let digest = event["payload"]["observationSha256"].as_str().unwrap_or_default().to_owned();
                if data.engine.insert((turn, seat), digest).is_some() {
                    violations.push(json!({"kind": "DUPLICATE_COMMITMENT", "match": index, "turn": turn, "seat": seat}));
                }
            }
            kind @ ("RUNTIME_FAILURE" | "BANKRUPTCY") => {
                let seat: usize = parse(&event["payload"]["seat"])?;
                data.terminal.entry(seat).or_insert((turn, sequence, kind.to_owned()));
            }
            _ => {}
        }
    }
    for row in sidecar["observations"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let key = (parse(&row["turn"])?, parse(&row["seatId"])?);
        let digest = typed_for(retail, "observation", "OBSERVATION", &row["observation"])?;
        if data.sidecar.insert(key, json!({"observation": row["observation"], "digest": digest})).is_some() {
            violations.push(json!({"kind": "DUPLICATE_SIDECAR_ROW", "match": index, "turn": key.0, "seat": key.1}));
        }
    }
    Ok(turns)
}

fn classify(data: &MatchData, turns: u16, index: usize, violations: &mut Vec<Value>) -> (usize, usize, usize) {
    let keys: BTreeSet<Key> = data.delivered.keys().chain(data.engine.keys()).chain(data.sidecar.keys()).copied().collect();
    let (mut expected, mut justified, mut agreeing) = (0, 0, 0);
    for turn in 1..=turns {
        for seat in 0..SEATS {
            let key = (turn, seat);
            let should = expected_for(data, turn, seat);
            let present = (data.delivered.contains_key(&key), data.engine.contains_key(&key), data.sidecar.contains_key(&key));
            let at = |kind: &str| json!({"kind": kind, "match": index, "turn": turn, "seat": seat});
            if should {
                expected += 1;
                match present {
                    (true, true, true) => {
                        let (observation, digest) = &data.delivered[&key];
                        let sidecar = &data.sidecar[&key];
                        let mut agree = true;
                        if *observation != sidecar["observation"] {
                            violations.push(at("DELIVERED_DIFFERS_FROM_SIDECAR"));
                            agree = false;
                        }
                        if *digest != data.engine[&key] {
                            violations.push(at("DELIVERED_DIFFERS_FROM_ENGINE_COMMITMENT"));
                            agree = false;
                        }
                        if sidecar["digest"] != data.engine[&key] {
                            violations.push(at("SIDECAR_DIFFERS_FROM_ENGINE_COMMITMENT"));
                            agree = false;
                        }
                        agreeing += usize::from(agree);
                    }
                    _ => violations.push(json!({"kind": "MISSING_EXPECTED_OBSERVATION", "match": index, "turn": turn, "seat": seat,
                        "delivered": present.0, "engineCommitment": present.1, "sidecar": present.2})),
                }
            } else if present == (false, false, false) {
                justified += 1;
            } else {
                violations.push(at("OBSERVATION_AFTER_RECORDED_INACTIVITY"));
            }
        }
    }
    for (turn, seat) in keys {
        if turn == 0 || turn > turns || seat >= SEATS {
            violations.push(json!({"kind": "OBSERVATION_OUTSIDE_MATCH", "match": index, "turn": turn, "seat": seat}));
        }
    }
    (expected, justified, agreeing)
}
