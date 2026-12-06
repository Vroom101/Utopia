//! Result C: chain evidence under TRUSTED_LOCAL_RPC.
//!
//! Checks the verifier's own capture: chain id and genesis anchor, a contiguous parent-hash chain from genesis through
//! the window, block membership and position of every transaction and receipt, receipt status, the emitter set, and
//! the decoding and internal joins of the admission, settlement and completion events. It also checks that every
//! transaction the producer claims exists in the captured blocks. It does not recompute block hashes, transaction or
//! receipt roots, and does not re-execute the EVM.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::abi::{self, AttemptAdmitted, AttemptClosed, CustomSwap, OperationSettled, OperatorsRotated, Settled,
    ShockApplied, ShockCall, ShockOrdinalConsumed, ShockSettled, SwapCall};
use super::capture::admitted_contracts;
use super::identity::{self, Address, BindingV2, Word, hex_word, parse_word};
use super::model::{self, Capture, Log, Receipt, Tx};
use super::{Expectation, Failure};

#[derive(Clone, Debug)]
pub(crate) enum ObservedBody {
    Swap { call: SwapCall, settled: Settled, book: CustomSwap },
    Shock { call: ShockCall, applied: ShockApplied, settled: ShockSettled },
}

/// One successful settlement transaction found in the captured window.
#[derive(Clone, Debug)]
pub(crate) struct ObservedOp {
    pub tx: Word,
    pub block: u64,
    pub index: u64,
    pub turn: u32,
    pub logical_key: Word,
    pub payload: Word,
    pub ordinal: u64,
    pub body: ObservedBody,
}

#[derive(Clone, Debug)]
pub(crate) struct ChainFacts {
    pub binding: BindingV2,
    pub admitted_digest: Word,
    pub authorization: Word,
    pub admission_tx: Word,
    pub admission_block: u64,
    pub completion_tx: Word,
    pub completion_block: u64,
    pub completion_index: u64,
    pub journal_digest: Word,
    pub ops: Vec<ObservedOp>,
    pub reverted: Vec<Word>,
    /// Successful transactions in the window that touch an admitted contract and are neither the admission, a
    /// settlement, an operator rotation of this attempt nor its completion.
    pub unexplained: Vec<Word>,
    /// Blocks holding more than one transaction that touches an admitted contract.
    pub shared_blocks: BTreeSet<u64>,
    pub txs_in_window: usize,
    pub blocks: usize,
}

pub(crate) struct ChainOutcome {
    pub failures: Vec<Failure>,
    pub facts: Option<ChainFacts>,
}

fn has_topic(log: &Log, emitter: &Address, signature: &str) -> bool {
    log.address == *emitter && log.topics.first() == Some(&abi::topic(signature))
}

/// Exactly one log of `signature` from `emitter`.
fn one<'a>(logs: &'a [Log], emitter: &Address, signature: &str) -> Option<&'a Log> {
    let mut found = logs.iter().filter(|log| has_topic(log, emitter, signature));
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// Check the captured chain and decode the attempt's operations. `claims` are the producer's settlement claims.
pub(crate) fn verify(capture: Option<&Capture>, expectation: &Expectation, claims: &Claims) -> ChainOutcome {
    let mut failures = Vec::new();
    let Some(capture) = capture else {
        return ChainOutcome { failures: vec![Failure::new("INCOMPLETE_CHAIN_WINDOW", "chain-capture")], facts: None };
    };
    let facts = check(capture, expectation, claims, &mut failures);
    ChainOutcome { facts: if failures.is_empty() { facts } else { None }, failures }
}

/// Producer claims that must point at captured transactions.
#[derive(Default, Debug)]
pub(crate) struct Claims {
    /// (locator, claimed tx hash, claimed block number, claimed tx index)
    pub txs: Vec<(String, Word, Option<u64>, Option<u64>)>,
    /// Locators of operations that declare themselves test doubles or simulations.
    pub test_doubles: Vec<String>,
}

