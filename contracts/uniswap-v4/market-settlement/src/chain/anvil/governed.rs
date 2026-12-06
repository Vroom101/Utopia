//! Local governed Anvil transport using the official Account preparation functions.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use agent_capital_identity::{encode, keccak256, word_address, word_u64};
use serde_json::{json, Value};

use super::receipt::event;
use super::{abi, block_tag, calldata, data, invalid, layout, log_topics, position, quantity, topic, AnvilPort};
use crate::core::{addr_hex, hex32, Address, MarketOperation, OpBody, OperationId, Word};
use crate::port::governed::{account_result, account_signing_digest, amount_result, append_bytes, decimal_u64, fixed, hex_bytes,
    parse_bytes, word_as_u64, AccountCall, AdapterAbi, GovernedOutcome, GovernedSubmission, MarketMethod,
    SwapRequest, AUTH_SCHEME};
use crate::port::{ExecutionCall, PortError, SettlementPort, SignedTx};

const HANDLER: [u8; 4] = [0xde, 0x0d, 0xf7, 0x93];
const META_PARAMS: &str = "createMetaTxParams(address,bytes4,uint8,uint256,uint256,address)";
const GENERATE: &str = "generateUnsignedMetaTransactionForNew(address,address,uint256,uint256,bytes32,bytes4,bytes,(uint256,uint256,address,bytes4,uint8,uint256,uint256,address))";
const SIGNER_NONCE: &str = "getSignerNonce(address)";
const ADAPTER_EVENT: &str = "GovernedOperation(bytes32,address,address,uint8,bytes32,bytes32,bytes32,uint64,uint256,uint256,uint8)";
const INNER_GAS: u64 = 8_000_000;
const OUTER_GAS: u64 = 10_000_000;
const META_LIFETIME: u64 = 3_600;

/// Runtime keystore coordinates. The optional value names an environment variable
/// containing the keystore password. Neither the password nor the key is journaled.
#[derive(Clone)]
pub struct Keystore {
    pub path: PathBuf,
    pub password_env: Option<String>,
}

impl Keystore {
    fn apply(&self, command: &mut Command) -> Result<(), PortError> {
        let password = match &self.password_env {
            Some(name) => std::env::var_os(name).ok_or_else(|| invalid("missing keystore password environment variable"))?,
            None => std::ffi::OsString::new(),
        };
        command.arg("--keystore").arg(&self.path).env("ETH_PASSWORD", password);
        Ok(())
    }

