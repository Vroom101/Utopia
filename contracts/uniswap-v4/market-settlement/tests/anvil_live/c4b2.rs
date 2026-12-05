//! Live recovery and bounded stateful parity. Only the orchestrator and its port are
//! reopened at recovery boundaries. The Anvil child and the admitted contracts stay live.
use super::*;
use market_settlement::journal::{verify_journal_dir, AttemptHeader, RecordKind, State};

fn journal_snapshot(orch: &Orchestrator<AnvilPort>) -> Value {
    let journal = orch.journal().unwrap();
    json!({
        "records": journal.records().iter().map(|record| record.to_json()).collect::<Vec<_>>(),
        "unappliedBacking": orch.spendable_backing().to_string(),
    })
}

fn assert_no_release(orch: &Orchestrator<AnvilPort>) {
    let journal = orch.journal().unwrap();
    assert!(!journal.records().iter().any(|record| record.to == Some(State::Released)));
    assert!(orch.fund_replacement([0xfe; 32]).is_err());
}

fn receipt_by_hash(node: &Node, tx_hash: &str) -> Value {
    serde_json::from_str(&node.cast(&["rpc", "eth_getTransactionReceipt", tx_hash])).unwrap()
}

fn assert_once(orch: &Orchestrator<AnvilPort>, applied: &CommittedTurn, reference: &Value, expected_fees: usize) -> Value {
    let journal = orch.journal().unwrap();
    assert_eq!(applied.output, *reference);
    assert_eq!(fee_transfers(&applied.output), expected_fees);
    assert_eq!(journal.records().iter().filter(|record| record.kind == RecordKind::TurnCommitted).count(), 1);
    assert_eq!(orch.spendable_backing(), 0);
    for key in &applied.op_ids {
        let view = journal.op_view(key).unwrap();
        assert_eq!(view.state, State::Applied);
        for transition in [State::Prepared, State::Reserved, State::ConfirmedSuccess, State::Applied] {
            assert_eq!(view.history.iter().filter(|&&state| state == transition).count(), 1);
        }
    }
    let entries = live_checkpoint_paths(journal);
    assert_eq!(entries.len(), 1, "exactly one durable Turn checkpoint");
    let checkpoint: Value = serde_json::from_slice(&fs::read(&entries[0]).unwrap()).unwrap();
    assert_eq!(checkpoint["output"], *reference);
    assert_eq!(checkpoint["applicationId"], hex32(&applied.application_id));
    verify_journal_dir(journal.dir()).unwrap();
    assert_no_release(orch);
    checkpoint
}

