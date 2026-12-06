//! Governed journal and outcome tests. TestChain execution is fixture-only.
mod common;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent_capital_identity::{encode, keccak256, word_address, word_u64};
use market_settlement::core::{addr_hex, Address, DeploymentIdentity, MarketOperation, OpBody, OperationId, Pool, Reserves, Word};
use market_settlement::fixtures::swap;
use market_settlement::journal::{verify_journal_dir, QuarantineReason, State};
use market_settlement::orchestrator::{Config, MarketCheckpoint, Orchestrator, ProvenancePolicy, SettleError};
use market_settlement::port::governed::{account_result, account_signing_digest, AccountCall, AdapterAbi, GovernedOutcome, GovernedSubmission, MarketMethod, SwapRequest};
use market_settlement::port::{ExecutionCall, Lookup, PortError, SettlementPort, ShockLog, SignedTx};
use market_settlement::shocks::ShockSchedule;
use market_settlement::testchain::TestChain;
use serde_json::{json, Value};

use common::{chain_for, checkpoint_files, config, native, schedule, world, TempDir};

const ACCOUNT: Address = [0xa1; 20];
const ADAPTER: Address = [0xa2; 20];
const OPERATOR: Address = [0xa3; 20];
const BROADCASTER: Address = [0xa4; 20];
const ENGINE: Address = [0xa5; 20];
const SELECTOR: [u8; 4] = [0x74, 0x9d, 0x5d, 0xce];
const HANDLER: &str = "0xde0df793";

fn hex(bytes: &[u8]) -> String { format!("0x{}", hex::encode(bytes)) }

fn call() -> AccountCall {
    AccountCall { account: ACCOUNT, operator: OPERATOR, adapter: ADAPTER, selector: SELECTOR,
        operation_type: MarketMethod::BuyRaw.operation_type() }
}

fn account_logs(status: u8, result: &[u8]) -> Vec<Value> {
    let event = hex(&keccak256(b"TransactionEvent(uint256,bytes4,uint8,address,address,bytes32,bytes32)"));
    let result_event = hex(&keccak256(b"TxExecutionResult(uint256,bytes)"));
    let ledger = hex(&word_u64(73));
    let mut selector_word = [0; 32];
    selector_word[..4].copy_from_slice(&SELECTOR);
    let scope = call();
    let topics = json!([event, ledger, hex(&selector_word), hex(&word_address(&scope.operator))]);
    let result_hash = if result.is_empty() { [0; 32] } else { keccak256(result) };
    let status_data = |status, hash| hex(&encode(&[
        word_u64(status), word_address(&scope.adapter), scope.operation_type, hash
    ]));
    let mut result_data = encode(&[word_u64(32), word_u64(result.len() as u64)]);
    result_data.extend(result);
    result_data.resize(result_data.len().next_multiple_of(32), 0);
    vec![
        json!({"address": addr_hex(&ACCOUNT), "topics": topics, "data": status_data(1, [0; 32])}),
        json!({"address": addr_hex(&ACCOUNT), "topics": [result_event, ledger], "data": hex(&result_data)}),
        json!({"address": addr_hex(&ACCOUNT), "topics": topics, "data": status_data(status.into(), result_hash)}),
    ]
}

