//! Independent OFFLINE calibration admission and replay (lane 3E).
//!
//! Contract: `ETHWorld_Wave3/reports/OFFLINE_CALIBRATION_CONTRACT_offline-cal-2.md`.
//!
//! This is a separate evidence class. It shares with the producer only the offline document types and digests of
//! `canonical-codec`. It enumerates the logical Matches itself, recomputes the Stream 19 priority itself, replays every
//! accepted attempt with the production independent replay (`replay::run`) and rebuilds the ledgers and the inventory
//! from what it found, comparing them byte for byte. It never uses the Engine, the Agent Runtime, the producer or the
//! scheduler of the tournament runner.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

use canonical_codec::B256;
use canonical_codec::offline::{
    self, AttemptRecord, Disposition, Manifest, MatchKey, PathKind, Plan, build_ledger, classify_path,
    parse_manifest, terminal_rows,
};

use crate::*;

type Failure = &'static str;

mod directory;
pub use directory::verify_offline_directory;

#[derive(Default)]
struct Timings {
    parse: Duration,
    replay: Duration,
    reconciliation: Duration,
}

fn timed<T>(total: &mut Duration, operation: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = operation();
    *total += start.elapsed();
    result
}

const SIDECARS: [(&str, &str); 3] = [
    ("agent-inputs.json", "agent-inputs"),
    ("observation-sidecar.json", "observation-sidecar"),
    ("byte-counter-sidecar.json", "byte-counter-sidecar"),
];

const TRUSTED_FACTS: [&str; 7] = [
    "Infrastructure void classification and completeness of the attempt history are trusted publisher facts: a publisher who controls the whole bundle can replace a completed attempt by a voided one and rebuild every digest.",
    "Delivered Observation pipe bytes are not captured: Observations are established by the Engine commitment and the replayed observation sidecar only.",
    "Attribution of an Action stream to the named policy executable and the build provenance fields are recorded claims, not proven by replay.",
    "Replay cannot detect substitution of a recorded Agent action followed by consistent transitions and commitments.",
    "Bundle integrity beyond the out-of-band plan anchor (and the optional inventory anchor) is self-consistency only.",
    "Epoch and Match selection are chosen by the plan author: seed shopping before the plan anchor is published is not detectable here.",
    "Execution is not verified; nothing here authorizes Ranked or calibrates the public Ruleset.",
];

/// Verify an offline calibration bundle against an out-of-band plan anchor (and optionally an inventory anchor).
pub fn verify_offline(bundle: &EvidenceFiles, plan_anchor: &str, inventory_anchor: Option<&str>) -> Value {
    let paths = bundle.keys().map(String::as_str).collect();
    let read = |path: &str| bundle.get(path).map(|data| Cow::Borrowed(data.as_slice())).ok_or("OFFLINE_EVIDENCE_FILE_MISSING");
    finish(run(paths, read, plan_anchor, inventory_anchor, &mut Timings::default()))
}

fn finish(result: Result<Value>) -> Value {
    match result {
        Ok(report) => report,
        Err(code) => report("OFFLINE_VERIFICATION_FAILED", vec![code], Value::Null, json!([]), json!([]), None),
    }
}

fn report(verdict: &str, failed: Vec<&str>, plan: Value, matches: Value, missing: Value, inventory: Option<String>) -> Value {
    json!({
        "evidenceClass": "OFFLINE_CALIBRATION_NOT_TOURNAMENT",
        "schemaRevision": offline::REVISION,
        "verdict": verdict,
        "failedChecks": failed,
        "coverage": plan["coverage"],
        "coverageComplete": verdict == "OFFLINE_TRACE_VERIFIED",
        "planSha256": plan["planSha256"],
        "suiteId": plan["suiteId"],
        "inventorySha256": inventory,
        "matches": matches,
        "missing": missing,
        "rankedAuthorization": "NONE",
        "publicCalibration": "NOT_CALIBRATED",
        "execution": "EXECUTION_NOT_VERIFIED",
        "attemptHistory": "TRUSTED_PUBLISHER_CLAIM",
        "trustedFacts": TRUSTED_FACTS,
    })
}