#[test]
fn live_recovery_reopens_every_interruption_boundary_without_resettling() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("recovery-boundaries") else { return; };
    let base = p20_genesis_request().unwrap();
    let request = turn_request(&base, None, &[vec![swap("RAW", "buy", 100_400, 1), swap("PART", "buy", 200_000, 1)]], None);
    let reference = native(&request);
    assert_eq!(count_events(&reference, "SWAP_EXECUTED"), 2);
    assert_eq!(fee_transfers(&reference), 2);
    let cases = [
        ("before-reservation", MarketCheckpoint::BeforeReserve, false, [State::Prepared, State::Prepared], 0, false),
        ("after-reservation", MarketCheckpoint::AfterReserve, false, [State::Reserved, State::Prepared], 0, false),
        ("signed-before-journal", MarketCheckpoint::BeforeJournalSubmitted, false, [State::Reserved, State::Prepared], 0, false),
        ("before-submission", MarketCheckpoint::BeforeBroadcast, false, [State::Submitted, State::Prepared], 0, false),
        ("mined-response-unrecorded", MarketCheckpoint::AfterBroadcast, false, [State::Submitted, State::Prepared], 1, false),
        ("receipt-read-unconfirmed", MarketCheckpoint::AfterMined, false, [State::Submitted, State::Prepared], 1, false),
        ("confirmed-before-next-operation", MarketCheckpoint::BeforeReserve, true, [State::ConfirmedSuccess, State::Prepared], 1, false),
        ("before-economic-application", MarketCheckpoint::BeforeApply, false, [State::ConfirmedSuccess, State::ConfirmedSuccess], 2, false),
        ("after-application-before-journal", MarketCheckpoint::AfterApplyBeforeJournal, false, [State::ConfirmedSuccess, State::ConfirmedSuccess], 2, true),
    ];
    for (i, (name, point, second, states, mined, checkpoint_written)) in cases.into_iter().enumerate() {
        let (port, start, schedule, auth, manifest) = node.deploy(name, 810 + i as u32, &request, &[], &[]);
        let tmp = TempDir::new(name);
        let chain_view = port.chain_view_id().unwrap();
        let initial_head = port.head_block().unwrap();
        let original_pid = node.process.id();
        let keys = [logical_swap_id(port.identity(), 1, 0, 0), logical_swap_id(port.identity(), 1, 0, 1)];
        let mut first = orchestrator(&port, start.clone(), schedule.clone(), &tmp);
        let target = if second { keys[1] } else { keys[0] };
        first.set_checkpoint(Box::new(move |event| event.point == point && event.op.is_none_or(|id| id == target)));
        let interrupted = first.run_turn(&request);
        assert!(
            matches!(&interrupted, Err(SettleError::Interrupted(actual)) if *actual == point),
            "{name}: expected {point:?}, run_turn returned {interrupted:?}"
        );
        let context = || format!("{name}: run_turn returned {interrupted:?}");
        assert_eq!(port.last_ordinal().unwrap(), mined, "{}", context());
        assert_eq!(port.head_block().unwrap(), initial_head + mined, "{}", context());
        assert_no_release(&first);
        let journal = first.journal().unwrap();
        let paths = live_checkpoint_paths(journal);
        assert_eq!(paths.len(), usize::from(checkpoint_written), "{}", context());
        let published_before = paths.first().map(|path| {
            (fs::read(path).unwrap(), fs::metadata(path).unwrap().modified().unwrap())
        });
        if let Some((bytes, _)) = &published_before {
            let checkpoint: Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(checkpoint["output"], reference, "{}", context());
        }
        for (key, state) in keys.into_iter().zip(states) {
            assert_eq!(journal.op_view(&key).unwrap().state, state, "{}: op {key:?}", context());
        }
        assert!(journal.turn_record(RecordKind::TurnCommitted, 1).is_none(), "{}", context());
        let before = journal_snapshot(&first);
        let submitted: Vec<Value> = keys.iter().map(|key| {
            journal.op_view(key).unwrap().last_submitted.clone().unwrap_or(Value::Null)
        }).collect();
        let before_receipts: Vec<Value> = submitted.iter().map(|record| match record["txHash"].as_str() {
            Some(hash) => receipt_by_hash(&node, hash),
            None => Value::Null,
        }).collect();
        assert_eq!(before_receipts.iter().filter(|receipt| receipt["status"] == "0x1").count(), mined as usize, "{}", context());
        let before_block = node.cast(&["block", &port.head_block().unwrap().to_string(), "--json"]);
        let before_block: Value = serde_json::from_str(&before_block).unwrap();
        drop(first);
        drop(port);

        let fresh = node.reconnect(&manifest, &schedule, &auth);
        assert_eq!(node.process.id(), original_pid, "{}", context());
        assert_eq!(fresh.chain_view_id().unwrap(), chain_view, "{}", context());
        let same_block: Value = serde_json::from_str(&node.cast(&["block", &fresh.head_block().unwrap().to_string(), "--json"])).unwrap();
        assert_eq!(before_block["hash"], same_block["hash"], "{}", context());
        assert_eq!(fresh.last_ordinal().unwrap(), mined, "{}", context());
        let mut restarted = Orchestrator::resume(live_config(&fresh, start.clone(), schedule.clone(), &tmp), fresh.clone())
            .unwrap_or_else(|error| panic!("{}: reopen returned {error:?}", context()));
        assert_no_release(&restarted);
        let applied = restarted.resume_turn(1).unwrap_or_else(|error| panic!("{}: resume_turn returned {error:?}", context()));
        let checkpoint = assert_once(&restarted, &applied, &reference, 2);
        if let Some((bytes, timestamp)) = &published_before {
            let paths = live_checkpoint_paths(restarted.journal().unwrap());
            assert_eq!(fs::read(&paths[0]).unwrap(), *bytes, "{}: original publication preserved", context());
            assert_eq!(fs::metadata(&paths[0]).unwrap().modified().unwrap(), *timestamp, "{}", context());
        }
        assert_eq!(fresh.last_ordinal().unwrap(), 2, "{}", context());
        assert_eq!(fresh.head_block().unwrap(), initial_head + 2, "{}: no extra mined transaction", context());
        let fresh_receipts: Vec<_> = keys.iter().enumerate().map(|(index, key)| {
            let evidence = fresh.operation_evidence(key).unwrap();
            assert_eq!(evidence["ordinal"], (index + 1).to_string(), "{}: op {key:?}", context());
            if !submitted[index].is_null() {
                assert_eq!(submitted[index]["txHash"], evidence["txHash"], "{}: original signed transaction", context());
            }
            if !before_receipts[index].is_null() {
                assert_eq!(before_receipts[index]["blockHash"], evidence["receipt"]["blockHash"], "{}: original receipt", context());
                assert_eq!(restarted.journal().unwrap().op_view(key).unwrap().submissions, 1, "{}: no second submission", context());
            }
            node.record(&format!("{name}/operation-{}", index + 1), &evidence);
            evidence
        }).collect();
        let after = journal_snapshot(&restarted);
        let record_count = restarted.journal().unwrap().records().len();
        drop(restarted);
        drop(fresh);

        let replay_port = node.reconnect(&manifest, &schedule, &auth);
        let mut replay = Orchestrator::resume(live_config(&replay_port, start, schedule, &tmp), replay_port.clone())
            .unwrap_or_else(|error| panic!("{}: replay reopen returned {error:?}", context()));
        let replayed = replay.resume_turn(1)
            .unwrap_or_else(|error| panic!("{}: replay resume_turn returned {error:?}", context()));
        assert_eq!(assert_once(&replay, &replayed, &reference, 2), checkpoint, "{}", context());
        assert_eq!(replayed.application_id, applied.application_id, "{}", context());
        assert_eq!(replay.journal().unwrap().records().len(), record_count, "{}", context());
        assert_eq!(replay_port.head_block().unwrap(), initial_head + 2, "{}", context());
        assert_eq!(replay_port.last_ordinal().unwrap(), 2, "{}", context());
        replay.finish().unwrap_or_else(|error| panic!("{}: replay finish returned {error:?}", context()));
        node.record(&format!("{name}/recovery"), &json!({
            "interruption": format!("{point:?}"), "anvilPid": original_pid, "chainViewId": hex32(&chain_view),
            "attemptId": manifest["attemptId"], "blockHashAtInterruptionAndReopen": before_block["hash"],
            "ordinalAtInterruption": mined, "ordinalAfterRecoveryAndReplay": 2,
            "blockBeforeTurn": initial_head, "blockAfterRecoveryAndReplay": initial_head + 2,
            "checkpointAlreadyPublished": checkpoint_written, "journalBefore": before, "journalAfter": after,
            "receiptsAtInterruption": before_receipts, "receiptsAfterRecovery": fresh_receipts,
            "publishedCheckpoint": checkpoint, "independentNativeOutput": reference,
        }));
    }
}

