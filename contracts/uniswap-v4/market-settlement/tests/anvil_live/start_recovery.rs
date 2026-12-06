//! Reconstruct settlement state from disk and the same live Anvil chain.
use super::*;
use market_settlement::journal::{verify_journal_dir, RecordKind, State};
use std::cell::Cell;
use std::rc::Rc;

const TURN: u32 = 1;
const SHOCK: Option<(&str, u64)> = Some(("inject", 10));
const SCHEDULE: [(u32, bool, u64); 1] = [(TURN, true, 10)];

fn rpc_transaction(node: &Node, method: &str, hash: &str) -> Value {
    serde_json::from_str(&node.cast(&["rpc", method, hash])).unwrap()
}

fn assert_no_frames(journal: &Journal) {
    assert!(journal.turn_record(RecordKind::FramesSealed, TURN).is_none());
    assert!(live_checkpoint_paths(journal).is_empty());
}

fn assert_start_write_order(orch: &mut Orchestrator<AnvilPort>, shock: OperationId) -> Rc<Cell<usize>> {
    let dir = orch.journal().unwrap().dir().to_path_buf();
    let checkpoints = Rc::new(Cell::new(0));
    let seen = Rc::clone(&checkpoints);
    orch.set_checkpoint(Box::new(move |event| {
        use MarketCheckpoint::*;
        let expected_count = match event.point {
            BeforeReserve => 3,
            BeforeJournalSubmitted => 4,
            BeforeBroadcast => 5,
            _ => return false,
        };
        assert_eq!(event.op, Some(shock));
        let report = verify_journal_dir(&dir).unwrap();
        assert_eq!(report.records, expected_count);
        let record = |seq: u64| -> Value {
            serde_json::from_slice(&fs::read(dir.join(format!("{seq:010}.rec"))).unwrap()).unwrap()
        };
        let seal = record(1);
        assert_eq!(seal["kind"], "START_SEALED");
        assert_eq!(seal["body"]["shockOpId"], shock.hex());
        assert!(dir.join("evidence/turn-000001-start-input.json").is_file());
        assert_eq!(record(2)["to"], "PREPARED");
        if expected_count >= 4 {
            assert_eq!(record(3)["to"], "RESERVED");
        }
        if expected_count == 5 {
            let submitted = record(4);
            assert_eq!(submitted["to"], "SUBMITTED");
            assert!(submitted["body"]["rawTx"].is_string());
        }
        seen.set(seen.get() + 1);
        false
    }));
    checkpoints
}

#[test]
fn live_reopens_confirmed_start_before_observations() {
    reopen_start("start-recovery-confirmed", 857, false);
}

#[test]
fn live_reopens_pending_start_before_observations() {
    reopen_start("start-recovery-pending", 858, true);
}

