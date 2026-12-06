//! The exported settlement journal (`market-journal/v1`, `settlement/journal.jsonl`), read for journal consistency.
//!
//! The journal is producer-recorded. The verifier checks its envelope, its gapless sequence and its SHA-256 hash
//! chain, and that its head equals the journal digest the operator committed in `AttemptCompleted`. Ordering facts
//! read from it (START_SEALED before FRAMES_SEALED) are producer-recorded ordering, not chain proof of when
//! observations were delivered.

use serde_json::Value;

use super::Failure;
use super::identity::{Word, hex_word, parse_word};
use crate::codec;

pub(crate) const VERSION: &str = "market-journal/v1";
const MAX_RECORDS: usize = 1 << 20;
const ENVELOPE: [&str; 12] = ["v", "seq", "prevHash", "kind", "attemptId", "opId", "turn", "from", "to", "wallTimeUtc",
    "body", "recordHash"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub seq: u64,
    pub kind: String,
    pub turn: Option<u32>,
    pub op_id: Option<Word>,
    pub to: Option<String>,
    pub hash: Word,
    pub body: Value,
}

#[derive(Clone, Debug)]
pub(crate) struct Journal {
    pub records: Vec<Record>,
}

impl Journal {
    pub(crate) fn head(&self) -> Option<&Record> {
        self.records.last()
    }

    /// Sequence number of the Turn-scoped record `kind` for `turn` (the first one; duplicates are reported).
    pub(crate) fn turn_record(&self, kind: &str, turn: u32) -> Vec<u64> {
        self.records.iter().filter(|r| r.kind == kind && r.turn == Some(turn)).map(|r| r.seq).collect()
    }

    /// Sequence number of the first transition of `op` into `state`.
    pub(crate) fn transition(&self, op: &Word, state: &str) -> Option<u64> {
        self.records.iter().find(|r| r.kind == "OP_TRANSITION" && r.op_id.as_ref() == Some(op)
            && r.to.as_deref() == Some(state)).map(|r| r.seq)
    }
}

/// The producer's canonical form: object keys sorted, no whitespace, scalars as serde_json prints them.
pub(crate) fn canon(value: &Value) -> String {
    fn write(value: &Value, out: &mut String) {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (i, key) in keys.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&Value::String(key.clone()).to_string());
                    out.push(':');
                    write(&map[key], out);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut out = String::new();
    write(value, &mut out);
    out
}

fn bad<T>(line: usize, what: &str) -> Result<T, Failure> {
    Err(Failure::new("JOURNAL_CHAIN_INVALID", format!("settlement/journal.jsonl/{line}/{what}")))
}

