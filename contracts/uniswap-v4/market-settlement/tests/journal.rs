mod common;
use common::*;
use market_settlement::core::*;
use market_settlement::journal::*;
use serde_json::{json, Value};
use State::*;

const ALL: [State; 9] = [Prepared, Reserved, Submitted, OutcomeUnknown, ConfirmedSuccess, ConfirmedFailure,
    Applied, Released, Quarantined];

/// The transition table of the journal specification, section 3, written out independently.
fn spec_allowed(from: Option<State>, to: State) -> bool {
    match (from, to) {
        (None, Prepared) => true,
        (Some(Prepared), Reserved) => true,
        (Some(Prepared | Reserved), Released) => true,
        (Some(Reserved), Submitted) => true,
        (Some(Submitted), Submitted) => true,
        (Some(Submitted), OutcomeUnknown) => true,
        (Some(Submitted | OutcomeUnknown), ConfirmedSuccess) => true,
        (Some(Submitted | OutcomeUnknown), ConfirmedFailure) => true,
        (Some(OutcomeUnknown), OutcomeUnknown) => true,
        (Some(OutcomeUnknown), Submitted) => true,
        (Some(ConfirmedFailure), Submitted) => true,
        (Some(ConfirmedFailure), Released) => true,
        (Some(ConfirmedSuccess), Applied) => true,
        (Some(from), Quarantined) => !from.is_terminal(),
        _ => false,
    }
}

fn contexts() -> Vec<TransitionContext> {
    let mut out = Vec::new();
    for has_submitted in [false, true] {
        for prev_confirmed in [false, true] {
            for turn_all_success in [false, true] {
                for failure_class in [None, Some(FailureClass::B), Some(FailureClass::D)] {
                    for submissions in [0, 1, 4] {
                        out.push(TransitionContext { has_submitted, prev_confirmed, turn_all_success, failure_class, submissions });
                    }
                }
            }
        }
    }
    out
}

#[test]
fn the_transition_table_equals_the_specification_for_every_pair() {
    let froms: Vec<Option<State>> = std::iter::once(None).chain(ALL.iter().copied().map(Some)).collect();
    for from in froms {
        for to in ALL {
            let any_ok = contexts().iter().any(|c| check_transition(from, to, c).is_ok());
            assert_eq!(any_ok, spec_allowed(from, to), "{from:?} -> {to:?}");
        }
    }
}

#[test]
fn never_release_from_submitted_unknown_or_confirmed_success_under_any_context() {
    for from in [Submitted, OutcomeUnknown, ConfirmedSuccess] {
        for c in contexts() {
            assert!(check_transition(Some(from), Released, &c).is_err(), "{from:?} {c:?}");
        }
    }
    for c in contexts() {
        assert!(check_transition(Some(ConfirmedSuccess), Submitted, &c).is_err(), "never resubmit a success");
    }
}

#[test]
fn context_conditions_of_the_table_are_enforced() {
    let base = TransitionContext { has_submitted: false, prev_confirmed: true, turn_all_success: true,
        failure_class: None, submissions: 1 };
    assert!(check_transition(Some(Prepared), Reserved, &base).is_ok());
    assert!(check_transition(Some(Prepared), Reserved, &TransitionContext { prev_confirmed: false, ..base }).is_err());
    assert!(check_transition(Some(Reserved), Released, &base).is_ok());
    assert!(check_transition(Some(Reserved), Released, &TransitionContext { has_submitted: true, ..base }).is_err());
    assert!(check_transition(Some(ConfirmedSuccess), Applied, &base).is_ok());
    assert!(check_transition(Some(ConfirmedSuccess), Applied, &TransitionContext { turn_all_success: false, ..base }).is_err());
    let b = TransitionContext { failure_class: Some(FailureClass::B), ..base };
    let d = TransitionContext { failure_class: Some(FailureClass::D), ..base };
    assert!(check_transition(Some(ConfirmedFailure), Submitted, &b).is_ok());
    assert!(check_transition(Some(ConfirmedFailure), Submitted, &d).is_err(), "class D is never retried");
    assert!(check_transition(Some(ConfirmedFailure), Submitted, &TransitionContext { submissions: 4, ..b }).is_err(), "budget");
    assert!(check_transition(Some(ConfirmedFailure), Released, &b).is_ok());
    assert!(check_transition(Some(ConfirmedFailure), Released, &d).is_err());
    assert!(check_transition(Some(ConfirmedFailure), Quarantined, &d).is_ok());
    assert!(check_transition(Some(OutcomeUnknown), Submitted, &TransitionContext { submissions: 4, ..base }).is_err());
}

// ---------------------------------------------------------------------------------------------------