fn check(capture: &Capture, expectation: &Expectation, claims: &Claims, failures: &mut Vec<Failure>) -> Option<ChainFacts> {
    let mut fail = |code: &'static str, locator: String| failures.push(Failure::new(code, locator));
    if capture.chain_id != expectation.chain_id {
        fail("CHAIN_ID_MISMATCH", "chain-capture/chainId".into());
    }
    if capture.genesis != expectation.genesis_hash {
        fail("GENESIS_HASH_MISMATCH", "chain-capture/genesisHash".into());
    }
    // Window: every block from genesis to `to`, each linked to its parent.
    let expected_count = capture.to.checked_sub(capture.from).map(|span| span + 1);
    if capture.from != 0 || expected_count != Some(capture.blocks.len() as u64) {
        fail("INCOMPLETE_CHAIN_WINDOW", "chain-capture/blocks".into());
        return None;
    }
    for (offset, block) in capture.blocks.iter().enumerate() {
        if block.number != offset as u64 {
            fail("CHAIN_WINDOW_DISCONTINUOUS", format!("block/{}", block.number));
            return None;
        }
        if offset == 0 && block.hash != capture.genesis {
            fail("GENESIS_HASH_MISMATCH", "block/0".into());
        }
        if offset > 0 && block.parent != capture.blocks[offset - 1].hash {
            fail("CHAIN_WINDOW_DISCONTINUOUS", format!("block/{}", block.number));
        }
    }
    // Membership and position of every transaction and receipt.
    let mut located: BTreeMap<Word, (u64, &Tx)> = BTreeMap::new();
    for block in &capture.blocks {
        for (position, tx) in block.txs.iter().enumerate() {
            if tx.index != position as u64 || located.insert(tx.hash, (block.number, tx)).is_some() {
                fail("RECEIPT_POSITION_MISMATCH", format!("tx/{}", hex_word(&tx.hash)));
                continue;
            }
            match capture.receipts.get(&tx.hash) {
                None => fail("NOT_CHAIN_EVIDENCE", format!("tx/{}/receipt", hex_word(&tx.hash))),
                Some(receipt) if receipt.block != block.number || receipt.index != tx.index =>
                    fail("RECEIPT_POSITION_MISMATCH", format!("tx/{}", hex_word(&tx.hash))),
                Some(receipt) if !matches!(receipt.status, 0 | 1) || (receipt.status == 0 && !receipt.logs.is_empty()) =>
                    fail("RECEIPT_STATUS", format!("tx/{}", hex_word(&tx.hash))),
                Some(_) => {}
            }
        }
    }
    for hash in capture.receipts.keys().filter(|hash| !located.contains_key(*hash)) {
        fail("NOT_CHAIN_EVIDENCE", format!("receipt/{}", hex_word(hash)));
    }
    // Producer claims: test doubles are refused; every claimed transaction must be in the captured blocks.
    for locator in &claims.test_doubles {
        fail("NOT_CHAIN_EVIDENCE", locator.clone());
    }
    for (locator, hash, block, index) in &claims.txs {
        match located.get(hash) {
            Some((number, tx)) if block.is_none_or(|b| b == *number) && index.is_none_or(|i| i == tx.index)
                && capture.receipts.contains_key(hash) => {}
            _ => fail("NOT_CHAIN_EVIDENCE", locator.clone()),
        }
    }
    let receipt_of = |hash: &Word| capture.receipts.get(hash);
    // Admission of the expected attempt by the expected authority.
    let ordered: Vec<(u64, &Tx, &Receipt)> = capture.blocks.iter()
        .flat_map(|block| block.txs.iter().filter_map(move |tx| receipt_of(&tx.hash).map(|r| (block.number, tx, r))))
        .collect();
    let admissions: Vec<_> = ordered.iter().flat_map(|(number, tx, receipt)| receipt.logs.iter()
        .filter(|log| has_topic(log, &expectation.authority, abi::ATTEMPT_ADMITTED)
            && log.topics.get(2) == Some(&expectation.attempt_id))
        .map(move |log| (*number, *tx, *receipt, log))).collect();
    let [(admission_block, admission_tx, admission_receipt, admission_log)] = admissions.as_slice() else {
        fail(if admissions.is_empty() { "ADMISSION_NOT_FOUND" } else { "DUPLICATE_ADMISSION" }, "chain/AttemptAdmitted".into());
        return None;
    };
    let admitted = match AttemptAdmitted::decode(&admission_log.topics, &admission_log.data) {
        Ok(admitted) => admitted,
        Err(code) => {
            fail("EVENT_DECODE", format!("tx/{}/{code}", hex_word(&admission_tx.hash)));
            return None;
        }
    };
    let binding = admitted.binding.clone();
    if admission_receipt.status != 1 || admission_tx.to != Some(expectation.authority)
        || admission_tx.input.get(..4) != Some(&abi::selector(abi::ADMIT))
        || admitted.attempt_id != binding.attempt_id || admitted.logical_match_id != binding.logical_match_id
        || binding.authority != expectation.authority {
        fail("EVENT_JOIN_MISMATCH", format!("tx/{}", hex_word(&admission_tx.hash)));
    }
    let admitted_set: BTreeSet<Address> = admitted_contracts(&binding).into_iter().collect();
    let emitters: BTreeSet<Address> = [binding.authority, binding.vault, binding.hook, binding.pool_manager, binding.gc,
        binding.raw, binding.part].into_iter().collect();
    // Completion (or fence) of the attempt.
    let closes = |signature: &str| -> Vec<(u64, &Tx, &Log)> {
        ordered.iter().flat_map(|(number, tx, receipt)| receipt.logs.iter()
            .filter(move |log| has_topic(log, &binding.authority, signature)
                && log.topics.get(1) == Some(&binding.attempt_id) && receipt.status == 1)
            .map(move |log| (*number, *tx, log))).collect()
    };
    let completions = closes(abi::ATTEMPT_COMPLETED);
    if !closes(abi::ATTEMPT_FENCED).is_empty() {
        fail("ATTEMPT_NOT_COMPLETED", "chain/AttemptFenced".into());
    }
    // The authority's own lifecycle state, read at the verifier-chosen blocks: a fenced attempt is never accepted.
    for (block, point) in capture.state.range(*admission_block..) {
        if point.authority.status == model::STATUS_FENCED {
            fail("ATTEMPT_NOT_COMPLETED", format!("state/{block}/authority/status"));
        }
    }
    // Runtime code of every admitted contract: present at admission and unchanged to the end of the window.
    let empty_code = identity::keccak(&[]);
    for contract in &admitted_set {
        match capture.code.get(contract) {
            None => fail("INCOMPLETE_CHAIN_WINDOW", format!("chain-capture/code/{}", identity::hex_address(contract))),
            Some(hashes) if hashes.admission == empty_code =>
                fail("RUNTIME_CODE_MISSING", format!("code/{}", identity::hex_address(contract))),
            Some(hashes) if hashes.last != hashes.admission =>
                fail("RUNTIME_CODE_CHANGED", format!("code/{}", identity::hex_address(contract))),
            Some(_) => {}
        }
    }
    let [(completion_block, completion_tx, completion_log)] = completions.as_slice() else {
        fail("INCOMPLETE_CHAIN_WINDOW", "chain/AttemptCompleted".into());
        return None;
    };
    let completion = AttemptClosed::decode(abi::ATTEMPT_COMPLETED, &completion_log.topics, &completion_log.data);
    let journal_digest = match (completion, abi::close_call(abi::COMPLETE, &completion_tx.input)) {
        (Ok(event), Ok((attempt, digest))) if attempt == binding.attempt_id && digest == event.journal_digest
            && completion_tx.to == Some(binding.authority) => event.journal_digest,
        _ => {
            fail("EVENT_JOIN_MISMATCH", format!("tx/{}", hex_word(&completion_tx.hash)));
            [0; 32]
        }
    };
    // Required state points (the verifier's own rule, applied to the verified blocks).
    let points = model::required_state_points(&capture.blocks, &capture.receipts, &admitted_set, *admission_block,
        Some(*completion_block), capture.to);
    if let Some(missing) = points.iter().find(|block| !capture.state.contains_key(block)) {
        fail("INCOMPLETE_CHAIN_WINDOW", format!("chain-capture/state/{missing}"));
    }
    // Lifecycle in the authority's state: the admitted binding throughout, ADMITTED before the completion block and
    // COMPLETED with the committed journal digest from it on.
    for (block, point) in capture.state.range(*admission_block..) {
        let view = &point.authority;
        let lifecycle = if *block < *completion_block { view.status == model::STATUS_ADMITTED }
            else { view.status == model::STATUS_COMPLETED && view.journal_digest == journal_digest };
        if view.binding_digest != admitted.digest || !lifecycle {
            fail("AUTHORITY_STATE_MISMATCH", format!("state/{block}/authority"));
        }
    }
    // Every transaction from the admission block on that touches an admitted contract.
    let mut swap_operator = binding.swap_operator;
    let mut shock_operator = binding.shock_operator;
    let mut ops = Vec::new();
    let mut reverted = Vec::new();
    let mut unexplained = Vec::new();
    let mut per_block: BTreeMap<u64, usize> = BTreeMap::new();
    // Operators in force at the end of each touching block, as derived from the admission and rotation events.
    let mut operators_at: BTreeMap<u64, (Address, Address)> = BTreeMap::new();
    let mut txs_in_window = 0;
    for (number, tx, receipt) in ordered.iter().filter(|(number, ..)| *number >= *admission_block) {
        txs_in_window += 1;
        if !model::touches(tx, Some(receipt), &admitted_set) {
            continue;
        }
        operators_at.insert(*number, (swap_operator, shock_operator));
        let locator = format!("tx/{}", hex_word(&tx.hash));
        if tx.hash == admission_tx.hash || tx.hash == completion_tx.hash {
            continue;
        }
        if receipt.status == 0 {
            reverted.push(tx.hash);
            continue;
        }
        let selector = tx.input.get(..4);
        let to_authority = tx.to == Some(binding.authority);
        if to_authority && selector == Some(&abi::selector(abi::ROTATE_OPERATORS)) {
            // A completed attempt admits no further authority effect (the authority itself requires a live attempt).
            if (*number, tx.index) > (*completion_block, completion_tx.index) {
                fail("AUTHORITY_EFFECT_AFTER_COMPLETION", locator.clone());
            }
            match one(&receipt.logs, &binding.authority, abi::OPERATORS_ROTATED)
                .map(|log| OperatorsRotated::decode(&log.topics, &log.data)) {
                Some(Ok(rotated)) if rotated.attempt_id == binding.attempt_id => {
                    swap_operator = rotated.swap_operator;
                    shock_operator = rotated.shock_operator;
                    operators_at.insert(*number, (swap_operator, shock_operator));
                }
                _ => unexplained.push(tx.hash),
            }
            continue;
        }
        if to_authority && selector == Some(&abi::selector(abi::FENCE)) {
            fail("ATTEMPT_NOT_COMPLETED", locator);
            continue;
        }
        let is_swap = to_authority && selector == Some(&abi::selector(abi::EXECUTE_SWAP));
        let is_shock = to_authority && selector == Some(&abi::selector(abi::EXECUTE_SHOCK));
        if !is_swap && !is_shock {
            unexplained.push(tx.hash);
            continue;
        }
        if receipt.logs.iter().any(|log| !emitters.contains(&log.address)) {
            fail("FORBIDDEN_EMITTER", locator.clone());
            continue;
        }
        let operator = if is_swap { swap_operator } else { shock_operator };
        if tx.from != operator {
            fail("SIGNER_NOT_OPERATOR", locator.clone());
        }
        let decoded = if is_swap { swap(tx, receipt, &binding, &admitted.digest, &capture.seats) }
            else { shock(tx, receipt, &binding, &admitted.digest) };
        match decoded {
            Ok(mut op) => {
                op.block = *number;
                let deadline = match &op.body {
                    ObservedBody::Swap { call, .. } => call.deadline_block,
                    ObservedBody::Shock { call, .. } => call.deadline_block,
                };
                if *number > deadline {
                    fail("DEADLINE_EXCEEDED", locator.clone());
                }
                // Only settlements change the reserves and ordinals that N-1/N reconciliation reads.
                *per_block.entry(*number).or_default() += 1;
                ops.push(op);
            }
            Err(code) => fail(code, locator),
        }
    }
    // The event-derived operators must be the ones the authority holds at the end of each touching block.
    for (block, (swap, shock)) in &operators_at {
        if let Some(point) = capture.state.get(block)
            && (point.authority.swap_operator, point.authority.shock_operator) != (*swap, *shock) {
            fail("OPERATOR_STATE_MISMATCH", format!("state/{block}/authority"));
        }
    }
    let shared_blocks = per_block.into_iter().filter(|(_, count)| *count > 1).map(|(block, _)| block).collect();
    Some(ChainFacts { binding, admitted_digest: admitted.digest, authorization: admitted.authorization,
        admission_tx: admission_tx.hash, admission_block: *admission_block, completion_tx: completion_tx.hash,
        completion_block: *completion_block, completion_index: completion_tx.index, journal_digest, ops, reverted,
        unexplained, shared_blocks, txs_in_window, blocks: capture.blocks.len() })
}