#[test]
fn live_recovery_keeps_pending_entitlement_and_reconciles_original_transaction() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("recovery-pending") else { return; };
    let base = p20_genesis_request().unwrap();
    let request = turn_request(&base, None, &[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let reference = native(&request);
    let (port, start, schedule, auth, manifest) = node.deploy("pending-recovery", 820, &request, &[], &[]);
    let tmp = TempDir::new("c4b2-pending");
    let initial_head = port.head_block().unwrap();
    let chain_view = port.chain_view_id().unwrap();
    let key = logical_swap_id(port.identity(), 1, 0, 0);
    assert_eq!(node.cast(&["rpc", "anvil_setAutomine", "false"]), "null");
    let mut original = orchestrator(&port, start.clone(), schedule.clone(), &tmp);
    let error = original.run_turn(&request).unwrap_err();
    assert_eq!(error.settlement_class(), Some(SettlementClass::OutcomeUnknown));
    assert_no_release(&original);
    assert_eq!(original.spendable_backing(), 100_400);
    let submitted = original.journal().unwrap().op_view(&key).unwrap().last_submitted.clone().unwrap();
    let hash = submitted["txHash"].as_str().unwrap();
    let before = journal_snapshot(&original);
    drop(original);
    drop(port);

    let pending_port = node.reconnect(&manifest, &schedule, &auth);
    assert_eq!(pending_port.chain_view_id().unwrap(), chain_view);
    let mut pending = Orchestrator::resume(live_config(&pending_port, start.clone(), schedule.clone(), &tmp), pending_port.clone()).unwrap();
    let error = pending.resume_turn(1).unwrap_err();
    assert_eq!(error.settlement_class(), Some(SettlementClass::OutcomeUnknown));
    assert_eq!(pending.spendable_backing(), 100_400);
    assert_eq!(pending.journal().unwrap().op_view(&key).unwrap().submissions, 1);
    assert_eq!(pending_port.last_ordinal().unwrap(), 0);
    assert_eq!(pending_port.head_block().unwrap(), initial_head);
    assert!(live_checkpoint_paths(pending.journal().unwrap()).is_empty());
    assert_no_release(&pending);
    let pending_tx: Value = serde_json::from_str(&node.cast(&["rpc", "eth_getTransactionByHash", hash])).unwrap();
    assert_eq!(pending_tx["hash"], hash);
    assert!(pending_tx["blockHash"].is_null() && receipt_by_hash(&node, hash).is_null());
    let while_pending = journal_snapshot(&pending);
    drop(pending);
    drop(pending_port);

    node.cast(&["rpc", "anvil_mine", "0x1"]);
    let mined = receipt_by_hash(&node, hash);
    assert_eq!(mined["status"], "0x1");
    let fresh = node.reconnect(&manifest, &schedule, &auth);
    assert_eq!(fresh.chain_view_id().unwrap(), chain_view);
    assert_eq!(fresh.last_ordinal().unwrap(), 1);
    let mut restarted = Orchestrator::resume(live_config(&fresh, start, schedule, &tmp), fresh.clone()).unwrap();
    let applied = restarted.resume_turn(1).unwrap();
    let checkpoint = assert_once(&restarted, &applied, &reference, 1);
    assert_eq!(restarted.journal().unwrap().op_view(&key).unwrap().submissions, 1);
    assert_eq!(fresh.last_ordinal().unwrap(), 1);
    assert_eq!(fresh.head_block().unwrap(), initial_head + 1);
    let operation = fresh.operation_evidence(&key).unwrap();
    assert_eq!(operation["txHash"], hash);
    assert_eq!(operation["receipt"]["blockHash"], mined["blockHash"]);
    restarted.finish().unwrap();
    node.record("pending-recovery", &json!({"anvilPid": node.process.id(), "attemptId": manifest["attemptId"],
        "chainViewId": hex32(&chain_view), "beforeRestart": before, "whilePending": while_pending,
        "pendingTransaction": pending_tx, "minedBeforeReopen": mined, "operation": operation,
        "journalAfter": journal_snapshot(&restarted), "checkpoint": checkpoint, "independentNativeOutput": reference,
    }));
}

#[test]
fn live_recovery_rejects_modified_payload_and_duplicate_logical_operation() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("recovery-replay") else { return; };
    let base = p20_genesis_request().unwrap();
    let request = turn_request(&base, None, &[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let modified = turn_request(&base, None, &[vec![swap("RAW", "buy", 140_400, 1)]], None);
    let reference = native(&request);
    let (port, start, schedule, auth, manifest) = node.deploy("replay-recovery", 821, &request, &[], &[]);
    let tmp = TempDir::new("c4b2-replay");
    let mut original = orchestrator(&port, start.clone(), schedule.clone(), &tmp);
    original.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::AfterBroadcast));
    assert!(matches!(original.run_turn(&request), Err(SettleError::Interrupted(MarketCheckpoint::AfterBroadcast))));
    let key = logical_swap_id(port.identity(), 1, 0, 0);
    let op = original.prepared_op(&key).unwrap();
    let submitted = original.journal().unwrap().op_view(&key).unwrap().last_submitted.clone().unwrap();
    assert_eq!(port.last_ordinal().unwrap(), 1);
    let head = port.head_block().unwrap();
    let dir = original.journal().unwrap().dir().to_path_buf();
    assert_no_release(&original);
    drop(original);
    drop(port);

    let fresh = node.reconnect(&manifest, &schedule, &auth);
    let header = AttemptHeader::from_identity(fresh.identity()).with_first_turn(1);
    let mut journal = Journal::open_existing(tmp.path(), &header).unwrap();
    let record_count = journal.records().len();
    let prepared = journal.records().iter().find(|record| record.to == Some(State::Prepared)).unwrap().body.clone();
    let duplicate_error = journal.transition(&key, State::Prepared, prepared).unwrap_err();
    assert_eq!(duplicate_error, market_settlement::journal::JournalError::DuplicateOperation(key.hex()));
    assert_eq!(journal.records().len(), record_count);
    drop(journal);
    verify_journal_dir(&dir).unwrap();
    let mut replay = Orchestrator::resume(live_config(&fresh, start, schedule.clone(), &tmp), fresh.clone()).unwrap();
    let error = replay.run_turn(&modified).unwrap_err();
    assert!(matches!(error, SettleError::Quarantined { reason: QuarantineReason::PlanDigestMismatch, .. }));
    assert_eq!(fresh.head_block().unwrap(), head);
    assert_eq!(fresh.last_ordinal().unwrap(), 1);
    assert!(live_checkpoint_paths(replay.journal().unwrap()).is_empty());
    assert_no_release(&replay);
    verify_journal_dir(&dir).unwrap();
    node.record("journal-replay-refusals", &json!({"attemptId": manifest["attemptId"], "originalSubmission": submitted,
        "duplicatePreparedError": format!("{duplicate_error:?}"), "modifiedRequestError": error.to_string(),
        "headAfterRefusals": head, "ordinalAfterRefusals": 1, "publishedCheckpoint": false,
        "journal": journal_snapshot(&replay)}));

    // Recompute fresh pre-state and amounts with the Engine, retaining the original logical slot.
    for (name, amount, same_payload) in [("duplicate-slot-revert", 100_400, true), ("changed-payload-revert", 140_400, false)] {
        let hypothetical = turn_request(&base, Some(&reference), &[vec![swap("RAW", "buy", amount, 1)]], None);
        let plan = TurnPlan::new(1, native(&hypothetical)).unwrap();
        let replayed = derive_operations_from(&plan, None, fresh.identity(), 1, 0).unwrap().remove(0);
        assert_eq!(replayed.id, op.id);
        assert_eq!(replayed.payload_commitment == op.payload_commitment, same_payload);
        let call = ExecutionCall::for_operation(fresh.identity(), &schedule, &replayed, fresh.head_block().unwrap() + 16).unwrap();
        assert_eq!(fresh.preflight(&replayed, &call).unwrap(), Preflight::Reverted { selector: "OperationAlreadyConsumed".into() });
        let pre = fresh.backing().unwrap();
        submit_external(&node, name, &fresh, &schedule, &replayed, 0);
        assert_eq!(fresh.last_ordinal().unwrap(), 1);
        assert_eq!(fresh.backing().unwrap(), pre);
    }
}