fn header() -> AttemptHeader {
    AttemptHeader::from_identity(&identity(2))
}

fn body(state: State, id: &OperationId) -> Value {
    let mut map = serde_json::Map::new();
    for field in required_fields(state) {
        map.insert((*field).into(), json!("x"));
    }
    if state == Prepared {
        map.insert("op".into(), json!({"opId": id.hex(), "turn": 2, "pool": "RAW", "payloadCommitment": "0x00"}));
        map.insert("planOpIndex".into(), json!(0));
    }
    Value::Object(map)
}

fn op(n: u8) -> OperationId {
    OperationId([n; 32])
}

/// Re-review N-2: an operation is PREPARED only in a sealed, planned Turn. Seals Turn 2 once if needed
/// (two records: FRAMES_SEALED, PLAN_COMPUTED).
fn seal_turn_2(j: &mut Journal) {
    if j.turn_record(RecordKind::FramesSealed, 2).is_none() {
        j.append_turn(RecordKind::FramesSealed, Some(2), json!({"inputSha256": "x", "frames": []})).unwrap();
        j.append_turn(RecordKind::PlanComputed, Some(2), json!({"planDigest": "x"})).unwrap();
    }
}

fn walk(j: &mut Journal, id: &OperationId, states: &[State]) {
    for s in states {
        if *s == Prepared {
            seal_turn_2(j);
        }
        j.transition(id, *s, body(*s, id)).unwrap_or_else(|e| panic!("{s:?}: {e:?}"));
    }
}

fn rec_files(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".rec")).collect();
    v.sort();
    v
}

fn open_dir(root: &std::path::Path) -> std::path::PathBuf {
    root.join(hex::encode(header().attempt_id))
}

#[test]
fn records_are_hash_chained_write_once_files_and_reload_identically() {
    let tmp = TempDir::new("chain");
    let id = op(1);
    {
        let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
        j.append_turn(RecordKind::FramesSealed, Some(2), json!({"inputSha256": "x", "frames": []})).unwrap();
        j.append_turn(RecordKind::PlanComputed, Some(2), json!({"planDigest": "x"})).unwrap();
        walk(&mut j, &id, &[Prepared, Reserved, Submitted, ConfirmedSuccess]);
        assert_eq!(j.records().len(), 7);
        assert_eq!(rec_files(&open_dir(tmp.path())).len(), 7);
        assert_eq!(rec_files(&open_dir(tmp.path()))[0], "0000000000.rec");
        for (i, r) in j.records().iter().enumerate() {
            assert_eq!(r.seq, i as u64);
            assert_eq!(r.v, "market-journal/v1");
            if i > 0 {
                assert_eq!(r.prev_hash, j.records()[i - 1].record_hash);
            }
        }
    }
    let j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    assert_eq!(j.records().len(), 7);
    assert_eq!(j.op_view(&id).unwrap().state, ConfirmedSuccess);
    let report = verify_journal_dir(&open_dir(tmp.path())).unwrap();
    assert_eq!(report.records, 7);
    assert!(j.export_jsonl().lines().count() == 7);
}

#[test]
fn required_fields_are_enforced_per_state() {
    let tmp = TempDir::new("fields");
    let id = op(1);
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    walk(&mut j, &id, &[Prepared, Reserved]);
    let mut incomplete = body(Submitted, &id);
    incomplete.as_object_mut().unwrap().remove("rawTx");
    assert!(matches!(j.transition(&id, Submitted, incomplete), Err(JournalError::MissingField { .. })));
    assert_eq!(j.op_view(&id).unwrap().state, Reserved, "a refused record changes nothing");
    // tx identity, nonce and hash are required before anything can be broadcast
    for f in ["txHash", "nonce", "signer", "rawTx", "submissionSeq"] {
        assert!(required_fields(Submitted).contains(&f), "{f}");
    }
    for f in ["reservedAmount", "expectedReserveRevision", "fundingRef"] {
        assert!(required_fields(Reserved).contains(&f), "{f}");
    }
    assert!(required_fields(Applied).contains(&"applicationId"));
    assert!(required_fields(ConfirmedSuccess).contains(&"receipt"));
}