#[test]
fn account_decoder_binds_emitter_ledger_request_and_result_hash() {
    let revert = [0x55, 0xe9, 0x7b, 0x0d];
    let logs = account_logs(6, &revert);
    let decoded = account_result(call(), &logs).unwrap();
    assert_eq!(decoded.ledger_id, word_u64(73));
    assert_eq!(decoded.status, 6);
    assert_eq!(decoded.result, revert);
    assert_eq!(decoded.result_hash, keccak256(&revert));

    for field in ["emitter", "ledger", "selector", "resultHash", "missing", "duplicate"] {
        let mut modified = logs.clone();
        match field {
            "emitter" => modified[2]["address"] = json!(addr_hex(&ADAPTER)),
            "ledger" => modified[1]["topics"][1] = json!(hex(&word_u64(74))),
            "selector" => modified[2]["topics"][2] = json!(hex(&[0; 32])),
            "resultHash" => modified[1] = account_logs(6, &[1, 2, 3])[1].clone(),
            "missing" => { modified.remove(1); }
            "duplicate" => modified.push(modified[2].clone()),
            _ => unreachable!(),
        }
        assert!(account_result(call(), &modified).is_err(), "{field}");
    }
    let mut empty = account_logs(5, &[]);
    let mut foreign = empty[2].clone();
    foreign["address"] = json!(addr_hex(&ADAPTER));
    empty.push(foreign);
    assert_eq!(account_result(call(), &empty).unwrap().result_hash, [0; 32]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict { Completed, InnerFailed, OuterRevert, MissingTerminal, MissingSettlement, Dropped, ExpiredUnmined, RevokedUnmined }

#[derive(Clone)]
struct GovernedFixture {
    identity: DeploymentIdentity,
    chain: TestChain,
    journal_root: PathBuf,
    timeline: Arc<Mutex<Timeline>>,
}

struct Timeline {
    verdict: Verdict,
    preparation_count: u64,
    broadcast_count: u64,
    outcome: Option<GovernedOutcome>,
    submissions: Vec<SignedTx>,
}

impl GovernedFixture {
    fn on_disk(&self, state: &str, id: &OperationId) -> Option<Value> {
        let directory = self.journal_root.join(hex::encode(self.identity.attempt_id));
        std::fs::read_dir(directory).ok()?.filter_map(Result::ok).filter_map(|entry| {
            let json: Value = serde_json::from_slice(&std::fs::read(entry.path()).ok()?).ok()?;
            (json["to"] == state && json["opId"] == id.hex()).then_some(json)
        }).max_by_key(|row| row["seq"].as_u64())
    }
}

impl SettlementPort for GovernedFixture {
    fn is_test_double(&self) -> bool { true }
    fn governs_swaps(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, PortError> { self.chain.chain_view_id() }
    fn last_ordinal(&self) -> Result<u64, PortError> { self.chain.last_ordinal() }
    fn head_block(&self) -> Result<u64, PortError> { self.chain.head_block() }
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> { self.chain.reserves(pool) }
    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> { self.chain.shock_logs(turns) }
    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> { self.chain.lookup(id) }
    fn sign(&self, op: &MarketOperation, direct: &ExecutionCall) -> Result<SignedTx, PortError> {
        assert!(op.is_shock(), "governed swap took the direct signing path");
        self.chain.sign(op, direct)
    }

    fn governed_request(&self, op: &MarketOperation) -> Result<SwapRequest, PortError> {
        SwapRequest::for_operation(self.identity.chain_id, ADAPTER, self.identity.attempt_id,
            self.identity.deployment_record_digest(), ACCOUNT, self.identity.pool_key(op.pool()), op)
    }

    fn prepare_governed(&self, op: &MarketOperation, request: &SwapRequest, deadline: u64) -> Result<GovernedSubmission, PortError> {
        let reserved = self.on_disk("RESERVED", &op.id).expect("RESERVED already on disk before signing");
        assert_eq!(reserved["body"]["authorizationRef"], request.reservation());
        let mut timeline = self.timeline.lock().unwrap();
        timeline.preparation_count += 1;
        let epoch = timeline.preparation_count;
        let OpBody::Swap(_) = &op.body else { panic!("test expected swap") };
        let tx = self.chain.sign(op, &ExecutionCall {
            authority: ACCOUNT, operator: BROADCASTER, chain_id: self.identity.chain_id, deadline_block: deadline, calldata: vec![],
        })?;
        let tx = SignedTx { tx_hash: keccak256(&tx.raw_tx), ..tx };
        let authorization = json!({
            "scheme": "EngineSwapAuthorizationV1", "abi": "ABI_PENDING", "requestDigest": hex(&request.digest()),
            "authorizationDigest": hex(&request.authorization_digest(deadline, epoch)), "signerEpoch": epoch.to_string(),
            "signer": addr_hex(&ENGINE), "deadlineBlock": deadline.to_string(), "signature": hex(&[1; 65]),
            "custodianOp": request.custodian_json(op, self.identity.pool_key(op.pool()), deadline)?,
            "renewalOf": null,
        });
        let account_meta = json!({"account": addr_hex(&ACCOUNT), "operator": addr_hex(&OPERATOR), "target": addr_hex(&ADAPTER),
            "signedTxId": "0", "handlerSelector": HANDLER, "nonce": "4", "deadline": "200",
            "message": hex(&[2; 32]), "digest": hex(&account_signing_digest([2; 32])), "signature": hex(&[3; 65]), "selector": hex(&SELECTOR),
            "operationType": hex(&call().operation_type), "signedBytes": format!("{HANDLER}00"),
            "adapterCalldata": hex(&request.adapter_calldata(AdapterAbi::CanonicalCandidate,
                MarketMethod::BuyRaw, deadline, epoch, &[1; 65]))});
        Ok(GovernedSubmission { tx, authorization, account_meta })
    }

    fn track_governed_submission(&self, id: &OperationId, tx: &SignedTx, _: &Value) -> Result<(), PortError> {
        assert!(self.on_disk("SUBMITTED", id).is_some(), "Account submission not durable");
        let mut timeline = self.timeline.lock().unwrap();
        if !timeline.submissions.contains(tx) { timeline.submissions.push(tx.clone()); }
        Ok(())
    }

    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> {
        if op.is_shock() { return self.chain.broadcast(tx, op); }
        let durable = self.on_disk("SUBMITTED", &op.id).expect("SUBMITTED exists before broadcast");
        assert_eq!(durable["body"]["txHash"], hex(&tx.tx_hash));
        assert_eq!(durable["body"]["rawTx"], hex(&tx.raw_tx));
        assert!(durable["body"]["authorization"]["signature"].is_string());
        assert_eq!(durable["body"]["accountMeta"]["signedTxId"], "0");
        assert!(durable["body"]["accountMeta"].get("ledgerId").is_none());
        let mut timeline = self.timeline.lock().unwrap();
        timeline.broadcast_count += 1;
        let tx_hash = tx.tx_hash;
        let mut evidence = json!({"txHash": hex(&tx_hash), "blockHash": hex(&[0x39; 32]),
            "metaDigest": durable["body"]["accountMeta"]["digest"]});
        timeline.outcome = Some(match timeline.verdict {
            Verdict::OuterRevert => {
                evidence["kind"] = json!("OuterRevert");
                evidence["outerStatus"] = json!(0);
                evidence["accountNonceSpent"] = json!(false);
                evidence["accountNonceBefore"] = json!("4");
                evidence["accountNonceAfter"] = json!("4");
                GovernedOutcome::Failed { tx_hash, evidence, selector: None }
            }
            Verdict::MissingTerminal => {
                let evidence = account_result(call(), &[]).unwrap_err();
                GovernedOutcome::Unknown(evidence.to_string())
            }
            Verdict::Dropped | Verdict::ExpiredUnmined | Verdict::RevokedUnmined => GovernedOutcome::Unseen,
            verdict => {
                let result = if verdict == Verdict::InnerFailed { vec![0x55, 0xe9, 0x7b, 0x0d] } else { vec![] };
                let status = if verdict == Verdict::InnerFailed { 6 } else { 5 };
                let account = account_result(call(), &account_logs(status, &result)).unwrap();
                evidence["outerStatus"] = json!(1);
                evidence["status"] = json!(account.status);
                evidence["ledgerId"] = json!(hex(&account.ledger_id));
                evidence["result"] = json!(hex(&account.result));
                evidence["resultHash"] = json!(hex(&account.result_hash));
                evidence["accountNonceSpent"] = json!(true);
                evidence["accountNonceBefore"] = json!("4");
                evidence["accountNonceAfter"] = json!("5");
                match verdict {
                    Verdict::InnerFailed => {
                        evidence["kind"] = json!("InnerFailed");
                        GovernedOutcome::Failed { tx_hash, evidence, selector: Some("AmountMismatch".into()) }
                    }
                    Verdict::MissingSettlement => GovernedOutcome::Unknown("missing canonical U2 events".into()),
                    Verdict::Completed => {
                        self.chain.broadcast(tx, op)?;
                        let Lookup::Confirmed(receipt) = self.chain.lookup(&op.id)? else { panic!("fixture settlement missing") };
                        evidence["kind"] = json!("Completed");
                        evidence["adapterEvent"] = json!({"address": addr_hex(&ADAPTER), "logIndex": "0x6"});
                        GovernedOutcome::Confirmed { receipt, evidence }
                    }
                    _ => unreachable!(),
                }
            }
        });
        Ok(())
    }

    fn governed_outcome(&self, _: &MarketOperation) -> Result<GovernedOutcome, PortError> {
        let timeline = self.timeline.lock().unwrap();
        if timeline.verdict == Verdict::ExpiredUnmined {
            if let Some(tx) = timeline.submissions.last() {
                if self.chain.head_block()? > tx.deadline_block {
                    return Ok(GovernedOutcome::ExpiredUnmined {
                        tx_hash: tx.tx_hash, head: self.chain.head_block()?, broadcaster_nonce: tx.nonce + 1,
                    });
                }
            }
        }
        if timeline.verdict == Verdict::RevokedUnmined {
            if let Some(tx) = timeline.submissions.last().filter(|_| self.chain.head_block().unwrap() > 0) {
                return Ok(GovernedOutcome::RevokedUnmined {
                    tx_hash: tx.tx_hash, head: self.chain.head_block()?, epoch: 1, broadcaster_nonce: tx.nonce + 1,
                });
            }
        }
        Ok(timeline.outcome.clone().unwrap_or(GovernedOutcome::Unseen))
    }
}

fn setup(verdict: Verdict) -> (TempDir, Config, GovernedFixture, Value) {
    let directory = TempDir::new("governed");
    let state = world(10_000_000);
    let input = state.request(&[vec![swap("RAW", "buy", 100_400, 1)]], None);
    let cfg = config(directory.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
    let port = GovernedFixture {
        identity: cfg.identity.clone(), chain: chain_for(&state), journal_root: directory.0.clone(),
        timeline: Arc::new(Mutex::new(Timeline { verdict, preparation_count: 0, broadcast_count: 0, outcome: None, submissions: vec![] })),
    };
    (directory, cfg, port, input)
}

#[test]
fn completed_account_with_settlement_applies_once_from_durable_bytes() {
    let (tmp, cfg, port, input) = setup(Verdict::Completed);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    let first = runner.run_turn(&input).unwrap();
    assert_eq!(first.output, native(&input));
    assert_eq!(runner.resume_turn(2).unwrap().output, first.output);
    assert_eq!(port.chain.execution_count(&first.op_ids[0]), 1);
    assert_eq!(port.timeline.lock().unwrap().broadcast_count, 1);
    assert_eq!(checkpoint_files(tmp.path(), 2), 1);
    let j = runner.journal().unwrap();
    let view = j.op_view(&first.op_ids[0]).unwrap();
    assert_eq!(view.state, State::Applied);
    assert_eq!(view.receipt.as_ref().unwrap()["governance"]["ledgerId"], hex(&word_u64(73)));
    assert_eq!(view.receipt.as_ref().unwrap()["authorizationDigest"],
        view.last_submitted.as_ref().unwrap()["authorization"]["authorizationDigest"]);
    verify_journal_dir(j.dir()).unwrap();
}

fn failure(verdict: Verdict, expected_outer: u64, spent: bool, result: Value) {
    let (tmp, cfg, port, input) = setup(verdict);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    assert!(matches!(runner.run_turn(&input), Err(SettleError::Quarantined {
        reason: QuarantineReason::ContractRejectedNativeValid, ..
    })));
    let j = runner.journal().unwrap();
    let failed = j.records().iter().find(|row| row.to == Some(State::ConfirmedFailure)).unwrap();
    let evidence = &failed.body["evidence"];
    assert_eq!(evidence["outerStatus"], expected_outer);
    assert_eq!(evidence["accountNonceSpent"], spent);
    assert_eq!(evidence["result"], result);
    assert!(j.is_fenced());
    assert_eq!(port.chain.last_ordinal().unwrap(), 0);
    assert_eq!(checkpoint_files(tmp.path(), 2), 0);
    assert_eq!(port.timeline.lock().unwrap().preparation_count, 1);
}

#[test]
fn outer_success_inner_failed_spends_account_nonce_without_economic_application() {
    failure(Verdict::InnerFailed, 1, true, json!("0x55e97b0d"));
}

#[test]
fn outer_revert_records_failure_without_spending_account_nonce() {
    failure(Verdict::OuterRevert, 0, false, Value::Null);
}

#[test]
fn missing_terminal_or_settlement_remains_unknown_without_resigning_or_rebroadcasting() {
    for verdict in [Verdict::MissingTerminal, Verdict::MissingSettlement] {
        let (tmp, cfg, port, input) = setup(verdict);
        let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
        assert!(matches!(runner.run_turn(&input), Err(SettleError::OutcomeUnknown { .. })));
        drop(runner);
        let reopened = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
        let mut resumed = Orchestrator::new_for_tests(reopened, port.clone()).unwrap();
        assert!(matches!(resumed.resume_turn(2), Err(SettleError::OutcomeUnknown { .. })));
        let timeline = port.timeline.lock().unwrap();
        assert_eq!((timeline.preparation_count, timeline.broadcast_count), (1, 1));
        assert_eq!(checkpoint_files(tmp.path(), 2), 0);
    }
}

#[test]
fn crash_after_signing_before_durable_submission_fences_issuance() {
    let (_tmp, cfg, port, input) = setup(Verdict::Completed);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    runner.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::BeforeJournalSubmitted));
    assert!(runner.run_turn(&input).is_err());
    runner.set_checkpoint(Box::new(|_| false));
    assert!(matches!(runner.resume_turn(2),
        Err(SettleError::OutcomeUnknown { reason: "GOVERNED_ISSUANCE_UNRESOLVED", .. })));
    let timeline = port.timeline.lock().unwrap();
    assert_eq!((timeline.preparation_count, timeline.broadcast_count), (1, 0));
}

#[test]
fn crash_after_persistence_rebroadcasts_identical_account_and_outer_bytes() {
    let (_tmp, cfg, port, input) = setup(Verdict::Completed);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    runner.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::BeforeBroadcast));
    assert!(runner.run_turn(&input).is_err());
    runner.set_checkpoint(Box::new(|_| false));
    let committed = runner.resume_turn(2).unwrap();
    let j = runner.journal().unwrap();
    let submissions: Vec<_> = j.records().iter().filter(|row| row.to == Some(State::Submitted)).collect();
    assert_eq!(submissions.len(), 2);
    for key in ["authorization", "accountMeta", "rawTx", "txHash"] {
        assert_eq!(submissions[0].body[key], submissions[1].body[key]);
    }
    assert_eq!(port.timeline.lock().unwrap().preparation_count, 1);
    assert_eq!(port.chain.execution_count(&committed.op_ids[0]), 1);
}

