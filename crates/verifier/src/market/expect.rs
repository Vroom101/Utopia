//! Result A: independent native replay of the single Match and the expected operation list.
//!
//! The Match is replayed with the verifier's own `replay::run` (trace hash chain bound to the manifest, observations,
//! inputs, byte counters, every transition, per-Turn state digests, final marks and terminal balances). Only when
//! that replay accepts the trace are its events read again, from the same bytes, to join each accepted swap and each
//! rejection to its collected intent by (Turn, Seat, intentIndex). Fills, reserves and shocks are then recomputed a
//! second time here from the Ruleset and the verifier's own `retail_scenario` draw, so the expected economics never
//! rest on an event payload alone.

use std::collections::BTreeMap;

use serde_json::Value;

use super::{Expectation, Failure};
use crate::retail_scenario::Scenario;
use crate::{codec, replay, retail_digest, retail_document, trace::Trace};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Pool {
    pub qty: u128,
    pub mgc: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExpectedSwap {
    pub turn: u32,
    pub seat: u8,
    pub intent_index: u32,
    pub raw: bool,
    pub buy: bool,
    pub amount_in: u128,
    pub amount_out: u128,
    pub min_out: u128,
    pub pre: Pool,
    pub post: Pool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExpectedShock {
    pub turn: u32,
    pub inject: bool,
    pub magnitude_percent: u128,
    pub requested: u128,
    pub realized: u128,
    pub pre: Pool,
    pub post_qty: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExpectedOp {
    Swap(ExpectedSwap),
    Shock(ExpectedShock),
}

impl ExpectedOp {
    pub(crate) fn turn(&self) -> u32 {
        match self {
            Self::Swap(swap) => swap.turn,
            Self::Shock(shock) => shock.turn,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rejection {
    pub turn: u32,
    pub seat: u8,
    pub intent_index: u32,
    pub intent_type: String,
    pub code: String,
    pub fee_mgc: u128,
}

/// Everything result A establishes, in replay order.
#[derive(Clone, Debug)]
pub(crate) struct Replayed {
    pub manifest: Value,
    pub turns: u16,
    pub scenario_seed: [u8; 32],
    pub ruleset_sha256: [u8; 32],
    pub genesis: [Pool; 2],
    pub terminal: [Pool; 2],
    /// One slot per Turn (index Turn - 1): `(inject, magnitudePercent)` when scheduled.
    pub schedule: Vec<Option<(bool, u128)>>,
    pub ops: Vec<ExpectedOp>,
    pub rejections: Vec<Rejection>,
    pub action_fees_mgc: u128,
    pub state_digests: Vec<String>,
}

fn fail<T>(code: &'static str, locator: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::new(code, locator))
}

fn dec(value: &Value, locator: &str) -> Result<u128, Failure> {
    value.as_str().and_then(|text| codec::parse_unsigned::<u128>(text).ok())
        .ok_or_else(|| Failure::new("REPLAY_SCHEMA", locator))
}

fn small<T: TryFrom<u128>>(value: &Value, locator: &str) -> Result<T, Failure> {
    T::try_from(dec(value, locator)?).map_err(|_| Failure::new("REPLAY_SCHEMA", locator))
}

fn document(files: &BTreeMap<String, Vec<u8>>, path: &str, schema: &str) -> Result<Value, Failure> {
    let bytes = files.get(path).ok_or_else(|| Failure::new("MISSING_EVIDENCE_FILE", path))?;
    retail_document(schema, bytes).map_err(|code| Failure::new(code, path))
}

fn digest_word(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        return None;
    }
    hex::decode(text).ok()?.try_into().ok()
}

/// The 60-slot START shock schedule from the verifier's own scenario draw (cursor separate from any replay).
pub(crate) fn shock_schedule(rules: &Value, seed: [u8; 32], turns: u16) -> Result<Vec<Option<(bool, u128)>>, Failure> {
    let scenario = Scenario::new(rules, seed.into()).map_err(|code| Failure::new(code, "scenario"))?;
    let mut previous = None;
    let mut slots = Vec::with_capacity(usize::from(turns));
    for turn in 1..=turns {
        let drawn = scenario.advance(rules, turn, previous).map_err(|code| Failure::new(code, format!("scenario/turn/{turn}")))?;
        previous = Some(drawn.regime);
        slots.push(drawn.shock);
    }
    Ok(slots)
}

/// Run result A over the bundle's manifest, Ruleset, trace and sidecars.
pub(crate) fn replay_match(files: &BTreeMap<String, Vec<u8>>, expectation: &Expectation) -> Result<Replayed, Failure> {
    let manifest = document(files, "match/match-manifest.json", "match-manifest")?;
    let manifest_digest = retail_digest(&manifest, "MATCH_MANIFEST", "match-manifest")
        .map_err(|code| Failure::new(code, "match/match-manifest.json"))?;
    if manifest_digest != expectation.match_manifest_sha256 {
        return fail("MATCH_MANIFEST_MISMATCH", "match/match-manifest.json");
    }
    let rules = document(files, "match/ruleset.json", "ruleset")?;
    let ruleset_digest = retail_digest(&rules, "RULESET", "ruleset").map_err(|code| Failure::new(code, "match/ruleset.json"))?;
    let manifest_ruleset = manifest["rulesetSha256"].as_str().and_then(digest_word);
    if manifest_ruleset != Some(ruleset_digest) || ruleset_digest != expectation.ruleset_sha256 {
        return fail("RULESET_MISMATCH", "match/ruleset.json");
    }
    let inputs = document(files, "match/agent-inputs.json", "agent-inputs")?;
    let observations = document(files, "match/observations.json", "observation-sidecar")?;
    let frames = document(files, "match/byte-counters.json", "byte-counter-sidecar")?;
    let trace_bytes = files.get("match/trace.jsonl").ok_or_else(|| Failure::new("MISSING_EVIDENCE_FILE", "match/trace.jsonl"))?;
    let trace = Trace::read(trace_bytes, &manifest).map_err(|code| Failure::new(code, "match/trace.jsonl"))?;
    if trace.voided() {
        return fail("VOIDED_ATTEMPT", "match/trace.jsonl");
    }
    replay::run(&rules, &manifest, trace, &inputs, &observations, &frames)
        .map_err(|code| Failure::new(code, "match/trace.jsonl"))?;
    let seed = manifest["scenarioSeed"].as_str().and_then(digest_word)
        .ok_or_else(|| Failure::new("REPLAY_SCHEMA", "match/match-manifest.json/scenarioSeed"))?;
    derive(&rules, trace_bytes, manifest, seed, ruleset_digest)
}

/// Build the expectations from a trace that `replay::run` has accepted.
pub(crate) fn derive(rules: &Value, trace_bytes: &[u8], manifest: Value, seed: [u8; 32], ruleset_sha256: [u8; 32])
    -> Result<Replayed, Failure> {
    let turns: u16 = small(&rules["match"]["turns"], "ruleset/match/turns")?;
    let schedule = shock_schedule(rules, seed, turns)?;
    let pool_rule = |name: &str| -> Result<Pool, Failure> {
        Ok(Pool { qty: dec(&rules["genesis"]["pools"][name]["reserveQty"], "ruleset/genesis")?,
            mgc: dec(&rules["genesis"]["pools"][name]["reserveMgc"], "ruleset/genesis")? })
    };
    let genesis = [pool_rule("RAW")?, pool_rule("PART")?];
    let amm = &rules["amm"];
    let fee_multiplier = dec(&amm["feeMultiplier"], "ruleset/amm/feeMultiplier")?;
    let fee_denominator = dec(&amm["feeDenominator"], "ruleset/amm/feeDenominator")?;
    let raw_max = dec(&amm["pools"]["RAW"]["maxReserveQty"], "ruleset/amm/pools/RAW/maxReserveQty")?;
    let drain_floor = dec(&rules["shock"]["minDrainReserveQty"], "ruleset/shock/minDrainReserveQty")?;
    let action_fee = dec(&rules["actionFeeMgc"], "ruleset/actionFeeMgc")?;

    let text = std::str::from_utf8(trace_bytes).map_err(|_| Failure::new("REPLAY_SCHEMA", "match/trace.jsonl"))?;
    let mut pools = genesis;
    let mut ops = Vec::new();
    let mut rejections = Vec::new();
    let mut intents: BTreeMap<(u32, u8, u32), Value> = BTreeMap::new();
    let mut shocked = vec![false; usize::from(turns)];
    let mut state_digests = Vec::new();
    let mut end = Value::Null;
    let mut action_fees_mgc = 0u128;
    for (line_number, line) in text.lines().enumerate() {
        let record: Value = codec::parse_json(line.as_bytes()).map_err(|error| Failure::new(error.code, "match/trace.jsonl"))?;
        if record["type"] == "TRACE_END" {
            end = record;
            continue;
        }
        if record["type"] != "EVENT" {
            continue;
        }
        let event = &record["event"];
        let payload = &event["payload"];
        let locator = format!("match/trace.jsonl/{}", line_number + 1);
        let turn: u32 = small(&event["turn"], &locator)?;
        match event["type"].as_str().unwrap_or("") {
            "SHOCK_APPLIED" => {
                let slot = turn.checked_sub(1).and_then(|index| schedule.get(index as usize).copied().flatten())
                    .ok_or_else(|| Failure::new("SHOCK_SCHEDULE_REPLAY_MISMATCH", &locator))?;
                let (inject, magnitude_percent) = slot;
                if ops.iter().any(|op: &ExpectedOp| op.turn() == turn) || shocked[turn as usize - 1] {
                    return fail("SHOCK_SCHEDULE_REPLAY_MISMATCH", locator);
                }
                shocked[turn as usize - 1] = true;
                let previous = pools[0].qty;
                let requested = previous.checked_mul(magnitude_percent).ok_or_else(|| Failure::new("ARITHMETIC", &locator))? / 100;
                let realized = if inject { requested.min(raw_max.saturating_sub(previous)) }
                    else { requested.min(previous.saturating_sub(drain_floor)) };
                let next = if inject { previous + realized } else { previous - realized };
                let direction = if inject { "INJECT" } else { "DRAIN" };
                if payload["direction"] != direction || dec(&payload["requestedQty"], &locator)? != requested
                    || dec(&payload["realizedQty"], &locator)? != realized
                    || dec(&payload["previousReserveQty"], &locator)? != previous
                    || dec(&payload["newReserveQty"], &locator)? != next {
                    return fail("SHOCK_SCHEDULE_REPLAY_MISMATCH", locator);
                }
                ops.push(ExpectedOp::Shock(ExpectedShock { turn, inject, magnitude_percent, requested, realized,
                    pre: pools[0], post_qty: next }));
                pools[0].qty = next;
            }
            "INTENT_COLLECTED" => {
                let key = (turn, small(&payload["seat"], &locator)?, small(&payload["intentIndex"], &locator)?);
                if intents.insert(key, payload["intent"].clone()).is_some() {
                    return fail("INTENT_JOIN_MISMATCH", locator);
                }
            }
            "LEDGER_TRANSFER" if payload["reason"] == "ACTION_FEE" => {
                action_fees_mgc = action_fees_mgc.checked_add(dec(&payload["amountMgc"], &locator)?)
                    .ok_or_else(|| Failure::new("ARITHMETIC", &locator))?;
            }
            "SWAP_EXECUTED" => {
                let seat: u8 = small(&payload["seat"], &locator)?;
                let intent_index: u32 = small(&payload["intentIndex"], &locator)?;
                let intent = intents.get(&(turn, seat, intent_index)).ok_or_else(|| Failure::new("INTENT_JOIN_MISMATCH", &locator))?;
                if intent["type"] != "swap" || intent["pool"] != payload["pool"] || intent["direction"] != payload["direction"]
                    || intent["amountIn"] != payload["amountIn"] {
                    return fail("INTENT_JOIN_MISMATCH", locator);
                }
                let raw = match payload["pool"].as_str() { Some("RAW") => true, Some("PART") => false,
                    _ => return fail("REPLAY_SCHEMA", locator) };
                let buy = match payload["direction"].as_str() { Some("buy") => true, Some("sell") => false,
                    _ => return fail("REPLAY_SCHEMA", locator) };
                let amount_in = dec(&payload["amountIn"], &locator)?;
                let min_out = dec(&intent["minOut"], &locator)?;
                let pool = &mut pools[usize::from(!raw)];
                let pre = *pool;
                let (input, output) = if buy { (pre.mgc, pre.qty) } else { (pre.qty, pre.mgc) };
                let weighted = fee_multiplier.checked_mul(amount_in).ok_or_else(|| Failure::new("ARITHMETIC", &locator))?;
                let denominator = fee_denominator.checked_mul(input).and_then(|value| value.checked_add(weighted))
                    .filter(|value| *value > 0).ok_or_else(|| Failure::new("ARITHMETIC", &locator))?;
                let amount_out = weighted.checked_mul(output).ok_or_else(|| Failure::new("ARITHMETIC", &locator))? / denominator;
                let post = if buy { Pool { qty: pre.qty - amount_out, mgc: pre.mgc + amount_in } }
                    else { Pool { qty: pre.qty + amount_in, mgc: pre.mgc - amount_out } };
                let wire = |pool: Pool| serde_json::json!({"reserveQty": pool.qty.to_string(), "reserveMgc": pool.mgc.to_string()});
                if amount_out == 0 || amount_out < min_out || dec(&payload["amountOut"], &locator)? != amount_out
                    || payload["previousReserves"] != wire(pre) || payload["newReserves"] != wire(post) {
                    return fail("FILL_RECOMPUTATION_MISMATCH", locator);
                }
                *pool = post;
                ops.push(ExpectedOp::Swap(ExpectedSwap { turn, seat, intent_index, raw, buy, amount_in, amount_out,
                    min_out, pre, post }));
            }
            "ACTION_REJECTED" => {
                let seat: u8 = small(&payload["seat"], &locator)?;
                let intent_index: u32 = small(&payload["intentIndex"], &locator)?;
                let intent = intents.get(&(turn, seat, intent_index)).ok_or_else(|| Failure::new("INTENT_JOIN_MISMATCH", &locator))?;
                let code = payload["code"].as_str().ok_or_else(|| Failure::new("REPLAY_SCHEMA", &locator))?.to_owned();
                let fee_mgc = if code == "NO_FEE_CASH" { 0 } else { action_fee };
                rejections.push(Rejection { turn, seat, intent_index,
                    intent_type: intent["type"].as_str().unwrap_or("").to_owned(), code, fee_mgc });
            }
            "TURN_STATE_DIGEST" => state_digests.push(payload["stateSha256"].as_str().unwrap_or("").to_owned()),
            _ => {}
        }
    }
    for (index, slot) in schedule.iter().enumerate() {
        if slot.is_some() != shocked[index] {
            return fail("SHOCK_SCHEDULE_REPLAY_MISMATCH", format!("turn/{}", index + 1));
        }
    }
    let terminal = &end["terminalBalances"];
    if terminal["rawPoolMgc"] != pools[0].mgc.to_string() || terminal["partPoolMgc"] != pools[1].mgc.to_string()
        || state_digests.len() != usize::from(turns) {
        return fail("TERMINAL_REPLAY_MISMATCH", "match/trace.jsonl");
    }
    Ok(Replayed { manifest, turns, scenario_seed: seed, ruleset_sha256, genesis, terminal: pools, schedule, ops,
        rejections, action_fees_mgc, state_digests })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    const CASE: &str = "fixtures/offline-calibration/small-case/bundle/offline-calibration";
    const MATCH: &str = "arms/cc47b2ec46a70d6adebfe9d1e9f73cb38c35527e6ae450872ac849be6c117747/matches/2-0/attempt-1";

    fn read(relative: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../{CASE}/{relative}", env!("CARGO_MANIFEST_DIR"))).expect("fixture")
    }

    /// A real 60-Turn retail Match from the committed offline fixture, replayed with the production replay.
    pub(crate) fn replayed() -> Replayed {
        let rules = retail_document("ruleset", &read("ruleset.json")).unwrap();
        let manifest: Value = serde_json::from_slice(&read(&format!("{MATCH}/offline-match-manifest.json"))).unwrap();
        let projection = json!({"tierId": manifest["tierId"], "scenarioSeed": manifest["scenarioSeed"],
            "priorityBaseSeat": manifest["priorityBaseSeat"], "rulesetSha256": manifest["rulesetSha256"],
            "genesisStateSha256": manifest["genesisStateSha256"]});
        let trace_bytes = read(&format!("{MATCH}/trace.jsonl"));
        let header: Value = serde_json::from_str(std::str::from_utf8(&trace_bytes).unwrap().lines().next().unwrap()).unwrap();
        let bound = digest_word(header["matchManifestSha256"].as_str().unwrap()).unwrap();
        let trace = Trace::read_offline(&trace_bytes, bound).unwrap();
        let sidecar = |name: &str, schema: &str| retail_document(schema, &read(&format!("{MATCH}/{name}"))).unwrap();
        replay::run(&rules, &projection, trace, &sidecar("agent-inputs.json", "agent-inputs"),
            &sidecar("observation-sidecar.json", "observation-sidecar"),
            &sidecar("byte-counter-sidecar.json", "byte-counter-sidecar")).expect("replay accepts the fixture");
        let seed = digest_word(manifest["scenarioSeed"].as_str().unwrap()).unwrap();
        let ruleset = retail_digest(&rules, "RULESET", "ruleset").unwrap();
        derive(&rules, &trace_bytes, projection, seed, ruleset).unwrap()
    }

    #[test]
    fn real_match_yields_ordered_expectations_with_recomputed_fills_and_full_schedule() {
        let replayed = replayed();
        assert_eq!(replayed.turns, 60);
        assert_eq!(replayed.schedule.len(), 60);
        let swaps = replayed.ops.iter().filter(|op| matches!(op, ExpectedOp::Swap(_))).count();
        let shocks: Vec<_> = replayed.ops.iter().filter_map(|op| match op { ExpectedOp::Shock(s) => Some(s), _ => None }).collect();
        assert_eq!(swaps, 36);
        assert_eq!(shocks.len(), 4);
        assert_eq!(shocks.len(), replayed.schedule.iter().flatten().count());
        assert_eq!(replayed.state_digests.len(), 60);
        assert!(!replayed.rejections.is_empty());
        // Logical order: Turns ascend and a Turn's shock precedes its swaps.
        for pair in replayed.ops.windows(2) {
            assert!(pair[0].turn() <= pair[1].turn());
            assert!(!(pair[0].turn() == pair[1].turn() && matches!(pair[1], ExpectedOp::Shock(_))));
        }
        // Reserves chain from genesis through every operation to the terminal pools.
        let mut pools = replayed.genesis;
        for op in &replayed.ops {
            match op {
                ExpectedOp::Swap(swap) => {
                    assert_eq!(pools[usize::from(!swap.raw)], swap.pre);
                    pools[usize::from(!swap.raw)] = swap.post;
                }
                ExpectedOp::Shock(shock) => {
                    assert_eq!(pools[0], shock.pre);
                    pools[0].qty = shock.post_qty;
                }
            }
        }
        assert_eq!(pools, replayed.terminal);
        assert!(replayed.rejections.iter().all(|r| (r.code == "NO_FEE_CASH") == (r.fee_mgc == 0)));
    }

    #[test]
    fn schedule_is_independent_of_the_playing_cursor_and_deterministic() {
        let rules = retail_document("ruleset", &read("ruleset.json")).unwrap();
        let seed = [0x5a; 32];
        assert_eq!(shock_schedule(&rules, seed, 60).unwrap(), shock_schedule(&rules, seed, 60).unwrap());
        // The U4 acceptance seed: injections on Turns 9 (6%), 34 (5%), 36 (8%) and 57 (10%).
        let seed = digest_word("b66f297a8127989795d04bb733e7c42b3d99a93369aae307d76c7b946bfc76ae").unwrap();
        let slots = shock_schedule(&rules, seed, 60).unwrap();
        let scheduled: Vec<_> = slots.iter().enumerate().filter_map(|(i, slot)| slot.map(|s| (i + 1, s))).collect();
        assert_eq!(scheduled, vec![(9, (true, 6)), (34, (true, 5)), (36, (true, 8)), (57, (true, 10))]);
    }

    #[test]
    fn a_fill_that_disagrees_with_the_ruleset_formula_is_rejected() {
        let rules = retail_document("ruleset", &read("ruleset.json")).unwrap();
        let manifest: Value = serde_json::from_slice(&read(&format!("{MATCH}/offline-match-manifest.json"))).unwrap();
        let seed = digest_word(manifest["scenarioSeed"].as_str().unwrap()).unwrap();
        let text = String::from_utf8(read(&format!("{MATCH}/trace.jsonl"))).unwrap();
        // Change one swap output by one unit (no replay here: this exercises the second, independent computation).
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        let position = lines.iter().position(|line| line.contains("\"SWAP_EXECUTED\"")).unwrap();
        let mut record: Value = serde_json::from_str(&lines[position]).unwrap();
        let out: u128 = record["event"]["payload"]["amountOut"].as_str().unwrap().parse().unwrap();
        record["event"]["payload"]["amountOut"] = json!((out + 1).to_string());
        lines[position] = record.to_string();
        let error = derive(&rules, lines.join("\n").as_bytes(), Value::Null, seed, [0; 32]).unwrap_err();
        assert_eq!(error.code, "FILL_RECOMPUTATION_MISMATCH");
    }
}