fn reopen_start(name: &str, match_index: u32, pending: bool) {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let node = Node::start(name).expect("START recovery requires live Anvil");
    let tmp = TempDir::new(name);
    let observations = tmp.path().join("observations.json");
    let base = p20_genesis_request().unwrap();
    let (auth, journal_dir, before, chain_view, shock, tx_hash, previous_start) = {
        let dry = turn_request(&base, None, &[], SHOCK);
        let (port, engine_start, schedule, auth, _) = node.deploy(name, match_index, &dry, &[], &SCHEDULE);
        let shock = logical_shock_id(port.identity(), TURN, &port.identity().pool(Pool::Raw).pool_id);
        let before = port.head_block().unwrap();
        let chain_view = port.chain_view_id().unwrap();
        let mut original = orchestrator(&port, engine_start, schedule, &tmp);
        original.require_start_gate();

        let previous_start = if pending {
            assert_eq!(node.cast(&["rpc", "anvil_setAutomine", "false"]), "null");
            original.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::AfterBroadcast));
            assert!(matches!(original.settle_start(&dry), Err(SettleError::Interrupted(MarketCheckpoint::AfterBroadcast))));
            assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (before, 0));
            assert!(port.shock_logs(TURN..TURN + 1).unwrap().is_empty());
            None
        } else {
            let checkpoints = assert_start_write_order(&mut original, shock);
            let settled = original.settle_start(&dry).unwrap();
            assert_eq!(checkpoints.get(), 3, "observe reservation, signing and broadcast boundaries");
            assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (before + 1, 1));
            assert_eq!(port.shock_logs(TURN..TURN + 1).unwrap().len(), 1);
            Some(settled)
        };

        let journal = original.journal().unwrap();
        assert!(journal.turn_record(RecordKind::StartSealed, TURN).is_some());
        assert_no_frames(journal);
        assert!(!observations.exists());
        let view = journal.op_view(&shock).unwrap();
        assert_eq!(view.state, if pending { State::Submitted } else { State::ConfirmedSuccess });
        assert_eq!(view.submissions, 1);
        let hash = view.last_submitted.as_ref().unwrap()["txHash"].as_str().unwrap().to_owned();
        let receipt = rpc_transaction(&node, "eth_getTransactionReceipt", &hash);
        if pending {
            let tx = rpc_transaction(&node, "eth_getTransactionByHash", &hash);
            assert_eq!(tx["hash"], hash);
            assert!(tx["blockHash"].is_null() && receipt.is_null());
        } else {
            assert_eq!(receipt["status"], "0x1");
        }
        (auth, journal.dir().to_path_buf(), before, chain_view, shock, hash, previous_start)
        // The original orchestrator and every clone of its port are dropped here.
    };

    let before_reopen = verify_journal_dir(&journal_dir).unwrap();
    let read_json = |path: &Path| -> Value { serde_json::from_slice(&fs::read(path).unwrap()).unwrap() };
    let manifest = read_json(&node.evidence.join(format!("{name}-deployment.json")));
    let dry = read_json(&journal_dir.join("evidence/turn-000001-start-input.json"));
    let dry_output = native(&dry);
    let schedule = ShockSchedule::from_entries(60, [(TURN, ScheduledShock { inject: true, magnitude_percent: 10 })]).unwrap();
    let fresh = node.reconnect(&manifest, &schedule, &auth);
    assert_eq!(fresh.chain_view_id().unwrap(), chain_view);
    let engine_start = EngineStart::verify(fresh.identity(), &schedule, 1..=60, &[], &dry).unwrap();
    let mut resumed = Orchestrator::resume(live_config(&fresh, engine_start, schedule, &tmp), fresh.clone()).unwrap();
    resumed.require_start_gate();
    assert_eq!(verify_journal_dir(&journal_dir).unwrap().last_hash, before_reopen.last_hash);

    if pending {
        assert!(matches!(fresh.lookup(&shock).unwrap(), Lookup::Pending));
        assert!(matches!(resumed.settle_start(&dry), Err(SettleError::OutcomeUnknown { op, .. }) if op == shock));
        assert!(matches!(resumed.run_turn(&dry), Err(SettleError::ExecutionAuthorization(detail)) if detail.contains("not confirmed")));
        let journal = resumed.journal().unwrap();
        assert_eq!(journal.op_view(&shock).unwrap().submissions, 1);
        assert_no_frames(journal);
        assert!(!observations.exists());
        assert_eq!((fresh.head_block().unwrap(), fresh.last_ordinal().unwrap()), (before, 0));
        assert!(rpc_transaction(&node, "eth_getTransactionReceipt", &tx_hash).is_null());
        node.cast(&["rpc", "anvil_mine", "0x1"]);
        assert_eq!(node.cast(&["rpc", "anvil_setAutomine", "true"]), "null");
    }

    let recovered = resumed.settle_start(&dry).unwrap();
    if let Some(previous) = previous_start {
        assert_eq!(recovered, previous);
        assert_eq!(verify_journal_dir(&journal_dir).unwrap().last_hash, before_reopen.last_hash);
    }
    assert_eq!(recovered.shock_op, Some(shock));
    assert_eq!(hex32(&recovered.shock_tx.unwrap()), tx_hash);
    assert_eq!((fresh.head_block().unwrap(), fresh.last_ordinal().unwrap()), (before + 1, 1));
    assert_eq!(fresh.shock_logs(TURN..TURN + 1).unwrap().len(), 1);
    let receipt = rpc_transaction(&node, "eth_getTransactionReceipt", &tx_hash);
    assert_eq!(receipt["status"], "0x1");
    let recovered_books = fresh.backing().unwrap()["reserves"].clone();
    assert_eq!(recovered_books, dry_output["state"]["pools"]);
    assert_eq!(recovered.post_start, Pool::ALL.map(|pool| fresh.reserves(pool).unwrap()));
    let journal = resumed.journal().unwrap();
    assert_eq!(journal.op_view(&shock).unwrap().state, State::ConfirmedSuccess);
    assert_no_frames(journal);
    assert!(!observations.exists());

    // The test caller publishes Engine observation digests at the same boundary as the runner's START hook.
    let published: Vec<_> = dry_output["events"].as_array().unwrap().iter()
        .filter(|event| event["type"] == "OBSERVATION_ISSUED").map(|event| event["payload"].clone()).collect();
    assert!(!published.is_empty());
    fs::write(&observations, serde_json::to_vec(&published).unwrap()).unwrap();

    let real = turn_request(&base, None, &[vec![swap("PART", "buy", 1_000_000, 1)]], SHOCK);
    let committed = resumed.run_turn(&real).unwrap();
    assert_eq!(contract_backed_gate(&committed.evidence).unwrap().len(), 2);
    let first = committed.output;
    assert_eq!(first, native(&real));
    assert_eq!(count_events(&first, "SHOCK_APPLIED"), 1);
    assert_eq!(count_events(&first, "SWAP_EXECUTED"), 1);
    assert_eq!((fresh.head_block().unwrap(), fresh.last_ordinal().unwrap()), (before + 2, 2));
    assert_eq!(fresh.backing().unwrap()["reserves"], first["state"]["pools"]);
    let [shock_id, swap_id] = committed.op_ids.try_into().unwrap();
    assert_eq!(shock_id, shock);
    assert_eq!(fresh.operation_evidence(&swap_id).unwrap()["ordinal"], "2");

    let next_dry = turn_request(&base, Some(&first), &[], None);
    assert!(resumed.settle_start(&next_dry).unwrap().shock_op.is_none());
    let next = turn_request(&base, Some(&first), &[vec![swap("PART", "sell", 1, 0)]], None);
    let last = compare_turn(&node, "next-turn-swap", &fresh, &mut resumed, &next);
    assert_eq!(count_events(&last, "SWAP_EXECUTED"), 1);
    assert_eq!((fresh.head_block().unwrap(), fresh.last_ordinal().unwrap()), (before + 3, 3));
    assert_eq!(fresh.backing().unwrap()["reserves"], last["state"]["pools"]);
    assert_eq!(resumed.finish().unwrap().shock_logs, 1);

    let journal = resumed.journal().unwrap();
    let view = journal.op_view(&shock).unwrap();
    assert_eq!(view.history, [State::Prepared, State::Reserved, State::Submitted]
        .into_iter().chain(pending.then_some(State::OutcomeUnknown)).chain([State::ConfirmedSuccess, State::Applied])
        .collect::<Vec<_>>());
    assert_eq!(view.submissions, 1);
    assert_eq!(verify_journal_dir(journal.dir()).unwrap().operations, 3);
    node.record("start-recovery", &json!({
        "pendingWhenDropped": pending, "receipt": receipt, "postStartReserves": recovered_books,
        "publishedObservationDigests": read_json(&observations), "finalOrdinal": 3, "finalReserves": last["state"]["pools"],
        "journal": journal.records().iter().map(|record| record.to_json()).collect::<Vec<_>>(),
    }));
}

