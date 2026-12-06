//! Independent observations for the governed profile. The caller pins the bytes obtained from a
//! trusted capturer. "chain" uses the existing chain-capture schema, with adapter code hashes
//! added at admission and end. "operations" is keyed by outer tx hash and carries the immediate
//! Account-to-adapter call trace, tx-position signer readback, and effective market role grants.
//! A block-end signer snapshot is insufficient if a transaction shares its block with a rotation.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::{Mapping, R, account_result_hash, address, ensure, fail, hex_bytes, number, operation_type, word};
use super::super::abi::{self, AttemptAdmitted, OperationSettled, Settled, ShockOrdinalConsumed, ShockSettled};
use super::super::governed_eip712::uint;
use super::super::identity::{Address, BindingV2, Word, hex_address, hex_word, word_address, word_u64};
use super::super::model::{Capture, Log, Receipt, Tx};

const FORMAT: &str = "utopia-governance-capture/v1";
const TRANSACTION_EVENT: &str = "TransactionEvent(uint256,bytes4,uint8,address,address,bytes32,bytes32)";
const EXECUTION_RESULT: &str = "TxExecutionResult(uint256,bytes)";
const ADAPTER_EVENT: &str = "GovernedOperation(bytes32,address,address,uint8,bytes32,bytes32,bytes32,uint64,uint256,uint256,uint8)";
const ACCOUNT_HANDLER: [u8; 4] = [0xde, 0x0d, 0xf7, 0x93];
const SIGN_ACTION: &str = "SIGN_META_REQUEST_AND_APPROVE";
const EXECUTE_ACTION: &str = "EXECUTE_META_REQUEST_AND_APPROVE";

type Position = (u64, u64);

pub(super) struct GovernedCapture {
    chain: Capture,
    operations: Value,
}

pub(super) struct BoundCapture<'a> {
    capture: &'a GovernedCapture,
    locations: BTreeMap<Word, (Word, &'a Tx, &'a Receipt)>,
    settled: BTreeSet<Word>,
    pub shocks: Vec<Shock>,
}

pub(super) struct Shock {
    pub position: Position,
    pub event: ShockSettled,
}

impl Shock {
    pub(super) fn apply(&self, ordinal: &mut u128, reserves: &mut [(u128, u128); 2]) -> R<()> {
        *ordinal += 1;
        ensure(u128::from(self.event.ordinal) == *ordinal, "GOV_ORDINAL_GAP", "noncontiguous shock ordinal")?;
        ensure((self.event.prev_qty, self.event.prev_mgc) == reserves[0], "GOV_RESERVES", "shock pre-reserves differ")?;
        reserves[0].0 = self.event.next_qty;
        Ok(())
    }
}

impl GovernedCapture {
    pub(super) fn parse(bytes: &[u8]) -> R<Self> {
        let mut value: Value = serde_json::from_slice(bytes).map_err(|error| ("GOV_CAPTURE_SCHEMA".into(), error.to_string()))?;
        ensure(value["format"] == FORMAT && value["operations"].is_object(),
            "GOV_CAPTURE_SCHEMA", "expected governance capture format and operations object")?;
        let chain = Capture::from_json(&value["chain"]).map_err(|locator| ("GOV_CAPTURE_SCHEMA".into(), locator))?;
        Ok(Self { chain, operations: value["operations"].take() })
    }

