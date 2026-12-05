mod common;

use common::{chain_for, config, identity, schedule, world, TempDir};
use market_settlement::canon::{canon, hex32, sha256};
use market_settlement::core::OperationId;
use market_settlement::journal::{verify_journal_dir, AttemptHeader, Journal, JournalError, RecordKind, State, FENCE_MARKER};
use market_settlement::orchestrator::{Orchestrator, ProvenancePolicy, SettleError};
use serde_json::{json, Value};
use std::{fs, path::Path};

fn header() -> AttemptHeader {
    AttemptHeader::from_identity(&identity(6)).with_first_turn(2)
}

fn frames() -> Value {
    json!({"inputSha256": "input", "frames": []})
}

fn plan() -> Value {
    json!({"planDigest": "plan"})
}

fn finish() -> Value {
    json!({"reasonCode": "FINISHED"})
}

fn publish_commit(journal: &mut Journal) {
    let dir = journal.dir().join("turn");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("000002-app.checkpoint"), b"checkpoint").unwrap();
    let body = json!({"applicationId": "app", "stateDigest": "state", "planDigest": "plan",
        "checkpointSha256": hex32(&sha256(&[b"checkpoint"]))});
    journal.append_turn(RecordKind::TurnCommitted, Some(2), body).unwrap();
}

fn forge_tail(journal: Journal, kind: RecordKind, turn: Option<u32>, body: Value) {
    let mut record = journal.records().last().unwrap().clone();
    record.seq += 1;
    record.prev_hash = record.record_hash.clone();
    record.kind = kind;
    record.turn = turn;
    record.op_id = None;
    record.from = None;
    record.to = None;
    record.body = body;
    record.record_hash = record.compute_hash();
    fs::write(journal.dir().join(format!("{:010}.rec", record.seq)), canon(&record.to_json())).unwrap();
}

#[test]
fn fa_finished_requires_commits_and_terminal_operations() {
    for scenario in ["empty", "reserved", "quarantined", "open turn", "confirmed only"] {
        let tmp = TempDir::new("r3c-finish");
        let mut journal = Journal::create(tmp.path(), &header()).unwrap();
        if scenario != "empty" {
            journal.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
            journal.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
        }
        if matches!(scenario, "reserved" | "quarantined" | "confirmed only") {
            let op = OperationId([3; 32]);
            journal.transition(&op, State::Prepared, json!({"op": {"opId": op.hex(), "turn": 2, "pool": "RAW"},
                "planDigest": "plan", "planOpIndex": 0, "prevStateDigest": "prev", "nextStateDigest": "next"})).unwrap();
            if scenario == "quarantined" {
                journal.transition(&op, State::Quarantined, json!({"reasonCode": "RECEIPT_DIVERGENCE", "evidence": "x"})).unwrap();
            } else {
                journal.transition(&op, State::Reserved, json!({"reservedAsset": "GC", "reservedAmount": "1",
                    "expectedReserveRevision": null, "fundingRef": null, "authorizationRef": null})).unwrap();
                if scenario == "confirmed only" {
                    journal.transition(&op, State::Submitted, json!({"txHash": "tx", "nonce": "1", "submissionSeq": 1,
                        "signer": "signer", "rawTx": "raw", "maxFeePerGas": "1", "gasLimit": "1", "chainViewId": "view"})).unwrap();
                    journal.transition(&op, State::ConfirmedSuccess, json!({"receipt": {}})).unwrap();
                    publish_commit(&mut journal);
                }
            }
        }
        if scenario == "open turn" {
            publish_commit(&mut journal);
            journal.append_turn(RecordKind::FramesSealed, Some(3), frames()).unwrap();
        }
        let dir = journal.dir().to_path_buf();
        let count = journal.records().len();
        assert!(journal.append_turn(RecordKind::AttemptClosed, None, finish()).is_err(), "{scenario}");
        assert_eq!(journal.records().len(), count, "{scenario}");
        verify_journal_dir(&dir).unwrap();
        forge_tail(journal, RecordKind::AttemptClosed, None, finish());
        assert_rejected(tmp.path(), &dir, &header(), scenario);
    }
}

