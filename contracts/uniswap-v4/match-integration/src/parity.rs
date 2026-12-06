//! Native parity (profile P6): the identical Match through `match_runner::play` (no driver, same manifest, Seat
//! commands and Runtime limits) compared with the contract-backed run.
//!
//! Compared: every event, every Observation, the accepted Agent inputs and byte-counter frames, per-Turn Engine
//! state digests, final marks, terminal balances, the final state and the evidence bytes (trace included); and, per
//! committed Turn, the chain pool books against the Engine pools. The native per-Turn digests are obtained by
//! re-executing the native run's recorded Turn inputs through the pure `economy_engine::step` (checked to reproduce
//! the recorded events exactly). The contract run's sealed Engine inputs are replayed through the same pure step to
//! separate settlement parity from Agent nondeterminism. Nothing is hidden: every difference is listed.
use std::path::Path;

use match_runner::{Played, RetailScenario};
use serde_json::{json, Value};

use crate::driver::TurnRecord;
use crate::Result;

fn turns_of(rules: &Value) -> u16 {
    rules["match"]["turns"].as_str().and_then(|text| text.parse().ok()).unwrap_or(0)
}

/// Engine outputs of every Turn of a played Match, rebuilt from its recorded inputs. `Err` names the first Turn whose
/// rebuilt events differ from the recorded ones (for example after a runtime failure, which the frames do not carry).
pub fn rebuild_outputs(rules: &Value, manifest: &Value, played: &Played) -> std::result::Result<Vec<Value>, String> {
    let seed = manifest["scenarioSeed"].as_str().and_then(|text| text.parse().ok()).ok_or("scenarioSeed")?;
    let mut scenario = RetailScenario::new(seed, rules.to_string().as_bytes()).map_err(|e| e.to_string())?;
    let tier: u8 = manifest["tierId"].as_str().and_then(|t| t.parse().ok()).ok_or("tierId")?;
    let mut state = scenario.initial_state(tier).map_err(|e| e.to_string())?;
    // Input index -> (Turn, payload bytes), from the accepted frames of the byte-counter sidecar.
    let accepted: Vec<&Value> = played.frames.iter().filter(|frame| frame["failure"].is_null()).collect();
    if accepted.len() != played.inputs.len() {
        return Err("accepted frames and inputs differ in number".into());
    }
    let mut cursor = 2usize;
    let mut outputs = Vec::new();
    for turn in 1..=turns_of(rules) {
        let mut context = scenario.draw(turn).map_err(|e| e.to_string())?;
        context["tierId"] = manifest["tierId"].clone();
        context["priorityBaseSeat"] = manifest["priorityBaseSeat"].clone();
        let mut inputs = Vec::new();
        let mut sizes = Vec::new();
        for (frame, input) in accepted.iter().zip(&played.inputs) {
            if frame["turn"] == turn.to_string() {
                inputs.push(input.clone());
                sizes.push(json!((frame["rawPayloadHex"].as_str().unwrap_or("").len() / 2).to_string()));
            }
        }
        let sequence = played.events[cursor - 1]["sequence"].clone();
        let request = json!({"ruleset": rules, "prevState": state, "scenarioContext": context, "lastEventSequence": sequence,
            "agentInputs": inputs, "agentInputPayloadBytes": sizes, "runtimeFailureObservations": []});
        let output = economy_engine::step(&request).map_err(|e| format!("Turn {turn}: {} {}", e.code, e.reason))?;
        let events = output["events"].as_array().cloned().unwrap_or_default();
        if played.events.get(cursor..cursor + events.len()) != Some(events.as_slice()) {
            return Err(format!("Turn {turn}: rebuilt events differ from the recorded events"));
        }
        cursor += events.len();
        state = output["state"].clone();
        outputs.push(output);
    }
    if cursor != played.events.len() || state != played.final_state {
        return Err("rebuilt Match does not end at the recorded final state".into());
    }
    Ok(outputs)
}

fn first_event_difference(native: &[Value], contract: &[Value]) -> Option<Value> {
    let index = (0..native.len().max(contract.len())).find(|&i| native.get(i) != contract.get(i))?;
    let pick = |events: &[Value]| events.get(index).cloned().unwrap_or(Value::Null);
    let probe = contract.get(index).or(native.get(index)).cloned().unwrap_or(Value::Null);
    Some(json!({"index": index, "turn": probe["turn"], "sequence": probe["sequence"], "type": probe["type"],
        "native": pick(native), "contract": pick(contract)}))
}

fn first_index<T: PartialEq>(a: &[T], b: &[T]) -> Option<usize> {
    (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i))
}

fn pool_books(pools: &Value) -> Value {
    json!({"RAW": {"reserveQty": pools["RAW"]["reserveQty"], "reserveMgc": pools["RAW"]["reserveMgc"]},
        "PART": {"reserveQty": pools["PART"]["reserveQty"], "reserveMgc": pools["PART"]["reserveMgc"]}})
}