fn events_of(output: &Value, kind: &str) -> Vec<Value> {
    output["events"].as_array().unwrap().iter().filter(|event| event["type"] == kind).cloned().collect()
}

#[test]
fn live_stateful_production_retail_and_shocks_reconcile_every_turn() {
    use market_settlement::fixtures::{build, configure_online, produce};
    use std::sync::Arc;

    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("stateful-five-turns") else { return; };
    let base = p20_genesis_request().unwrap();
    let turns = [
        (vec![vec![build("Producer"), build("Manufacturer"), build("Trader")], vec![swap("RAW", "buy", 100_400, 1)]], None),
        (vec![vec![produce("Producer", 12), swap("RAW", "buy", 200_000, 1), produce("Manufacturer", 4)]], Some(("inject", 10))),
        (vec![vec![swap("PART", "buy", 270_000, 1), produce("Trader", 4), configure_online(50_000, 4)]], None),
        (vec![vec![swap("RAW", "sell", 3, 0), swap("PART", "sell", 2, 0), produce("Producer", 5)]], Some(("drain", 10))),
        (vec![vec![swap("RAW", "buy", 85_000, 1), produce("Manufacturer", 2)]], None),
    ];
    let first = turn_request(&base, None, &turns[0].0, None);
    let (port, start, schedule, _, _) = node.deploy("stateful", 822, &first, &[], &[(2, true, 10), (4, false, 10)]);
    let tmp = TempDir::new("c4b2-stateful");
    let mut orch = orchestrator(&port, start, schedule.clone(), &tmp);
    let mut independent_previous = None;
    let mut live_previous = None;
    let mut all_events = Vec::new();
    for (i, (intents, shock)) in turns.iter().enumerate() {
        let turn = (i + 1) as u32;
        let name = format!("turn-{turn:02}");
        let request = turn_request(&base, live_previous.as_ref(), intents, *shock);
        let independent_request = turn_request(&base, independent_previous.as_ref(), intents, *shock);
        let independent = native(&independent_request);
        let expected_swaps = count_events(&independent, "SWAP_EXECUTED");
        assert!(expected_swaps > 0, "each Turn must exercise the real market");
        assert!(events_of(&independent, "ACTION_REJECTED").is_empty(), "{name}: {:?}", events_of(&independent, "ACTION_REJECTED"));
        let pre = port.backing().unwrap();
        assert_eq!(pre["reserves"], independent_request["prevState"]["pools"]);
        let head_before = port.head_block().unwrap();
        let ordinal_before = port.last_ordinal().unwrap();

        let observations_at_start = Arc::new(Mutex::new(None));
        if shock.is_some() {
            // A WAIT-only native step projects the START events and observation digests. Use
            // the fixture's first swap checkpoint to publish them after verified chain settlement.
            let dry = native(&turn_request(&base, independent_previous.as_ref(), &[], *shock));
            let dry_shocks = events_of(&dry, "SHOCK_APPLIED");
            assert_eq!(dry_shocks, events_of(&independent, "SHOCK_APPLIED"));
            let dry_observations = events_of(&dry, "OBSERVATION_ISSUED");
            assert_eq!(dry_observations, events_of(&independent, "OBSERVATION_ISSUED"));
            assert!(!dry_observations.is_empty());
            let mut start_reserves = independent_request["prevState"]["pools"].clone();
            start_reserves["RAW"]["reserveQty"] = dry_shocks[0]["payload"]["newReserveQty"].clone();
            let events = independent["events"].as_array().unwrap();
            let shock_index = events.iter().position(|event| event["type"] == "SHOCK_APPLIED").unwrap();
            let first_observation = events.iter().position(|event| event["type"] == "OBSERVATION_ISSUED").unwrap();
            let last_observation = events.iter().rposition(|event| event["type"] == "OBSERVATION_ISSUED").unwrap();
            let first_intent = events.iter().position(|event| event["type"] == "INTENT_COLLECTED").unwrap();
            let first_resolved = events.iter().position(|event| event["type"] == "LEDGER_TRANSFER"
                && event["payload"]["reason"] == "ACTION_FEE").unwrap();
            assert!(shock_index < first_observation && last_observation < first_intent && first_intent < first_resolved);

            let plan = TurnPlan::new(turn, independent.clone()).unwrap();
            let raw_mgc = dec(&request["prevState"]["pools"]["RAW"]["reserveMgc"]).unwrap();
            let ops = derive_operations_from(&plan, schedule.scheduled(turn), port.identity(), ordinal_before, raw_mgc).unwrap();
            assert!(ops[0].is_shock() && !ops[1].is_shock());
            let (shock_key, first_swap) = (ops[0].id, ops[1].id);
            let live = port.clone();
            let resolution_request = independent_request.clone();
            let expected_resolution_digest = independent["stateDigest"].clone();
            let evidence = observations_at_start.clone();
            orch.set_checkpoint(Box::new(move |event| {
                if event.point == MarketCheckpoint::BeforeReserve && event.op == Some(first_swap) {
                    let shock_receipt = live.operation_evidence(&shock_key).unwrap();
                    assert_eq!(shock_receipt["receiptStatus"], "0x1");
                    assert_eq!(live.last_ordinal().unwrap(), ordinal_before + 1);
                    assert_eq!(live.head_block().unwrap(), head_before + 1);
                    let backing = live.backing().unwrap();
                    assert_eq!(backing["reserves"], start_reserves);
                    let mut captured = evidence.lock().unwrap();
                    assert!(captured.is_none());
                    let resolved_after_observation = native(&resolution_request);
                    assert_eq!(resolved_after_observation["stateDigest"], expected_resolution_digest);
                    *captured = Some(json!({
                        "shockReceipt": shock_receipt,
                        "nativeResolutionStateDigestAfterGate": resolved_after_observation["stateDigest"], "headAtObservationGate": head_before + 1,
                        "ordinalAtObservationGate": ordinal_before + 1, "firstSwapLogicalKey": first_swap.hex(),
                        "chainBackingAtObservationGate": backing, "expectedStartReserves": start_reserves,
                        "waitOnlyNativeObservationDigests": dry_observations, "engineShockEventIndex": shock_index,
                        "engineFirstObservationIndex": first_observation, "engineFirstIntentIndex": first_intent,
                        "engineFirstResolvedActionIndex": first_resolved,
                    }));
                }
                false
            }));
        } else {
            orch.set_checkpoint(Box::new(|_| false));
        }

        let actual = compare_turn(&node, &name, &port, &mut orch, &request);
        assert_eq!(actual, independent);
        let post = port.backing().unwrap();
        let raw = Reserves::from_json(&independent["state"]["pools"]["RAW"]).unwrap();
        let part = Reserves::from_json(&independent["state"]["pools"]["PART"]).unwrap();
        let gc = raw.mgc.checked_add(part.mgc).unwrap();
        assert_eq!(post["marketGcBacking"], gc.to_string());
        for (asset, market_amount, supply) in [("GC", gc, port.identity().gc_supply), ("RAW", raw.qty, 16_000), ("PART", part.qty, 6_000)] {
            let balances = &post["assets"][asset];
            assert_eq!(balances["manager"], market_amount.to_string());
            assert_eq!(balances["hookClaims"], market_amount.to_string());
            assert_eq!(balances["vault"], (supply - market_amount).to_string());
            assert_eq!(balances["hook"], "0");
            assert_eq!(balances["controller"], "0");
            assert!(balances["seats"].as_array().unwrap().iter().all(|balance| balance == "0"));
        }
        let start_evidence = observations_at_start.lock().unwrap().take();
        assert_eq!(start_evidence.is_some(), shock.is_some());
        let operation_ids = orch.journal().unwrap().ops_of_turn(turn);
        let settlements: Vec<_> = operation_ids.iter().map(|key| {
            let receipt = port.operation_evidence(key).unwrap();
            json!({"logicalKey": key.hex(), "ordinal": receipt["ordinal"], "txHash": receipt["txHash"], "block": receipt["receipt"]["blockNumber"]})
        }).collect();
        if let Some(start) = &start_evidence {
            assert_eq!(settlements[0]["txHash"], start["shockReceipt"]["txHash"]);
            assert_eq!(settlements[1]["block"], format!("0x{:x}", head_before + 2));
        }
        node.record(&format!("{name}-reconciliation"), &json!({
            "turn": turn, "attemptId": hex32(&port.identity().attempt_id),
            "blockBefore": head_before, "blockAfter": port.head_block().unwrap(),
            "ordinalBefore": ordinal_before, "ordinalAfter": port.last_ordinal().unwrap(),
            "before": pre, "after": post, "engineBefore": independent_request["prevState"],
            "engineAfter": independent["state"], "independentStateDigest": independent["stateDigest"],
            "publishedStateDigest": actual["stateDigest"], "nativeEvents": independent["events"],
            "publishedEvents": actual["events"], "observationsAfterLiveShock": start_evidence,
            "settlements": settlements, "unexplainedDifferences": [],
        }));
        all_events.extend_from_slice(independent["events"].as_array().unwrap());
        independent_previous = Some(independent);
        live_previous = Some(actual);
    }

    for kind in ["FACILITY_BUILT", "FACILITY_ACTIVATED", "JOB_STARTED", "JOB_COMPLETED",
        "SWAP_EXECUTED", "SALES_CONFIGURED", "OUTLET_STOCK_MOVED", "NPC_PURCHASED", "CHARGES_APPLIED"] {
        assert!(all_events.iter().any(|event| event["type"] == kind), "fixture failed to exercise {kind}");
    }
    for role in ["Producer", "Manufacturer", "Trader"] {
        assert!(all_events.iter().any(|event| event["type"] == "JOB_COMPLETED"
            && event["payload"]["job"]["role"] == role), "{role} job never finished");
    }
    assert!(all_events.iter().any(|event| event["type"] == "NPC_PURCHASED"
        && event["payload"]["outlet"]["channel"] == "ONLINE"));
    assert!(all_events.iter().all(|event| event["type"] != "MATCH_END"));
    assert_eq!(orch.finish().unwrap().shock_logs, 2);
    verify_journal_dir(orch.journal().unwrap().dir()).unwrap();
}

