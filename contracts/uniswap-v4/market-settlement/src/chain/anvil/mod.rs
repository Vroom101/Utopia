//! Real settlement against a disposable Anvil on IPv4 loopback. The two signing keys
//! are the standard Anvil operator accounts. A local Cast process signs; Rust sends
//! only after the orchestrator has durably journaled the signed bytes.
mod rpc;
mod receipt;
pub mod governed;

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use agent_capital_identity::{self as identity, keccak256, word_address, word_u64};
use serde_json::{json, Value};

use super::abi::{self, AttemptAdmitted, AttemptView, OperationSettled, ShockApplied};
use crate::core::{addr_hex, hex32, typehashes, Address, DeploymentIdentity, MarketOperation, OpBody, OperationId, Pool, Reserves, Word};
use crate::manifest::word;
use crate::port::{ExecutionCall, Lookup, PortError, Preflight, RevertInfo, SettlementPort, ShockLog, SignedTx};
use crate::shocks::ShockSchedule;

use rpc::{Rpc, RpcError};

const LOCAL_CHAIN: u64 = 31337;
const SWAP_OPERATOR: &str = "0x3c44cdddb6a900fa2b585dd299e03d12fa4293bc";
const SHOCK_OPERATOR: &str = "0x90f79bf6eb2c4f870365e785982e1f101e93b906";
const MNEMONIC: &str = "test test test test test test test test test test test junk";
const GAS_LIMIT: u64 = 1_000_000;

/// Independent match authorization. Keep this separate from the deployment manifest and chain readback.
#[derive(Clone, Debug)]
pub struct AttemptAuthorization {
    pub authority: Address,
    pub season_id: Word,
    pub stage: u8,
    pub match_index: u32,
    pub attempt: u32,
    pub scenario_id: Word,
    pub ruleset_sha256: Word,
    pub first_turn: u32,
    pub authorization_ref: Word,
}

#[derive(Clone)]
pub struct AnvilPort {
    rpc: Rpc,
    cast: PathBuf,
    identity: DeploymentIdentity,
    schedule: ShockSchedule,
    genesis: Word,
    admission: Value,
    tracked: Arc<Mutex<Tracked>>,
    governance: Option<Arc<governed::GovernedConfig>>,
}

#[derive(Default)]
struct Tracked {
    operations: BTreeMap<OperationId, MarketOperation>,
    submissions: BTreeMap<OperationId, Vec<SignedTx>>,
    governed: BTreeMap<OperationId, Vec<governed::TrackedSubmission>>,
}

fn invalid(error: impl std::fmt::Display) -> PortError { PortError::Rejected(error.to_string()) }
fn layout(error: abi::DecodeError) -> PortError { invalid(format!("invalid EVM response: {error:?}")) }

fn quantity(value: &Value) -> Result<u64, PortError> {
    let hex = value.as_str().and_then(|s| s.strip_prefix("0x")).ok_or_else(|| invalid("expected hex quantity"))?;
    u64::from_str_radix(hex, 16).map_err(invalid)
}

fn data(value: &Value) -> Result<Vec<u8>, PortError> {
    hex::decode(value.as_str().and_then(|s| s.strip_prefix("0x")).ok_or_else(|| invalid("expected ABI data"))?).map_err(invalid)
}

fn topic(signature: &str) -> String { hex32(&keccak256(signature.as_bytes())) }
fn block_tag(block: u64) -> String { format!("0x{block:x}") }

fn calldata(signature: &str, words: &[Word]) -> Vec<u8> {
    let mut bytes = keccak256(signature.as_bytes())[..4].to_vec();
    bytes.extend(identity::encode(words));
    bytes
}

fn log_topics(log: &Value) -> Result<Vec<Word>, PortError> {
    log["topics"].as_array().ok_or_else(|| invalid("missing event topics"))?.iter()
        .map(|v| word(v, "topic").map_err(invalid)).collect()
}

fn position(log: &Value) -> Result<u64, PortError> {
    let block = quantity(&log["blockNumber"])?;
    let index = u32::try_from(quantity(&log["logIndex"])?).map_err(invalid)?;
    block.checked_mul(1_u64 << 32).and_then(|b| b.checked_add(index.into()))
        .ok_or_else(|| invalid("settlement position overflow"))
}