#[test]
fn reconciled_expiry_links_renewal_and_keeps_the_reserved_request() {
    assert_renewal(Verdict::ExpiredUnmined);
}

#[test]
fn explicit_epoch_revocation_links_renewal_without_waiting_for_expiry() {
    assert_renewal(Verdict::RevokedUnmined);
}

fn assert_renewal(verdict: Verdict) {
    let (_tmp, cfg, port, input) = setup(Verdict::Dropped);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    assert!(matches!(runner.run_turn(&input), Err(SettleError::OutcomeUnknown { .. })));
    port.timeline.lock().unwrap().verdict = verdict;
    port.chain.advance_blocks(if verdict == Verdict::ExpiredUnmined { 17 } else { 1 });
    runner.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::BeforeBroadcast));
    assert!(runner.resume_turn(2).is_err());
    let records = runner.journal().unwrap().records();
    let submissions: Vec<_> = records.iter().filter(|row| row.to == Some(State::Submitted)).collect();
    assert_eq!(submissions.len(), 2);
    let old = &submissions[0].body["authorization"];
    let fresh = &submissions[1].body["authorization"];
    assert_eq!(fresh["requestDigest"], old["requestDigest"]);
    assert_eq!(fresh["renewalOf"], old["authorizationDigest"]);
    for key in ["authorizationDigest", "signerEpoch", "deadlineBlock"] { assert_ne!(fresh[key], old[key]); }
    assert_eq!(port.timeline.lock().unwrap().broadcast_count, 1);
}