#[test]
fn live_recovery_mined_but_unrecorded_single_swap_keeps_original_ordinal() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("recovery-mined-single") else { return; };
    let base = p20_genesis_request().unwrap();
    let request = turn_request(&base, None, &[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let reference = native(&request);
    let (port, start, schedule, auth, manifest) = node.deploy("mined-single", 823, &request, &[], &[]);
    let tmp = TempDir::new("c4b2-mined-single");
    let pid = node.process.id();
    let genesis = port.chain_view_id().unwrap();
    let head_before = port.head_block().unwrap();
    let mut original = orchestrator(&port, start.clone(), schedule.clone(), &tmp);
    original.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::AfterBroadcast));
    assert!(matches!(original.run_turn(&request), Err(SettleError::Interrupted(MarketCheckpoint::AfterBroadcast))));
    assert!(live_checkpoint_paths(original.journal().unwrap()).is_empty());
    let key = logical_swap_id(port.identity(), 1, 0, 0);
    let view = original.journal().unwrap().op_view(&key).unwrap();
    assert_eq!(view.state, State::Submitted);
    let hash = view.last_submitted.as_ref().unwrap()["txHash"].as_str().unwrap().to_string();
    let original_receipt = receipt_by_hash(&node, &hash);
    assert_eq!(original_receipt["status"], "0x1");
    let head = port.head_block().unwrap();
    assert_eq!(head, head_before + 1);
    assert_eq!(port.last_ordinal().unwrap(), 1);
    assert_no_release(&original);
    let before = journal_snapshot(&original);
    drop(original);
    drop(port);

    let fresh = node.reconnect(&manifest, &schedule, &auth);
    assert_eq!(node.process.id(), pid);
    assert_eq!(fresh.chain_view_id().unwrap(), genesis);
    let mut restarted = Orchestrator::resume(live_config(&fresh, start, schedule, &tmp), fresh.clone()).unwrap();
    let applied = restarted.resume_turn(1).unwrap();
    assert_eq!(applied.op_ids, vec![key]);
    let checkpoint = assert_once(&restarted, &applied, &reference, 1);
    assert_eq!(fresh.head_block().unwrap(), head);
    assert_eq!(fresh.last_ordinal().unwrap(), 1);
    assert_eq!(restarted.journal().unwrap().op_view(&key).unwrap().submissions, 1);
    let operation = fresh.operation_evidence(&key).unwrap();
    assert_eq!(operation["txHash"], hash);
    assert_eq!(operation["ordinal"], "1");
    assert_eq!(operation["receipt"], original_receipt);
    restarted.finish().unwrap();
    node.record("single-swap-recovery", &json!({
        "attemptId": manifest["attemptId"], "anvilPid": pid, "chainViewId": hex32(&genesis),
        "journalAtInterruption": before, "journalAfter": journal_snapshot(&restarted),
        "blockBeforeTurn": head_before, "blockBeforeAndAfterRecovery": head, "ordinalBeforeAndAfterRecovery": 1,
        "originalReceipt": original_receipt, "operation": operation, "checkpoint": checkpoint,
        "independentNativeOutput": reference,
    }));
}