    pub(super) fn bind<'a>(&'a self, anchor: &Value, binding: &BindingV2, seats: &[Address],
        adapter_code: Option<Word>) -> R<BoundCapture<'a>> {
        let chain = &self.chain;
        let genesis = word(&anchor["genesisHash"], "GOV_ANCHOR_SCHEMA", "genesisHash")?;
        ensure(chain.chain_id == binding.chain_id && chain.genesis == genesis && chain.seats == seats
            && chain.from == 0 && chain.to.checked_add(1) == Some(chain.blocks.len() as u64),
            "GOV_CAPTURE_CHAIN", "capture chain ID, genesis, window or Seats differ from the anchor and binding")?;
        let code = chain.code.get(&binding.swap_operator)
            .ok_or(("GOV_ADAPTER_CODE_HASH".into(), "missing captured adapter runtime code hash".into()))?;
        ensure(adapter_code == Some(code.admission) && adapter_code == Some(code.last), "GOV_ADAPTER_CODE_HASH",
            "adapter runtime hash at admission or end differs from the anchor")?;
        let mut locations = BTreeMap::new();
        let mut settled = BTreeSet::new();
        let mut shocks = Vec::new();
        let mut parent = [0; 32];
        let mut admission = None;
        for (offset, block) in chain.blocks.iter().enumerate() {
            ensure(block.number == offset as u64 && block.parent == parent && (offset > 0 || block.hash == genesis),
                "GOV_CAPTURE_CHAIN", "capture block continuity differs")?;
            parent = block.hash;
            let mut last_log = None;
            for (index, tx) in block.txs.iter().enumerate() {
                let receipt = chain.receipts.get(&tx.hash)
                    .ok_or(("GOV_CAPTURE_RECEIPT".into(), format!("missing receipt {}", hex_word(&tx.hash))))?;
                ensure(tx.index == index as u64 && receipt.block == block.number && receipt.index == tx.index
                    && receipt.status <= 1 && (receipt.status != 0 || receipt.logs.is_empty())
                    && locations.insert(tx.hash, (block.hash, tx, receipt)).is_none(),
                    "GOV_CAPTURE_RECEIPT", "invalid transaction or receipt position, duplicate hash, or reverted logs")?;
                for log in &receipt.logs {
                    ensure(last_log.is_none_or(|previous| log.index > previous), "GOV_CAPTURE_RECEIPT", "log indices out of order or repeated")?;
                    last_log = Some(log.index);
                }
                let position = (block.number, tx.index);
                for log in matching(&receipt.logs, &binding.authority, abi::ATTEMPT_ADMITTED) {
                    let admitted = decode(AttemptAdmitted::decode(&log.topics, &log.data), "admission")?;
                    if admitted.attempt_id == binding.attempt_id {
                        ensure(admission.replace(position).is_none() && admitted.binding == *binding
                            && admitted.digest == binding.digest() && admitted.logical_match_id == binding.logical_match_id,
                            "GOV_CAPTURE_ADMISSION", "admission event differs from the anchored binding")?;
                    }
                }
                if admission.is_none_or(|admitted| position <= admitted) {
                    continue;
                }
                let swap_count = matching(&receipt.logs, &binding.vault, abi::SETTLED).count();
                let adapter_count = matching(&receipt.logs, &binding.swap_operator, ADAPTER_EVENT).count();
                let shock_event = optional(&receipt.logs, &binding.authority, abi::SHOCK_SETTLED)?;
                let shock_ordinal = optional(&receipt.logs, &binding.vault, abi::SHOCK_ORDINAL_CONSUMED)?;
                match (swap_count, adapter_count, shock_event, shock_ordinal) {
                    (1, 1, None, None) => { settled.insert(tx.hash); }
                    (0, 0, Some(event), Some(ordinal)) => {
                        let event = decode(ShockSettled::decode(&event.topics, &event.data), "shock settlement")?;
                        let ordinal = decode(ShockOrdinalConsumed::decode(&ordinal.topics, &ordinal.data), "shock ordinal")?;
                        ensure(event.attempt_id == binding.attempt_id && event.ordinal == ordinal.ordinal
                            && event.logical_key == ordinal.logical_key && tx.from == binding.shock_operator
                            && tx.to == Some(binding.authority), "GOV_SHOCK_EVENT", "shock attribution or ordinal differs")?;
                        shocks.push(Shock { position, event });
                    }
                    (0, 0, None, None) => {}
                    _ => return fail("GOV_CAPTURE_SETTLEMENT", "unmatched or duplicate captured settlement events"),
                }
            }
        }
        ensure(admission.is_some() && locations.len() == chain.receipts.len(), "GOV_CAPTURE_CHAIN",
            "missing admission or receipt outside the captured block transactions")?;
        Ok(BoundCapture { capture: self, locations, settled, shocks })
    }
}