fn swap(tx: &Tx, receipt: &Receipt, binding: &BindingV2, digest: &Word, seats: &[Address])
    -> Result<ObservedOp, &'static str> {
    let call = SwapCall::decode(&tx.input).map_err(|_| "CALLDATA_DECODE")?;
    if call.attempt_id != binding.attempt_id || call.binding_digest != *digest || call.key.hooks != binding.hook
        || (call.key != binding.pool_key(true) && call.key != binding.pool_key(false)) {
        return Err("CALLDATA_BINDING_MISMATCH");
    }
    // The committed key and payload must be the ones the call's own fields produce (Seat account as payer and
    // recipient), independently of the replay.
    let account = seats.get(usize::from(call.seat)).ok_or("CALLDATA_COMMITMENT_MISMATCH")?;
    let key = identity::logical_swap_key(binding.chain_id, &binding.hook, &binding.match_domain, &binding.scenario_id,
        call.turn, call.seat, call.intent_index);
    let payload = identity::swap_payload(&key, &call.key.id(), call.zero_for_one, &call.amount_specified,
        &call.min_out, account, account);
    if key != call.logical_key || payload != call.payload_commitment {
        return Err("CALLDATA_COMMITMENT_MISMATCH");
    }
    let logs = &receipt.logs;
    if [abi::SHOCK_APPLIED, abi::SHOCK_SETTLED, abi::SHOCK_ORDINAL_CONSUMED].iter()
        .any(|signature| logs.iter().any(|log| log.topics.first() == Some(&abi::topic(signature)))) {
        return Err("EVENT_JOIN_MISMATCH");
    }
    let (Some(hook), Some(cash), Some(book)) = (one(logs, &binding.hook, abi::OPERATION_SETTLED),
        one(logs, &binding.vault, abi::SETTLED), one(logs, &binding.hook, abi::CUSTOM_SWAP)) else {
        return Err("MISSING_SETTLEMENT_EVENT");
    };
    let hook = OperationSettled::decode(&hook.topics, &hook.data).map_err(|_| "EVENT_DECODE")?;
    let settled = Settled::decode(&cash.topics, &cash.data).map_err(|_| "EVENT_DECODE")?;
    let book = CustomSwap::decode(&book.topics, &book.data).map_err(|_| "EVENT_DECODE")?;
    let (c0, c1) = (call.key.currency0, call.key.currency1);
    let (token_in, token_out) = if call.zero_for_one { (c0, c1) } else { (c1, c0) };
    let joined = hook.logical_key == call.logical_key && settled.logical_key == call.logical_key
        && hook.payload_commitment == call.payload_commitment && settled.payload_commitment == call.payload_commitment
        && (hook.turn, hook.seat, hook.intent_index) == (call.turn, call.seat, call.intent_index)
        && settled.seat == call.seat && settled.ordinal == call.ordinal
        && (hook.amount_in, hook.amount_out) == (settled.amount_in, settled.amount_out)
        && (book.amount_in, book.amount_out) == (settled.amount_in, settled.amount_out)
        && (settled.amount_in, settled.amount_out) == (call.expected_amount_in, call.expected_amount_out)
        && settled.amount_in == call.amount_in
        && (settled.token_in, settled.token_out) == (token_in, token_out)
        && book.pool_id == call.key.id() && book.buy == (token_in == binding.gc);
    if !joined {
        return Err("EVENT_JOIN_MISMATCH");
    }
    Ok(ObservedOp { tx: tx.hash, block: receipt.block, index: tx.index, turn: call.turn, logical_key: call.logical_key,
        payload: call.payload_commitment, ordinal: call.ordinal, body: ObservedBody::Swap { call, settled, book } })
}