/// The `parity/native-comparison.json` document.
#[allow(clippy::too_many_arguments)]
pub fn compare(rules: &Value, manifest: &Value, contract: &Played, native: &Played, turns: &[TurnRecord],
    sealed_dir: &Path, contract_files: &match_runner::Files, native_files: &match_runner::Files) -> Result<Value>
{
    let mut differences = Vec::new();
    let mut first: Option<Value> = None;
    let mut note = |what: &str, detail: Value, first: &mut Option<Value>| {
        if first.is_none() {
            *first = Some(json!({"check": what, "detail": detail}));
        }
        differences.push(json!({"check": what, "detail": detail}));
    };

    // 1. Events (the canonical economic record of both runs).
    if let Some(diff) = first_event_difference(&native.events, &contract.events) {
        note("events", diff, &mut first);
    }
    // 2. Observations delivered to the Agents.
    if let Some(i) = first_index(&native.observations, &contract.observations) {
        note("observations", json!({"index": i, "native": native.observations.get(i), "contract": contract.observations.get(i)}), &mut first);
    }
    // 3. Sealed Agent inputs and byte-counter frames (Agent-side divergence locator).
    if let Some(i) = first_index(&native.inputs, &contract.inputs) {
        note("agentInputs", json!({"index": i, "native": native.inputs.get(i), "contract": contract.inputs.get(i)}), &mut first);
    }
    if let Some(i) = first_index(&native.frames, &contract.frames) {
        note("byteCounterFrames", json!({"index": i, "native": native.frames.get(i), "contract": contract.frames.get(i)}), &mut first);
    }
    // 4. Per-Turn Engine state digests.
    let native_outputs = rebuild_outputs(rules, manifest, native);
    let native_digests: Vec<Value> = match &native_outputs {
        Ok(outputs) => outputs.iter().map(|o| o["stateDigest"].clone()).collect(),
        Err(reason) => {
            note("nativePerTurnRebuild", json!(reason), &mut first);
            Vec::new()
        }
    };
    let contract_digests: Vec<Value> = turns.iter().map(|t| json!(t.committed.state_digest)).collect();
    if native_outputs.is_ok() {
        if let Some(i) = first_index(&native_digests, &contract_digests) {
            note("perTurnStateDigest", json!({"turn": i + 1, "native": native_digests.get(i), "contract": contract_digests.get(i)}), &mut first);
        }
    }
    // 5. Final marks, terminal balances, final state.
    for (what, a, b) in [("finalMarks", json!(native.final_marks), json!(contract.final_marks)),
        ("terminalBalances", native.terminal_balances.clone(), contract.terminal_balances.clone()),
        ("finalState", native.final_state.clone(), contract.final_state.clone())] {
        if a != b {
            note(what, json!({"native": a, "contract": b}), &mut first);
        }
    }
    // 6. Evidence bytes (manifest, trace, inputs, observations, byte counters).
    let mut evidence_bytes = Vec::new();
    for path in native_files.keys().chain(contract_files.keys()).collect::<std::collections::BTreeSet<_>>() {
        let (a, b) = (native_files.get(path), contract_files.get(path));
        let equal = a == b;
        evidence_bytes.push(json!({"path": path, "identical": equal,
            "nativeSha256": a.map(|bytes| crate::sha256_hex(bytes)), "contractSha256": b.map(|bytes| crate::sha256_hex(bytes))}));
        if !equal {
            note("evidenceBytes", json!({"path": path}), &mut first);
        }
    }
    // 7. Chain books against Engine pools at every committed Turn (contract run).
    let mut reserves = Vec::new();
    for record in turns {
        let engine = pool_books(&record.committed.output["state"]["pools"]);
        let equal = engine == record.chain_reserves;
        reserves.push(json!({"turn": record.committed.turn.to_string(), "headBlock": record.head_block.to_string(),
            "engine": engine, "chain": record.chain_reserves, "equal": equal}));
        if !equal {
            note("chainReservesAtCommit", json!({"turn": record.committed.turn.to_string(),
                "operations": record.committed.op_ids.iter().map(|id| id.hex()).collect::<Vec<_>>(),
                "engine": engine, "chain": record.chain_reserves}), &mut first);
        }
    }
    // 8. Settlement parity: the sealed Engine inputs of the contract run through the pure native step.
    let mut sealed = Vec::new();
    let mut sealed_differ = None;
    for record in turns {
        let path = sealed_dir.join(format!("turn-{:06}-input.json", record.committed.turn));
        let status = match std::fs::read(&path).map_err(|e| e.to_string())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string()))
            .and_then(|request| economy_engine::step(&request).map_err(|e| format!("{} {}", e.code, e.reason)))
        {
            Ok(output) if output == record.committed.output => "IDENTICAL".to_owned(),
            Ok(_) => "DIFFERS".to_owned(),
            Err(reason) => format!("UNAVAILABLE: {reason}"),
        };
        if status != "IDENTICAL" && sealed_differ.is_none() {
            sealed_differ = Some(record.committed.turn);
        }
        sealed.push(json!({"turn": record.committed.turn.to_string(), "pureStepVersusCommittedOutput": status}));
    }
    if let Some(turn) = sealed_differ {
        note("sealedInputReplay", json!({"turn": turn.to_string()}), &mut first);
    }

    let verdict = if differences.is_empty() { "NO_DIFFERENCE" } else { "DIFFERENCE" };
    Ok(json!({
        "format": "utopia-native-comparison/v1",
        "control": "match_runner::play (no driver), same Match manifest, Ruleset, seeds, Seat commands and Runtime limits",
        "verdict": verdict,
        "firstDifference": first,
        "differences": differences,
        "counts": {"events": {"native": native.events.len().to_string(), "contract": contract.events.len().to_string()},
            "observations": {"native": native.observations.len().to_string(), "contract": contract.observations.len().to_string()},
            "agentInputs": {"native": native.inputs.len().to_string(), "contract": contract.inputs.len().to_string()},
            "committedTurns": turns.len().to_string()},
        "perTurnStateDigests": contract_digests.iter().enumerate().map(|(i, digest)| json!({
            "turn": (i + 1).to_string(), "contract": digest, "native": native_digests.get(i)})).collect::<Vec<_>>(),
        "chainReservesAtCommit": reserves,
        "sealedInputReplay": sealed,
        "evidenceBytes": evidence_bytes,
    }))
}
