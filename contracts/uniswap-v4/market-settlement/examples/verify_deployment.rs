use std::error::Error;

use market_settlement::canon::hex32;
use market_settlement::chain::abi::AttemptView;
use market_settlement::core::{DeploymentIdentity, Pool, ScheduledShock};
use market_settlement::manifest::{decimal, deployment, word};
use market_settlement::engine_start::EngineStart;
use market_settlement::shocks::ShockSchedule;
use serde_json::Value;

fn validate_input(input: &Value, history_path: Option<&String>) -> Result<(), Box<dyn Error>> {
    let chain_id: u64 = decimal(&input["chainId"], "chainId")?;
    if chain_id != 31337 {
        return Err("expected local chain 31337".into());
    }
    let turns: u32 = decimal(&input["scenarioTurns"], "scenarioTurns")?;
    let seat_count: u8 = decimal(&input["seatCount"], "seatCount")?;
    if !(1..=16).contains(&seat_count) {
        return Err("seat count outside 1..=16".into());
    }
    let shocks = input["shockTurns"].as_array().ok_or("missing shock turns")?;
    let directions = input["shockInject"].as_array().ok_or("missing shock directions")?;
    let magnitudes = input["shockMagnitudePercent"].as_array().ok_or("missing shock magnitudes")?;
    if shocks.len() != directions.len() || shocks.len() != magnitudes.len() {
        return Err("shock array lengths differ".into());
    }
    let entries = shocks.iter().zip(directions).zip(magnitudes).map(|((turn, inject), magnitude)| {
        Ok::<_, String>((decimal(turn, "shock Turn")?, ScheduledShock {
            inject: inject.as_bool().ok_or("bad shock direction")?,
            magnitude_percent: decimal(magnitude, "shock magnitude")?,
        }))
    }).collect::<Result<Vec<_>, _>>()?;
    let schedule = ShockSchedule::from_entries(turns, entries).map_err(|e| format!("{e:?}"))?;
    let mut history: Vec<Value> = match history_path {
        Some(path) => serde_json::from_slice(&std::fs::read(path)?)?,
        None => vec![market_settlement::fixtures::p20_genesis_request()?],
    };
    let first = history.pop().ok_or("missing first Turn request")?;
    if first["prevState"]["seats"].as_array().map(Vec::len) != Some(usize::from(seat_count)) {
        return Err("seat count differs from verified Engine state".into());
    }

    // Only pre-deployment fields are relevant to EngineStart. Solidity verifies the real
    // schedule commitment after the RAW token address is known and before calling admit.
    let (mut b, seats) = market_settlement::fixtures::test_binding(usize::from(seat_count));
    b.chain_id = chain_id;
    b.first_turn = decimal(&input["firstTurn"], "firstTurn")?;
    b.scenario_id = word(&input["scenarioId"], "scenarioId")?;
    b.ruleset_sha256 = word(&input["rulesetSha256"], "rulesetSha256")?;
    b.raw_genesis_qty = decimal(&input["rawQty"], "rawQty")?;
    b.raw_genesis_mgc = decimal(&input["rawMgc"], "rawMgc")?;
    b.part_genesis_qty = decimal(&input["partQty"], "partQty")?;
    b.part_genesis_mgc = decimal(&input["partMgc"], "partMgc")?;
    b.gc_supply = decimal(&input["gcSupply"], "gcSupply")?;
    let provisional = DeploymentIdentity::new(b.clone(), seats.clone()).map_err(|e| e.to_string())?;
    b.shock_schedule_root = schedule.commitment(&provisional);
    let id = DeploymentIdentity::new(b, seats).map_err(|e| e.to_string())?;
    let range = decimal(&input["authorizedFirstTurn"], "authorizedFirstTurn")?..=
        decimal(&input["authorizedLastTurn"], "authorizedLastTurn")?;
    EngineStart::verify(&id, &schedule, range, &history, &first)?;
    println!("verified Engine start at Turn {}", id.first_turn);
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode, path, ..] if mode == "preflight" => {
            let input = serde_json::from_slice(&std::fs::read(path)?)?;
            validate_input(&input, args.get(2))
        }
        [path, raw_attempt] => {
            let manifest = serde_json::from_slice(&std::fs::read(path)?)?;
            let id = deployment(&manifest)?;
            let return_bytes = hex::decode(raw_attempt.strip_prefix("0x").ok_or("missing ABI hex prefix")?)?;
            let view = AttemptView::decode(&return_bytes).map_err(|e| format!("{e:?}"))?;
            if view.status != 1 || view.chain_id != id.chain_id || view.first_turn != id.first_turn
                || view.attempt != id.attempt || view.logical_match_id != id.logical_match_id
                || view.raw_pool_id != id.pool(Pool::Raw).pool_id
                || word(&manifest["rawPool"]["poolId"], "RAW pool id")? != view.raw_pool_id
                || word(&manifest["partPool"]["poolId"], "PART pool id")? != id.pool(Pool::Part).pool_id
                || (view.router, view.hook, view.vault, view.controller, view.pool_manager,
                    view.swap_operator, view.shock_operator) != (id.router, id.hook, id.vault, id.controller,
                    id.pool_manager, id.swap_operator, id.shock_operator)
                || view.binding_digest != id.deployment_record_digest()
                || view.binding_digest != word(&manifest["bindingDigest"], "manifest digest")?
                || id.attempt_id != word(&manifest["attemptId"], "manifest attemptId")?
            {
                return Err("on-chain attempt differs from the manifest or Rust V2 binding digest".into());
            }
            println!("identity-rs V2 digest = on-chain bindingDigest = {}", hex32(&view.binding_digest));
            Ok(())
        }
        _ => Err("usage: verify_deployment preflight INPUT [HISTORY] | MANIFEST CAST_RETURN_HEX".into()),
    }
}