fn hex64(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn raw(bytes: &[u8]) -> String {
    hex::encode(codec::sha256_raw(bytes))
}

fn code<T>(result: std::result::Result<T, codec::CodecError>) -> std::result::Result<T, Failure> {
    result.map_err(|error| error.code)
}

fn canonical(value: &Value) -> std::result::Result<Vec<u8>, Failure> {
    code(codec::canonicalize_json(&serde_json::to_vec(value).map_err(|_| "SCHEMA")?))
}

/// This verifier's own enumeration of a plan's logical Matches (arm, then Scenario, Tier, rotation).
fn expected_keys(plan: &Plan) -> Vec<MatchKey> {
    let mut keys = Vec::new();
    for arm in &plan.arms {
        for scenario in 0..plan.scenario_count {
            for tier in 0..3u8 {
                for rotation in 0..6u8 {
                    let index = (scenario * 3 + u32::from(tier)) * 6 + u32::from(rotation);
                    if plan.selection.as_ref().is_none_or(|rows| rows.binary_search(&index).is_ok()) {
                        keys.push(MatchKey { arm_id: arm.id.clone(), stage: plan.stage, scenario_index: scenario, tier, rotation });
                    }
                }
            }
        }
    }
    keys
}

struct Replayed {
    manifest: Manifest,
    score: [schedule::Score; 6],
    final_marks: Vec<String>,
}

fn voided_reason(trace: &[u8]) -> std::result::Result<String, Failure> {
    let text = std::str::from_utf8(trace).map_err(|_| "SCHEMA")?;
    let last = text.lines().last().ok_or("MISSING_TRACE_END")?;
    let record = code(codec::parse_json(last.as_bytes()))?;
    let reason = string(&record["reason"])?.to_owned();
    check(offline::VOID_REASONS.contains(&reason.as_str()), "OFFLINE_VOID_REASON")?;
    Ok(reason)
}

fn run<'a>(
    paths: BTreeSet<&str>,
    mut read: impl FnMut(&str) -> Result<Cow<'a, [u8]>>,
    plan_anchor: &str,
    inventory_anchor: Option<&str>,
    timings: &mut Timings,
) -> Result<Value> {
    check(hex64(plan_anchor) && inventory_anchor.is_none_or(hex64), "OFFLINE_PLAN_MISMATCH")?;
    let mut hashes = BTreeMap::new();
    let mut file = |path: &str, missing: Failure| {
        check(paths.contains(path), missing)?;
        let bytes = read(path)?;
        let digest = raw(&bytes);
        hashes.insert(path.to_owned(), digest.clone());
        Ok((bytes, digest))
    };
    let (plan_bytes, _) = file(offline::PLAN_PATH, "OFFLINE_PLAN_MISSING")?;
    let plan = timed(&mut timings.parse, || code(Plan::parse(&plan_bytes)))?;
    check(plan.sha256 == plan_anchor, "OFFLINE_PLAN_MISMATCH")?;
    check(plan.stage == 2, "OFFLINE_ENUMERATION_ONLY")?;

    // Typed Ruleset and nested Runtime Configuration are recomputed here, never trusted from the plan.
    let (ruleset_bytes, _) = file(offline::RULESET_PATH, "OFFLINE_RULESET_MISSING")?;
    let ruleset = timed(&mut timings.parse, || retail_document("ruleset", &ruleset_bytes))?;
    check(hex::encode(retail_digest(&ruleset, "RULESET", "ruleset")?) == plan.ruleset_sha256
        && hex::encode(retail_digest(&ruleset["runtime"], "RUNTIME_CONFIGURATION", "runtime-configuration")?) == plan.runtime_sha256,
        "OFFLINE_PLAN_MISMATCH")?;

    // Namespace: every path must be an offline path of this plan.
    let roots: BTreeSet<&str> = plan.arms.iter().map(|arm| arm.root_sha256.as_str()).collect();
    let mut present: BTreeMap<(String, u32, u8), BTreeSet<String>> = BTreeMap::new();
    let mut ledgers = BTreeSet::new();
    for path in &paths {
        match code(classify_path(path))? {
            PathKind::Plan | PathKind::Ruleset | PathKind::Inventory => {}
            PathKind::ArmLedger { arm_root } => {
                check(roots.contains(arm_root.as_str()), "OFFLINE_ARM_ROOT_MISMATCH")?;
                ledgers.insert(arm_root);
            }
            PathKind::MatchFile { arm_root, stage, match_index, attempt, name } => {
                check(roots.contains(arm_root.as_str()), "OFFLINE_ARM_ROOT_MISMATCH")?;
                check(stage == plan.stage, "OFFLINE_NAMESPACE_PATH")?;
                present.entry((arm_root, match_index, attempt)).or_default().insert(name);
            }
        }
    }

    let keys = expected_keys(&plan);
    let expected: BTreeSet<(String, u32)> = keys.iter()
        .map(|key| (plan.arm(&key.arm_id).expect("expected keys name plan arms").root_sha256.clone(), key.match_index())).collect();
    check(present.keys().all(|(root, index, _)| expected.contains(&(root.clone(), *index))), "OFFLINE_COVERAGE_MISMATCH")?;

    let mut matches = Vec::new();
    let mut missing = Vec::new();
    let mut ledger_rows: BTreeMap<String, BTreeMap<u32, Vec<AttemptRecord>>> = BTreeMap::new();
    for key in &keys {
        let arm = plan.arm(&key.arm_id).expect("expected keys name plan arms");
        let index = key.match_index();
        let attempts_present: Vec<u8> = (1..=3u8)
            .filter(|attempt| present.contains_key(&(arm.root_sha256.clone(), index, *attempt))).collect();
        if attempts_present.is_empty() {
            missing.push(json!({"armId": key.arm_id, "matchIndex": decimal(index), "reason": "NOT_EXECUTED"}));
            continue;
        }
        check(attempts_present.iter().enumerate().all(|(position, attempt)| usize::from(*attempt) == position + 1), "OFFLINE_ATTEMPT_ORDER")?;
        let mut records = Vec::new();
        let mut accepted: Option<Replayed> = None;
        let mut accepted_attempt = 0u8;
        for attempt in attempts_present {
            check(accepted.is_none(), "OFFLINE_RETRY_UNACCOUNTED")?;
            let folder = offline::match_dir(&arm.root_sha256, plan.stage, index, attempt);
            let names = &present[&(arm.root_sha256.clone(), index, attempt)];
            let mut attempt_file = |name: &str| file(&format!("{folder}/{name}"), "OFFLINE_EVIDENCE_FILE_MISSING");
            let (manifest_bytes, manifest_raw_sha256) = attempt_file("offline-match-manifest.json")?;
            let manifest = timed(&mut timings.parse, || code(parse_manifest(&plan, &manifest_bytes)))?;
            check(manifest.attempt == attempt && manifest.key == *key && manifest.arm_root_sha256 == arm.root_sha256
                && manifest.match_index() == index, "OFFLINE_MATCH_KEY_MISMATCH")?;
            let (trace_bytes, trace_raw_sha256) = attempt_file("trace.jsonl")?;
            let trace = timed(&mut timings.parse, || trace::Trace::read_offline(&trace_bytes, manifest.digest()))?;
            check(retail_scenario::priority_base(manifest.scenario_seed.parse::<B256>().map_err(|_| "SCHEMA")?)?
                == usize::from(manifest.priority_base), "OFFLINE_PRIORITY_MISMATCH")?;
            let projection = json!({
                "tierId": decimal(key.tier), "scenarioSeed": manifest.scenario_seed,
                "priorityBaseSeat": decimal(manifest.priority_base), "rulesetSha256": manifest.ruleset_sha256,
                "genesisStateSha256": manifest.genesis_sha256,
            });
            let mut record = AttemptRecord {
                attempt, disposition: Disposition::Voided, void_reason: None,
                manifest_raw_sha256, trace_raw_sha256, sidecars: None, terminal_rows: None,
            };
            if trace.voided() {
                check(names.len() == 2, "OFFLINE_NAMESPACE_PATH")?;
                timed(&mut timings.replay, || replay::verify_void_genesis(&ruleset, &projection, trace))?;
                record.void_reason = Some(timed(&mut timings.parse, || voided_reason(&trace_bytes))?);
            } else {
                let mut documents = Vec::new();
                let mut hashes = Vec::new();
                for (name, schema) in SIDECARS {
                    let (bytes, digest) = attempt_file(name)?;
                    hashes.push(digest);
                    documents.push(timed(&mut timings.parse, || retail_document(schema, &bytes))?);
                }
                let score = timed(&mut timings.replay, || replay::run(&ruleset, &projection, trace, &documents[0], &documents[1], &documents[2]))?;
                let final_marks = timed(&mut timings.parse, || final_marks(&trace_bytes))?;
                record.disposition = Disposition::Completed;
                record.sidecars = Some([hashes[0].clone(), hashes[1].clone(), hashes[2].clone()]);
                record.terminal_rows = Some(terminal_rows(&score.iter()
                    .map(|row| (row.profit.to_string(), row.attempts.to_string())).collect::<Vec<_>>()));
                accepted = Some(Replayed { manifest, score, final_marks });
                accepted_attempt = attempt;
            }
            records.push(record);
        }
        let aggregate_start = Instant::now();
        let attempts: Vec<Value> = records.iter().map(|record| json!({
            "attempt": decimal(record.attempt),
            "disposition": if record.disposition == Disposition::Completed { "COMPLETED" } else { "VOIDED" },
            "voidReason": record.void_reason,
        })).collect();
        match accepted {
            Some(replayed) => {
                let manifest = &replayed.manifest;
                let seat_rows: Vec<Value> = manifest.seats.iter().map(|seat| {
                    let seat_id = usize::from(seat.seat_id);
                    json!({
                        "seatId": decimal(seat.seat_id), "lineupSlot": decimal(seat.lineup_slot), "policyId": seat.policy_id,
                        "policyIdentitySha256": seat.policy_identity_sha256, "calibrationRole": seat.role,
                        "profitMgc": replayed.score[seat_id].profit.to_string(), "finalMarkMgc": replayed.final_marks[seat_id],
                        "attemptsUsed": replayed.score[seat_id].attempts.to_string(),
                    })
                }).collect();
                matches.push(json!({
                    "armId": key.arm_id, "matchIndex": decimal(index), "matchEvidenceId": manifest.evidence_id,
                    "acceptedAttempt": decimal(accepted_attempt), "attempts": attempts, "seatRows": seat_rows,
                }));
            }
            None => missing.push(json!({
                "armId": key.arm_id, "matchIndex": decimal(index),
                "reason": if records.len() == 3 { "RETRIES_EXHAUSTED" } else { "RETRIES_PENDING" },
                "attempts": attempts,
            })),
        }
        ledger_rows.entry(arm.root_sha256.clone()).or_default().insert(index, records);
        timings.reconciliation += aggregate_start.elapsed();
    }

    let aggregate_start = Instant::now();
    // Ledgers: rebuilt from what this verifier found and compared byte for byte with the stored ones.
    for arm in &plan.arms {
        check(ledgers.contains(&arm.root_sha256), "OFFLINE_LEDGER_MISMATCH")?;
        let rows = ledger_rows.remove(&arm.root_sha256).unwrap_or_default();
        let (expected_ledger, _) = code(build_ledger(&plan.sha256, &arm.id, &arm.root_sha256, plan.stage, &rows))?;
        let path = format!("{}{}/attempt-ledger.json", offline::ARM_DIR_PREFIX, arm.root_sha256);
        let (stored, _) = file(&path, "OFFLINE_LEDGER_MISMATCH")?;
        check(*stored == canonical(&expected_ledger)?, "OFFLINE_LEDGER_MISMATCH")?;
    }

    // Inventory: every non-inventory file, in order, with raw digests; compared byte for byte.
    check(paths.contains(offline::INVENTORY_PATH), "OFFLINE_INVENTORY_MISMATCH")?;
    let stored = read(offline::INVENTORY_PATH)?;
    check(hashes.len() + 1 == paths.len(), "OFFLINE_INVENTORY_MISMATCH")?;
    let inventory_rows: Vec<_> = hashes.into_iter().map(|(path, digest)| json!({"path": path, "sha256": digest})).collect();
    let inventory = json!({"schemaRevision": offline::REVISION, "planSha256": plan.sha256, "files": inventory_rows});
    let inventory_digest = code(offline::typed_digest("OFFLINE_CAL_INVENTORY", &inventory))?;
    check(*stored == canonical(&inventory)?, "OFFLINE_INVENTORY_MISMATCH")?;
    let inventory_digest = hex::encode(inventory_digest);
    check(inventory_anchor.is_none_or(|anchor| anchor == inventory_digest), "OFFLINE_INVENTORY_MISMATCH")?;

    let verdict = if missing.is_empty() { "OFFLINE_TRACE_VERIFIED" } else { "OFFLINE_INCOMPLETE" };
    let plan_facts = json!({"coverage": plan.coverage().label(), "planSha256": plan.sha256, "suiteId": plan.suite_id});
    let output = report(verdict, Vec::new(), plan_facts, Value::Array(matches), Value::Array(missing), Some(inventory_digest));
    timings.reconciliation += aggregate_start.elapsed();
    Ok(output)
}

/// `finalMarkMgc` per Seat from the trace `MATCH_END`; only read after the replay reproduced it.
fn final_marks(trace: &[u8]) -> std::result::Result<Vec<String>, Failure> {
    let text = std::str::from_utf8(trace).map_err(|_| "SCHEMA")?;
    for line in text.lines() {
        let record = code(codec::parse_json(line.as_bytes()))?;
        if record["event"]["type"] == "MATCH_END" {
            let marks = rows(&record["event"]["payload"]["finalMarks"])?;
            return marks.iter().map(|mark| string(&mark["finalMarkMgc"]).map(str::to_owned)).collect();
        }
    }
    Err("MISSING_TRACE_END")
}