#[test]
fn strict_reload_rejects_missing_or_altered_governed_submission_material() {
    let (_tmp, cfg, port, input) = setup(Verdict::Completed);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    runner.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::BeforeBroadcast));
    assert!(runner.run_turn(&input).is_err());
    let journal = runner.journal().unwrap();
    let directory = journal.dir().to_path_buf();
    let original = journal.records().last().unwrap().clone();
    assert_eq!(original.to, Some(State::Submitted));
    drop(runner);
    let file = directory.join(format!("{:010}.rec", original.seq));
    for field in ["authorization", "deadline", "custodianOp", "accountSelector"] {
        let mut changed = original.clone();
        match field {
            "authorization" => { changed.body.as_object_mut().unwrap().remove(field); }
            "deadline" => changed.body["authorization"]["deadlineBlock"] = json!("9999"),
            "custodianOp" => changed.body["authorization"]["custodianOp"]["swap"]["key"]["fee"] = json!("1"),
            "accountSelector" => changed.body["accountMeta"]["selector"] = json!("0xffffffff"),
            _ => unreachable!(),
        }
        changed.record_hash = changed.compute_hash();
        std::fs::write(&file, market_settlement::canon::canon(&changed.to_json())).unwrap();
        assert!(verify_journal_dir(&directory).is_err(), "{field}");
    }
    std::fs::write(&file, market_settlement::canon::canon(&original.to_json())).unwrap();
    assert!(verify_journal_dir(&directory).is_ok());
}

