//! Optional real-chain smoke step driven by Run-GovernedSmoke.ps1.
use std::{env, fs, path::PathBuf, thread, time::{Duration, Instant}};

use agent_capital_identity::keccak256;
use market_settlement::chain::anvil::governed::{BasicAccountAbi, EpochReadback, GovernedConfig, GovernedSeat, Keystore};
use market_settlement::chain::anvil::{AnvilPort, AttemptAuthorization};
use market_settlement::core::{derive_operations_from, hex32, verify_receipt};
use market_settlement::manifest::{address, deployment, word};
use market_settlement::port::governed::{account_signing_digest, AdapterAbi, GovernedOutcome, MarketMethod};
use market_settlement::port::{PortError, SettlementPort, SignedTx};
use market_settlement::shocks::ShockSchedule;
use serde_json::{json, Value};

use crate::common::{collected, plan_of, swap_intent, swapped};

fn read(path: PathBuf) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn decimal<T: std::str::FromStr>(value: &Value) -> T {
    value.as_str().unwrap().parse().ok().expect("decimal ABI value")
}

fn selector(signature: &str) -> [u8; 4] {
    keccak256(signature.as_bytes())[..4].try_into().unwrap()
}

fn dev_actor(index: usize) -> Keystore {
    // The smoke Cast stand-in recognizes these labels and derives public Anvil dev keys in memory.
    Keystore { path: PathBuf::from(format!("anvil-dev-{index}")), password_env: None }
}