fn reverted(data: &[u8]) -> Option<String> {
    let selector = abi::revert_selector(data).ok()?;
    let names = ["Expired", "Unauthorized", "NotAdmitted", "BindingMismatch", "WrongHook",
        "WrongPool", "BadShockKey", "TurnBeforeFirstTurn", "StaleState", "ShockMismatch",
        "BadOrdinal", "NotExactInput", "BadPool", "BadSeat", "InsufficientBuffer",
        "TokenTransferFailed", "AmountMismatch", "SeatNotZero", "BufferConservation",
        "PARAMS", "QTY_CAP", "INPUT_CAP", "ZERO_OUTPUT", "OUTPUT_QTY_CAP", "RESERVE_BOUND",
        "SLIPPAGE", "DuplicateShock", "InvalidShockProof", "InvalidOperationIdentity",
        "OperationAlreadyConsumed", "SettlementMismatch"];
    Some(names.into_iter().find(|name| selector == keccak256(format!("{name}()").as_bytes())[..4])
        .map(str::to_string).unwrap_or_else(|| format!("0x{}", hex::encode(selector))))
}

impl AnvilPort {
    pub fn connect(
        port: u16, cast: PathBuf, expected: DeploymentIdentity, schedule: ShockSchedule,
        authorized: &AttemptAuthorization,
    ) -> Result<Self, PortError> {
        Self::connect_mode(port, cast, expected, schedule, authorized, None)
    }

    pub fn connect_governed(
        port: u16, cast: PathBuf, expected: DeploymentIdentity, schedule: ShockSchedule,
        authorized: &AttemptAuthorization, governance: governed::GovernedConfig,
    ) -> Result<Self, PortError> {
        Self::connect_mode(port, cast, expected, schedule, authorized, Some(Arc::new(governance)))
    }

    fn connect_mode(
        port: u16, cast: PathBuf, expected: DeploymentIdentity, schedule: ShockSchedule,
        authorized: &AttemptAuthorization, governance: Option<Arc<governed::GovernedConfig>>,
    ) -> Result<Self, PortError> {
        let ty = typehashes();
        let logical = identity::logical_match_id(&ty, &authorized.season_id, authorized.stage, authorized.match_index);
        let attempt = identity::attempt_id(&ty, &logical, authorized.attempt);
        if expected.chain_id != LOCAL_CHAIN || expected.authority != authorized.authority
            || expected.logical_match_id != logical || expected.attempt_id != attempt
            || expected.attempt != authorized.attempt || expected.first_turn != authorized.first_turn
            || expected.scenario_id != authorized.scenario_id || expected.ruleset_sha256 != authorized.ruleset_sha256
            || !expected.match_domain_is_derived()
            || governance.as_ref().map_or_else(|| addr_hex(&expected.swap_operator) != SWAP_OPERATOR,
                |config| config.adapter != expected.swap_operator)
            || addr_hex(&expected.shock_operator) != SHOCK_OPERATOR
            || !schedule.contains_turn(expected.first_turn)
        {
            return Err(invalid("deployment differs from the independently authorized local attempt"));
        }
        schedule.check_published_root(&expected, &expected.shock_schedule_root)
            .map_err(|error| invalid(format!("{error:?}")))?;
        let rpc = Rpc::new(port)?;
        let chain_id = quantity(&rpc.call("eth_chainId", json!([]))?)?;
        if chain_id != LOCAL_CHAIN { return Err(invalid(format!("expected chain 31337, got {chain_id}"))); }
        let genesis_block = rpc.call("eth_getBlockByNumber", json!(["0x0", false]))?;
        let genesis = word(&genesis_block["hash"], "genesis block").map_err(invalid)?;
        let mut this = Self { rpc, cast, identity: expected, schedule, genesis, admission: Value::Null,
            tracked: Arc::new(Mutex::new(Tracked::default())), governance };
        this.live_attempt()?;
        let logs = this.logs(this.identity.authority, json!([
            topic(AttemptAdmitted::SIGNATURE), hex32(&logical), hex32(&attempt)
        ]))?;
        let [log] = logs.as_slice() else { return Err(invalid("expected exactly one AttemptAdmitted log")); };
        let admission = AttemptAdmitted::decode(&log_topics(log)?, &data(&log["data"])?).map_err(layout)?;
        let digest = identity::binding::v2::binding_digest_v2(&admission.binding);
        if admission.authorization != authorized.authorization_ref || admission.digest != digest
            || digest != this.identity.deployment_record_digest() || &admission.binding != this.identity.binding()
        {
            return Err(invalid("live admission differs from the authorized V2 binding"));
        }
        let tx_hash = word(&log["transactionHash"], "admission transaction hash").map_err(invalid)?;
        let receipt = this.raw_receipt(&tx_hash)?;
        if quantity(&receipt["status"])? != 1 || receipt["blockHash"] != log["blockHash"]
            || !receipt["logs"].as_array().is_some_and(|logs| logs.iter().any(|row| {
                ["address", "topics", "data", "logIndex", "blockHash", "transactionHash"]
                    .into_iter().all(|key| row[key] == log[key])
            }))
        {
            return Err(invalid("admission receipt does not contain the successful event"));
        }
        let block = quantity(&receipt["blockNumber"])?;
        let canonical = this.rpc.call("eth_getBlockByNumber", json!([block_tag(block), false]))?;
        if canonical["hash"] != receipt["blockHash"] { return Err(invalid("noncanonical admission block")); }
        for (i, &account) in this.identity.seat_accounts().iter().enumerate() {
            let index = u8::try_from(i).map_err(invalid)?;
            let [decoded] = abi::words(&this.read(this.identity.router, "seatAccount(uint8)", &[word_u64(index.into())], "latest")?).map_err(layout)?;
            if decoded != word_address(&account) { return Err(invalid("live Seat registry differs from binding")); }
        }
        let audit = this.backing_at(&block_tag(block))?;
        for (pool, expected) in Pool::ALL.into_iter().zip(this.identity.genesis()) {
            if audit["reserves"][pool.name()] != expected.to_json() {
                return Err(invalid("live admission genesis reserves differ from the binding"));
            }
        }
        this.admission = json!({"chainId": chain_id, "chainViewId": hex32(&genesis),
            "bindingDigest": hex32(&digest), "admissionLog": log,
            "seats": this.identity.seat_accounts().iter().map(addr_hex).collect::<Vec<_>>()});
        if let Some(config) = &this.governance {
            this.admission["governance"] = this.validate_governance(config)?;
        }
        Ok(this)
    }