#[test]
fn live_unknown_outcome_adopts_original_hash_before_economic_application() {
    let _lock = FORGE.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(node) = Node::start("recovery-adopt-hash") else { return; };
    let base = p20_genesis_request().unwrap();
    let request = turn_request(&base, None, &[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let reference = native(&request);
    let (port, start, schedule, auth, manifest) = node.deploy("adopt-hash", 856, &request, &[], &[]);
    let tmp = TempDir::new("owner-cp5-adopt");
    let mut original = orchestrator(&port, start.clone(), schedule.clone(), &tmp);
    original.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::AfterReserve));
    assert!(matches!(original.run_turn(&request), Err(SettleError::Interrupted(MarketCheckpoint::AfterReserve))));
    let key = logical_swap_id(port.identity(), 1, 0, 0);
    let op = original.prepared_op(&key).unwrap();
    let view = hex32(&port.chain_view_id().unwrap());
    assert_no_release(&original);
    drop(original);

    // Model a recovered pending submission whose identity was unavailable to the host.
    let header = AttemptHeader::from_identity(port.identity()).with_first_turn(1);
    let mut journal = Journal::open_existing(tmp.path(), &header).unwrap();
    journal.transition(&key, State::Submitted, json!({
        "submissionSeq": 1, "signer": null, "nonce": null, "txHash": null, "rawTx": null,
        "maxFeePerGas": null, "gasLimit": null, "deadlineBlock": null, "chainViewId": view, "recoveredByLookup": true,
    })).unwrap();
    journal.transition(&key, State::OutcomeUnknown, json!({
        "unknownReason": "TIMEOUT", "lastLookup": {"lookup": "Pending"}
    })).unwrap();
    assert!(live_checkpoint_paths(&journal).is_empty());
    assert!(journal.op_view(&key).unwrap().last_submitted.as_ref().unwrap()["txHash"].is_null());
    drop(journal);
    let cfg = |port: &AnvilPort| live_config(port, start.clone(), schedule.clone(), &tmp);
    let still_unknown = node.reconnect(&manifest, &schedule, &auth);
    let head_before = still_unknown.head_block().unwrap();
    let mut unresolved = Orchestrator::resume(cfg(&still_unknown), still_unknown.clone()).unwrap();
    assert!(matches!(unresolved.resume_turn(1), Err(SettleError::OutcomeUnknown { .. })));
    assert_eq!(still_unknown.head_block().unwrap(), head_before);
    assert_eq!(still_unknown.last_ordinal().unwrap(), 0);
    assert!(live_checkpoint_paths(unresolved.journal().unwrap()).is_empty());
    assert_no_release(&unresolved);
    drop(unresolved);


    let call = ExecutionCall::for_operation(port.identity(), &schedule, &op, port.head_block().unwrap() + 16).unwrap();
    let tx = port.sign(&op, &call).unwrap();
    port.broadcast(&tx, &op).unwrap();
    let hash = hex32(&tx.tx_hash);
    assert_eq!(receipt_by_hash(&node, &hash)["status"], "0x1");
    let head = port.head_block().unwrap();
    drop(port);

    let fresh = node.reconnect(&manifest, &schedule, &auth);
    let mut recovering = Orchestrator::resume(cfg(&fresh), fresh.clone()).unwrap();
    recovering.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::BeforeApply));
    assert!(matches!(recovering.resume_turn(1), Err(SettleError::Interrupted(MarketCheckpoint::BeforeApply))));
    assert!(live_checkpoint_paths(recovering.journal().unwrap()).is_empty());
    assert_no_release(&recovering);
    let association = journal_snapshot(&recovering);
    let records = association["records"].as_array().unwrap();
    let durable = records.iter().find(|record| record["to"] == "SUBMITTED" && record["body"]["txHash"] == hash).unwrap();
    assert_eq!(durable["opId"], key.hex());
    assert_eq!(durable["body"]["reconciledReceipt"]["payloadCommitment"], hex32(&op.payload_commitment));
    assert_eq!(durable["body"]["reconciledReceipt"]["ordinal"], "1");
    assert_eq!(durable["body"]["reconciledReceipt"]["attemptId"], manifest["attemptId"]);
    assert_eq!(durable["body"]["reconciledReceipt"]["bindingDigest"], hex32(&fresh.identity().deployment_record_digest()));
    let journal_dir = recovering.journal().unwrap().dir().to_owned();
    let last = recovering.journal().unwrap().records().last().unwrap();
    assert_eq!(last.to, Some(State::ConfirmedSuccess));
    drop(recovering);

    // Keep the durable recovered hash and model a crash before the final confirmation reached disk.
    // This journal belongs to this test alone. The original mined transaction is untouched.
    let last_record = fs::read_dir(journal_dir).unwrap().map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rec")).max().unwrap();
    fs::remove_file(last_record).unwrap();

    let reopened = node.reconnect(&manifest, &schedule, &auth);
    let mut recovering = Orchestrator::resume(cfg(&reopened), reopened.clone()).unwrap();
    let submitted = recovering.journal().unwrap().op_view(&key).unwrap();
    assert_eq!(submitted.state, State::Submitted);
    assert_eq!(submitted.last_submitted.as_ref().unwrap()["txHash"], hash);
    let applied = recovering.resume_turn(1).unwrap();
    assert_eq!(contract_backed_gate(&applied.evidence).unwrap()[0].chain().tx_hash(), &tx.tx_hash);
    let checkpoint = assert_once(&recovering, &applied, &reference, 1);
    assert_eq!(recovering.journal().unwrap().op_view(&key).unwrap().submissions, 2,
        "recovery reused the durable hash association");
    assert_eq!(reopened.head_block().unwrap(), head);
    assert_eq!(reopened.last_ordinal().unwrap(), 1);
    node.record("adopted-before-apply", &json!({"txHash": hash, "head": head, "ordinal": 1,
        "beforeApply": association, "afterApply": journal_snapshot(&recovering), "checkpoint": checkpoint}));
}