#[test]
fn fa_finished_refuses_a_live_fence_marker() {
    let tmp = TempDir::new("r3c-fence");
    let mut journal = Journal::create(tmp.path(), &header()).unwrap();
    journal.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
    journal.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
    publish_commit(&mut journal);
    fs::write(journal.dir().join(FENCE_MARKER), br#"{"reasonCode":"RECEIPT_DIVERGENCE"}"#).unwrap();
    assert!(journal.append_turn(RecordKind::AttemptClosed, None, finish()).is_err());
}

#[test]
fn fb_only_the_next_turn_can_open() {
    for (scenario, kind, turn, body) in [
        ("wrong first", RecordKind::FramesSealed, 1, frames()),
        ("stale", RecordKind::FramesSealed, 1, frames()),
        ("gap", RecordKind::FramesSealed, 4, frames()),
        ("parallel", RecordKind::FramesSealed, 3, frames()),
        ("unsealed plan", RecordKind::PlanComputed, 2, plan()),
    ] {
        let tmp = TempDir::new("r3c-turn-order");
        let header = if scenario == "parallel" { AttemptHeader::from_identity(&identity(6)) } else { header() };
        let mut journal = Journal::create(tmp.path(), &header).unwrap();
        if matches!(scenario, "stale" | "gap" | "parallel") {
            journal.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap();
            journal.append_turn(RecordKind::PlanComputed, Some(2), plan()).unwrap();
            if scenario != "parallel" {
                publish_commit(&mut journal);
            }
        }
        let dir = journal.dir().to_path_buf();
        verify_journal_dir(&dir).unwrap();
        assert!(journal.append_turn(kind, Some(turn), body.clone()).is_err(), "{scenario}");
        forge_tail(journal, kind, Some(turn), body);
        assert_rejected(tmp.path(), &dir, &header, scenario);
    }
}

#[test]
fn fc_create_refuses_each_surviving_attempt_artifact() {
    let w = world(10_000_000);
    for artifact in ["turn/000002-app.checkpoint", "evidence/input.json", "quarantine/tail.rec", FENCE_MARKER] {
        let tmp = TempDir::new("r3c-partial-loss");
        let journal = Journal::create(tmp.path(), &header()).unwrap();
        let dir = journal.dir().to_path_buf();
        drop(journal);
        let path = dir.join(artifact);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"surviving attempt artifact").unwrap();
        let record = dir.join("0000000000.rec");
        fs::remove_file(&record).unwrap();
        let cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
        assert!(matches!(Orchestrator::create(cfg, chain_for(&w)), Err(SettleError::Journal(JournalError::AlreadyExists))), "{artifact}");
        assert!(!record.exists(), "{artifact}");
        assert_eq!(fs::read(path).unwrap(), b"surviving attempt artifact");
    }
}

fn rehash(record: &mut Value) {
    record.as_object_mut().unwrap().remove("recordHash");
    record["recordHash"] = json!(hex32(&sha256(&[canon(record).as_bytes()])));
}

fn assert_rejected(root: &Path, dir: &Path, header: &AttemptHeader, scenario: &str) {
    let verified = verify_journal_dir(dir);
    let reopened = Journal::open_existing(root, header);
    assert!(verified.is_err() && reopened.is_err(), "{scenario}: verifier={:?}, reload={:?}", verified.err(), reopened.err());
}

#[test]
fn fd_first_turn_requires_canonical_decimal() {
    for text in ["+2", "02"] {
        let tmp = TempDir::new("r3c-first-turn");
        let journal = Journal::create(tmp.path(), &header()).unwrap();
        let dir = journal.dir().to_path_buf();
        let mut record = journal.records()[0].to_json();
        drop(journal);
        record["body"]["firstTurn"] = json!(text);
        rehash(&mut record);
        fs::write(dir.join("0000000000.rec"), canon(&record)).unwrap();
        assert_rejected(tmp.path(), &dir, &header(), text);
    }
}

#[test]
fn fe_record_files_require_a_canonical_envelope() {
    for scenario in ["hash aliases Turn 2", "hash covers oversized turn", "extra field", "trailing newline"] {
        let tmp = TempDir::new("r3c-envelope");
        let mut journal = Journal::create(tmp.path(), &header()).unwrap();
        let mut record = journal.append_turn(RecordKind::FramesSealed, Some(2), frames()).unwrap().to_json();
        let dir = journal.dir().to_path_buf();
        drop(journal);
        verify_journal_dir(&dir).unwrap();
        assert!(Journal::open_existing(tmp.path(), &header()).is_ok());
        match scenario {
            "hash aliases Turn 2" | "hash covers oversized turn" => record["turn"] = json!(u64::from(u32::MAX) + 3),
            "extra field" => record["unbound"] = json!(true),
            _ => {}
        }
        if scenario == "hash covers oversized turn" {
            rehash(&mut record);
        }
        let mut bytes = canon(&record);
        if scenario == "trailing newline" {
            bytes.push('\n');
        }
        let path = dir.join("0000000001.rec");
        fs::write(&path, &bytes).unwrap();
        let expected = if scenario.starts_with("hash") { "invalid record envelope" } else { "not a canonical record" };
        let verified = verify_journal_dir(&dir).err();
        let reopened = Journal::open_existing(tmp.path(), &header()).err();
        for error in [verified, reopened] {
            assert!(matches!(&error, Some(JournalError::Corrupt(message)) if message.contains(expected)), "{scenario}: {error:?}");
        }
        assert_eq!(fs::read_to_string(path).unwrap(), bytes, "{scenario}");
    }
}