    pub fn identity(&self) -> &DeploymentIdentity { &self.identity }

    fn live_attempt(&self) -> Result<AttemptView, PortError> {
        let id = &self.identity;
        let view = AttemptView::decode(&self.read(id.authority, "attempt(bytes32)", &[id.attempt_id], "latest")?).map_err(layout)?;
        let [active] = abi::words(&self.read(id.authority, "activeAttemptId(bytes32)", &[id.logical_match_id], "latest")?).map_err(layout)?;
        if view.status != 1 || active != id.attempt_id || view.chain_id != LOCAL_CHAIN
            || view.attempt != id.attempt || view.first_turn != id.first_turn
            || view.logical_match_id != id.logical_match_id || view.binding_digest != id.deployment_record_digest()
            || view.raw_pool_id != id.pool(Pool::Raw).pool_id
            || (view.router, view.hook, view.vault, view.controller, view.pool_manager, view.swap_operator, view.shock_operator)
                != (id.router, id.hook, id.vault, id.controller, id.pool_manager, id.swap_operator, id.shock_operator)
        {
            return Err(invalid("attempt is missing, inactive, fenced or differs from the authorized binding"));
        }
        Ok(view)
    }

    fn read(&self, to: Address, signature: &str, words: &[Word], block: &str) -> Result<Vec<u8>, PortError> {
        let result = self.rpc.call("eth_call", json!([
            {"to": addr_hex(&to), "data": format!("0x{}", hex::encode(calldata(signature, words)))}, block
        ]))?;
        data(&result)
    }

    fn amount_at(&self, to: Address, signature: &str, words: &[Word], block: &str) -> Result<u128, PortError> {
        let [result] = abi::words(&self.read(to, signature, words, block)?).map_err(layout)?;
        abi::amount(result).map_err(layout)
    }

