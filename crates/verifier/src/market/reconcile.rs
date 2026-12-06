//! Result B: reconcile the replayed Match (A) with the decoded chain facts (C) and the captured state.
//!
//! Every identity is recomputed from the Match manifest and Ruleset; every expected operation gets its logical key
//! and payload commitment from the verifier's own encoding; the observed settlements must be in bijection with them,
//! in replay order, with dense shared ordinals, and the captured reserves before and after each settlement must equal
//! the replay. Producer claim files are cross-checked against these results and never used as their source.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::chain::{ChainFacts, ObservedBody, ObservedOp, number};
use super::expect::{ExpectedOp, Pool, Replayed};
use super::identity::{self, Word, parse_word, word_i128, word_u64, word_u128};
use super::journal;
use super::model::{Capture, Reserves, StatePoint};
use super::{Expectation, Failure};
use crate::codec;

/// Label of the journal-consistency check, also written into the report.
pub(crate) const JOURNAL_LABEL: &str = "journal-consistency: producer-recorded, hash-chained ordering (START_SEALED and \
the Turn's shock CONFIRMED_SUCCESS before FRAMES_SEALED), anchored by the AttemptCompleted journal digest; not chain \
proof of observation timing";

pub(crate) struct Inputs<'a> {
    pub files: &'a BTreeMap<String, Vec<u8>>,
    pub expectation: &'a Expectation,
    pub replayed: &'a Replayed,
    pub facts: &'a ChainFacts,
    pub capture: &'a Capture,
}

pub(crate) struct Reconciled {
    pub failures: Vec<Failure>,
    pub journal: &'static str,
}

#[derive(Default)]
struct Out(Vec<Failure>);

impl Out {
    fn fail(&mut self, code: &'static str, locator: impl Into<String>) {
        self.0.push(Failure::new(code, locator));
    }

    fn require(&mut self, condition: bool, code: &'static str, locator: impl Into<String>) {
        if !condition {
            self.fail(code, locator);
        }
    }
}

struct Expected<'a> {
    key: Word,
    payload: Word,
    op: &'a ExpectedOp,
}

fn reserves_eq(chain: &Reserves, pool: &Pool) -> bool {
    chain.qty == pool.qty && chain.mgc == pool.mgc
}

fn claim_word(value: &Value) -> Option<Word> {
    value.as_str().map(str::to_ascii_lowercase).as_deref().and_then(parse_word)
}