#[test]
#[ignore = "Run with the isolated deployment and signed envelopes from Run-GovernedSmoke.ps1"]
fn live_canonical_account() {
    let run = PathBuf::from(env::var_os("PARTICLECS_EVIDENCE_DIR").expect("smoke run directory"));
    let package = run.join("fixture/integrations/particlecs");
    let rpc = env::var("PARTICLECS_RPC_URL").unwrap();
    let port = rpc.strip_prefix("http://127.0.0.1:").unwrap().parse().unwrap();
    let probe = read(run.join("rust-request.json"));
    let admitted = read(run.join("deployment.json"));
    let identity = deployment(&admitted["binding"]).unwrap();
    let auth_ref = &admitted["authorizationReference"];
    let authorized = AttemptAuthorization { authority: identity.authority,
        season_id: word(&auth_ref["seasonId"], "seasonId").unwrap(), stage: auth_ref["stage"].as_u64().unwrap() as u8,
        match_index: auth_ref["matchIndex"].as_u64().unwrap() as u32, attempt: 0,
        scenario_id: identity.scenario_id, ruleset_sha256: identity.ruleset_sha256, first_turn: identity.first_turn,
        authorization_ref: word(&auth_ref["authorization"], "authorization").unwrap() };
    let abi = read(package.join("node_modules/@bloxchain/contracts/artifacts/BasicAccount.json"));
    let config = GovernedConfig { adapter: identity.swap_operator,
        adapter_code_hash: word(&admitted["adapterCodeHash"], "adapterCodeHash").unwrap(),
        adapter_abi: AdapterAbi::CanonicalCandidate,
        epoch_readback: Some(EpochReadback { current_epoch: selector("currentEpoch()"),
            current_signer: selector("activeSigner()"), revoked: selector("epochRevoked(uint64)") }),
        engine: address(&admitted["engine"], "engine").unwrap(), engine_key: dev_actor(5),
        broadcaster: address(&probe["signed"]["broadcaster"], "broadcaster").unwrap(), broadcaster_key: dev_actor(1),
        seats: probe["agents"].as_array().unwrap().iter().enumerate().map(|(seat, agent)| GovernedSeat {
            agent_id: agent["agentId"].as_str().unwrap().to_string(),
            account: address(&agent["account"], "account").unwrap(),
            account_code_hash: word(&agent["codeHash"], "codeHash").unwrap(),
            operator: address(&agent["operator"], "operator").unwrap(), operator_key: dev_actor(16 + seat),
        }).collect(), account_abi: BasicAccountAbi::from_artifact(&abi, 3).unwrap() };
    let port = AnvilPort::connect_governed(port, package.join("cast-dev.cmd"), identity.clone(),
        ShockSchedule::from_entries(60, []).unwrap(), &authorized, config.clone()).unwrap();

    let signed = &probe["signed"];
    let authorization = &signed["authorization"];
    let op = &authorization["op"];
    let swap = &op["swap"];
    let expected_out: u128 = decimal(&op["expectedAmountOut"]);
    let actual_out: u128 = decimal(&probe["actualOutput"]);
    let amount_in: u128 = decimal(&op["expectedAmountIn"]);
    let prev_qty: u128 = decimal(&op["expectedPrevQty"]);
    let prev_mgc: u128 = decimal(&op["expectedPrevMgc"]);
    let intent_index = swap["intentIndex"].as_u64().unwrap() as usize;
    let turn = swap["turn"].as_u64().unwrap() as u32;
    let ordinal: u64 = decimal(&op["ordinal"]);
    let deadline = decimal(&op["deadlineBlock"]);
    let plan = plan_of(turn, vec![
        collected(1, 0, intent_index, swap_intent("RAW", "buy", amount_in, actual_out)),
        swapped(2, 0, intent_index, "RAW", "buy", amount_in, expected_out,
            (prev_qty, prev_mgc), (prev_qty - expected_out, prev_mgc + amount_in)),
    ]);
    let [operation] = derive_operations_from(&plan, None, &identity, ordinal - 1, prev_mgc)
        .unwrap().try_into().expect("one smoke operation");
    assert_eq!(operation.id.hex(), swap["logicalKey"]);
    assert_eq!(hex32(&operation.payload_commitment), swap["payloadCommitment"]);
    let request = port.governed_request(&operation).unwrap();
    assert_eq!(hex32(&request.digest()), signed["requestDigest"]);
    assert_eq!(hex32(&request.authorization_digest(deadline, 1)), signed["authorizationDigest"]);

    let should_fail = probe["shouldFail"].as_bool().unwrap();
    let message = word(&signed["accountMetaDigest"], "accountMetaDigest").unwrap();
    let preparation = match port.prepare_governed(&operation, &request, deadline) {
        Ok(prepared) if !should_fail => {
            assert_eq!(prepared.authorization["authorizationDigest"], signed["authorizationDigest"]);
            assert_eq!(prepared.account_meta["adapterCalldata"], signed["adapterCalldata"]);
            assert_eq!(prepared.account_meta["signedBytes"], signed["accountCalldata"]);
            json!("Rust independently prepared the same signed BasicAccount calldata")
        }
        Err(PortError::Rejected(reason)) if should_fail && reason.contains("0x55e97b0d") => {
            json!({"intentionalMismatchRejectedByRustPreflight": reason})
        }
        Err(PortError::Rejected(reason)) if !should_fail && reason.contains("0x2adfdc30") => {
            json!({"rustPreparation": "BLOXCHAIN_INVALID_SIGNATURE", "rawAccountDigest": hex32(&message),
                "rustAccountSigningDigest": hex32(&account_signing_digest(message)), "details": reason})
        }
        result => panic!("unexpected Rust preparation result: {result:?}"),
    };

    // The adversarial authorization must pass through the real Account handler to expose FAILED=6.
    // Its valid SDK envelope bypasses the Rust preparation preflight, and the same broadcast and
    // reconciliation methods observe both live cases. The driver persisted exact SDK bytes first.
    let serialized = &probe["outer"];
    let tx = SignedTx { signer: config.broadcaster, nonce: serialized["nonce"].as_u64().unwrap(),
        tx_hash: word(&signed["outerTransactionHash"], "outerTransactionHash").unwrap(),
        raw_tx: hex::decode(signed["rawTransaction"].as_str().unwrap().strip_prefix("0x").unwrap()).unwrap(),
        max_fee_per_gas: decimal(&serialized["maxFeePerGas"]), gas_limit: decimal(&serialized["gas"]),
        deadline_block: deadline, chain_view_id: port.chain_view_id().unwrap() };
    let epoch = &authorization["signerEpoch"];
    let body = json!({"authorization": {"scheme": "EngineSwapAuthorizationV1", "abi": "ABI_PENDING",
        "requestDigest": signed["requestDigest"], "authorizationDigest": signed["authorizationDigest"], "signerEpoch": epoch,
        "signature": signed["engineSignature"], "deadlineBlock": op["deadlineBlock"]}, "accountMeta": {
        "account": authorization["governedAccount"].as_str().unwrap().to_lowercase(),
        "operator": probe["agents"][0]["operator"].as_str().unwrap().to_lowercase(),
        "target": market_settlement::core::addr_hex(&config.adapter),
        "nonce": signed["accountSignerNonce"], "digest": hex32(&message),
        "selector": "0x749d5dce", "operationType": hex32(&MarketMethod::BuyRaw.operation_type()),
        "adapterCalldata": signed["adapterCalldata"], "signedBytes": signed["accountCalldata"]}});
    port.track_governed_submission(&operation.id, &tx, &body).unwrap();
    let previous_block = port.head_block().unwrap();
    port.broadcast(&tx, &operation).unwrap();
    // A returned submission hash can precede mining. The isolated node has only this pending transaction.
    let receipt_timeout = Instant::now() + Duration::from_secs(10);
    while port.head_block().unwrap() == previous_block {
        assert!(Instant::now() < receipt_timeout, "Anvil did not mine the submitted governed transaction");
        thread::sleep(Duration::from_millis(100));
    }
    let outcome = match port.governed_outcome(&operation).unwrap() {
        GovernedOutcome::Confirmed { receipt, evidence } if !should_fail => {
            verify_receipt(&operation, receipt).unwrap();
            assert_eq!(evidence["status"], 5);
            evidence
        }
        GovernedOutcome::Failed { tx_hash, evidence, selector } if should_fail => {
            assert_eq!(tx_hash, tx.tx_hash);
            assert_eq!(selector.as_deref(), Some("AmountMismatch"));
            assert_eq!(evidence["status"], 6);
            assert_eq!(evidence["result"], "0x55e97b0d");
            evidence
        }
        outcome => panic!("unexpected Rust governed outcome: {outcome:?}"),
    };
    let label = if should_fail { "amount-mismatch" } else { "canonical-settlement" };
    fs::write(run.join(format!("rust-{label}.json")), serde_json::to_vec_pretty(&json!({
        "preparation": preparation, "outcome": outcome,
    })).unwrap()).unwrap();
}