    fn reserves_at(&self, pool: Pool, block: &str) -> Result<Reserves, PortError> {
        let [qty, mgc] = abi::words(&self.read(self.identity.hook, "reserves(bytes32)", &[self.identity.pool(pool).pool_id], block)?)
            .map_err(layout)?;
        Ok(Reserves { qty: abi::amount(qty).map_err(layout)?, mgc: abi::amount(mgc).map_err(layout)? })
    }

    fn logs(&self, contract: Address, topics: Value) -> Result<Vec<Value>, PortError> {
        let rows = self.rpc.call("eth_getLogs", json!([{
            "address": addr_hex(&contract), "fromBlock": "0x0", "toBlock": "latest", "topics": topics
        }]))?;
        rows.as_array().cloned().ok_or_else(|| invalid("RPC logs response is not an array"))
    }

    /// Balance and claim reconciliation at the latest block. Returned decimal strings preserve u128.
    pub fn backing(&self) -> Result<Value, PortError> { self.backing_at(&block_tag(self.head_block()?)) }

    fn backing_at(&self, block: &str) -> Result<Value, PortError> {
        let id = &self.identity;
        let raw = self.reserves_at(Pool::Raw, block)?;
        let part = self.reserves_at(Pool::Part, block)?;
        let gc = raw.mgc.checked_add(part.mgc).ok_or_else(|| invalid("market GC backing overflow"))?;
        let mut assets = serde_json::Map::new();
        for (name, token, book, total) in [
            ("GC", id.gc, gc, id.gc_supply), ("RAW", id.raw, raw.qty, identity::binding::v2::RAW_SUPPLY),
            ("PART", id.part, part.qty, identity::binding::v2::PART_SUPPLY)
        ] {
            let balance = |account| self.amount_at(token, "balanceOf(address)", &[word_address(&account)], block);
            let manager = balance(id.pool_manager)?;
            let vault = balance(id.vault)?;
            let hook = balance(id.hook)?;
            let controller = balance(id.controller)?;
            let supply = self.amount_at(token, "totalSupply()", &[], block)?;
            let claims = self.amount_at(id.pool_manager, "balanceOf(address,uint256)",
                &[word_address(&id.hook), word_address(&token)], block)?;
            let seats = id.seat_accounts().iter().map(|&account| balance(account))
                .collect::<Result<Vec<_>, _>>()?;
            if manager != book || claims != book || supply != total || manager.checked_add(vault) != Some(supply)
                || hook != 0 || controller != 0 || seats.iter().any(|&seat| seat != 0)
            {
                return Err(invalid(format!("{name} ERC-20 balances and ERC-6909 claims do not reconcile")));
            }
            assets.insert(name.into(), json!({"manager": manager.to_string(), "vault": vault.to_string(),
                "hook": hook.to_string(), "controller": controller.to_string(), "supply": supply.to_string(),
                "seats": seats.iter().map(u128::to_string).collect::<Vec<_>>(), "hookClaims": claims.to_string()}));
        }
        Ok(json!({"reserves": {"RAW": raw.to_json(), "PART": part.to_json()},
            "marketGcBacking": gc.to_string(), "assets": assets}))
    }

    fn raw_receipt(&self, hash: &Word) -> Result<Value, PortError> {
        Ok(self.rpc.call("eth_getTransactionReceipt", json!([hex32(hash)]))?)
    }

    /// The original receipt, pre/post market reserves, balances and claims used for independent audit.
    pub fn operation_evidence(&self, id: &OperationId) -> Result<Value, PortError> {
        let Lookup::Confirmed(receipt) = self.lookup(id)? else { return Err(invalid("no verified settlement receipt")); };
        let crate::core::Provenance::Chain(chain) = receipt.provenance() else { return Err(invalid("missing chain provenance")); };
        let block = chain.block_number();
        let tx_hash = chain.tx_hash();
        let rpc_receipt = self.raw_receipt(tx_hash)?;
        Ok(json!({"classification": "CONFIRMED_SUCCESS", "logicalKey": id.hex(),
            "payloadCommitment": hex32(&receipt.payload_commitment), "ordinal": receipt.metadata.ordinal.to_string(),
            "txHash": hex32(tx_hash), "receiptStatus": rpc_receipt["status"], "receipt": rpc_receipt,
            "events": rpc_receipt["logs"], "pre": self.backing_at(&block_tag(block - 1))?,
            "post": self.backing_at(&block_tag(block))?}))
    }

