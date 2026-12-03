//! Evidence files of one Match: manifest, hash-chained trace and the three protocol sidecars.

use std::collections::BTreeMap;

use agent_runtime::{ByteCounters, process::FailureEvidence};
use canonical_codec as codec;
use serde_json::{Value, json};

use crate::play::Played;
use crate::util::{Result, canon, dec, num, validated_for};

pub type Files = BTreeMap<String, Vec<u8>>;

#[derive(Default)]
pub(crate) struct ProtocolLog {
    pub inputs: Vec<Value>,
    pub frames: Vec<Value>,
}

impl ProtocolLog {
    /// Index the raw frame and its counters by host Turn. The input retains the Agent's claim.
    pub fn accept(&mut self, turn: u16, seat: usize, raw: &[u8], counters: &mut ByteCounters, retail: bool) -> Result<Value> {
        let message = if retail { agent_runtime::retail_agent_message(raw)? }
            else { codec::validate_json("runtime-message", raw)? };
        let entry = json!({"seatId": dec(seat), "message": message});
        let before = *counters;
        counters.turn_messages += 1;
        counters.turn_bytes += raw.len() as u128;
        counters.match_bytes += raw.len() as u128;
        self.frame(turn, seat, raw, before, *counters, None);
        self.inputs.push(entry.clone());
        Ok(entry)
    }

    /// Record a rejected transport unit if its actual bytes suffice to reproduce the gate.
    /// The frozen sidecar has no truncation flag. That flag is recorded in the run summary.
    pub fn reject(&mut self, failure: &FailureEvidence, limits: &Value) -> Result<bool> {
        let Some(raw) = &failure.raw_payload else { return Ok(false) };
        let before = failure.counters_before;
        let proves_gate = !failure.truncated || match failure.code {
            "MESSAGE_LIMIT" => true,
            "BYTE_LIMIT" => before.turn_bytes + raw.len() as u128 > num(&limits["maxTurnBytes"])?
                || before.match_bytes + raw.len() as u128 > num(&limits["maxMatchBytes"])?,
            "MALFORMED" => raw.len() as u128 > num(&limits["maxMessageBytes"])?,
            _ => unreachable!("transport gate"),
        };
        if proves_gate {
            self.frame(failure.turn, usize::from(failure.seat), raw, before, failure.counters_after, Some(failure.code));
        }
        Ok(proves_gate)
    }

    fn frame(&mut self, turn: u16, seat: usize, raw: &[u8], before: ByteCounters, after: ByteCounters, failure: Option<&str>) {
        self.frames.push(json!({
            "turn": dec(turn), "seatId": dec(seat), "beforeInput": dec(self.inputs.len()),
            "rawPayloadHex": hex::encode(raw), "countersBefore": counters(before),
            "countersAfter": counters(after), "failure": failure,
        }));
    }
}

fn counters(value: ByteCounters) -> Value {
    json!({"turnMessages": dec(value.turn_messages), "turnBytes": dec(value.turn_bytes), "matchBytes": dec(value.match_bytes)})
}

pub(crate) fn failure_summary(failure: &FailureEvidence) -> Value {
    json!({
        "seatId": dec(failure.seat), "turn": dec(failure.turn), "code": failure.code,
        "id": failure.id.map(dec), "replyTo": failure.reply_to.map(dec),
        "countersBefore": counters(failure.counters_before), "countersAfter": counters(failure.counters_after),
        "rawPayloadHex": failure.raw_payload.as_ref().map(hex::encode), "truncated": failure.truncated,
        "termination": {"killed": failure.termination.killed, "reaped": failure.termination.reaped,
            "exitCode": failure.termination.exit_code},
    })
}

/// The Match folder for attempt 1 of Match `index` in `stage`.
pub fn match_folder(stage: u8, index: usize) -> String {
    format!("matches/{stage}-{index}/attempt-1")
}