impl BoundCapture<'_> {
    pub(super) fn receipt(&self, hash: &Word) -> R<&Receipt> {
        self.locations.get(hash).map(|(_, _, receipt)| *receipt)
            .ok_or(("GOV_CAPTURE_RECEIPT".into(), format!("transaction absent from capture: {}", hex_word(hash))))
    }

    pub(super) fn position(&self, hash: &Word, block: u64, block_hash: &Word) -> R<Position> {
        let receipt = self.receipt(hash)?;
        ensure(receipt.block == block && self.locations[hash].0 == *block_hash,
            "GOV_CAPTURE_CHAIN", "settlement block number or hash differs from the pinned capture")?;
        Ok((receipt.block, receipt.index))
    }

    pub(super) fn check_settlement(&self, hash: &Word, mapping: &Mapping, binding: &BindingV2,
        claim: &Value, outcome: &Value, result: &[u8], ordinal: u64, method: &str) -> R<()> {
        let receipt = self.receipt(hash)?;
        let tx = self.locations[hash].1;
        ensure(receipt.status == 1 && tx.to == Some(mapping.account) && tx.from == mapping.broadcaster
            && tx.input.starts_with(&ACCOUNT_HANDLER), "GOV_CAPTURE_TRANSACTION", "Account handler, broadcaster or outer result differs")?;
        check_account(receipt, &mapping.account, outcome, result)?;
        let adapter = binding.swap_operator;
        let governed = one(&receipt.logs, &adapter, ADAPTER_EVENT)?;
        let settled_log = one(&receipt.logs, &binding.vault, abi::SETTLED)?;
        let hook_log = one(&receipt.logs, &binding.hook, abi::OPERATION_SETTLED)?;
        let settled = decode(Settled::decode(&settled_log.topics, &settled_log.data), "Custodian settlement")?;
        let hook = decode(OperationSettled::decode(&hook_log.topics, &hook_log.data), "Hook operation")?;
        let amounts = [abi_word(settled.amount_in), abi_word(settled.amount_out)];
        let direction = super::METHODS.iter().position(|name| *name == method).expect("checked method");
        let expected_topics = [abi::topic(ADAPTER_EVENT), binding.attempt_id, word_address(&mapping.account),
            word_address(&mapping.operator)];
        let expected_data = [word_u64(mapping.seat_index as u64), settled.logical_key, settled.payload_commitment,
            binding.digest(), word_u64(ordinal), amounts[0], amounts[1], word_u64(direction as u64)];
        let details = &claim["settlementEvent"];
        let hook_claim = &claim["operationSettledEvent"];
        ensure(governed.topics == expected_topics && governed.data == expected_data.concat()
            && governed.index == log_index(&claim["governedOperation"])?
            && settled_log.index == log_index(details)? && hook_log.index == log_index(hook_claim)?
            && hook_log.index < settled_log.index && settled_log.index < governed.index,
            "GOV_CAPTURE_EVENTS", "adapter event data, emitters or settlement log order differ")?;
        ensure(settled.ordinal == ordinal && settled.seat as usize == mapping.seat_index
            && settled.logical_key == word(&details["logicalKey"], "GOV_CAPTURE_EVENTS", "logicalKey")?
            && settled.payload_commitment == word(&details["payloadCommitment"], "GOV_CAPTURE_EVENTS", "payloadCommitment")?
            && settled.token_in == address(&details["tokenIn"], "GOV_CAPTURE_EVENTS", "tokenIn")?
            && settled.token_out == address(&details["tokenOut"], "GOV_CAPTURE_EVENTS", "tokenOut")?
            && settled.amount_in == number(&details["amountIn"], "GOV_CAPTURE_EVENTS", "amountIn")?
            && settled.amount_out == number(&details["amountOut"], "GOV_CAPTURE_EVENTS", "amountOut")?
            && hook.logical_key == settled.logical_key && hook.payload_commitment == settled.payload_commitment
            && hook.seat == settled.seat && hook.amount_in == settled.amount_in && hook.amount_out == settled.amount_out
            && hook_claim["turn"].as_u64() == Some(hook.turn.into())
            && hook_claim["intentIndex"].as_u64() == Some(hook.intent_index.into()),
            "GOV_CAPTURE_EVENTS", "captured Custodian or Hook fields differ from the sidecar")?;
        if let Some(observation) = self.capture.operations.get(hex_word(hash)) {
            let args = &observation["adapterCall"];
            ensure(address(&args["from"], "GOV_CAPTURE_ADAPTER_CALL", "from")? == mapping.account
                && address(&args["to"], "GOV_CAPTURE_ADAPTER_CALL", "to")? == adapter,
                "GOV_CAPTURE_ADAPTER_CALL", "captured call is not from Account to adapter")?;
            let policy = &observation["permissionReadback"];
            let selectors: Vec<_> = super::METHODS.iter().map(|m| {
                let selector = super::canonical_selector(m);
                json!({"selector": format!("0x{}", hex::encode(selector)), "operationType": hex_word(&operation_type(m)),
                    "targets": [hex_address(&adapter)], "operatorActions": [SIGN_ACTION], "broadcasterActions": [EXECUTE_ACTION]})
            }).collect();
            ensure(policy == &json!({"account": hex_address(&mapping.account), "operator": hex_address(&mapping.operator),
                "broadcaster": hex_address(&mapping.broadcaster), "handlerSelector": "0xde0df793",
                "handlerOperatorActions": [SIGN_ACTION], "marketPermissions": selectors, "treasuryPermissions": "NONE"}),
                "GOV_CAPTURE_PERMISSION_POLICY", "transaction-position effective grants differ from the narrow market policy")?;
        }
        Ok(())
    }

    pub(super) fn check_authorization(&self, hash: &Word, input: &[u8], signer: Address, epoch: u64,
        revoked: &BTreeSet<u64>) -> R<()> {
        let row = self.capture.operations.get(hex_word(hash))
            .ok_or(("GOV_CAPTURE_AUTHORIZATION".into(), "missing transaction-position authorization capture".into()))?;
        ensure(hex_bytes(&row["adapterCall"]["input"]).as_deref() == Some(input), "GOV_CAPTURE_AUTHORIZATION",
            "captured Account-to-adapter calldata differs from the verified Engine authorization")?;
        let state = &row["signerReadback"];
        ensure(address(&state["signer"], "GOV_WRONG_SIGNER", "captured signer")? == signer,
            "GOV_WRONG_SIGNER", "captured signer differs from the anchor")?;
        let observed = state["epoch"].as_u64()
            .ok_or(("GOV_WRONG_EPOCH".into(), "missing transaction-position epoch".into()))?;
        ensure(observed > 0 && !revoked.contains(&observed) && state["revoked"] == false, "GOV_REVOKED_EPOCH",
            "captured signer epoch is revoked or zero")?;
        ensure(observed <= epoch, "GOV_STALE_EPOCH", "authorization uses an epoch older than the captured active epoch")?;
        ensure(observed == epoch, "GOV_WRONG_EPOCH", "captured epoch differs from the anchor")?;
        Ok(())
    }

    pub(super) fn check_refusal(&self, hash: &Word, binding: &BindingV2, claim: &Value, entry: &Value) -> R<()> {
        let receipt = self.receipt(hash)?;
        let (block_hash, tx, _) = self.locations[hash];
        if let Some(claimed) = claim.get("blockHash") {
            ensure(word(claimed, "GOV_CAPTURE_CHAIN", "refusal blockHash")? == block_hash, "GOV_CAPTURE_CHAIN", "refusal block hash differs")?;
        }
        if let Some(claimed) = claim.get("blockNumber") {
            ensure(number(claimed, "GOV_CAPTURE_CHAIN", "refusal blockNumber")? == u128::from(receipt.block), "GOV_CAPTURE_CHAIN", "refusal block number differs")?;
        }
        if entry["classification"] == "REVERTED_SUBMISSION" {
            return ensure(receipt.status == 0, "GOV_CAPTURE_ACCOUNT", "claimed outer revert succeeded");
        }
        let account = address(&claim["account"], "GOV_CAPTURE_ACCOUNT", "failed Account")?;
        ensure(receipt.status == 1 && tx.to == Some(account) && tx.input.starts_with(&ACCOUNT_HANDLER)
            && matching(&receipt.logs, &binding.swap_operator, ADAPTER_EVENT).next().is_none()
            && matching(&receipt.logs, &binding.vault, abi::SETTLED).next().is_none()
            && matching(&receipt.logs, &binding.hook, abi::OPERATION_SETTLED).next().is_none(),
            "GOV_CAPTURE_ACCOUNT", "failed Account submission has incorrect outer call or economic logs")?;
        let outcome = claim["outcomes"].as_array().and_then(|list| list.iter().find(|outcome|
            super::same_address(&outcome["address"], &claim["account"]) && outcome["status"] == 6))
            .ok_or(("GOV_CAPTURE_ACCOUNT".into(), "missing claimed FAILED outcome".into()))?;
        let result = hex_bytes(&outcome["result"]).ok_or(("GOV_CAPTURE_ACCOUNT".into(), "invalid failed result".into()))?;
        check_account(receipt, &account, outcome, &result)
    }

    pub(super) fn check_final(&self, settlements: &BTreeSet<Word>, ordinal: u128, reserves: [(u128, u128); 2]) -> R<()> {
        ensure(&self.settled == settlements, "GOV_CAPTURE_SETTLEMENT", "captured and reported settlements differ")?;
        let state = self.capture.chain.state.get(&self.capture.chain.to)
            .ok_or(("GOV_CAPTURE_STATE".into(), "missing end state readback".into()))?;
        ensure(u128::from(state.last_ordinal) == ordinal && [(state.raw.qty, state.raw.mgc), (state.part.qty, state.part.mgc)] == reserves,
            "GOV_CAPTURE_STATE", "captured end reserves or shared ordinal differ")?;
        Ok(())
    }
}