#[test]
fn illegal_transitions_are_rejected_and_write_nothing() {
    let tmp = TempDir::new("illegal");
    let (a, b) = (op(1), op(2));
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    walk(&mut j, &a, &[Prepared, Reserved, Submitted]);
    let before = rec_files(&open_dir(tmp.path())).len();
    assert!(matches!(j.transition(&a, Released, body(Released, &a)), Err(JournalError::IllegalTransition { .. })));
    walk(&mut j, &a, &[OutcomeUnknown]);
    assert!(matches!(j.transition(&a, Released, body(Released, &a)), Err(JournalError::IllegalTransition { .. })));
    assert_eq!(rec_files(&open_dir(tmp.path())).len(), before + 1);
    walk(&mut j, &a, &[ConfirmedSuccess]);
    assert!(j.transition(&a, Submitted, body(Submitted, &a)).is_err(), "never resubmit a confirmed success");
    assert!(j.transition(&a, Released, body(Released, &a)).is_err());
    // R6: one outstanding op per attempt
    walk(&mut j, &b, &[Prepared]);
    assert!(j.transition(&b, Reserved, body(Reserved, &b)).is_ok());
    // a duplicate PREPARED for the same operation is refused
    assert!(matches!(j.transition(&b, Prepared, body(Prepared, &b)), Err(JournalError::DuplicateOperation(_))));
}

#[test]
fn next_op_cannot_reserve_until_the_previous_op_is_confirmed() {
    let tmp = TempDir::new("r6");
    let (a, b) = (op(1), op(2));
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    walk(&mut j, &a, &[Prepared]);
    walk(&mut j, &b, &[Prepared]);
    walk(&mut j, &a, &[Reserved, Submitted]);
    assert!(j.transition(&b, Reserved, body(Reserved, &b)).is_err());
    walk(&mut j, &a, &[ConfirmedSuccess]);
    assert!(j.transition(&b, Reserved, body(Reserved, &b)).is_ok());
}

#[test]
fn quarantine_is_terminal_and_sticky_for_the_whole_attempt() {
    let tmp = TempDir::new("quar");
    let (a, b) = (op(1), op(2));
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    walk(&mut j, &a, &[Prepared, Reserved, Submitted, ConfirmedFailure]);
    j.transition(&a, Quarantined, body(Quarantined, &a)).unwrap();
    assert!(j.is_quarantined());
    assert!(j.transition(&a, Released, body(Released, &a)).is_err());
    assert!(j.transition(&b, Prepared, body(Prepared, &b)).is_err(), "no new work after a quarantine");
    assert!(j.append_turn(RecordKind::FramesSealed, Some(3), json!({"inputSha256":"x","frames":[]})).is_err());
    drop(j);
    assert!(Journal::open_for_tests(tmp.path(), &header()).unwrap().is_quarantined());
}

#[test]
fn applied_needs_every_op_of_the_turn_confirmed() {
    let tmp = TempDir::new("applied");
    let (a, b) = (op(1), op(2));
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    walk(&mut j, &a, &[Prepared]);
    walk(&mut j, &b, &[Prepared]);
    walk(&mut j, &a, &[Reserved, Submitted, ConfirmedSuccess]);
    // APPLIED follows the Turn's TURN_COMMITTED (same applicationId and checkpoint digest).
    assert!(j.transition(&a, Applied, body(Applied, &a)).is_err(), "no TURN_COMMITTED yet");
    // (Turn 2 was sealed and planned by `walk` before the first PREPARED: re-review N-2.)
    let commit = json!({"applicationId": "x", "stateDigest": "x", "planDigest": "x", "checkpointSha256": "x"});
    // Review R3 (R-4): the Turn cannot even be committed while op b is unconfirmed, so neither op is applied.
    assert!(matches!(j.append_turn(RecordKind::TurnCommitted, Some(2), commit.clone()), Err(JournalError::UnsettledTurn { .. })));
    assert!(j.transition(&a, Applied, body(Applied, &a)).is_err(), "op b is not confirmed yet");
    walk(&mut j, &b, &[Reserved, Submitted, ConfirmedSuccess]);
    j.append_turn(RecordKind::TurnCommitted, Some(2), commit).unwrap();
    walk(&mut j, &a, &[Applied]);
    walk(&mut j, &b, &[Applied]);
}

#[test]
fn retry_budget_is_three_resubmissions() {
    let tmp = TempDir::new("retry");
    let a = op(1);
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    walk(&mut j, &a, &[Prepared, Reserved, Submitted, OutcomeUnknown, Submitted, OutcomeUnknown, Submitted,
        OutcomeUnknown, Submitted]);
    assert_eq!(j.op_view(&a).unwrap().submissions, 4);
    walk(&mut j, &a, &[OutcomeUnknown]);
    assert!(j.transition(&a, Submitted, body(Submitted, &a)).is_err(), "fourth retry refused");
}

#[test]
fn second_writer_is_refused_by_the_owner_lock_and_by_write_once() {
    let tmp = TempDir::new("lock");
    let j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    assert!(matches!(Journal::open_for_tests(tmp.path(), &header()), Err(JournalError::LockHeld)));
    drop(j);
    assert!(Journal::open_for_tests(tmp.path(), &header()).is_ok());
    let file = tmp.path().join("once.bin");
    market_settlement::storage::write_once(&file, b"first").unwrap();
    assert!(market_settlement::storage::write_once(&file, b"second").is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"first");
    let leftovers: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("txn-")).collect();
    assert!(leftovers.len() <= 1, "the losing writer's temp file is the only possible leftover");
}

