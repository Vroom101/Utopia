//! `verifier --capture-contract-chain`: obtain the chain facts over loopback JSON-RPC.
//!
//! The verifier chooses what to read. It locates the admission of the expected attempt by its own log query, takes the
//! admitted addresses from the decoded binding, scans every block from genesis to the head it observes, records every
//! transaction and receipt, and reads state with `eth_call` at the block numbers fixed by `required_state_points`. It
//! takes no block list, transaction list or state point from the producer. TRUSTED_LOCAL_RPC: the node's answers are
//! trusted; no block hash, root or execution is recomputed.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::abi::{self, AttemptAdmitted};
use super::identity::{Address, BindingV2, Word, hex_address, hex_word, keccak, parse_address, parse_word, word_address,
    word_u64};
use super::model::{self, AuthorityView, Block, Capture, CodeHashes, Holdings, Log, MAX_BLOCKS, MAX_SEATS, Receipt,
    Reserves, StatePoint, Tx};
use super::rpc::Rpc;
use super::Expectation;

pub(crate) fn quantity(value: &Value, what: &str) -> Result<u64, String> {
    value.as_str().and_then(|text| text.strip_prefix("0x")).and_then(|hex| u64::from_str_radix(hex, 16).ok())
        .ok_or_else(|| format!("{what}: expected a hex quantity"))
}

pub(crate) fn word(value: &Value, what: &str) -> Result<Word, String> {
    value.as_str().map(str::to_ascii_lowercase).as_deref().and_then(parse_word).ok_or_else(|| format!("{what}: expected a 32-byte word"))
}

fn address(value: &Value, what: &str) -> Result<Address, String> {
    value.as_str().map(str::to_ascii_lowercase).as_deref().and_then(parse_address).ok_or_else(|| format!("{what}: expected an address"))
}

pub(crate) fn data(value: &Value, what: &str) -> Result<Vec<u8>, String> {
    value.as_str().and_then(|text| text.strip_prefix("0x")).and_then(|hex| hex::decode(hex).ok())
        .ok_or_else(|| format!("{what}: expected hex data"))
}

fn tag(block: u64) -> String {
    format!("0x{block:x}")
}

fn calldata(signature: &str, words: &[Word]) -> String {
    let mut bytes = abi::selector(signature).to_vec();
    bytes.extend(words.concat());
    model::hex_bytes(&bytes)
}

pub(crate) struct Reader {
    pub rpc: Rpc,
}

impl Reader {
    fn call(&mut self, to: &Address, signature: &str, words: &[Word], block: u64) -> Result<Vec<Word>, String> {
        let result = self.rpc.call("eth_call", json!([{"to": hex_address(to), "data": calldata(signature, words)}, tag(block)]))?;
        abi::words(&data(&result, signature)?).map_err(|code| format!("{signature}: {code}"))
    }

    pub(crate) fn amount(&mut self, to: &Address, signature: &str, words: &[Word], block: u64) -> Result<u128, String> {
        match self.call(to, signature, words, block)?.as_slice() {
            [value] => abi::uint128(value).map_err(|code| format!("{signature}: {code}")),
            _ => Err(format!("{signature}: expected one word")),
        }
    }

    fn reserves(&mut self, hook: &Address, pool: &Word, block: u64) -> Result<Reserves, String> {
        match self.call(hook, "reserves(bytes32)", &[*pool], block)?.as_slice() {
            [qty, mgc] => Ok(Reserves { qty: abi::uint128(qty).map_err(str::to_owned)?, mgc: abi::uint128(mgc).map_err(str::to_owned)? }),
            _ => Err("reserves: expected two words".into()),
        }
    }