    fn transaction_count(&self, signer: Address, block: &str) -> Result<u64, PortError> {
        quantity(&self.rpc.call("eth_getTransactionCount", json!([addr_hex(&signer), block]))?)
    }

    fn known_transactions(&self, id: &OperationId) -> Result<Lookup, PortError> {
        let known = self.tracked.lock().expect("Anvil tracking lock").submissions.get(id).cloned().unwrap_or_default();
        let mut failure = None;
        let mut unresolved = false;
        for tx in known.iter().rev() {
            let receipt = self.raw_receipt(&tx.tx_hash)?;
            if receipt.is_null() {
                let transaction = self.rpc.call("eth_getTransactionByHash", json!([hex32(&tx.tx_hash)]))?;
                if !transaction.is_null() {
                    if transaction["blockHash"].is_null() { return Ok(Lookup::Pending); }
                    return Ok(Lookup::Inconsistent("mined transaction without receipt".into()));
                }
                if self.transaction_count(tx.signer, "latest")? <= tx.nonce { unresolved = true; }
            } else if quantity(&receipt["status"])? == 0 {
                if failure.is_none() {
                    let trace = self.rpc.call("debug_traceTransaction", json!([hex32(&tx.tx_hash),
                        {"disableStorage": true, "disableStack": true, "enableMemory": false}]))?;
                    let output = trace["returnValue"].as_str().unwrap_or("");
                    let selector = reverted(&hex::decode(output.strip_prefix("0x").unwrap_or(output)).map_err(invalid)?);
                    failure = Some(RevertInfo { tx_hash: Some(tx.tx_hash), selector, proven_not_executable: true });
                }
            } else {
                return Ok(Lookup::Inconsistent("successful submission without settlement evidence".into()));
            }
        }
        if unresolved || known.is_empty() { return Ok(Lookup::NotSeen); }
        Ok(Lookup::Reverted(failure.unwrap_or(RevertInfo {
            tx_hash: None, selector: None, proven_not_executable: true,
        })))
    }
}

impl SettlementPort for AnvilPort {
    fn governs_swaps(&self) -> bool { self.governance.is_some() }

    fn governed_request(&self, op: &MarketOperation) -> Result<crate::port::governed::SwapRequest, PortError> {
        self.swap_request(op)
    }

    fn prepare_governed(&self, op: &MarketOperation, request: &crate::port::governed::SwapRequest, deadline: u64)
        -> Result<crate::port::governed::GovernedSubmission, PortError>
    {
        self.prepare_account_swap(op, request, deadline)
    }

    fn track_governed_submission(&self, id: &OperationId, tx: &SignedTx, body: &Value) -> Result<(), PortError> {
        self.track_account_swap(id, tx, body)
    }

    fn governed_outcome(&self, op: &MarketOperation) -> Result<crate::port::governed::GovernedOutcome, PortError> {
        self.account_swap_outcome(op)
    }

    fn validate_identity(&self, id: &DeploymentIdentity) -> Result<(), PortError> {
        if id.binding() != self.identity.binding() || id.seat_accounts() != self.identity.seat_accounts() {
            return Err(invalid("journal identity differs from the verified deployment"));
        }
        self.live_attempt()?;
        if self.chain_view_id()? != self.genesis { return Err(invalid("Anvil genesis changed")); }
        Ok(())
    }

    fn identity_evidence(&self) -> Option<Value> { Some(self.admission.clone()) }

    fn track_operation(&self, op: &MarketOperation) -> Result<(), PortError> {
        let mut tracked = self.tracked.lock().expect("Anvil tracking lock");
        if let Some(old) = tracked.operations.get(&op.id) {
            if old != op { return Err(invalid("operation changed after tracking")); }
        } else {
            tracked.operations.insert(op.id, op.clone());
        }
        Ok(())
    }

    fn track_submission(&self, id: &OperationId, tx: &SignedTx) -> Result<(), PortError> {
        if tx.chain_view_id != self.genesis || tx.tx_hash != keccak256(&tx.raw_tx) {
            return Err(invalid("journal submission has a different chain view or invalid transaction hash"));
        }
        let mut tracked = self.tracked.lock().expect("Anvil tracking lock");
        let submitted = tracked.submissions.entry(*id).or_default();
        if !submitted.contains(tx) { submitted.push(tx.clone()); }
        Ok(())
    }