#[test]
fn governed_reservation_cannot_be_resumed_in_direct_mode() {
    let (tmp, cfg, port, input) = setup(Verdict::Completed);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    runner.set_checkpoint(Box::new(|event| event.point == MarketCheckpoint::AfterReserve));
    assert!(runner.run_turn(&input).is_err());
    drop(runner);
    let reopened = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule(&[]));
    assert!(matches!(Orchestrator::new_for_tests(reopened, port.chain.clone()),
        Err(SettleError::ExecutionAuthorization(_))));
    assert_eq!(port.chain.tx_count(), 0);
}

#[test]
fn native_economic_rejection_does_not_issue_governed_authorization() {
    let (_tmp, cfg, mut port, _) = setup(Verdict::Completed);
    let state = world(5_000);
    port.chain = chain_for(&state);
    let input = state.request(&[vec![swap("RAW", "buy", 10_000, 1)]], None);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    let output = runner.run_turn(&input).unwrap();
    assert_eq!(output.output, native(&input));
    assert!(output.op_ids.is_empty());
    assert_eq!(port.timeline.lock().unwrap().preparation_count, 0);
}

#[test]
fn reconciled_missing_unexpired_submission_reuses_existing_authorization() {
    let (_tmp, cfg, port, input) = setup(Verdict::Dropped);
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    assert!(matches!(runner.run_turn(&input), Err(SettleError::OutcomeUnknown { .. })));
    port.timeline.lock().unwrap().verdict = Verdict::Completed;
    assert!(runner.resume_turn(2).is_ok());
    let timeline = port.timeline.lock().unwrap();
    assert_eq!((timeline.preparation_count, timeline.broadcast_count, timeline.submissions.len()), (1, 2, 1));
}

