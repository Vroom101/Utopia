//! Replay-viewer input from a written run. States and events are copied from the trace; the only
//! arithmetic is bookkeeping of absolute cash and attempts at each recorded ledger transfer or
//! tool use, cross-checked against the trace's own terminal balances.

use std::path::Path;

use canonical_codec as codec;
use serde_json::{Value, json};

use crate::state;
use crate::util::{Result, RunnerError, dec, num, validated};

pub(crate) mod local;
pub(crate) mod retail;

fn text<'a>(value: &'a Value, what: &str) -> Result<&'a str> {
    value.as_str().ok_or_else(|| RunnerError::new("SCHEMA", format!("expected {what} as a string")))
}

/// `report` is the verifier's verification report for the run; the replay carries it verbatim.
pub fn to_replay(run_dir: &Path, match_index: usize, report: &Value) -> Result<Value> {
    let folder = run_dir.join(format!("bundle/matches/0-{match_index}/attempt-1"));
    let manifest = codec::validate_json("match-manifest", &std::fs::read(folder.join("match-manifest.json"))?)?;
    let ruleset = codec::validate_json("ruleset", &std::fs::read(run_dir.join("bundle/ruleset.json"))?)?;
    let season = codec::validate_json("season-manifest", &std::fs::read(run_dir.join("bundle/season-manifest.json"))?)?;
    let trace = std::fs::read_to_string(folder.join("trace.jsonl"))?;

    let mut events = Vec::new();
    let mut terminal = Value::Null;
    for line in trace.lines() {
        let record = codec::parse_json(line.as_bytes())?;
        match text(&record["type"], "record type")? {
            "EVENT" => events.push(validated("event", &record["event"])?),
            "TRACE_END" => terminal = record["terminalBalances"].clone(),
            _ => {}
        }
    }
    let tier: u8 = num(&manifest["tierId"])? as u8;
    let initial = state::genesis(&ruleset, tier, num(&manifest["priorityBaseSeat"])? as u8)?;
    if crate::util::typed("game-state", "STATE", &initial)? != text(&manifest["genesisStateSha256"], "genesis digest")? {
        return Err(RunnerError::new("WRONG_GENESIS", "the manifest does not commit to the rebuilt genesis state"));
    }
    if !events.first().is_some_and(|event| event["type"] == "MATCH_START"
        && event["payload"]["genesisStateSha256"] == manifest["genesisStateSha256"])
    {
        return Err(RunnerError::new("WRONG_GENESIS", "MATCH_START does not commit to the manifest's genesis state"));
    }

    let updates = financial_updates(&initial, &events, &terminal)?;
    validated("replay-viewer-input", &json!({
        "schemaVersion": "0.8", "matchManifest": manifest, "initialState": initial, "events": events,
        "seatOwnership": manifest["seats"], "financialUpdates": updates,
        "calibrationReportSha256": season["calibrationReportSha256"], "verification": report,
    }))
}

pub(crate) fn financial_updates(initial: &Value, events: &[Value], terminal: &Value) -> Result<Vec<Value>> {
    let mut cash: Vec<u128> = initial["seats"].as_array().unwrap().iter().map(|seat| num(&seat["cashMgc"])).collect::<Result<_>>()?;
    let mut attempts = vec![0u128; cash.len()];
    let mut updates = Vec::new();
    let mut previous_turn = 0;
    for (index, event) in events.iter().enumerate() {
        let turn = num(&event["turn"])?;
        if event["sequence"] != dec(index + 1) || turn < previous_turn {
            return Err(RunnerError::new("EVENT_ORDER", "replay events are out of order"));
        }
        previous_turn = turn;
        let payload = &event["payload"];
        let mut touched = Vec::new();
        match text(&event["type"], "event type")? {
            "LEDGER_TRANSFER" => {
                let amount = num(&payload["amountMgc"])?;
                if payload["from"]["kind"] == "AGENT" {
                    let seat = num(&payload["from"]["seat"])? as usize;
                    cash[seat] = cash[seat].checked_sub(amount).ok_or_else(|| {
                        RunnerError::new("REPLAY_CASH_MISMATCH", format!("Seat {seat}: ledger debit exceeds cash"))
                    })?;
                    touched.push(seat);
                }
                if payload["to"]["kind"] == "AGENT" {
                    let seat = num(&payload["to"]["seat"])? as usize;
                    cash[seat] = cash[seat].checked_add(amount).ok_or_else(|| {
                        RunnerError::new("REPLAY_CASH_MISMATCH", format!("Seat {seat}: ledger credit overflows cash"))
                    })?;
                    touched.push(seat);
                }
            }
            "INTENT_COLLECTED" | "INFO_RESPONDED" => {
                let seat = num(&payload["seat"])? as usize;
                attempts[seat] = num(&payload["attemptsUsed"])?;
                touched.push(seat);
            }
            _ => {}
        }
        for seat in touched {
            updates.push(json!({"sequence": event["sequence"], "seat": dec(seat), "cashMgc": dec(cash[seat]),
                "attemptsUsed": dec(attempts[seat])}));
        }
    }
    let balances = terminal["agents"].as_array().filter(|balances| balances.len() == cash.len())
        .ok_or_else(|| RunnerError::new("REPLAY_CASH_MISMATCH", "trace lacks a terminal balance for every Seat"))?;
    for (seat, balance) in balances.iter().enumerate() {
        if num(balance)? != cash[seat] {
            return Err(RunnerError::new("REPLAY_CASH_MISMATCH",
                format!("Seat {seat}: ledger replay disagrees with the trace's terminal balance")));
        }
    }
    Ok(updates)
}