fn abi_word(amount: u128) -> Word {
    let mut word = [0; 32];
    word[16..].copy_from_slice(&amount.to_be_bytes());
    word
}

fn decode<T>(value: abi::Decoded<T>, context: &str) -> R<T> {
    value.map_err(|code| ("GOV_CAPTURE_EVENT_ABI".into(), format!("{context}: {code}")))
}

fn log_index(event: &Value) -> R<u64> {
    event["logIndex"].as_u64().ok_or(("GOV_CAPTURE_EVENTS".into(), "missing logIndex".into()))
}

fn matching<'a>(logs: &'a [Log], emitter: &Address, signature: &str) -> impl Iterator<Item = &'a Log> {
    let topic = abi::topic(signature);
    let emitter = *emitter;
    logs.iter().filter(move |log| log.address == emitter && log.topics.first() == Some(&topic))
}

fn optional<'a>(logs: &'a [Log], emitter: &Address, signature: &str) -> R<Option<&'a Log>> {
    let mut matches = matching(logs, emitter, signature);
    let first = matches.next();
    ensure(matches.next().is_none(), "GOV_CAPTURE_EVENTS", format!("duplicate {signature} from {}", hex_address(emitter)))?;
    Ok(first)
}

fn one<'a>(logs: &'a [Log], emitter: &Address, signature: &str) -> R<&'a Log> {
    optional(logs, emitter, signature)?.ok_or(("GOV_CAPTURE_EVENTS".into(), format!("missing {signature} from {}", hex_address(emitter))))
}