    fn state(&mut self, binding: &BindingV2, seats: &[Address], block: u64) -> Result<StatePoint, String> {
        let raw = self.reserves(&binding.hook, &binding.pool_key(true).id(), block)?;
        let part = self.reserves(&binding.hook, &binding.pool_key(false).id(), block)?;
        let last_ordinal = u64::try_from(self.amount(&binding.vault, "lastOrdinal()", &[], block)?)
            .map_err(|_| "lastOrdinal out of range".to_owned())?;
        let authority = self.authority_view(binding, block)?;
        let mut point = StatePoint { raw, part, last_ordinal, authority, ..StatePoint::default() };
        for (i, token) in [binding.gc, binding.raw, binding.part].iter().enumerate() {
            point.claims[i] = self.amount(&binding.pool_manager, "balanceOf(address,uint256)",
                &[word_address(&binding.hook), word_address(token)], block)?;
            let mut holdings = Holdings {
                manager: self.amount(token, "balanceOf(address)", &[word_address(&binding.pool_manager)], block)?,
                vault: self.amount(token, "balanceOf(address)", &[word_address(&binding.vault)], block)?,
                supply: self.amount(token, "totalSupply()", &[], block)?,
                seats: Vec::new(),
            };
            for seat in seats {
                holdings.seats.push(self.amount(token, "balanceOf(address)", &[word_address(seat)], block)?);
            }
            point.balances[i] = holdings;
        }
        Ok(point)
    }

    /// `DeploymentAuthority.attempt(attemptId)`: the static 15-word `Attempt` struct.
    pub(crate) fn authority_view(&mut self, binding: &BindingV2, block: u64) -> Result<AuthorityView, String> {
        let words = self.call(&binding.authority, "attempt(bytes32)", &[binding.attempt_id], block)?;
        let [status, _, _, _, _, digest, _, journal, _, _, _, _, _, swap, shock] = words.as_slice() else {
            return Err("attempt(bytes32): expected 15 words".into());
        };
        Ok(AuthorityView { status: abi::uint8(status).map_err(str::to_owned)?, binding_digest: *digest,
            journal_digest: *journal, swap_operator: abi::address(swap).map_err(str::to_owned)?,
            shock_operator: abi::address(shock).map_err(str::to_owned)? })
    }

    fn code_hash(&mut self, address: &Address, block: u64) -> Result<Word, String> {
        let code = self.rpc.call("eth_getCode", json!([hex_address(address), tag(block)]))?;
        Ok(keccak(&data(&code, "eth_getCode")?))
    }
}

pub(crate) fn logs(rpc: &mut Rpc, authority: &Address, topics: Value) -> Result<Vec<Value>, String> {
    rpc.call("eth_getLogs", json!([{"address": hex_address(authority), "fromBlock": "0x0", "toBlock": "latest",
        "topics": topics}]))?.as_array().cloned().ok_or_else(|| "eth_getLogs: not an array".into())
}

pub(crate) fn log_topics(log: &Value) -> Result<Vec<Word>, String> {
    log["topics"].as_array().ok_or("log without topics")?.iter().map(|topic| word(topic, "topic")).collect()
}