/// Five records since re-review N-2: ATTEMPT_OPEN, FRAMES_SEALED, PLAN_COMPUTED, PREPARED, RESERVED (tail: seq 4).
fn three_records(tmp: &TempDir) -> OperationId {
    let id = op(1);
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    walk(&mut j, &id, &[Prepared, Reserved]);
    id
}

#[test]
fn leftover_temp_files_are_ignored_and_deleted_on_open() {
    let tmp = TempDir::new("txn");
    three_records(&tmp);
    let dir = open_dir(tmp.path());
    std::fs::write(dir.join("txn-1-1"), b"partial").unwrap();
    let j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    assert_eq!(j.records().len(), 5);
    assert!(!dir.join("txn-1-1").exists());
}

#[test]
fn a_torn_tail_record_is_quarantined_aside_and_treated_as_lost() {
    let tmp = TempDir::new("torn");
    let id = three_records(&tmp);
    let dir = open_dir(tmp.path());
    let tail = dir.join("0000000004.rec");
    let bytes = std::fs::read(&tail).unwrap();
    std::fs::write(&tail, &bytes[..bytes.len() / 2]).unwrap();
    let mut j = Journal::open_for_tests(tmp.path(), &header()).unwrap();
    assert_eq!(j.records().len(), 4);
    assert_eq!(j.op_view(&id).unwrap().state, Prepared);
    assert!(dir.join("quarantine").join("0000000004.rec").exists());
    assert!(!tail.exists());
    // the lost record can be written again
    j.transition(&id, Reserved, body(Reserved, &id)).unwrap();
}

#[test]
fn a_tampered_tail_hash_is_treated_as_a_torn_tail() {
    let tmp = TempDir::new("tamper-tail");
    three_records(&tmp);
    let tail = open_dir(tmp.path()).join("0000000004.rec");
    let text = std::fs::read_to_string(&tail).unwrap().replace("\"turn\":2", "\"turn\":3");
    std::fs::write(&tail, text).unwrap();
    // identical length edit may not apply to this record: force a hash mismatch explicitly
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&tail).unwrap()).unwrap();
    v["recordHash"] = json!("0x".to_string() + &"ab".repeat(32));
    std::fs::write(&tail, v.to_string()).unwrap();
    assert_eq!(Journal::open_for_tests(tmp.path(), &header()).unwrap().records().len(), 4);
}

#[test]
fn mid_chain_corruption_a_gap_or_an_unknown_version_fails_closed() {
    let tmp = TempDir::new("mid");
    three_records(&tmp);
    let dir = open_dir(tmp.path());
    let mid = dir.join("0000000001.rec");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&mid).unwrap()).unwrap();
    v["recordHash"] = json!("0x".to_string() + &"cd".repeat(32));
    std::fs::write(&mid, v.to_string()).unwrap();
    assert!(matches!(Journal::open_for_tests(tmp.path(), &header()), Err(JournalError::Corrupt(_))));
    assert!(matches!(verify_journal_dir(&dir), Err(JournalError::Corrupt(_))));

    let tmp = TempDir::new("gap");
    three_records(&tmp);
    std::fs::remove_file(open_dir(tmp.path()).join("0000000001.rec")).unwrap();
    assert!(matches!(Journal::open_for_tests(tmp.path(), &header()), Err(JournalError::Corrupt(_))));

    let tmp = TempDir::new("version");
    three_records(&tmp);
    let first = open_dir(tmp.path()).join("0000000000.rec");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&first).unwrap()).unwrap();
    v["v"] = json!("market-journal/v2");
    std::fs::write(&first, v.to_string()).unwrap();
    assert!(matches!(Journal::open_for_tests(tmp.path(), &header()), Err(JournalError::UnknownVersion(_))));
}

#[test]
fn a_journal_for_another_attempt_or_deployment_is_not_reopened() {
    let tmp = TempDir::new("header");
    three_records(&tmp);
    let (mut binding, accounts) = market_settlement::fixtures::test_binding(2);
    binding.routes_hash = w(0xee);
    let other = market_settlement::core::DeploymentIdentity::new(binding, accounts).unwrap();
    let h = AttemptHeader::from_identity(&other);
    // same attempt id, different deployment: the genesis prevHash differs, so the chain does not verify
    assert!(Journal::open_for_tests(tmp.path(), &h).is_err());
}