fn check_account(receipt: &Receipt, account: &Address, claim: &Value, result: &[u8]) -> R<()> {
    let ledger_id = uint(&claim["txId"], 256).ok_or(("GOV_CAPTURE_ACCOUNT".into(), "invalid Account ledger ID".into()))?.to_be_bytes::<32>();
    let selector = hex_bytes(&claim["functionHash"])
        .filter(|selector| selector.len() == 4)
        .ok_or(("GOV_CAPTURE_ACCOUNT".into(), "invalid selector".into()))?;
    let mut function_hash = [0; 32];
    function_hash[..4].copy_from_slice(&selector);
    let requester = address(&claim["requester"], "GOV_CAPTURE_ACCOUNT", "requester")?;
    let target = address(&claim["target"], "GOV_CAPTURE_ACCOUNT", "target")?;
    let operation = word(&claim["operationType"], "GOV_CAPTURE_ACCOUNT", "operationType")?;
    let status = claim["status"].as_u64().ok_or(("GOV_CAPTURE_ACCOUNT".into(), "missing claimed Account status".into()))?;
    let mut terminal = None;
    for log in matching(&receipt.logs, account, TRANSACTION_EVENT) {
        let data = decode(abi::words(&log.data), "Account transaction event")?;
        let [_, id, called, requested_by] = log.topics.as_slice() else {
            return fail("GOV_CAPTURE_ACCOUNT", "invalid TransactionEvent topics");
        };
        let [observed_status, observed_target, observed_operation, result_hash] = data.as_slice() else {
            return fail("GOV_CAPTURE_ACCOUNT", "invalid TransactionEvent data");
        };
        let observed = decode(abi::uint8(observed_status), "Account status")? as u64;
        if matches!(observed, 5 | 6) {
            ensure(terminal.replace(log.index).is_none() && observed == status && *id == ledger_id
                && *called == function_hash && *requested_by == word_address(&requester)
                && *observed_target == word_address(&target) && *observed_operation == operation,
                "GOV_CAPTURE_ACCOUNT", "duplicate or mismatched terminal Account outcome")?;
            ensure(*result_hash == account_result_hash(result), "GOV_RESULT_HASH", "terminal Account resultHash differs from expected bytes")?;
        }
    }
    ensure(terminal.is_some(), "GOV_CAPTURE_ACCOUNT", "missing terminal TransactionEvent from the associated Account")?;
    let log = one(&receipt.logs, account, EXECUTION_RESULT)?;
    ensure(log.topics.as_slice() == [abi::topic(EXECUTION_RESULT), ledger_id],
        "GOV_CAPTURE_ACCOUNT", "TxExecutionResult ledger ID differs from TransactionEvent")?;
    let mut expected = [word_u64(32), word_u64(result.len() as u64)].concat();
    expected.extend(result);
    expected.resize(expected.len().next_multiple_of(32), 0);
    ensure(log.data == expected, "GOV_CAPTURE_ACCOUNT", "TxExecutionResult differs from claimed result bytes")
}
