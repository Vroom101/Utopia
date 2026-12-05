//! Checked JSON boundaries for deployment manifests and transaction metadata.
use serde_json::Value;

use crate::canon::{parse_hex20, parse_hex32};
use crate::core::{Address, BindingV2, DeploymentIdentity, Word};

pub fn decimal<T: std::str::FromStr>(value: &Value, field: &str) -> Result<T, String> {
    if let Some(text) = value.as_str() {
        return text.parse().map_err(|_| format!("out-of-range decimal {field}"));
    }
    value.as_u64().and_then(|n| n.to_string().parse().ok()).ok_or_else(|| format!("out-of-range decimal {field}"))
}

pub fn word(value: &Value, field: &str) -> Result<Word, String> {
    value.as_str().and_then(parse_hex32).ok_or_else(|| format!("bad bytes32 {field}"))
}

pub fn address(value: &Value, field: &str) -> Result<Address, String> {
    value.as_str().and_then(parse_hex20).ok_or_else(|| format!("bad address {field}"))
}

pub fn deployment(manifest: &Value) -> Result<DeploymentIdentity, String> {
    let b = &manifest["binding"];
    let word = |name: &str| word(&b[name], name);
    let address_at = |name: &str| address(&b[name], name);
    let seats = manifest["seats"].as_array().ok_or("missing Seat accounts")?.iter()
        .map(|value| address(value, "Seat account")).collect::<Result<Vec<_>, _>>()?;
    let binding = BindingV2 {
        logical_match_id: word("logicalMatchId")?,
        attempt: decimal(&b["attempt"], "attempt")?,
        attempt_id: word("attemptId")?,
        scenario_id: word("scenarioId")?,
        ruleset_sha256: word("rulesetSha256")?,
        chain_id: decimal(&b["chainId"], "chainId")?,
        match_domain: word("matchDomain")?,
        first_turn: decimal(&b["firstTurn"], "firstTurn")?,
        pool_manager: address_at("poolManager")?,
        hook: address_at("hook")?,
        router: address_at("router")?,
        gc: address_at("gc")?,
        raw: address_at("raw")?,
        part: address_at("part")?,
        vault: address_at("vault")?,
        controller: address_at("controller")?,
        authority: address_at("authority")?,
        swap_operator: address_at("swapOperator")?,
        shock_operator: address_at("shockOperator")?,
        shock_schedule_root: word("shockScheduleRoot")?,
        seats_hash: word("seatsHash")?,
        routes_hash: word("routesHash")?,
        raw_genesis_qty: decimal(&b["rawGenesisQty"], "rawGenesisQty")?,
        raw_genesis_mgc: decimal(&b["rawGenesisMgc"], "rawGenesisMgc")?,
        part_genesis_qty: decimal(&b["partGenesisQty"], "partGenesisQty")?,
        part_genesis_mgc: decimal(&b["partGenesisMgc"], "partGenesisMgc")?,
        gc_supply: decimal(&b["gcSupply"], "gcSupply")?,
    };
    DeploymentIdentity::new(binding, seats).map_err(|e| e.to_string())
}