/// Capture the chain window of the expected attempt from the node on `127.0.0.1:port`.
pub(crate) fn capture(port: u16, expectation: &Expectation) -> Result<Capture, String> {
    let mut rpc = Rpc::loopback(port)?;
    let chain_id = quantity(&rpc.call("eth_chainId", json!([]))?, "eth_chainId")?;
    if chain_id != expectation.chain_id {
        return Err(format!("node chain id {chain_id} differs from the expectation"));
    }
    let admissions = logs(&mut rpc, &expectation.authority, json!([hex_word(&abi::topic(abi::ATTEMPT_ADMITTED)),
        Value::Null, hex_word(&expectation.attempt_id)]))?;
    let [admission] = admissions.as_slice() else {
        return Err(format!("expected exactly one AttemptAdmitted for the attempt, found {}", admissions.len()));
    };
    let admitted = AttemptAdmitted::decode(&log_topics(admission)?, &data(&admission["data"], "admission data")?)
        .map_err(|code| format!("AttemptAdmitted: {code}"))?;
    let binding = admitted.binding;
    let admission_block = quantity(&admission["blockNumber"], "admission block")?;
    let completions = logs(&mut rpc, &expectation.authority, json!([hex_word(&abi::topic(abi::ATTEMPT_COMPLETED)),
        hex_word(&expectation.attempt_id)]))?;
    let completion = match completions.as_slice() {
        [] => None,
        [log] => Some(quantity(&log["blockNumber"], "completion block")?),
        _ => return Err("more than one AttemptCompleted for the attempt".into()),
    };
    let head = quantity(&rpc.call("eth_blockNumber", json!([]))?, "eth_blockNumber")?;
    if head >= MAX_BLOCKS {
        return Err(format!("chain head {head} exceeds the capture bound"));
    }
    let mut blocks = Vec::new();
    let mut receipts = BTreeMap::new();
    for number in 0..=head {
        let block = rpc.call("eth_getBlockByNumber", json!([tag(number), true]))?;
        if quantity(&block["number"], "block number")? != number {
            return Err(format!("node returned another block for {number}"));
        }
        let hash = word(&block["hash"], "block hash")?;
        let mut txs = Vec::new();
        for (index, tx) in block["transactions"].as_array().ok_or("block without transactions")?.iter().enumerate() {
            let tx_hash = word(&tx["hash"], "tx hash")?;
            if quantity(&tx["transactionIndex"], "tx index")? != index as u64 || word(&tx["blockHash"], "tx block")? != hash {
                return Err(format!("transaction {} is not at its block position", hex_word(&tx_hash)));
            }
            txs.push(Tx { hash: tx_hash, from: address(&tx["from"], "tx from")?,
                to: if tx["to"].is_null() { None } else { Some(address(&tx["to"], "tx to")?) },
                input: data(&tx["input"], "tx input")?, nonce: quantity(&tx["nonce"], "tx nonce")?, index: index as u64 });
            let receipt = rpc.call("eth_getTransactionReceipt", json!([hex_word(&tx_hash)]))?;
            if word(&receipt["transactionHash"], "receipt hash")? != tx_hash || word(&receipt["blockHash"], "receipt block")? != hash {
                return Err(format!("receipt of {} does not match its transaction", hex_word(&tx_hash)));
            }
            let mut receipt_logs = Vec::new();
            for log in receipt["logs"].as_array().ok_or("receipt without logs")? {
                receipt_logs.push(Log { address: address(&log["address"], "log address")?, topics: log_topics(log)?,
                    data: data(&log["data"], "log data")?, index: quantity(&log["logIndex"], "log index")? });
            }
            receipts.insert(tx_hash, Receipt { status: quantity(&receipt["status"], "receipt status")?,
                block: quantity(&receipt["blockNumber"], "receipt block")?,
                index: quantity(&receipt["transactionIndex"], "receipt index")?,
                gas_used: quantity(&receipt["gasUsed"], "gas used")?, logs: receipt_logs });
        }
        blocks.push(Block { number, hash, parent: word(&block["parentHash"], "parent hash")?, txs });
    }
    let genesis = blocks.first().map(|block| block.hash).ok_or("empty chain")?;
    let mut reader = Reader { rpc };
    let mut seats = Vec::new();
    for index in 0..=MAX_SEATS {
        let [account] = reader.call(&binding.router, "seatAccount(uint8)", &[word_u64(index as u64)], admission_block)?[..] else {
            return Err("seatAccount: expected one word".into());
        };
        let account = abi::address(&account).map_err(str::to_owned)?;
        if account == [0; 20] {
            break;
        }
        if index == MAX_SEATS {
            return Err("more Seats than the bound".into());
        }
        seats.push(account);
    }
    let admitted_set: BTreeSet<Address> = admitted_contracts(&binding).into_iter().collect();
    let points = model::required_state_points(&blocks, &receipts, &admitted_set, admission_block, completion, head);
    let mut state = BTreeMap::new();
    for block in points {
        state.insert(block, reader.state(&binding, &seats, block)?);
    }
    let mut code = BTreeMap::new();
    for contract in admitted_set {
        let hashes = CodeHashes { admission: reader.code_hash(&contract, admission_block)?,
            last: reader.code_hash(&contract, head)? };
        code.insert(contract, hashes);
    }
    Ok(Capture { chain_id, genesis, from: 0, to: head, blocks, receipts, state, seats, code, rpc_calls: reader.rpc.calls })
}

/// Every contract named by the admitted binding.
pub(crate) fn admitted_contracts(binding: &BindingV2) -> [Address; 9] {
    [binding.authority, binding.vault, binding.hook, binding.pool_manager, binding.router, binding.gc, binding.raw,
        binding.part, binding.controller]
}