fn shock(tx: &Tx, receipt: &Receipt, binding: &BindingV2, digest: &Word) -> Result<ObservedOp, &'static str> {
    let call = ShockCall::decode(&tx.input).map_err(|_| "CALLDATA_DECODE")?;
    if call.attempt_id != binding.attempt_id || call.binding_digest != *digest || call.key != binding.pool_key(true) {
        return Err("CALLDATA_BINDING_MISMATCH");
    }
    if call.logical_key != identity::logical_shock_key(binding.chain_id, &binding.hook, &binding.match_domain,
        &binding.scenario_id, call.turn, &call.key.id()) {
        return Err("CALLDATA_COMMITMENT_MISMATCH");
    }
    let logs = &receipt.logs;
    if [abi::OPERATION_SETTLED, abi::SETTLED, abi::CUSTOM_SWAP].iter()
        .any(|signature| logs.iter().any(|log| log.topics.first() == Some(&abi::topic(signature)))) {
        return Err("EVENT_JOIN_MISMATCH");
    }
    let (Some(ordinal_log), Some(hook_log), Some(authority_log)) = (one(logs, &binding.vault, abi::SHOCK_ORDINAL_CONSUMED),
        one(logs, &binding.hook, abi::SHOCK_APPLIED), one(logs, &binding.authority, abi::SHOCK_SETTLED)) else {
        return Err("MISSING_SETTLEMENT_EVENT");
    };
    let consumed = ShockOrdinalConsumed::decode(&ordinal_log.topics, &ordinal_log.data).map_err(|_| "EVENT_DECODE")?;
    let applied = ShockApplied::decode(&hook_log.topics, &hook_log.data).map_err(|_| "EVENT_DECODE")?;
    let settled = ShockSettled::decode(&authority_log.topics, &authority_log.data).map_err(|_| "EVENT_DECODE")?;
    let next = if applied.inject { applied.previous_qty.checked_add(applied.realized_qty) }
        else { applied.previous_qty.checked_sub(applied.realized_qty) };
    let joined = ordinal_log.index < hook_log.index && hook_log.index < authority_log.index
        && [consumed.logical_key, applied.logical_key, settled.logical_key].iter().all(|key| *key == call.logical_key)
        && consumed.ordinal == call.ordinal && settled.ordinal == call.ordinal
        && settled.attempt_id == binding.attempt_id && applied.pool_id == call.key.id()
        && (applied.turn, applied.inject, applied.magnitude_percent) == (call.turn, call.inject, call.magnitude_percent)
        && (settled.turn, settled.inject, settled.magnitude_percent) == (call.turn, call.inject, call.magnitude_percent)
        && (settled.prev_qty, settled.prev_mgc, settled.next_qty) == (call.expected_prev_qty, call.expected_prev_mgc, call.expected_next_qty)
        && applied.previous_qty == call.expected_prev_qty && applied.new_qty == call.expected_next_qty
        && next == Some(applied.new_qty)
        && applied.payload_commitment == identity::shock_payload(&call.logical_key, call.inject, call.magnitude_percent);
    if !joined {
        return Err("EVENT_JOIN_MISMATCH");
    }
    Ok(ObservedOp { tx: tx.hash, block: receipt.block, index: tx.index, turn: call.turn, logical_key: call.logical_key,
        payload: applied.payload_commitment, ordinal: call.ordinal, body: ObservedBody::Shock { call, applied, settled } })
}