    fn has_mined_submission(&self, id: &OperationId, ordinal: u64) -> Result<bool, PortError> {
        let transactions = self.tracked.lock().expect("Anvil tracking lock").submissions.get(id).cloned().unwrap_or_default();
        for tx in transactions {
            let receipt = self.raw_receipt(&tx.tx_hash)?;
            if receipt.is_null() || quantity(&receipt["status"])? != 1 { continue; }
            let block = quantity(&receipt["blockNumber"])?;
            let canonical = self.rpc.call("eth_getBlockByNumber", json!([block_tag(block), false]))?;
            if canonical["hash"] != receipt["blockHash"] || receipt["transactionHash"] != hex32(&tx.tx_hash) {
                continue;
            }
            let Some(logs) = receipt["logs"].as_array() else { continue; };
            for log in logs {
                if log["address"] != addr_hex(&self.identity.vault) { continue; }
                let topics = log_topics(log)?;
                let bytes = data(&log["data"])?;
                if abi::Settled::decode(&topics, &bytes).is_ok_and(|e| e.logical_key == *id && e.ordinal == ordinal)
                    || abi::ShockOrdinalConsumed::decode(&topics, &bytes).is_ok_and(|e| e.logical_key == *id && e.ordinal == ordinal)
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn chain_view_id(&self) -> Result<Word, PortError> {
        if quantity(&self.rpc.call("eth_chainId", json!([]))?)? != LOCAL_CHAIN {
            return Err(invalid("Anvil chain id changed"));
        }
        let block = self.rpc.call("eth_getBlockByNumber", json!(["0x0", false]))?;
        word(&block["hash"], "genesis block").map_err(invalid)
    }

    fn last_ordinal(&self) -> Result<u64, PortError> {
        let [value] = abi::words(&self.read(self.identity.vault, "lastOrdinal()", &[], "latest")?).map_err(layout)?;
        abi::uint64(value).map_err(layout)
    }

    fn head_block(&self) -> Result<u64, PortError> { quantity(&self.rpc.call("eth_blockNumber", json!([]))?) }
    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> { self.reserves_at(pool, "latest") }

    fn preflight(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<Preflight, PortError> {
        if self.governs_swaps() && !op.is_shock() { return Err(invalid("governed swaps require an Account preflight")); }
        self.validate_identity(&self.identity)?;
        let response = self.rpc.call("eth_call", json!([{"from": addr_hex(&call.operator),
            "to": addr_hex(&call.authority), "data": format!("0x{}", hex::encode(&call.calldata))}, "latest"]));
        let bytes = match response {
            Ok(value) => data(&value)?,
            Err(RpcError::Remote(error)) => {
                if let Ok(revert_bytes) = data(&error["data"]) {
                    return Ok(Preflight::Reverted { selector: reverted(&revert_bytes).unwrap_or_else(|| "UnknownRevert".into()) });
                }
                return Err(RpcError::Remote(error).into());
            }
            Err(error) => return Err(error.into()),
        };
        if let OpBody::Swap(swap) = &op.body {
            let [input, output] = abi::words(&bytes).map_err(layout)?;
            if (abi::amount(input).map_err(layout)?, abi::amount(output).map_err(layout)?) != (swap.amount_in, swap.expected_out) {
                return Ok(Preflight::Differs("executeSwap return values differ from the Engine".into()));
            }
        } else if !bytes.is_empty() {
            return Ok(Preflight::Differs("executeShock returned unexpected data".into()));
        }
        Ok(Preflight::Agrees)
    }

    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> {
        if self.governs_swaps() && !op.is_shock() { return Err(invalid("governed swaps require Account signing")); }
        self.validate_identity(&self.identity)?;
        if ExecutionCall::for_operation(&self.identity, &self.schedule, op, call.deadline_block)? != *call {
            return Err(invalid("refusing to sign altered calldata"));
        }
        let index = if op.is_shock() { "3" } else { "2" };
        let nonce = self.transaction_count(call.operator, "pending")?;
        let fee = u128::from(quantity(&self.rpc.call("eth_gasPrice", json!([]))?)?);
        let output = Command::new(&self.cast).args(["mktx", &addr_hex(&call.authority),
            &format!("0x{}", hex::encode(&call.calldata)), "--rpc-url", &format!("http://{}", self.rpc.address),
            "--chain", "31337", "--legacy", "--nonce", &nonce.to_string(), "--gas-limit", &GAS_LIMIT.to_string(),
            "--gas-price", &fee.to_string(), "--mnemonic", MNEMONIC, "--mnemonic-index", index])
            .output().map_err(|e| PortError::Unavailable(format!("failed to start Cast signer: {e}")))?;
        if !output.status.success() {
            return Err(PortError::Unavailable(format!("Cast signer exited {}: {}", output.status,
                String::from_utf8_lossy(&output.stderr).trim())));
        }
        let raw_tx = data(&json!(String::from_utf8_lossy(&output.stdout).trim()))?;
        if raw_tx.is_empty() { return Err(invalid("Cast returned empty signed bytes")); }
        Ok(SignedTx { signer: call.operator, nonce, tx_hash: keccak256(&raw_tx), raw_tx,
            max_fee_per_gas: fee, gas_limit: GAS_LIMIT, deadline_block: call.deadline_block,
            chain_view_id: self.genesis })
    }

    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> {
        if self.governs_swaps() && !op.is_shock() && !self.has_tracked_account_swap(&op.id, tx) {
            return Err(invalid("governed transaction is missing durable Account correlation"));
        }
        self.track_submission(&op.id, tx)?;
        let submitted = self.rpc.call("eth_sendRawTransaction", json!([format!("0x{}", hex::encode(&tx.raw_tx))]))?;
        if word(&submitted, "sent hash").map_err(invalid)? != tx.tx_hash { return Err(invalid("RPC returned a different transaction hash")); }
        Ok(())
    }

    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> {
        if self.governs_swaps() {
            let op = self.tracked.lock().expect("Anvil tracking lock").operations.get(id).cloned();
            if let Some(op) = op.filter(|op| !op.is_shock()) {
                use crate::port::governed::GovernedOutcome;
                return Ok(match self.governed_outcome(&op)? {
                    GovernedOutcome::Unseen => Lookup::NotSeen,
                    GovernedOutcome::Confirmed { receipt, .. } => Lookup::Confirmed(receipt),
                    _ => Lookup::Pending,
                });
            }
        }
        let hook = self.identity.hook;
        let consumed = self.amount_at(hook, "consumed(bytes32)", &[id.0], "latest")?;
        let swaps = self.logs(hook, json!([topic(OperationSettled::SIGNATURE), id.hex()]))?;
        let shocks = self.logs(hook, json!([topic(ShockApplied::SIGNATURE), null, id.hex()]))?;
        match (consumed, swaps.as_slice(), shocks.as_slice()) {
            (0, [], []) => self.known_transactions(id),
            (1, [log], []) | (1, [], [log]) => {
                let op = self.tracked.lock().expect("Anvil tracking lock").operations.get(id).cloned();
                let Some(op) = op else { return Ok(Lookup::Inconsistent("consumed operation is absent from the plan".into())); };
                self.settlement_receipt(&op, log)
            }
            _ => Ok(Lookup::Inconsistent("consumed flag and settlement logs disagree".into())),
        }
    }

    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> {
        self.logs(self.identity.hook, json!([topic(ShockApplied::SIGNATURE)]))?.into_iter().filter_map(|log| {
            let result = (|| {
                let decoded = ShockApplied::decode(&log_topics(&log)?, &data(&log["data"])?).map_err(layout)?;
                if decoded.pool_id != self.identity.pool(Pool::Raw).pool_id { return Err(invalid("shock on a foreign pool")); }
                Ok(ShockLog { turn: decoded.turn, inject: decoded.inject,
                    magnitude_percent: u64::try_from(decoded.magnitude_percent).map_err(invalid)?,
                    requested: decoded.requested_qty, realized: decoded.realized_qty,
                    previous_qty: decoded.previous_qty, new_qty: decoded.new_qty, position: position(&log)? })
            })();
            if result.as_ref().is_ok_and(|log| !turns.contains(&log.turn)) { None } else { Some(result) }
        }).collect()
    }
}