#[test]
fn live_quarantines_shock_sent_outside_start_without_a_seal() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let name = "start-recovery-unjournaled";
    let node = Node::start(name).expect("START recovery requires live Anvil");
    let tmp = TempDir::new(name);
    let base = p20_genesis_request().unwrap();
    let dry = turn_request(&base, None, &[], SHOCK);
    let (port, engine_start, schedule, auth, manifest) = node.deploy(name, 859, &dry, &[], &SCHEDULE);
    let mut orch = orchestrator(&port, engine_start.clone(), schedule.clone(), &tmp);
    orch.require_start_gate();
    assert_eq!(orch.journal().unwrap().records().len(), 1, "only ATTEMPT_OPEN");

    let dry_output = native(&dry);
    let plan = TurnPlan::new(TURN, dry_output.clone()).unwrap();
    let raw_mgc = Reserves::from_json(&dry["prevState"]["pools"]["RAW"]).unwrap().mgc;
    let ops = derive_operations_from(&plan, schedule.scheduled(TURN), port.identity(), 0, raw_mgc).unwrap();
    let [shock] = ops.as_slice() else { panic!("expected one shock") };
    assert!(shock.is_shock());
    let before = port.head_block().unwrap();
    let call = ExecutionCall::for_operation(port.identity(), &schedule, shock, before + 16).unwrap();
    let sent = node.cast(&["send", &format!("0x{}", hex::encode(call.authority)), "--unlocked", "--from",
        &format!("0x{}", hex::encode(port.identity().shock_operator)), "--data",
        &format!("0x{}", hex::encode(&call.calldata)), "--json"]);
    let receipt: Value = serde_json::from_str(&sent).unwrap();
    assert_eq!(receipt["status"], "0x1");
    let consumed = node.cast(&["call", &format!("0x{}", hex::encode(port.identity().hook)),
        "consumed(bytes32)(bool)", &shock.id.hex()]);
    assert_eq!(consumed, "true");
    assert_eq!((port.head_block().unwrap(), port.last_ordinal().unwrap()), (before + 1, 1));
    let books = port.backing().unwrap()["reserves"].clone();
    assert_eq!(books, dry_output["state"]["pools"]);
    assert_eq!(orch.journal().unwrap().records().len(), 1, "external shock has no journal record");

    orch.set_checkpoint(Box::new(|_| panic!("an unjournaled shock must be refused before reservation")));
    let error = orch.settle_start(&dry).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::UnjournaledSubmission,
        op: Some(id), .. } if id == shock.id), "{error:?}");
    assert_eq!(orch.attempt_status(), AttemptStatus::Fenced);
    let journal = orch.journal().unwrap();
    assert_no_frames(journal);
    assert!(journal.turn_record(RecordKind::StartSealed, TURN).is_none());
    assert!(journal.op_view(&shock.id).is_none());
    let fence = journal.records().last().unwrap();
    assert_eq!(fence.kind, RecordKind::AttemptClosed);
    assert_eq!(fence.body["reasonCode"], "UNJOURNALED_SUBMISSION");
    let report = verify_journal_dir(journal.dir()).unwrap();
    assert_eq!((report.records, report.operations), (2, 0));
    drop(orch);
    drop(port);

    let fresh = node.reconnect(&manifest, &schedule, &auth);
    let mut reopened = Orchestrator::resume(live_config(&fresh, engine_start, schedule, &tmp), fresh.clone()).unwrap();
    reopened.require_start_gate();
    assert_eq!(reopened.attempt_status(), AttemptStatus::Fenced);
    for result in [reopened.settle_start(&dry).map(|_| ()), reopened.run_turn(&dry).map(|_| ())] {
        assert!(matches!(result, Err(SettleError::Quarantined { reason: QuarantineReason::UnjournaledSubmission, .. })));
    }
    assert_eq!(verify_journal_dir(reopened.journal().unwrap().dir()).unwrap().last_hash, report.last_hash);
    assert_eq!((fresh.head_block().unwrap(), fresh.last_ordinal().unwrap()), (before + 1, 1));
    assert_eq!(fresh.shock_logs(TURN..TURN + 1).unwrap().len(), 1);
    assert_eq!(fresh.backing().unwrap()["reserves"], books);
    node.record("external-shock-refusal", &json!({"receipt": receipt, "shockOp": shock.id.hex(), "ordinal": 1,
        "reserves": books, "reasonCode": "UNJOURNALED_SUBMISSION"}));
}