#[test]
fn scheduled_shock_uses_system_operator_before_governed_seat_swap() {
    let (tmp, _, mut port, _) = setup(Verdict::Completed);
    let schedule: ShockSchedule = schedule(&[(2, true, 10)]);
    let cfg = config(tmp.path(), ProvenancePolicy::AllowTestDouble, schedule);
    port.identity = cfg.identity.clone();
    let world = world(10_000_000);
    let input = world.request(&[vec![swap("RAW", "buy", 100_400, 1)]], Some(("inject", 10)));
    let dry = world.request(&[], Some(("inject", 10)));
    let mut runner = Orchestrator::new_for_tests(cfg, port.clone()).unwrap();
    runner.require_start_gate();
    runner.settle_start(&dry).unwrap();
    assert_eq!(port.chain.last_ordinal().unwrap(), 1);
    assert_eq!(port.timeline.lock().unwrap().preparation_count, 0);
    let result = runner.run_turn(&input).unwrap();
    let j = runner.journal().unwrap();
    let mut submissions = j.records().iter().filter(|row| row.to == Some(State::Submitted));
    let shock = submissions.next().unwrap();
    assert_eq!(shock.body["signer"], addr_hex(&port.identity.shock_operator));
    assert!(shock.body.get("authorization").is_none());
    assert!(submissions.next().unwrap().body.get("authorization").is_some());
    assert_eq!(port.chain.last_ordinal().unwrap(), 2);
    assert_eq!(result.output, native(&input));
}