fn claim_amount(value: &Value) -> Option<u128> {
    match value {
        Value::Number(number) => number.as_u64().map(u128::from),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

fn claim_pool(value: &Value) -> Option<Pool> {
    Some(Pool { qty: claim_amount(&value["qty"])?, mgc: claim_amount(&value["mgc"])? })
}

fn document(files: &BTreeMap<String, Vec<u8>>, path: &str, out: &mut Out) -> Value {
    match files.get(path).map(|bytes| codec::parse_json(bytes)) {
        Some(Ok(value)) => value,
        _ => {
            out.fail("BUNDLE_SCHEMA", path);
            Value::Null
        }
    }
}

pub(crate) fn reconcile(input: &Inputs) -> Reconciled {
    let mut out = Out::default();
    let (b, facts, replayed, capture, expectation) =
        (&input.facts.binding, input.facts, input.replayed, input.capture, input.expectation);

    // Binding digest: recomputed independently, equal to the admission event and to the external anchor.
    out.require(b.digest() == facts.admitted_digest && facts.admitted_digest == expectation.binding_digest,
        "BINDING_DIGEST_MISMATCH", "binding");
    // Identities re-derived from the replayed manifest.
    let manifest = &replayed.manifest;
    let field = |key: &str| manifest[key].as_str().and_then(|text| codec::parse_unsigned::<u64>(text).ok());
    match (field("seasonId"), field("stage").and_then(|v| u8::try_from(v).ok()),
        field("matchIndex").and_then(|v| u32::try_from(v).ok()), field("attempt").and_then(|v| u32::try_from(v).ok())) {
        (Some(season), Some(stage), Some(index), Some(manifest_attempt)) if manifest_attempt >= 1 => {
            let logical = identity::logical_match_id(&word_u64(season), stage, index);
            out.require(logical == b.logical_match_id && logical == expectation.logical_match_id, "WRONG_MATCH",
                "binding/logicalMatchId");
            let attempt = manifest_attempt - 1;
            let attempt_id = identity::attempt_id(&logical, attempt);
            out.require(attempt == b.attempt && attempt == expectation.attempt && attempt_id == b.attempt_id
                && attempt_id == expectation.attempt_id, "WRONG_ATTEMPT", "binding/attemptId");
        }
        _ => out.fail("BINDING_FIELD_MISMATCH", "match/match-manifest.json"),
    }
    let scenario = identity::scenario_id(&replayed.scenario_seed);
    out.require(scenario == b.scenario_id, "WRONG_SCENARIO", "binding/scenarioId");
    out.require(replayed.ruleset_sha256 == b.ruleset_sha256, "RULESET_MISMATCH", "binding/rulesetSha256");
    out.require(b.chain_id == expectation.chain_id, "CHAIN_ID_MISMATCH", "binding/chainId");
    let domain = identity::match_domain(expectation.chain_id, &b.attempt_id, &scenario, &replayed.ruleset_sha256);
    out.require(domain == b.match_domain, "MATCH_DOMAIN_MISMATCH", "binding/matchDomain");
    out.require(b.first_turn == 1, "BINDING_FIELD_MISMATCH", "binding/firstTurn");

    // Seats and token routes from the captured Seat accounts.
    let seats = &capture.seats;
    let manifest_seats = manifest["seats"].as_array().map_or(0, Vec::len);
    out.require(seats.len() == manifest_seats && identity::seats_hash(seats) == b.seats_hash, "SEATS_HASH_MISMATCH",
        "binding/seatsHash");
    let routes = |raw: bool| identity::token_routes_hash(&identity::canonical_routes(raw, &b.router, &b.pool_manager,
        &b.hook, &b.vault, &b.controller, seats));
    out.require(identity::combine(&routes(false), &routes(true), &routes(false)) == b.routes_hash, "ROUTES_HASH_MISMATCH",
        "binding/routesHash");

    // Genesis: binding, Ruleset and the chain state at admission.
    let [raw_genesis, part_genesis] = replayed.genesis;
    out.require((b.raw_genesis_qty, b.raw_genesis_mgc, b.part_genesis_qty, b.part_genesis_mgc)
        == (raw_genesis.qty, raw_genesis.mgc, part_genesis.qty, part_genesis.mgc), "GENESIS_MISMATCH", "binding/genesis");
    match capture.state.get(&facts.admission_block) {
        Some(point) => out.require(reserves_eq(&point.raw, &raw_genesis) && reserves_eq(&point.part, &part_genesis)
            && point.last_ordinal == 0, "GENESIS_STATE_MISMATCH", format!("state/{}", facts.admission_block)),
        None => out.fail("INCOMPLETE_CHAIN_WINDOW", format!("state/{}", facts.admission_block)),
    }

    // Shock schedule: leaves from the verifier's own draw, chronological; the binding commits their root.
    let leaves: Vec<Word> = replayed.schedule.iter().enumerate().filter_map(|(index, slot)| slot.map(|(inject, magnitude)|
        identity::shock_leaf(expectation.chain_id, &domain, &scenario, index as u32 + 1, &b.raw, inject, magnitude))).collect();
    let root = identity::merkle_root(&leaves).unwrap_or_else(|| identity::keccak(b"U2 empty shock schedule"));
    out.require(root == b.shock_schedule_root, "SHOCK_SCHEDULE_ROOT_MISMATCH", "binding/shockScheduleRoot");
    check_schedule_claim(input, &root, &mut out);

    // Expected operations with recomputed keys and commitments.
    let raw_pool = b.pool_key(true).id();
    let mut expected = Vec::new();
    for op in &replayed.ops {
        match op {
            ExpectedOp::Swap(swap) => {
                let Some(account) = seats.get(usize::from(swap.seat)) else {
                    out.fail("SEATS_HASH_MISMATCH", format!("seat/{}", swap.seat));
                    continue;
                };
                let Ok(amount) = i128::try_from(swap.amount_in) else {
                    out.fail("AMOUNT_MISMATCH", format!("turn/{}/seat/{}", swap.turn, swap.seat));
                    continue;
                };
                let key = identity::logical_swap_key(expectation.chain_id, &b.hook, &domain, &scenario, swap.turn,
                    swap.seat, swap.intent_index);
                let pool = b.pool_key(swap.raw);
                let zero_for_one = (pool.currency0 == b.gc) == swap.buy;
                let payload = identity::swap_payload(&key, &pool.id(), zero_for_one, &word_i128(-amount),
                    &word_u128(swap.min_out), account, account);
                expected.push(Expected { key, payload, op });
            }
            ExpectedOp::Shock(shock) => {
                let key = identity::logical_shock_key(expectation.chain_id, &b.hook, &domain, &scenario, shock.turn, &raw_pool);
                expected.push(Expected { key, payload: identity::shock_payload(&key, shock.inject, shock.magnitude_percent), op });
            }
        }
    }
    let pairs = match_operations(&expected, facts, replayed, &mut out);
    check_order(&pairs, &expected, facts, &mut out);
    for (observed, expected_index) in &pairs {
        check_state(&facts.ops[*observed], expected[*expected_index].op, facts, capture, &root, &mut out);
    }
    check_custody(input, &mut out);

    // Terminal books and completion.
    let completion = facts.completion_block;
    for block in [completion, capture.to] {
        match capture.state.get(&block) {
            Some(point) => {
                out.require(reserves_eq(&point.raw, &replayed.terminal[0]) && reserves_eq(&point.part, &replayed.terminal[1]),
                    "TERMINAL_STATE_MISMATCH", format!("state/{block}"));
                out.require(point.last_ordinal == facts.ops.len() as u64, "ORDINAL_GAP", format!("state/{block}/lastOrdinal"));
            }
            None => out.fail("INCOMPLETE_CHAIN_WINDOW", format!("state/{block}")),
        }
    }
    for op in facts.ops.iter().filter(|op| (op.block, op.index) > (completion, facts.completion_index)) {
        out.fail("SETTLEMENT_AFTER_COMPLETION", format!("tx/{}", identity::hex_word(&op.tx)));
    }
    for tx in &facts.unexplained {
        out.fail("UNEXPLAINED_CONTRACT_EFFECT", format!("tx/{}", identity::hex_word(tx)));
    }
    check_claims(input, &expected, &mut out);
    let before = out.0.len();
    check_journal(input, &expected, &mut out);
    let journal = if out.0.len() == before { "PASS" } else { "FAIL" };
    Reconciled { failures: out.0, journal }
}

fn check_schedule_claim(input: &Inputs, root: &Word, out: &mut Out) {
    let claim = document(input.files, "schedule.json", out);
    out.require(claim_word(&claim["root"]) == Some(*root), "CLAIM_MISMATCH", "schedule.json/root");
    let slots = claim["slots"].as_array().map(Vec::as_slice).unwrap_or_default();
    out.require(slots.len() == input.replayed.schedule.len(), "CLAIM_MISMATCH", "schedule.json/slots");
    for (index, (row, slot)) in slots.iter().zip(&input.replayed.schedule).enumerate() {
        let matches = number(&row["turn"]) == Some(index as u64 + 1) && match slot {
            Some((inject, magnitude)) => row["scheduled"] == true && row["inject"] == *inject
                && claim_amount(&row["magnitudePercent"]) == Some(*magnitude),
            None => row["scheduled"] == false,
        };
        out.require(matches, "CLAIM_MISMATCH", format!("schedule.json/slots/{index}"));
    }
}

/// Pair every observed settlement with exactly one expected operation, by recomputed logical key.
fn match_operations(expected: &[Expected], facts: &ChainFacts, replayed: &Replayed, out: &mut Out) -> Vec<(usize, usize)> {
    let mut by_key: BTreeMap<Word, Vec<usize>> = BTreeMap::new();
    for (index, op) in facts.ops.iter().enumerate() {
        by_key.entry(op.logical_key).or_default().push(index);
    }
    let mut used = BTreeSet::new();
    for (key, indices) in &by_key {
        if indices.len() > 1 {
            out.fail("DUPLICATE_SETTLEMENT", format!("logicalKey/{}", identity::hex_word(key)));
        }
    }
    let identity_of = |op: &ObservedOp| match &op.body {
        ObservedBody::Swap { call, .. } => (call.turn, Some((call.seat, call.intent_index))),
        ObservedBody::Shock { call, .. } => (call.turn, None),
    };
    let mut pairs = Vec::new();
    for (index, item) in expected.iter().enumerate() {
        let wanted = match item.op {
            ExpectedOp::Swap(swap) => (swap.turn, Some((swap.seat, swap.intent_index))),
            ExpectedOp::Shock(shock) => (shock.turn, None),
        };
        let locator = match wanted {
            (turn, Some((seat, intent))) => format!("turn/{turn}/seat/{seat}/intent/{intent}"),
            (turn, None) => format!("turn/{turn}/shock"),
        };
        if let Some(observed) = by_key.get(&item.key).and_then(|indices| indices.first()) {
            used.insert(*observed);
            if facts.ops[*observed].payload != item.payload {
                out.fail("PAYLOAD_COMMITMENT_MISMATCH", locator);
            } else {
                pairs.push((*observed, index));
            }
        } else if let Some(observed) = facts.ops.iter().enumerate()
            .position(|(i, op)| !used.contains(&i) && identity_of(op) == wanted) {
            used.insert(observed);
            out.fail("LOGICAL_KEY_MISMATCH", locator);
        } else {
            out.fail(if wanted.1.is_none() { "MISSING_SHOCK_SETTLEMENT" } else { "MISSING_SETTLEMENT" }, locator);
        }
    }
    let rejected: BTreeSet<(u32, u8, u32)> = replayed.rejections.iter().map(|r| (r.turn, r.seat, r.intent_index)).collect();
    for (index, op) in facts.ops.iter().enumerate().filter(|(index, _)| !used.contains(index)) {
        let locator = format!("tx/{}", identity::hex_word(&op.tx));
        if by_key.get(&op.logical_key).is_some_and(|indices| indices.first() != Some(&index)) {
            continue; // reported as DUPLICATE_SETTLEMENT
        }
        match identity_of(op) {
            (turn, Some((seat, intent))) if rejected.contains(&(turn, seat, intent)) =>
                out.fail("SETTLEMENT_FOR_REJECTED_INTENT", locator),
            (_, None) => out.fail("UNSCHEDULED_SHOCK_SETTLEMENT", locator),
            _ => out.fail("EXTRA_SETTLEMENT", locator),
        }
    }
    pairs
}

/// Chain order must equal replay order; ordinals are dense from 1 in chain order.
fn check_order(pairs: &[(usize, usize)], expected: &[Expected], facts: &ChainFacts, out: &mut Out) {
    for (position, op) in facts.ops.iter().enumerate() {
        if op.ordinal != position as u64 + 1 {
            out.fail("ORDINAL_GAP", format!("tx/{}/ordinal/{}", identity::hex_word(&op.tx), op.ordinal));
            break;
        }
    }
    let mut chain_order: Vec<(usize, usize)> = pairs.to_vec();
    chain_order.sort_by_key(|(observed, _)| (facts.ops[*observed].block, facts.ops[*observed].index));
    for window in chain_order.windows(2) {
        let ((_, first), (second_observed, second)) = (window[0], window[1]);
        if first > second {
            let (a, c) = (expected[first].op, expected[second].op);
            let code = if a.turn() == c.turn() && matches!(c, ExpectedOp::Shock(_)) && matches!(a, ExpectedOp::Swap(_)) {
                "SHOCK_AFTER_SWAP"
            } else {
                "OPERATION_ORDER_MISMATCH"
            };
            out.fail(code, format!("tx/{}", identity::hex_word(&facts.ops[second_observed].tx)));
            break;
        }
    }
}

/// Reserves at N-1 and N equal the replay; amounts equal the recomputed fill or shock.
fn check_state(op: &ObservedOp, expected: &ExpectedOp, facts: &ChainFacts, capture: &Capture, root: &Word, out: &mut Out) {
    let locator = format!("tx/{}", identity::hex_word(&op.tx));
    if facts.shared_blocks.contains(&op.block) {
        out.fail("SHARED_BLOCK_STATE_UNAVAILABLE", locator);
        return;
    }
    let (Some(before), Some(after)) = (op.block.checked_sub(1).and_then(|block| capture.state.get(&block)),
        capture.state.get(&op.block)) else {
        out.fail("INCOMPLETE_CHAIN_WINDOW", locator);
        return;
    };
    out.require(before.last_ordinal + 1 == op.ordinal && after.last_ordinal == op.ordinal, "ORDINAL_GAP", locator.clone());
    match (&op.body, expected) {
        (ObservedBody::Swap { call, settled, book }, ExpectedOp::Swap(swap)) => {
            let (book_before, book_after, other_before, other_after) = if swap.raw {
                (before.raw, after.raw, before.part, after.part)
            } else {
                (before.part, after.part, before.raw, after.raw)
            };
            out.require(reserves_eq(&book_before, &swap.pre) && reserves_eq(&book_after, &swap.post)
                && other_before == other_after && (book.qty, book.mgc) == (swap.post.qty, swap.post.mgc)
                && book.buy == swap.buy, "RESERVE_MISMATCH", locator.clone());
            out.require(settled.amount_in == swap.amount_in && settled.amount_out == swap.amount_out
                && call.expected_prev_qty == swap.pre.qty && call.expected_prev_mgc == swap.pre.mgc,
                "AMOUNT_MISMATCH", locator);
        }
        (ObservedBody::Shock { call, applied, settled }, ExpectedOp::Shock(shock)) => {
            out.require(reserves_eq(&before.raw, &shock.pre) && after.raw.qty == shock.post_qty
                && after.raw.mgc == before.raw.mgc && before.part == after.part, "RESERVE_MISMATCH", locator.clone());
            out.require(applied.requested_qty == shock.requested && applied.realized_qty == shock.realized
                && settled.prev_mgc == shock.pre.mgc && settled.next_qty == shock.post_qty,
                "AMOUNT_MISMATCH", locator.clone());
            let gc_part_still = |point: &StatePoint| (point.claims[0], point.claims[2], point.balances[0].manager,
                point.balances[0].vault, point.balances[2].manager, point.balances[2].vault);
            out.require(gc_part_still(before) == gc_part_still(after), "SHOCK_MOVED_GC_OR_PART", locator.clone());
            let leaf = identity::shock_leaf(facts.binding.chain_id, &facts.binding.match_domain, &facts.binding.scenario_id,
                call.turn, &facts.binding.raw, call.inject, call.magnitude_percent);
            out.require(identity::merkle_verify(&call.proof, root, &leaf), "SHOCK_PROOF_INVALID", locator);
        }
        _ => out.fail("EVENT_JOIN_MISMATCH", locator),
    }
}

/// At every captured state point from admission on: claims equal reserves, the manager holds exactly the claims,
/// manager plus custodian hold the whole supply, Seat accounts hold nothing, and supplies equal the binding.
fn check_custody(input: &Inputs, out: &mut Out) {
    let b = &input.facts.binding;
    for (block, point) in input.capture.state.range(input.facts.admission_block..) {
        let books = [point.raw.mgc.checked_add(point.part.mgc), Some(point.raw.qty), Some(point.part.qty)];
        let supplies = [b.gc_supply, identity::RAW_SUPPLY, identity::PART_SUPPLY];
        for token in 0..3 {
            let holdings = &point.balances[token];
            let held = holdings.manager.checked_add(holdings.vault);
            if books[token] != Some(point.claims[token]) || holdings.manager != point.claims[token]
                || held != Some(holdings.supply) || holdings.supply != supplies[token]
                || holdings.seats.iter().any(|balance| *balance != 0) {
                out.fail("CUSTODY_INVARIANT", format!("state/{block}/{}", super::model::TOKENS[token]));
            }
        }
    }
}

/// Producer claim files must agree with the independently obtained results.
fn check_claims(input: &Inputs, expected: &[Expected], out: &mut Out) {
    let facts = input.facts;
    let operations = document(input.files, "settlement/operations.json", out);
    let rows = operations["operations"].as_array().map(Vec::as_slice).unwrap_or_default();
    out.require(rows.len() == facts.ops.len(), "CLAIM_MISMATCH", "settlement/operations.json");
    let by_key: BTreeMap<Word, (&ObservedOp, Option<&Expected>)> = facts.ops.iter().map(|op|
        (op.logical_key, (op, expected.iter().find(|e| e.key == op.logical_key)))).collect();
    for (index, row) in rows.iter().enumerate() {
        let locator = format!("settlement/operations.json/{index}");
        let Some((op, item)) = claim_word(&row["logicalKey"]).and_then(|key| by_key.get(&key)) else {
            out.fail("CLAIM_MISMATCH", locator);
            continue;
        };
        let mut ok = claim_word(&row["payloadCommitment"]) == Some(op.payload)
            && claim_word(&row["txHash"]) == Some(op.tx) && number(&row["ordinal"]) == Some(op.ordinal)
            && number(&row["turn"]) == Some(u64::from(op.turn));
        if let Some(item) = item {
            ok &= match item.op {
                ExpectedOp::Swap(swap) => row["kind"] == "SWAP" && claim_pool(&row["pre"]) == Some(swap.pre)
                    && claim_pool(&row["post"]) == Some(swap.post) && claim_amount(&row["amountIn"]) == Some(swap.amount_in),
                ExpectedOp::Shock(shock) => row["kind"] == "SHOCK" && claim_pool(&row["pre"]) == Some(shock.pre)
                    && claim_pool(&row["post"]) == Some(Pool { qty: shock.post_qty, mgc: shock.pre.mgc })
                    && claim_amount(&row["realized"]) == Some(shock.realized),
            };
        }
        out.require(ok, "CLAIM_MISMATCH", locator);
    }
    let turns = document(input.files, "settlement/turns.json", out);
    let turn_rows = turns["turns"].as_array().map(Vec::as_slice).unwrap_or_default();
    out.require(turn_rows.len() == usize::from(input.replayed.turns), "CLAIM_MISMATCH", "settlement/turns.json");
    for (index, row) in turn_rows.iter().enumerate() {
        let turn = index as u32 + 1;
        let digest = row["stateDigest"].as_str().map(|text| text.trim_start_matches("0x").to_ascii_lowercase());
        let ops: Option<Vec<Word>> = row["opIds"].as_array().map(|ids| ids.iter().filter_map(claim_word).collect());
        let wanted: Vec<Word> = expected.iter().filter(|e| e.op.turn() == turn).map(|e| e.key).collect();
        out.require(number(&row["turn"]) == Some(u64::from(turn))
            && digest.as_deref() == input.replayed.state_digests.get(index).map(String::as_str)
            && ops.as_ref() == Some(&wanted), "CLAIM_MISMATCH", format!("settlement/turns.json/{index}"));
    }
    let completion = document(input.files, "settlement/completion.json", out);
    out.require(claim_word(&completion["completeTxHash"]) == Some(facts.completion_tx)
        && number(&completion["blockNumber"]) == Some(facts.completion_block), "CLAIM_MISMATCH", "settlement/completion.json");
    out.require(claim_word(&completion["journalDigest"]) == Some(facts.journal_digest), "JOURNAL_DIGEST_MISMATCH",
        "settlement/completion.json/journalDigest");
    let deployment = document(input.files, "deployment/manifest.json", out);
    out.require(claim_word(&deployment["bindingDigest"]) == Some(facts.admitted_digest)
        && claim_word(&deployment["admissionTransaction"]) == Some(facts.admission_tx), "CLAIM_MISMATCH",
        "deployment/manifest.json");
    let authorization = document(input.files, "deployment/authorization.json", out);
    let b = &facts.binding;
    out.require(claim_word(&authorization["authorizationRef"]) == Some(facts.authorization)
        && claim_word(&authorization["scenarioId"]) == Some(b.scenario_id)
        && claim_word(&authorization["rulesetSha256"]) == Some(b.ruleset_sha256)
        && number(&authorization["attempt"]) == Some(u64::from(b.attempt))
        && number(&authorization["firstTurn"]) == Some(u64::from(b.first_turn)), "CLAIM_MISMATCH",
        "deployment/authorization.json");
}

/// Journal consistency (see `JOURNAL_LABEL`).
fn check_journal(input: &Inputs, expected: &[Expected], out: &mut Out) {
    let (facts, b) = (input.facts, &input.facts.binding);
    let Some(bytes) = input.files.get("settlement/journal.jsonl") else {
        out.fail("MISSING_EVIDENCE_FILE", "settlement/journal.jsonl");
        return;
    };
    let journal = match journal::parse(bytes, &b.attempt_id) {
        Ok(journal) => journal,
        Err(failure) => {
            out.0.push(failure);
            return;
        }
    };
    let head = journal.head().expect("non-empty journal");
    out.require(head.kind == "ATTEMPT_CLOSED" && head.hash == facts.journal_digest, "JOURNAL_DIGEST_MISMATCH",
        "settlement/journal.jsonl/head");
    let open = &journal.records[0].body;
    let address = |value: &Value| value.as_str().map(str::to_ascii_lowercase).as_deref().and_then(identity::parse_address);
    let bound = claim_word(&open["logicalMatchId"]) == Some(b.logical_match_id)
        && claim_word(&open["attemptId"]) == Some(b.attempt_id) && claim_word(&open["matchDomain"]) == Some(b.match_domain)
        && claim_word(&open["scenarioId"]) == Some(b.scenario_id) && number(&open["chainId"]) == Some(b.chain_id)
        && address(&open["hook"]) == Some(b.hook) && address(&open["router"]) == Some(b.router);
    out.require(bound, "JOURNAL_BINDING_MISMATCH", "settlement/journal.jsonl/0");
    for turn in 1..=u32::from(input.replayed.turns) {
        let locator = format!("settlement/journal.jsonl/turn/{turn}");
        let frames = journal.turn_record("FRAMES_SEALED", turn);
        let [frames] = frames[..] else {
            out.fail("JOURNAL_INCOMPLETE", locator);
            continue;
        };
        let shock = expected.iter().find(|e| e.op.turn() == turn && matches!(e.op, ExpectedOp::Shock(_)))
            .map(|shock| &shock.key);
        let shock_position = shock.and_then(|key| facts.ops.iter().find(|op| op.logical_key == *key))
            .map(|op| (op.block, op.index));
        let first_swap = facts.ops.iter().filter(|op| op.turn == turn && matches!(op.body, ObservedBody::Swap { .. }))
            .map(|op| (op.block, op.index)).min();
        for reason in start_gate(&journal, turn, frames, shock, shock_position, first_swap) {
            out.fail("START_GATE_VIOLATION", format!("{locator}/{reason}"));
        }
    }
    for op in &facts.ops {
        out.require(journal.transition(&op.logical_key, "CONFIRMED_SUCCESS").is_some(), "JOURNAL_OP_MISSING",
            format!("settlement/journal.jsonl/op/{}", identity::hex_word(&op.logical_key)));
    }
}

/// START-phase ordering of one Turn (profile P5): exactly one START_SEALED before FRAMES_SEALED, naming the Turn's
/// scheduled shock (or none); the shock is PREPARED after START_SEALED and CONFIRMED_SUCCESS before FRAMES_SEALED;
/// on chain, the shock is mined before the Turn's first swap. Returns every violated rule. Positions are
/// (block, transaction index).
fn start_gate(journal: &journal::Journal, turn: u32, frames: u64, shock: Option<&Word>,
    shock_position: Option<(u64, u64)>, first_swap: Option<(u64, u64)>) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    let start = match journal.turn_record("START_SEALED", turn)[..] {
        [] => {
            reasons.push("startSealedMissing");
            None
        }
        [start] if start < frames => Some(start),
        [_] => {
            reasons.push("startSealedAfterFrames");
            None
        }
        _ => {
            reasons.push("startSealedDuplicated");
            None
        }
    };
    if let Some(start) = start {
        // U4_START_GATE_SPEC §3: required body fields; opId/from/to are null; the prior state equals the one the
        // Turn's frames were sealed on (same encoding).
        let record = &journal.records[start as usize];
        let fields = ["dryInputSha256", "prevStateDigest", "startDigest", "chainViewId", "shockOpId"];
        if record.op_id.is_some() || record.to.is_some()
            || !fields.iter().all(|key| record.body.as_object().is_some_and(|body| body.contains_key(*key))) {
            reasons.push("startSealedMalformed");
        }
        let frames_prev = &journal.records[frames as usize].body["prevStateDigest"];
        if !frames_prev.is_null() && *frames_prev != record.body["prevStateDigest"] {
            reasons.push("startPrevStateDiffersFromFrames");
        }
        let named = &record.body["shockOpId"];
        let named_ok = match shock {
            Some(key) => claim_word(named) == Some(*key),
            None => named.is_null(),
        };
        if !named_ok {
            reasons.push("shockOpIdMismatch");
        }
    }
    let Some(key) = shock else { return reasons };
    let prepared = journal.transition(key, "PREPARED");
    if !prepared.is_some_and(|prepared| prepared < frames) {
        reasons.push("shockPreparedAfterFrames");
    } else if start.is_some_and(|start| prepared.is_some_and(|prepared| prepared < start)) {
        reasons.push("shockPreparedBeforeStartSealed");
    }
    if !journal.transition(key, "CONFIRMED_SUCCESS").is_some_and(|confirmed| confirmed < frames) {
        reasons.push("shockConfirmedAfterFrames");
    }
    match (shock_position, first_swap) {
        (Some(shock), Some(swap)) if shock >= swap => reasons.push("shockMinedAfterSwap"),
        (None, _) => reasons.push("shockNotOnChain"),
        _ => {}
    }
    reasons
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn journal(rows: &[(&str, Option<u32>, Option<Word>, Option<&str>)], shock_op: Option<Word>) -> journal::Journal {
        let attempt = [7u8; 32];
        let mut built = journal::parse(&journal::tests::build(&attempt, &json!({}), rows), &attempt).unwrap();
        for record in built.records.iter_mut().filter(|record| record.kind == "START_SEALED") {
            record.body = json!({"dryInputSha256": "0x01", "prevStateDigest": "0x02", "startDigest": "0x03",
                "chainViewId": "view", "shockOpId": shock_op.map(|key| identity::hex_word(&key))});
        }
        built
    }

    #[test]
    fn start_gate_accepts_the_p5_order_and_names_each_violation() {
        let shock = [9u8; 32];
        let gated = [("ATTEMPT_OPEN", None, None, None), ("START_SEALED", Some(1), None, None),
            ("OP_TRANSITION", None, Some(shock), Some("PREPARED")), ("OP_TRANSITION", None, Some(shock), Some("CONFIRMED_SUCCESS")),
            ("FRAMES_SEALED", Some(1), None, None)];
        let j = journal(&gated, Some(shock));
        assert!(start_gate(&j, 1, 4, Some(&shock), Some((10, 0)), Some((11, 0))).is_empty());
        // Shock mined after the Turn's first swap.
        assert_eq!(start_gate(&j, 1, 4, Some(&shock), Some((12, 0)), Some((11, 0))), ["shockMinedAfterSwap"]);
        // A START_SEALED without its spec fields, or sealed on another prior state than the frames.
        let mut malformed = journal(&gated, Some(shock));
        malformed.records[1].body.as_object_mut().unwrap().remove("startDigest");
        assert_eq!(start_gate(&malformed, 1, 4, Some(&shock), Some((10, 0)), None), ["startSealedMalformed"]);
        let mut moved = journal(&gated, Some(shock));
        moved.records[4].body = json!({"prevStateDigest": "0x99"});
        assert_eq!(start_gate(&moved, 1, 4, Some(&shock), Some((10, 0)), None), ["startPrevStateDiffersFromFrames"]);
        // START_SEALED names another op.
        let j = journal(&gated, Some([8u8; 32]));
        assert_eq!(start_gate(&j, 1, 4, Some(&shock), Some((10, 0)), None), ["shockOpIdMismatch"]);
        // Unscheduled Turn: START_SEALED must name no shock.
        let j = journal(&[("ATTEMPT_OPEN", None, None, None), ("START_SEALED", Some(1), None, None),
            ("FRAMES_SEALED", Some(1), None, None)], None);
        assert!(start_gate(&j, 1, 2, None, None, Some((11, 0))).is_empty());
        // Legacy order (smoke1): no START_SEALED, shock prepared and confirmed after the frames.
        let legacy = journal(&[("ATTEMPT_OPEN", None, None, None), ("FRAMES_SEALED", Some(1), None, None),
            ("OP_TRANSITION", None, Some(shock), Some("PREPARED")),
            ("OP_TRANSITION", None, Some(shock), Some("CONFIRMED_SUCCESS"))], None);
        assert_eq!(start_gate(&legacy, 1, 1, Some(&shock), Some((10, 0)), None),
            ["startSealedMissing", "shockPreparedAfterFrames", "shockConfirmedAfterFrames"]);
        // START_SEALED after FRAMES_SEALED.
        let late = journal(&[("ATTEMPT_OPEN", None, None, None), ("FRAMES_SEALED", Some(1), None, None),
            ("START_SEALED", Some(1), None, None)], None);
        assert_eq!(start_gate(&late, 1, 1, None, None, None), ["startSealedAfterFrames"]);
    }
}