    fn command(&self, port: &AnvilPort, args: &[&str]) -> Result<String, PortError> {
        let mut command = Command::new(&port.cast);
        command.args(args);
        self.apply(&mut command)?;
        let output = command.output().map_err(|error| PortError::Unavailable(format!("Cast signing tool: {error}")))?;
        if !output.status.success() {
            return Err(PortError::Unavailable(format!("Cast signing tool exited {}", output.status)));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn address(&self, port: &AnvilPort) -> Result<Address, PortError> {
        let output = self.command(port, &["wallet", "address"])?;
        fixed(&json!(output)).ok_or_else(|| invalid("Cast wallet address is invalid"))
    }

    fn sign(&self, port: &AnvilPort, digest: Word) -> Result<[u8; 65], PortError> {
        let output = self.command(port, &["wallet", "sign", "--no-hash", &hex32(&digest)])?;
        fixed(&json!(output)).ok_or_else(|| invalid("Cast returned a malformed signature"))
    }
}

#[derive(Clone)]
pub struct GovernedSeat {
    pub agent_id: String,
    pub account: Address,
    pub account_code_hash: Word,
    pub operator: Address,
    pub operator_key: Keystore,
}

/// Readback selectors come from the candidate adapter artifact selected by the caller.
/// Revocation takes one ABI-encoded epoch and returns a bool.
#[derive(Clone)]
pub struct EpochReadback {
    pub current_epoch: [u8; 4],
    pub current_signer: [u8; 4],
    pub revoked: [u8; 4],
}

#[derive(Clone)]
pub struct GovernedConfig {
    pub adapter: Address,
    pub adapter_code_hash: Word,
    pub adapter_abi: AdapterAbi,
    pub epoch_readback: Option<EpochReadback>,
    pub engine: Address,
    pub engine_key: Keystore,
    pub broadcaster: Address,
    pub broadcaster_key: Keystore,
    /// Indexed by the admitted router Seat.
    pub seats: Vec<GovernedSeat>,
    pub account_abi: BasicAccountAbi,
}

#[derive(Clone)]
pub struct BasicAccountAbi {
    sign_action: u8,
    record: usize,
    meta_params: usize,
    message: usize,
    signature: usize,
    dynamic: Vec<usize>,
    head_words: usize,
    record_head_words: usize,
    record_id: usize,
    execution: usize,
    execution_head_words: usize,
    requester: usize,
    target: usize,
    value: usize,
    gas: usize,
    kind: usize,
    selector: usize,
    arguments: usize,
}

/// Resolve offsets from the official 2.0.0 GuardController ABI instead of
/// duplicating its nested tuple declaration in the port.
impl BasicAccountAbi {
    pub fn from_artifact(artifact: &Value, sign_action: u8) -> Result<Self, PortError> {
        let abi = artifact.as_array().or_else(|| artifact["abi"].as_array())
            .ok_or_else(|| invalid("expected the official GuardController ABI"))?;
        let handler = function(abi, "requestAndApproveExecution")?;
        let generator = function(abi, "generateUnsignedMetaTransactionForNew")?;
        let [argument] = list(handler, "inputs")? else { return Err(invalid("unexpected Account handler inputs")); };
        let [output] = list(generator, "outputs")? else { return Err(invalid("unexpected Account generator outputs")); };
        let tuple = abi_type(argument)?;
        if tuple != abi_type(output)? || keccak256(format!("requestAndApproveExecution({tuple})").as_bytes())[..4] != HANDLER {
            return Err(invalid("ABI does not match the official Account handler and generator"));
        }
        let root = list(argument, "components")?;
        let record = list(named(root, "txRecord")?, "components")?;
        let execution = list(named(record, "params")?, "components")?;
        let meta = named(root, "params")?;
        if abi_type(meta)? != "(uint256,uint256,address,bytes4,uint8,uint256,uint256,address)"
            || abi_type(named(root, "message")?)? != "bytes32"
            || abi_type(named(root, "signature")?)? != "bytes"
        {
            return Err(invalid("unexpected Account message or meta parameters ABI"));
        }
        let (dynamic, head_words) = head_layout(root)?;
        let (_, record_head_words) = head_layout(record)?;
        let (_, execution_head_words) = head_layout(execution)?;
        Ok(Self {
            sign_action,
            record: offset(root, "txRecord")?, meta_params: offset(root, "params")?,
            message: offset(root, "message")?, signature: offset(root, "signature")?, dynamic, head_words,
            record_head_words, record_id: offset(record, "txId")?, execution: offset(record, "params")?,
            execution_head_words, requester: offset(execution, "requester")?, target: offset(execution, "target")?,
            value: offset(execution, "value")?, gas: offset(execution, "gasLimit")?, kind: offset(execution, "operationType")?,
            selector: offset(execution, "executionSelector")?, arguments: offset(execution, "executionParams")?,
        })
    }

    fn unsigned_message(&self, bytes: &[u8], params: &[Word; 8], call: AccountCall, adapter: &[u8])
        -> Result<Word, PortError>
    {
        if abi_word(bytes, 0)? != word_u64(32) || bytes.len() % 32 != 0 {
            return Err(invalid("invalid Account generator return tuple"));
        }
        let body = &bytes[32..];
        let start = self.meta_params * 32;
        if body.get(start..start + 8 * 32) != Some(encode(params).as_slice()) {
            return Err(invalid("generated Account meta parameters changed"));
        }
        let record = dynamic_tail(body, self.record, self.head_words)?;
        let execution = dynamic_tail(record, self.execution, self.record_head_words)?;
        let args = dynamic_tail(execution, self.arguments, self.execution_head_words)?;
        let length = abi_number(abi_word(args, 0)?)?;
        if abi_word(record, self.record_id)? != [0; 32]
            || abi_word(execution, self.requester)? != word_address(&call.operator)
            || abi_word(execution, self.target)? != word_address(&call.adapter)
            || abi_word(execution, self.value)? != [0; 32]
            || abi_word(execution, self.gas)? != word_u64(INNER_GAS)
            || abi_word(execution, self.kind)? != call.operation_type
            || abi_word(execution, self.selector)? != selector_word(call.selector)
            || args.get(32..).and_then(|tail| tail.get(..length)) != adapter.get(4..)
        {
            return Err(invalid("official Account generator changed the signed new-operation request"));
        }
        let message = abi_word(body, self.message)?;
        if message == [0; 32] { return Err(invalid("empty Account signing message")); }
        Ok(message)
    }

    fn sign_calldata(&self, bytes: &[u8], signature: &[u8; 65]) -> Result<Vec<u8>, PortError> {
        let mut body = bytes[32..].to_vec();
        let at = abi_number(abi_word(&body, self.signature)?)?;
        let signature_tail = dynamic_tail(&body, self.signature, self.head_words)?;
        if abi_word(signature_tail, 0)? != [0; 32] {
            return Err(invalid("Account generator returned nonempty signature"));
        }
        let mut encoded = Vec::new();
        append_bytes(&mut encoded, signature);
        for &index in &self.dynamic {
            let prior = abi_number(abi_word(&body, index)?)?;
            if index != self.signature && prior == at { return Err(invalid("overlapping Account ABI offsets")); }
            if prior > at {
                body[index * 32..(index + 1) * 32].copy_from_slice(&word_u64((prior + encoded.len() - 32) as u64));
            }
        }
        body.splice(at..at + 32, encoded);
        let mut calldata = HANDLER.to_vec();
        calldata.extend(word_u64(32));
        calldata.extend(body);
        Ok(calldata)
    }
}

fn function<'a>(abi: &'a [Value], name: &str) -> Result<&'a Value, PortError> {
    abi.iter().find(|item| item["type"] == "function" && item["name"] == name)
        .ok_or_else(|| invalid(format!("official Account ABI is missing {name}")))
}