/// Read the producer's settlement claims: claimed transactions and self-declared test doubles.
pub(crate) fn claims(operations: &Value, completion: &Value) -> Result<Claims, Failure> {
    let mut claims = Claims::default();
    let rows = operations.as_array().or_else(|| operations["operations"].as_array())
        .ok_or_else(|| Failure::new("BUNDLE_SCHEMA", "settlement/operations.json"))?;
    for (i, row) in rows.iter().enumerate() {
        let locator = format!("settlement/operations.json/{i}");
        let marker = ["testDouble", "isTestDouble", "simulated", "isSimulated"].iter().any(|key| row.get(*key).is_some_and(|v| v != false))
            || row.get("provenance").is_some_and(|value| !matches!(value.as_str(), Some("CHAIN" | "chain" | "Chain")))
            || row.get("classification").is_some_and(|value| value != "CONFIRMED_SUCCESS");
        if marker {
            claims.test_doubles.push(locator.clone());
        }
        let hash = row["txHash"].as_str().and_then(parse_word)
            .ok_or_else(|| Failure::new("NOT_CHAIN_EVIDENCE", format!("{locator}/txHash")))?;
        claims.txs.push((locator, hash, number(&row["blockNumber"]), number(&row["txIndex"])));
    }
    if let Some(hash) = completion["completeTxHash"].as_str().and_then(parse_word) {
        claims.txs.push(("settlement/completion.json".into(), hash, number(&completion["blockNumber"]), None));
    } else {
        return Err(Failure::new("NOT_CHAIN_EVIDENCE", "settlement/completion.json/completeTxHash"));
    }
    Ok(claims)
}

/// A claimed integer: a decimal string or a JSON integer (hex quantities are also accepted for claimed positions).
pub(crate) fn number(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => match text.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => text.parse().ok(),
        },
        _ => None,
    }
}