/// Parse and authenticate the exported journal of `attempt_id`.
pub(crate) fn parse(bytes: &[u8], attempt_id: &Word) -> Result<Journal, Failure> {
    let text = std::str::from_utf8(bytes).map_err(|_| Failure::new("JOURNAL_CHAIN_INVALID", "settlement/journal.jsonl"))?;
    let text = text.strip_suffix('\n').unwrap_or(text);
    let attempt = hex_word(attempt_id);
    let mut records = Vec::new();
    let mut previous = String::new();
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        if index >= MAX_RECORDS {
            return bad(number, "size");
        }
        let Ok(value) = codec::parse_json(line.as_bytes()) else { return bad(number, "json") };
        let Some(object) = value.as_object() else { return bad(number, "envelope") };
        if object.len() != ENVELOPE.len() || !ENVELOPE.iter().all(|key| object.contains_key(*key)) {
            return bad(number, "envelope");
        }
        if canon(&value) != line {
            return bad(number, "canonical");
        }
        if value["v"] != VERSION {
            return bad(number, "v");
        }
        if value["seq"].as_u64() != Some(index as u64) {
            return bad(number, "seq");
        }
        if value["attemptId"] != attempt.as_str() {
            return bad(number, "attemptId");
        }
        let kind = value["kind"].as_str().unwrap_or_default().to_owned();
        if (index == 0) != (kind == "ATTEMPT_OPEN") {
            return bad(number, "kind");
        }
        let expected_previous = if index == 0 {
            let Some(digest) = value["body"]["deploymentRecordDigest"].as_str().and_then(parse_word) else {
                return bad(number, "body/deploymentRecordDigest");
            };
            hex::encode(codec::sha256_raw(&[VERSION.as_bytes(), attempt_id.as_slice(), digest.as_slice()].concat()))
        } else {
            previous.clone()
        };
        if value["prevHash"].as_str() != Some(format!("0x{expected_previous}").as_str()) {
            return bad(number, "prevHash");
        }
        let mut unhashed = value.clone();
        unhashed.as_object_mut().expect("object").remove("recordHash");
        let hash = codec::sha256_raw(canon(&unhashed).as_bytes());
        if value["recordHash"].as_str() != Some(hex_word(&hash).as_str()) {
            return bad(number, "recordHash");
        }
        previous = hex::encode(hash);
        let turn = match &value["turn"] {
            Value::Null => None,
            other => match other.as_u64().and_then(|turn| u32::try_from(turn).ok()) {
                Some(turn) => Some(turn),
                None => return bad(number, "turn"),
            },
        };
        let op_id = match &value["opId"] {
            Value::Null => None,
            Value::String(text) => match parse_word(text) {
                Some(word) => Some(word),
                None => return bad(number, "opId"),
            },
            _ => return bad(number, "opId"),
        };
        let to = value["to"].as_str().map(str::to_owned);
        records.push(Record { seq: index as u64, kind, turn, op_id, to, hash, body: value["body"].clone() });
    }
    if records.is_empty() {
        return bad(0, "empty");
    }
    Ok(Journal { records })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// Build a hash-chained journal in the producer's format from `(kind, turn, opId, to)` rows.
    pub(crate) fn build(attempt_id: &Word, open: &Value, rows: &[(&str, Option<u32>, Option<Word>, Option<&str>)]) -> Vec<u8> {
        let deployment = [0x11u8; 32];
        let mut previous = hex::encode(codec::sha256_raw(&[VERSION.as_bytes(), attempt_id.as_slice(), deployment.as_slice()].concat()));
        let mut lines = Vec::new();
        for (seq, (kind, turn, op, to)) in rows.iter().enumerate() {
            let body = if seq == 0 {
                let mut body = open.clone();
                body["deploymentRecordDigest"] = json!(hex_word(&deployment));
                body
            } else {
                json!({})
            };
            let mut record = json!({"v": VERSION, "seq": seq, "prevHash": format!("0x{previous}"), "kind": kind,
                "attemptId": hex_word(attempt_id), "opId": op.map(|op| hex_word(&op)), "turn": turn,
                "from": Value::Null, "to": to, "wallTimeUtc": "2026-12-05T00:00:00Z", "body": body});
            let hash = codec::sha256_raw(canon(&record).as_bytes());
            record["recordHash"] = json!(hex_word(&hash));
            previous = hex::encode(hash);
            lines.push(canon(&record));
        }
        lines.join("\n").into_bytes()
    }

    #[test]
    fn hash_chain_is_checked_and_turn_records_are_found() {
        let attempt = [7u8; 32];
        let shock = [9u8; 32];
        let bytes = build(&attempt, &json!({}), &[("ATTEMPT_OPEN", None, None, None), ("START_SEALED", Some(1), None, None),
            ("OP_TRANSITION", None, Some(shock), Some("CONFIRMED_SUCCESS")), ("FRAMES_SEALED", Some(1), None, None),
            ("ATTEMPT_CLOSED", None, None, None)]);
        let journal = parse(&bytes, &attempt).unwrap();
        assert_eq!(journal.turn_record("START_SEALED", 1), vec![1]);
        assert_eq!(journal.transition(&shock, "CONFIRMED_SUCCESS"), Some(2));
        assert_eq!(journal.head().unwrap().kind, "ATTEMPT_CLOSED");
        assert!(parse(&bytes, &[8u8; 32]).is_err());
        let mut tampered = String::from_utf8(bytes).unwrap();
        tampered = tampered.replacen("2026-12-05T00:00:00Z", "2026-12-05T00:00:01Z", 2);
        assert_eq!(parse(tampered.as_bytes(), &attempt).unwrap_err().code, "JOURNAL_CHAIN_INVALID");
    }
}