fn list<'a>(item: &'a Value, field: &str) -> Result<&'a [Value], PortError> {
    item[field].as_array().map(Vec::as_slice).ok_or_else(|| invalid("missing Account ABI component list"))
}

fn named<'a>(items: &'a [Value], name: &str) -> Result<&'a Value, PortError> {
    items.iter().find(|item| item["name"] == name).ok_or_else(|| invalid(format!("missing Account ABI field {name}")))
}

fn abi_type(item: &Value) -> Result<String, PortError> {
    let name = item["type"].as_str().ok_or_else(|| invalid("missing Account ABI type"))?;
    if name == "tuple" {
        let fields = list(item, "components")?.iter().map(abi_type).collect::<Result<Vec<_>, _>>()?;
        return Ok(format!("({})", fields.join(",")));
    }
    if name.contains('[') { return Err(invalid("unexpected array in official Account meta ABI")); }
    Ok(name.into())
}

fn static_width(item: &Value) -> Result<Option<usize>, PortError> {
    match item["type"].as_str() {
        Some("tuple") => {
            let mut total = 0;
            for field in list(item, "components")? {
                let Some(width) = static_width(field)? else { return Ok(None); };
                total += width;
            }
            Ok(Some(total))
        }
        Some("bytes" | "string") => Ok(None),
        Some(name) if !name.contains('[') => Ok(Some(1)),
        _ => Err(invalid("unsupported official Account ABI layout")),
    }
}

fn head_layout(items: &[Value]) -> Result<(Vec<usize>, usize), PortError> {
    let mut dynamic = Vec::new();
    let mut words = 0;
    for item in items {
        match static_width(item)? {
            Some(width) => words += width,
            None => { dynamic.push(words); words += 1; }
        }
    }
    Ok((dynamic, words))
}

fn offset(items: &[Value], name: &str) -> Result<usize, PortError> {
    let mut index = 0;
    for item in items {
        if item["name"] == name { return Ok(index); }
        index += static_width(item)?.unwrap_or(1);
    }
    Err(invalid(format!("missing Account ABI offset for {name}")))
}

fn selector_word(selector: [u8; 4]) -> Word {
    let mut word = [0; 32];
    word[..4].copy_from_slice(&selector);
    word
}

fn abi_word(bytes: &[u8], index: usize) -> Result<Word, PortError> {
    bytes.get(index * 32..(index + 1) * 32).and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| invalid("truncated Account ABI result"))
}

fn abi_number(word: Word) -> Result<usize, PortError> {
    word_as_u64(word).and_then(|value| value.try_into().ok()).ok_or_else(|| invalid("invalid Account ABI length"))
}