fn line(record: &Value) -> Result<Vec<u8>> {
    let mut bytes = canon(record)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// `trace.jsonl`: header bound to the manifest, hash-chained events, then the terminal balances.
/// `retail` anchors every tag and typed digest to the 0.9 economy; 0.8 bytes are unchanged.
pub fn trace(manifest: &Value, played: &Played, retail: bool) -> Result<Vec<u8>> {
    let version = if retail { "0.9" } else { "0.8" };
    let manifest_bytes = serde_json::to_vec(manifest)?;
    let manifest_hash = if retail {
        codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest", &manifest_bytes, version)?
    } else {
        codec::sha256_json("MATCH_MANIFEST", "match-manifest", &manifest_bytes)?
    };
    trace_bound_to(manifest_hash, played, retail)
}

/// `trace.jsonl` whose header and event-chain genesis bind `manifest_hash`. A tournament Match binds its
/// `MATCH_MANIFEST` typed digest; an offline calibration Match binds its own `OFFLINE_CAL_MATCH_MANIFEST` digest.
pub(crate) fn trace_bound_to(manifest_hash: [u8; 32], played: &Played, retail: bool) -> Result<Vec<u8>> {
    let version = if retail { "0.9" } else { "0.8" };
    let mut out = line(&json!({"schemaVersion": version, "type": "TRACE_HEADER",
        "matchManifestSha256": hex::encode(manifest_hash)}))?;
    let mut previous = codec::sha256_event_genesis(&manifest_hash);
    for event in &played.events {
        let bytes = serde_json::to_vec(event)?;
        previous = if retail { codec::sha256_event::retail(&previous, &bytes, version)? }
            else { codec::sha256_event(&previous, &bytes)? };
        out.extend(line(&json!({"schemaVersion": version, "type": "EVENT", "event": event,
            "eventSha256": hex::encode(previous)}))?);
    }
    out.extend(line(&json!({"schemaVersion": version, "type": "TRACE_END", "status": "COMPLETED",
        "terminalBalances": played.terminal_balances}))?);
    Ok(out)
}

/// Evidence of a voided retail attempt: its manifest and a header plus VOIDED end, no events.
/// The reason must be one of the closed host-infrastructure reasons of the match-trace schema.
pub fn retail_voided_attempt(manifest: &Value, reason: &str) -> Result<Files> {
    const VERSION: &str = "0.9";
    let manifest_bytes = canon(manifest)?;
    codec::validate_json::retail_anchored("match-manifest", &manifest_bytes, VERSION)?;
    let digest = codec::sha256_json::retail("MATCH_MANIFEST", "match-manifest", &manifest_bytes, VERSION)?;
    let mut trace = Vec::new();
    for record in [
        json!({"schemaVersion": VERSION, "type": "TRACE_HEADER", "matchManifestSha256": hex::encode(digest)}),
        json!({"schemaVersion": VERSION, "type": "TRACE_END", "status": "VOIDED", "reason": reason}),
    ] {
        let bytes = line(&record)?;
        codec::validate_json::retail_anchored("match-trace", &bytes[..bytes.len() - 1], VERSION)?;
        trace.extend(bytes);
    }
    let folder = format!("matches/{}-{}/attempt-{}", num(&manifest["stage"])?, num(&manifest["matchIndex"])?,
        num(&manifest["attempt"])?);
    Ok(Files::from([
        (format!("{folder}/match-manifest.json"), manifest_bytes),
        (format!("{folder}/trace.jsonl"), trace),
    ]))
}

/// Every file of one Match under its folder. Each document is schema-validated before it is written.
pub fn match_files(folder: &str, manifest: &Value, played: &Played, retail: bool) -> Result<Files> {
    let version = if retail { "0.9" } else { "0.8" };
    let mut files = Files::new();
    let mut put = |name: &str, bytes: Vec<u8>| {
        files.insert(format!("{folder}/{name}"), bytes);
    };
    put("match-manifest.json", canon(&validated_for(retail, "match-manifest", manifest)?)?);
    let inputs = json!({"schemaVersion": version, "inputs": played.inputs});
    put("agent-inputs.json", canon(&if retail { validated_for(true, "agent-inputs", &inputs)? } else { inputs })?);
    put("observation-sidecar.json", canon(&validated_for(retail, "observation-sidecar",
        &json!({"schemaVersion": version, "observations": played.observations}))?)?);
    put("byte-counter-sidecar.json", canon(&validated_for(retail, "byte-counter-sidecar",
        &json!({"schemaVersion": version, "frames": played.frames}))?)?);
    put("trace.jsonl", trace(manifest, played, retail)?);
    Ok(files)
}

/// The evidence manifest over every file in `files`, ordered by path bytes (raw SHA-256 each).
pub fn evidence_manifest(files: &Files, external: Vec<Value>, retail: bool) -> Result<Value> {
    validated_for(retail, "evidence-manifest", &json!({
        "schemaVersion": if retail { "0.9" } else { "0.8" },
        "files": files.iter().map(|(path, bytes)| json!({"path": path, "sha256": crate::util::raw_sha(bytes)}))
            .collect::<Vec<_>>(),
        "externalReferences": external,
    }))
}

/// Every file of one OFFLINE calibration attempt. The sidecars and the trace are the production 0.9 formats; the
/// manifest is the offline manifest and the trace header binds its `OFFLINE_CAL_MATCH_MANIFEST` digest.
pub(crate) fn offline_match_files(folder: &str, manifest_bytes: &[u8], manifest_digest: [u8; 32], played: &Played)
    -> Result<Files> {
    const VERSION: &str = "0.9";
    let mut files = Files::new();
    let mut put = |name: &str, bytes: Vec<u8>| {
        files.insert(format!("{folder}/{name}"), bytes);
    };
    put("offline-match-manifest.json", manifest_bytes.to_vec());
    put("agent-inputs.json", canon(&validated_for(true, "agent-inputs",
        &json!({"schemaVersion": VERSION, "inputs": played.inputs}))?)?);
    put("observation-sidecar.json", canon(&validated_for(true, "observation-sidecar",
        &json!({"schemaVersion": VERSION, "observations": played.observations}))?)?);
    put("byte-counter-sidecar.json", canon(&validated_for(true, "byte-counter-sidecar",
        &json!({"schemaVersion": VERSION, "frames": played.frames}))?)?);
    put("trace.jsonl", trace_bound_to(manifest_digest, played, true)?);
    Ok(files)
}

/// Evidence of a voided OFFLINE attempt: the manifest and a header plus `VOIDED` end, no events.
pub(crate) fn offline_voided_attempt(folder: &str, manifest_bytes: &[u8], manifest_digest: [u8; 32], reason: &str)
    -> Result<Files> {
    const VERSION: &str = "0.9";
    let mut trace = Vec::new();
    for record in [
        json!({"schemaVersion": VERSION, "type": "TRACE_HEADER", "matchManifestSha256": hex::encode(manifest_digest)}),
        json!({"schemaVersion": VERSION, "type": "TRACE_END", "status": "VOIDED", "reason": reason}),
    ] {
        let bytes = line(&record)?;
        codec::validate_json::retail_anchored("match-trace", &bytes[..bytes.len() - 1], VERSION)?;
        trace.extend(bytes);
    }
    Ok(Files::from([
        (format!("{folder}/offline-match-manifest.json"), manifest_bytes.to_vec()),
        (format!("{folder}/trace.jsonl"), trace),
    ]))
}