fn dynamic_tail(bytes: &[u8], index: usize, head_words: usize) -> Result<&[u8], PortError> {
    let at = abi_number(abi_word(bytes, index)?)?;
    if at < head_words * 32 || at % 32 != 0 {
        return Err(invalid("invalid Account dynamic ABI offset"));
    }
    bytes.get(at..).filter(|tail| tail.len() >= 32).ok_or_else(|| invalid("truncated Account dynamic ABI value"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TrackedSubmission {
    tx: SignedTx,
    meta: Value,
    authorization: Value,
}

impl AnvilPort {
    fn governance(&self) -> Result<&GovernedConfig, PortError> {
        self.governance.as_deref().ok_or_else(|| invalid("governance was not configured"))
    }

    fn code_hash(&self, address: Address) -> Result<Word, PortError> {
        let code = data(&self.rpc.call("eth_getCode", json!([addr_hex(&address), "latest"]))?)?;
        if code.is_empty() { return Err(invalid("expected contract code")); }
        Ok(keccak256(&code))
    }

    pub(super) fn validate_governance(&self, config: &GovernedConfig) -> Result<Value, PortError> {
        let id = &self.identity;
        if config.seats.len() != id.seat_accounts().len() || config.engine == config.broadcaster
            || config.adapter == id.shock_operator || config.adapter_code_hash != self.code_hash(config.adapter)?
            || config.broadcaster != config.broadcaster_key.address(self)?
        {
            return Err(invalid("configuration differs from admitted governed actors"));
        }
        let [authority] = abi::words(&self.read(config.adapter, "authority()", &[], "latest")?).map_err(layout)?;
        if authority != word_address(&id.authority) { return Err(invalid("adapter authority differs from the binding")); }
        self.engine_epoch(config)?;
        let mut accounts = BTreeSet::new();
        let mut agents = BTreeSet::new();
        let mut seats = Vec::new();
        for (index, seat) in config.seats.iter().enumerate() {
            let custody = id.seat_accounts()[index];
            let [account] = abi::words(&self.read(config.adapter, "accountForSeat(bytes32,uint8)",
                &[id.attempt_id, word_u64(index as u64)], "latest")?).map_err(layout)?;
            let [address, operator, configured] = abi::words(&self.read(config.adapter, "association(bytes32,address)",
                &[id.attempt_id, word_address(&seat.account)], "latest")?).map_err(layout)?;
            if seat.agent_id.trim().is_empty() || !agents.insert(seat.agent_id.as_str())
                || !accounts.insert(seat.account) || seat.account == config.adapter || id.seat_accounts().contains(&seat.account)
                || seat.account_code_hash != self.code_hash(seat.account)?
                || seat.operator == config.engine || seat.operator == config.broadcaster
                || seat.operator == id.shock_operator || seat.operator != seat.operator_key.address(self)?
                || account != word_address(&seat.account) || address != word_address(&custody)
                || operator != word_address(&seat.operator) || configured != word_u64(1)
            {
                return Err(invalid("live Account-to-Seat association differs from the governed configuration"));
            }
            seats.push(json!({"agentId": seat.agent_id, "seat": index, "custody": addr_hex(&custody), "account": addr_hex(&seat.account),
                "accountCodeHash": hex32(&seat.account_code_hash), "operator": addr_hex(&seat.operator)}));
        }
        Ok(json!({"adapter": addr_hex(&config.adapter), "adapterCodeHash": hex32(&config.adapter_code_hash),
            "broadcaster": addr_hex(&config.broadcaster), "seats": seats}))
    }

    fn engine_epoch(&self, config: &GovernedConfig) -> Result<u64, PortError> {
        if config.engine == self.identity.shock_operator || config.engine == config.adapter
            || config.engine == [0; 20] || config.engine != config.engine_key.address(self)?
        {
            return Err(invalid("Engine keystore does not identify a dedicated EOA"));
        }
        let engine_code = data(&self.rpc.call("eth_getCode", json!([addr_hex(&config.engine), "latest"]))?)?;
        if !engine_code.is_empty() { return Err(invalid("Engine signer must be an EOA")); }
        match (config.adapter_abi, &config.epoch_readback) {
            (AdapterAbi::LegacyFixture, None) => {
                let [signer] = abi::words(&self.read(config.adapter, "engineTestSigner()", &[], "latest")?).map_err(layout)?;
                if signer != word_address(&config.engine) { return Err(invalid("wrong legacy Engine signer")); }
                Ok(1)
            }
            (AdapterAbi::CanonicalCandidate, Some(readback)) => {
                let block = block_tag(self.head_block()?);
                let epoch = self.read_selector(config.adapter, readback.current_epoch, &[], &block)?;
                let number = word_as_u64(epoch).filter(|epoch| *epoch > 0).ok_or_else(|| invalid("invalid active signer epoch"))?;
                let signer = self.read_selector(config.adapter, readback.current_signer, &[], &block)?;
                let revoked = self.read_selector(config.adapter, readback.revoked, &[epoch], &block)?;
                if signer != word_address(&config.engine) || revoked != [0; 32] {
                    return Err(invalid("Engine signer is inactive or revoked"));
                }
                Ok(number)
            }
            _ => Err(invalid("adapter and signer epoch readback modes differ")),
        }
    }

    fn read_selector(&self, target: Address, selector: [u8; 4], words: &[Word], block: &str) -> Result<Word, PortError> {
        let mut input = selector.to_vec();
        input.extend(encode(words));
        let [answer] = abi::words(&self.governed_call(None, target, &input, block)?).map_err(layout)?;
        Ok(answer)
    }

    fn governed_call(&self, from: Option<Address>, to: Address, input: &[u8], block: &str) -> Result<Vec<u8>, PortError> {
        let mut call = json!({"to": addr_hex(&to), "data": hex_bytes(input)});
        if let Some(from) = from { call["from"] = json!(addr_hex(&from)); }
        let value = self.rpc.call("eth_call", json!([call, block]))?;
        data(&value)
    }

    fn account_nonce(&self, seat: &GovernedSeat, block: &str) -> Result<u64, PortError> {
        let bytes = self.governed_call(Some(seat.operator), seat.account,
            &calldata(SIGNER_NONCE, &[word_address(&seat.operator)]), block)?;
        let [nonce] = abi::words(&bytes).map_err(layout)?;
        word_as_u64(nonce).ok_or_else(|| invalid("Account signer nonce exceeds supported width"))
    }

    pub(super) fn swap_request(&self, op: &MarketOperation) -> Result<SwapRequest, PortError> {
        let config = self.governance()?;
        let OpBody::Swap(swap) = &op.body else { return Err(invalid("expected a discretionary swap")); };
        let seat = config.seats.get(usize::from(swap.seat)).ok_or_else(|| invalid("no governed Account for Seat"))?;
        SwapRequest::for_operation(self.identity.chain_id, config.adapter, self.identity.attempt_id,
            self.identity.deployment_record_digest(), seat.account, self.identity.pool_key(swap.pool), op)
    }

    pub(super) fn prepare_account_swap(&self, op: &MarketOperation, request: &SwapRequest, deadline: u64)
        -> Result<GovernedSubmission, PortError>
    {
        self.validate_identity(&self.identity)?;
        let config = self.governance()?;
        let OpBody::Swap(swap) = &op.body else { return Err(invalid("expected a discretionary swap")); };
        if self.swap_request(op)? != *request { return Err(invalid("refusing to sign a different economic request")); }
        let seat = &config.seats[usize::from(swap.seat)];
        let method = MarketMethod::for_swap(swap.pool, swap.direction);
        let epoch = self.engine_epoch(config)?;
        let (scheme, digest) = match config.adapter_abi {
            AdapterAbi::CanonicalCandidate => ("ABI_PENDING", request.authorization_digest(deadline, epoch)),
            AdapterAbi::LegacyFixture => ("LEGACY_EIP191_FIXTURE", request.legacy_digest(method, deadline)),
        };
        let engine_signature = config.engine_key.sign(self, digest)?;
        let adapter = request.adapter_calldata(config.adapter_abi, method, deadline, epoch, &engine_signature);
        let head = self.head_block()?;
        let block = block_tag(head);
        if head >= deadline || self.last_ordinal()? != op.ordinal - 1 || self.reserves(op.pool())? != swap.previous {
            return Err(invalid("governed swap pre-state, ordinal or deadline changed during preparation"));
        }
        let quote = self.governed_call(Some(seat.account), config.adapter, &adapter, &block)?;
        if quote != amount_result(swap.amount_in, swap.expected_out) {
            return Err(invalid("governed adapter preflight disagrees with the plan"));
        }
        let account_call = AccountCall { account: seat.account, operator: seat.operator, adapter: config.adapter,
            selector: method.selector(config.adapter_abi), operation_type: method.operation_type() };
        let (message, meta_deadline, nonce, signed, operator_signature) =
            self.prepare_meta(config, seat, account_call, &adapter, &block)?;
        // The official handler verifies the action, roles, signature and nonce on the
        // same pinned state. The successful simulation is never used as execution evidence.
        self.governed_call(Some(config.broadcaster), seat.account, &signed, &block)?;
        let broadcaster_nonce = self.transaction_count(config.broadcaster, "pending")?;
        if self.transaction_count(config.broadcaster, "latest")? != broadcaster_nonce {
            return Err(invalid("broadcaster already has a pending transaction"));
        }
        let fee = quantity(&self.rpc.call("eth_gasPrice", json!([]))?)?;
        let raw = config.broadcaster_key.command(self, &["mktx", &addr_hex(&seat.account), &hex_bytes(&signed),
            "--rpc-url", &format!("http://{}", self.rpc.address), "--chain", &self.identity.chain_id.to_string(),
            "--legacy", "--nonce", &broadcaster_nonce.to_string(), "--gas-limit", &OUTER_GAS.to_string(),
            "--gas-price", &fee.to_string()])?;
        let raw = data(&json!(raw))?;
        if raw.is_empty() { return Err(invalid("empty signed broadcaster transaction")); }
        let tx = SignedTx { signer: config.broadcaster, nonce: broadcaster_nonce, tx_hash: keccak256(&raw),
            raw_tx: raw, max_fee_per_gas: fee.into(), gas_limit: OUTER_GAS, deadline_block: deadline, chain_view_id: self.genesis };
        let authorization = json!({"scheme": AUTH_SCHEME, "abi": scheme, "requestDigest": hex32(&request.digest()),
            "authorizationDigest": hex32(&digest), "signerEpoch": epoch.to_string(), "signer": addr_hex(&config.engine),
            "deadlineBlock": deadline.to_string(), "signature": hex_bytes(&engine_signature),
            "custodianOp": request.custodian_json(op, self.identity.pool_key(swap.pool), deadline)?, "renewalOf": null});
        let account_meta = json!({"account": addr_hex(&seat.account), "operator": addr_hex(&seat.operator),
            "target": addr_hex(&config.adapter), "selector": hex_bytes(&account_call.selector),
            "operationType": hex32(&account_call.operation_type), "signedTxId": "0", "handlerSelector": hex_bytes(&HANDLER),
            "nonce": nonce.to_string(), "deadline": meta_deadline.to_string(), "message": hex32(&message),
            "digest": hex32(&account_signing_digest(message)), "signature": hex_bytes(&operator_signature),
            "adapterCalldata": hex_bytes(&adapter), "signedBytes": hex_bytes(&signed)});
        Ok(GovernedSubmission { tx, authorization, account_meta })
    }

    fn prepare_meta(&self, config: &GovernedConfig, seat: &GovernedSeat, call: AccountCall, adapter: &[u8], block: &str)
        -> Result<(Word, u64, u64, Vec<u8>, [u8; 65]), PortError>
    {
        let nonce = self.account_nonce(seat, block)?;
        let input = calldata(META_PARAMS, &[word_address(&seat.account), selector_word(HANDLER),
            word_u64(config.account_abi.sign_action.into()), word_u64(META_LIFETIME), [0; 32], word_address(&seat.operator)]);
        let result = self.governed_call(Some(seat.operator), seat.account, &input, block)?;
        let params: [Word; 8] = abi::words(&result).map_err(layout)?;
        let [chain, sequence, handler, selector, action, deadline, price, signer] = params;
        let meta_deadline = word_as_u64(deadline).ok_or_else(|| invalid("invalid signed Account deadline"))?;
        let timestamp = quantity(&self.rpc.call("eth_getBlockByNumber", json!([block, false]))?["timestamp"])?;
        if chain != word_u64(self.identity.chain_id) || sequence != word_u64(nonce)
            || handler != word_address(&seat.account) || selector != selector_word(HANDLER)
            || action != word_u64(config.account_abi.sign_action.into()) || price != [0; 32]
            || signer != word_address(&seat.operator) || timestamp.checked_add(META_LIFETIME) != Some(meta_deadline)
        {
            return Err(invalid("official Account meta parameters differ from the authorized scope"));
        }
        let mut words = vec![word_address(&seat.operator), word_address(&call.adapter), [0; 32],
            word_u64(INNER_GAS), call.operation_type, selector_word(call.selector), word_u64(15 * 32)];
        words.extend(params);
        let mut input = calldata(GENERATE, &words);
        append_bytes(&mut input, &adapter[4..]);
        let unsigned = self.governed_call(Some(seat.operator), seat.account, &input, block)?;
        let message = config.account_abi.unsigned_message(&unsigned, &params, call, adapter)?;
        let signature = seat.operator_key.sign(self, account_signing_digest(message))?;
        let signed = config.account_abi.sign_calldata(&unsigned, &signature)?;
        Ok((message, meta_deadline, nonce, signed, signature))
    }
}


impl AnvilPort {
    pub(super) fn track_account_swap(&self, id: &OperationId, tx: &SignedTx, body: &Value) -> Result<(), PortError> {
        let config = self.governance()?;
        let meta = &body["accountMeta"];
        if tx.signer != config.broadcaster || tx.chain_view_id != self.genesis || tx.tx_hash != keccak256(&tx.raw_tx)
            || meta["target"] != addr_hex(&config.adapter) || !config.seats.iter().any(|seat| {
                meta["account"] == addr_hex(&seat.account) && meta["operator"] == addr_hex(&seat.operator)
            })
            || body["authorization"]["deadlineBlock"] != tx.deadline_block.to_string()
        {
            return Err(invalid("durable Account submission differs from the governed attempt"));
        }
        let submission = TrackedSubmission { tx: tx.clone(), meta: meta.clone(), authorization: body["authorization"].clone() };
        let mut tracked = self.tracked.lock().expect("Anvil tracking lock");
        let entries = tracked.governed.entry(*id).or_default();
        if let Some(previous) = entries.iter().find(|previous| previous.tx.tx_hash == tx.tx_hash) {
            if previous != &submission { return Err(invalid("Account submission changed after tracking")); }
        } else {
            entries.push(submission);
        }
        Ok(())
    }

    pub(super) fn has_tracked_account_swap(&self, id: &OperationId, tx: &SignedTx) -> bool {
        self.tracked.lock().expect("Anvil tracking lock").governed.get(id)
            .is_some_and(|entries| entries.iter().any(|entry| entry.tx == *tx))
    }

    pub(super) fn account_swap_outcome(&self, op: &MarketOperation) -> Result<GovernedOutcome, PortError> {
        match self.checked_account_outcome(op) {
            Err(PortError::Rejected(detail)) => Ok(GovernedOutcome::Unknown(detail)),
            other => other,
        }
    }

    fn checked_account_outcome(&self, op: &MarketOperation) -> Result<GovernedOutcome, PortError> {
        let config = self.governance()?;
        let OpBody::Swap(swap) = &op.body else { return Err(invalid("expected discretionary swap")); };
        let seat = config.seats.get(usize::from(swap.seat)).ok_or_else(|| invalid("missing governed Account"))?;
        let head = self.head_block()?;
        let block = block_tag(head);
        let consumed = self.amount_at(self.identity.hook, "consumed(bytes32)", &[op.id.0], &block)?;
        let ordinal = self.amount_at(self.identity.vault, "lastOrdinal()", &[], &block)?;
        let intact = consumed == 0 && ordinal.checked_add(1) == Some(op.ordinal.into());
        let rows = self.tracked.lock().expect("Anvil tracking lock").governed.get(&op.id).cloned().unwrap_or_default();
        let Some(current) = rows.last() else {
            return if consumed == 0 && ordinal < op.ordinal.into() { Ok(GovernedOutcome::Unseen) }
                else { Err(invalid("logical key or shared ordinal advanced without a governed submission")) };
        };
        // An expired predecessor was replaced only after proving its nonce spent. If
        // its transaction becomes visible again, reconciliation must stop.
        for old in &rows[..rows.len() - 1] {
            let visible = self.rpc.call("eth_getTransactionByHash", json!([hex32(&old.tx.tx_hash)]))?;
            if !visible.is_null() || !self.raw_receipt(&old.tx.tx_hash)?.is_null() {
                return Err(invalid("a reconciled governed predecessor reappeared"));
            }
        }
        let tx_hash = current.tx.tx_hash;
        let hash = hex32(&tx_hash);
        let receipt = self.raw_receipt(&tx_hash)?;
        let transaction = self.rpc.call("eth_getTransactionByHash", json!([hash]))?;
        let meta_nonce = decimal_u64(&current.meta["nonce"]).ok_or_else(|| invalid("missing durable Account nonce"))?;
        if receipt.is_null() {
            if !transaction.is_null() { return Err(invalid("governed transaction is pending or missing its receipt")); }
            if !intact { return Err(invalid("key consumption or ordinal progress is missing its governed receipt")); }
            let latest = self.transaction_count(config.broadcaster, &block)?;
            let pending = self.transaction_count(config.broadcaster, "pending")?;
            let meta_current = self.account_nonce(seat, &block)?;
            if pending != latest || meta_current != meta_nonce {
                return Err(invalid("governed Account or broadcaster nonce is unresolved"));
            }
            if latest == current.tx.nonce { return Ok(GovernedOutcome::Unseen); }
            if latest > current.tx.nonce && head > current.tx.deadline_block {
                return Ok(GovernedOutcome::ExpiredUnmined { tx_hash, head, broadcaster_nonce: latest });
            }
            if let Some(readback) = &config.epoch_readback {
                let epoch = decimal_u64(&current.authorization["signerEpoch"])
                    .ok_or_else(|| invalid("missing durable Engine signer epoch"))?;
                if latest > current.tx.nonce
                    && self.read_selector(config.adapter, readback.revoked, &[word_u64(epoch)], &block)? == word_u64(1)
                {
                    return Ok(GovernedOutcome::RevokedUnmined { tx_hash, head, epoch, broadcaster_nonce: latest });
                }
            }
            return Err(invalid("governed broadcaster nonce changed before authorization expiry"));
        }

        let number = quantity(&receipt["blockNumber"])?;
        let canonical = self.rpc.call("eth_getBlockByNumber", json!([block_tag(number), false]))?;
        if receipt["transactionHash"] != hash || receipt["blockHash"] != canonical["hash"]
            || canonical["transactions"] != json!([hash]) || number == 0
            || quantity(&receipt["transactionIndex"])? != 0 || self.chain_view_id()? != self.genesis
            || receipt["from"] != addr_hex(&config.broadcaster) || receipt["to"] != addr_hex(&seat.account)
            || transaction["hash"] != hash || transaction["blockHash"] != receipt["blockHash"]
            || transaction["blockNumber"] != receipt["blockNumber"] || transaction["transactionIndex"] != receipt["transactionIndex"]
            || transaction["from"] != receipt["from"] || transaction["to"] != receipt["to"]
            || transaction["input"] != current.meta["signedBytes"] || quantity(&transaction["nonce"])? != current.tx.nonce
            || quantity(&transaction["value"])? != 0
        {
            return Err(invalid("canonical outer transaction does not match the durable Account submission"));
        }
        let logs = receipt["logs"].as_array().ok_or_else(|| invalid("governed receipt lacks logs"))?;
        for log in logs {
            if log["removed"] == true || ["transactionHash", "blockHash", "blockNumber", "transactionIndex"]
                .into_iter().any(|field| log[field] != receipt[field])
            {
                return Err(invalid("governed event lies outside the canonical receipt"));
            }
        }
        let prior = block_tag(number - 1);
        let mined = block_tag(number);
        let nonce_before = self.account_nonce(seat, &prior)?;
        let nonce_after = self.account_nonce(seat, &mined)?;
        let mut evidence = json!({"txHash": hash, "blockHash": receipt["blockHash"], "blockNumber": number.to_string(),
            "account": addr_hex(&seat.account), "operator": addr_hex(&seat.operator), "broadcaster": addr_hex(&config.broadcaster),
            "accountNonceBefore": nonce_before.to_string(), "accountNonceAfter": nonce_after.to_string(),
            "metaDigest": current.meta["digest"]});
        match quantity(&receipt["status"])? {
            0 if logs.is_empty() && nonce_before == nonce_after => {
                self.require_no_swap(op, number)?;
                evidence["kind"] = json!("OuterRevert");
                evidence["outerStatus"] = json!(0);
                evidence["accountNonceSpent"] = json!(false);
                return Ok(GovernedOutcome::Failed { tx_hash, evidence, selector: None });
            }
            1 if nonce_before == meta_nonce && nonce_before.checked_add(1) == Some(nonce_after) => {}
            _ => return Err(invalid("governed receipt status and Account nonce do not agree")),
        }
        let request = self.swap_request(op)?;
        let method = MarketMethod::for_swap(swap.pool, swap.direction);
        let epoch = decimal_u64(&current.authorization["signerEpoch"]).ok_or_else(|| invalid("invalid signed signer epoch"))?;
        let deadline = current.tx.deadline_block;
        let signature = fixed::<65>(&current.authorization["signature"]).ok_or_else(|| invalid("invalid Engine signature bytes"))?;
        let authorization_digest = match config.adapter_abi {
            AdapterAbi::CanonicalCandidate => request.authorization_digest(deadline, epoch),
            AdapterAbi::LegacyFixture => request.legacy_digest(method, deadline),
        };
        let call = AccountCall { account: seat.account, operator: seat.operator, adapter: config.adapter,
            selector: method.selector(config.adapter_abi), operation_type: method.operation_type() };
        if current.authorization["requestDigest"] != hex32(&request.digest())
            || current.authorization["authorizationDigest"] != hex32(&authorization_digest)
            || current.meta["selector"] != hex_bytes(&call.selector) || current.meta["operationType"] != hex32(&call.operation_type)
            || current.meta["adapterCalldata"] != hex_bytes(&request.adapter_calldata(config.adapter_abi, method, deadline, epoch, &signature))
        {
            return Err(invalid("durable governed material differs from the rotation-independent request"));
        }
        let result = account_result(call, logs)?;
        evidence["outerStatus"] = json!(1);
        evidence["ledgerId"] = json!(hex32(&result.ledger_id));
        evidence["status"] = json!(result.status);
        evidence["resultHash"] = json!(hex32(&result.result_hash));
        evidence["result"] = json!(hex_bytes(&result.result));
        evidence["accountNonceSpent"] = json!(true);
        if result.status == 6 {
            if logs.iter().any(|log| {
                (log["address"] == addr_hex(&config.adapter) && log["topics"][0] == topic(ADAPTER_EVENT))
                    || (log["address"] == addr_hex(&self.identity.vault) && log["topics"][0] == topic(abi::Settled::SIGNATURE))
                    || (log["address"] == addr_hex(&self.identity.hook) && log["topics"][0] == topic(abi::OperationSettled::SIGNATURE))
            }) {
                return Err(invalid("failed Account outcome carries settlement events"));
            }
            self.require_no_swap(op, number)?;
            evidence["kind"] = json!("InnerFailed");
            return Ok(GovernedOutcome::Failed { tx_hash, evidence, selector: super::reverted(&result.result) });
        }
        if consumed != 1 || ordinal < op.ordinal.into() || number > deadline
            || result.result != amount_result(swap.amount_in, swap.expected_out)
        {
            return Err(invalid("completed Account outcome has no matching economic settlement"));
        }
        let adapter_log = event(logs, config.adapter, ADAPTER_EVENT)?;
        let adapter_topics = log_topics(adapter_log)?;
        let expected_topics = [keccak256(ADAPTER_EVENT.as_bytes()), self.identity.attempt_id,
            word_address(&seat.account), word_address(&seat.operator)];
        let amounts = amount_result(swap.amount_in, swap.expected_out);
        let mut expected_data = encode(&[word_u64(swap.seat.into()), op.id.0, op.payload_commitment,
            request.binding_digest, word_u64(op.ordinal)]);
        expected_data.extend(amounts);
        expected_data.extend(word_u64(method.index().into()));
        let settlement = event(logs, self.identity.hook, abi::OperationSettled::SIGNATURE)?;
        if adapter_topics != expected_topics || data(&adapter_log["data"])? != expected_data
            || position(adapter_log)? <= position(settlement)?
        {
            return Err(invalid("adapter event does not match the completed Account and economic identities"));
        }
        let envelope = ExecutionCall { authority: seat.account, operator: config.broadcaster,
            chain_id: self.identity.chain_id, deadline_block: deadline,
            calldata: parse_bytes(&current.meta["signedBytes"]).ok_or_else(|| invalid("missing signed Account bytes"))? };
        let receipt = self.checked_settlement_receipt(op, settlement, Some(&envelope))?;
        evidence["kind"] = json!("Completed");
        evidence["adapterEvent"] = adapter_log.clone();
        Ok(GovernedOutcome::Confirmed { receipt, evidence })
    }

    fn require_no_swap(&self, op: &MarketOperation, block: u64) -> Result<(), PortError> {
        for at in [block_tag(block - 1), block_tag(block)] {
            if self.amount_at(self.identity.hook, "consumed(bytes32)", &[op.id.0], &at)? != 0
                || self.amount_at(self.identity.vault, "lastOrdinal()", &[], &at)? != u128::from(op.ordinal - 1)
            {
                return Err(invalid("failed governed submission has inconsistent key consumption or ordinal"));
            }
            if let OpBody::Swap(swap) = &op.body {
                if self.reserves_at(op.pool(), &at)? != swap.previous {
                    return Err(invalid("failed governed submission changed pool reserves"));
                }
            }
        }
        Ok(())
    }
}

