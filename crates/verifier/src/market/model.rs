//! `utopia-chain-capture/v1`: the chain facts the verifier obtained itself over loopback RPC, and the rule that
//! decides which state points it must hold. The same rule runs at capture time and at verification time.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::identity::{Address, Word, hex_address, hex_word, parse_address, parse_word};
use crate::codec;

pub(crate) const CAPTURE_FORMAT: &str = "utopia-chain-capture/v1";
pub(crate) const MAX_BLOCKS: u64 = 100_000;
pub(crate) const MAX_CAPTURE_BYTES: usize = 512 << 20;
pub(crate) const MAX_SEATS: usize = 16;
pub(crate) const TOKENS: [&str; 3] = ["GC", "RAW", "PART"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Log {
    pub address: Address,
    pub topics: Vec<Word>,
    pub data: Vec<u8>,
    pub index: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Receipt {
    pub status: u64,
    pub block: u64,
    pub index: u64,
    pub gas_used: u64,
    pub logs: Vec<Log>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tx {
    pub hash: Word,
    pub from: Address,
    pub to: Option<Address>,
    pub input: Vec<u8>,
    pub nonce: u64,
    pub index: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    pub number: u64,
    pub hash: Word,
    pub parent: Word,
    pub txs: Vec<Tx>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reserves {
    pub qty: u128,
    pub mgc: u128,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Holdings {
    pub manager: u128,
    pub vault: u128,
    pub supply: u128,
    pub seats: Vec<u128>,
}

/// The authority's `attempt(attemptId)` view: lifecycle status and the operators in force.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AuthorityView {
    /// NONE 0, ADMITTED 1, FENCED 2, COMPLETED 3.
    pub status: u8,
    pub binding_digest: Word,
    pub journal_digest: Word,
    pub swap_operator: Address,
    pub shock_operator: Address,
}

pub(crate) const STATUS_ADMITTED: u8 = 1;
pub(crate) const STATUS_FENCED: u8 = 2;
pub(crate) const STATUS_COMPLETED: u8 = 3;

/// Chain state read with `eth_call` at one block number. Arrays are ordered GC, RAW, PART.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatePoint {
    pub raw: Reserves,
    pub part: Reserves,
    pub last_ordinal: u64,
    pub claims: [u128; 3],
    pub balances: [Holdings; 3],
    pub authority: AuthorityView,
}

/// Keccak-256 of the runtime code of one admitted contract at the admission block and at the last captured block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CodeHashes {
    pub admission: Word,
    pub last: Word,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Capture {
    pub chain_id: u64,
    pub genesis: Word,
    pub from: u64,
    pub to: u64,
    pub blocks: Vec<Block>,
    pub receipts: BTreeMap<Word, Receipt>,
    pub state: BTreeMap<u64, StatePoint>,
    pub seats: Vec<Address>,
    pub code: BTreeMap<Address, CodeHashes>,
    pub rpc_calls: u64,
}

/// Whether a transaction touches one of the admitted contracts (destination or any log emitter).
pub(crate) fn touches(tx: &Tx, receipt: Option<&Receipt>, admitted: &BTreeSet<Address>) -> bool {
    tx.to.is_some_and(|to| admitted.contains(&to))
        || receipt.is_some_and(|receipt| receipt.logs.iter().any(|log| admitted.contains(&log.address)))
}

/// The state points the verifier requires: the block before admission, the admission block, N-1 and N for every
/// transaction from the admission block on that touches an admitted contract, the completion block and the last
/// captured block.
pub(crate) fn required_state_points(blocks: &[Block], receipts: &BTreeMap<Word, Receipt>, admitted: &BTreeSet<Address>,
    admission: u64, completion: Option<u64>, to: u64) -> BTreeSet<u64> {
    let mut points = BTreeSet::from([admission.saturating_sub(1), admission, to]);
    points.extend(completion);
    for block in blocks.iter().filter(|block| block.number >= admission) {
        if block.txs.iter().any(|tx| touches(tx, receipts.get(&tx.hash), admitted)) {
            points.insert(block.number.saturating_sub(1));
            points.insert(block.number);
        }
    }
    points
}

type Parse<T> = Result<T, String>;

fn dec<T: std::str::FromStr>(value: &Value, locator: &str) -> Parse<T> {
    value.as_str().and_then(|text| codec::parse_unsigned::<T>(text).ok()).ok_or_else(|| locator.to_owned())
}

fn word(value: &Value, locator: &str) -> Parse<Word> {
    value.as_str().filter(|text| text.bytes().all(|b| !b.is_ascii_uppercase())).and_then(parse_word)
        .ok_or_else(|| locator.to_owned())
}

fn address(value: &Value, locator: &str) -> Parse<Address> {
    value.as_str().filter(|text| text.bytes().all(|b| !b.is_ascii_uppercase())).and_then(parse_address)
        .ok_or_else(|| locator.to_owned())
}

fn bytes(value: &Value, locator: &str) -> Parse<Vec<u8>> {
    value.as_str().filter(|text| text.bytes().all(|b| !b.is_ascii_uppercase()))
        .and_then(|text| text.strip_prefix("0x")).and_then(|hex| hex::decode(hex).ok())
        .ok_or_else(|| locator.to_owned())
}

fn object<'a>(value: &'a Value, keys: &[&str], locator: &str) -> Parse<&'a Map<String, Value>> {
    let object = value.as_object().ok_or_else(|| locator.to_owned())?;
    if object.len() != keys.len() || !keys.iter().all(|key| object.contains_key(*key)) {
        return Err(locator.to_owned());
    }
    Ok(object)
}

fn array<'a>(value: &'a Value, locator: &str) -> Parse<&'a [Value]> {
    value.as_array().map(Vec::as_slice).ok_or_else(|| locator.to_owned())
}

pub(crate) fn hex_bytes(bytes: &[u8]) -> String {
    format!("0x{}", hex::encode(bytes))
}

fn reserves_json(reserves: &Reserves) -> Value {
    json!({"qty": reserves.qty.to_string(), "mgc": reserves.mgc.to_string()})
}

fn reserves(value: &Value, locator: &str) -> Parse<Reserves> {
    object(value, &["qty", "mgc"], locator)?;
    Ok(Reserves { qty: dec(&value["qty"], locator)?, mgc: dec(&value["mgc"], locator)? })
}

impl Capture {
    pub(crate) fn to_json(&self) -> Value {
        let blocks: Vec<Value> = self.blocks.iter().map(|block| json!({
            "number": block.number.to_string(), "hash": hex_word(&block.hash), "parentHash": hex_word(&block.parent),
            "txs": block.txs.iter().map(|tx| json!({"hash": hex_word(&tx.hash), "from": hex_address(&tx.from),
                "to": tx.to.as_ref().map(hex_address), "input": hex_bytes(&tx.input), "nonce": tx.nonce.to_string(),
                "index": tx.index.to_string()})).collect::<Vec<_>>(),
        })).collect();
        let receipts: Map<String, Value> = self.receipts.iter().map(|(hash, receipt)| (hex_word(hash), json!({
            "status": receipt.status.to_string(), "blockNumber": receipt.block.to_string(),
            "transactionIndex": receipt.index.to_string(), "gasUsed": receipt.gas_used.to_string(),
            "logs": receipt.logs.iter().map(|log| json!({"address": hex_address(&log.address),
                "topics": log.topics.iter().map(hex_word).collect::<Vec<_>>(), "data": hex_bytes(&log.data),
                "logIndex": log.index.to_string()})).collect::<Vec<_>>(),
        }))).collect();
        let state: Map<String, Value> = self.state.iter().map(|(block, point)| {
            let tokens = |values: &[u128; 3]| -> Value {
                Value::Object(TOKENS.iter().zip(values).map(|(name, value)| ((*name).to_owned(), json!(value.to_string()))).collect())
            };
            let balances: Map<String, Value> = TOKENS.iter().zip(&point.balances).map(|(name, holdings)| ((*name).to_owned(), json!({
                "manager": holdings.manager.to_string(), "vault": holdings.vault.to_string(),
                "supply": holdings.supply.to_string(),
                "seats": holdings.seats.iter().map(u128::to_string).collect::<Vec<_>>()}))).collect();
            let view = &point.authority;
            (block.to_string(), json!({"RAW": reserves_json(&point.raw), "PART": reserves_json(&point.part),
                "lastOrdinal": point.last_ordinal.to_string(), "claims": tokens(&point.claims), "balances": balances,
                "authority": {"status": view.status.to_string(), "bindingDigest": hex_word(&view.binding_digest),
                    "journalDigest": hex_word(&view.journal_digest), "swapOperator": hex_address(&view.swap_operator),
                    "shockOperator": hex_address(&view.shock_operator)}}))
        }).collect();
        let code: Map<String, Value> = self.code.iter().map(|(address, hashes)| (hex_address(address),
            json!({"admission": hex_word(&hashes.admission), "last": hex_word(&hashes.last)}))).collect();
        json!({"format": CAPTURE_FORMAT, "profile": "TRUSTED_LOCAL_RPC", "chainId": self.chain_id.to_string(),
            "genesisHash": hex_word(&self.genesis), "fromBlock": self.from.to_string(), "toBlock": self.to.to_string(),
            "blocks": blocks, "receipts": receipts, "state": state,
            "seats": self.seats.iter().map(hex_address).collect::<Vec<_>>(), "code": code,
            "rpcCalls": self.rpc_calls.to_string()})
    }

    /// Strict parse: exact key sets, lowercase hex, decimal strings, bounded sizes. Returns the failing locator.
    pub(crate) fn from_json(value: &Value) -> Parse<Self> {
        object(value, &["format", "profile", "chainId", "genesisHash", "fromBlock", "toBlock", "blocks", "receipts",
            "state", "seats", "code", "rpcCalls"], "capture")?;
        let from: u64 = dec(&value["fromBlock"], "capture/fromBlock")?;
        let to: u64 = dec(&value["toBlock"], "capture/toBlock")?;
        if to < from || to - from >= MAX_BLOCKS {
            return Err("capture/toBlock".into());
        }
        let mut blocks = Vec::new();
        for (i, row) in array(&value["blocks"], "capture/blocks")?.iter().enumerate() {
            let locator = format!("capture/blocks/{i}");
            object(row, &["number", "hash", "parentHash", "txs"], &locator)?;
            let mut txs = Vec::new();
            for (j, tx) in array(&row["txs"], &locator)?.iter().enumerate() {
                let locator = format!("{locator}/txs/{j}");
                object(tx, &["hash", "from", "to", "input", "nonce", "index"], &locator)?;
                txs.push(Tx { hash: word(&tx["hash"], &locator)?, from: address(&tx["from"], &locator)?,
                    to: if tx["to"].is_null() { None } else { Some(address(&tx["to"], &locator)?) },
                    input: bytes(&tx["input"], &locator)?, nonce: dec(&tx["nonce"], &locator)?,
                    index: dec(&tx["index"], &locator)? });
            }
            blocks.push(Block { number: dec(&row["number"], &locator)?, hash: word(&row["hash"], &locator)?,
                parent: word(&row["parentHash"], &locator)?, txs });
        }
        let mut receipts = BTreeMap::new();
        for (hash, row) in value["receipts"].as_object().ok_or("capture/receipts")? {
            let locator = format!("capture/receipts/{hash}");
            object(row, &["status", "blockNumber", "transactionIndex", "gasUsed", "logs"], &locator)?;
            let mut logs = Vec::new();
            for (k, log) in array(&row["logs"], &locator)?.iter().enumerate() {
                let locator = format!("{locator}/logs/{k}");
                object(log, &["address", "topics", "data", "logIndex"], &locator)?;
                let topics = array(&log["topics"], &locator)?.iter().map(|topic| word(topic, &locator))
                    .collect::<Parse<Vec<_>>>()?;
                if topics.len() > 4 {
                    return Err(locator);
                }
                logs.push(Log { address: address(&log["address"], &locator)?, topics, data: bytes(&log["data"], &locator)?,
                    index: dec(&log["logIndex"], &locator)? });
            }
            let receipt = Receipt { status: dec(&row["status"], &locator)?, block: dec(&row["blockNumber"], &locator)?,
                index: dec(&row["transactionIndex"], &locator)?, gas_used: dec(&row["gasUsed"], &locator)?, logs };
            receipts.insert(word(&Value::String(hash.clone()), &locator)?, receipt);
        }
        let seats = array(&value["seats"], "capture/seats")?.iter().map(|seat| address(seat, "capture/seats"))
            .collect::<Parse<Vec<_>>>()?;
        if seats.is_empty() || seats.len() > MAX_SEATS {
            return Err("capture/seats".into());
        }
        let mut state = BTreeMap::new();
        for (block, row) in value["state"].as_object().ok_or("capture/state")? {
            let locator = format!("capture/state/{block}");
            let number: u64 = dec(&Value::String(block.clone()), &locator)?;
            if number.to_string() != *block {
                return Err(locator);
            }
            object(row, &["RAW", "PART", "lastOrdinal", "claims", "balances", "authority"], &locator)?;
            object(&row["claims"], &TOKENS, &locator)?;
            object(&row["balances"], &TOKENS, &locator)?;
            let view = &row["authority"];
            object(view, &["status", "bindingDigest", "journalDigest", "swapOperator", "shockOperator"], &locator)?;
            let authority = AuthorityView { status: dec(&view["status"], &locator)?,
                binding_digest: word(&view["bindingDigest"], &locator)?, journal_digest: word(&view["journalDigest"], &locator)?,
                swap_operator: address(&view["swapOperator"], &locator)?,
                shock_operator: address(&view["shockOperator"], &locator)? };
            let mut point = StatePoint { raw: reserves(&row["RAW"], &locator)?, part: reserves(&row["PART"], &locator)?,
                last_ordinal: dec(&row["lastOrdinal"], &locator)?, authority, ..StatePoint::default() };
            for (i, name) in TOKENS.iter().enumerate() {
                point.claims[i] = dec(&row["claims"][*name], &locator)?;
                let holdings = &row["balances"][*name];
                object(holdings, &["manager", "vault", "supply", "seats"], &locator)?;
                let seat_balances = array(&holdings["seats"], &locator)?.iter().map(|value| dec(value, &locator))
                    .collect::<Parse<Vec<u128>>>()?;
                if seat_balances.len() != seats.len() {
                    return Err(locator);
                }
                point.balances[i] = Holdings { manager: dec(&holdings["manager"], &locator)?,
                    vault: dec(&holdings["vault"], &locator)?, supply: dec(&holdings["supply"], &locator)?,
                    seats: seat_balances };
            }
            state.insert(number, point);
        }
        let mut code = BTreeMap::new();
        for (key, row) in value["code"].as_object().ok_or("capture/code")? {
            let locator = format!("capture/code/{key}");
            object(row, &["admission", "last"], &locator)?;
            code.insert(address(&Value::String(key.clone()), &locator)?,
                CodeHashes { admission: word(&row["admission"], &locator)?, last: word(&row["last"], &locator)? });
        }
        if value["format"] != CAPTURE_FORMAT || value["profile"] != "TRUSTED_LOCAL_RPC" {
            return Err("capture/format".into());
        }
        Ok(Self { chain_id: dec(&value["chainId"], "capture/chainId")?, genesis: word(&value["genesisHash"], "capture/genesisHash")?,
            from, to, blocks, receipts, state, seats, code, rpc_calls: dec(&value["rpcCalls"], "capture/rpcCalls")? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> Capture {
        let tx = Tx { hash: [1; 32], from: [2; 20], to: Some([3; 20]), input: vec![1, 2, 3], nonce: 0, index: 0 };
        let receipt = Receipt { status: 1, block: 1, index: 0, gas_used: 21000,
            logs: vec![Log { address: [3; 20], topics: vec![[4; 32]], data: vec![5], index: 0 }] };
        let holdings = Holdings { manager: 1, vault: 2, supply: 3, seats: vec![0] };
        let point = StatePoint { raw: Reserves { qty: 4000, mgc: 40_000_000 }, part: Reserves { qty: 1500, mgc: 43_200_000 },
            last_ordinal: 0, claims: [1, 2, 3], balances: [holdings.clone(), holdings.clone(), holdings],
            authority: AuthorityView { status: 1, binding_digest: [5; 32], journal_digest: [0; 32], swap_operator: [7; 20],
                shock_operator: [8; 20] } };
        Capture { chain_id: 31337, genesis: [9; 32], from: 0, to: 1,
            blocks: vec![Block { number: 0, hash: [9; 32], parent: [0; 32], txs: vec![] },
                Block { number: 1, hash: [8; 32], parent: [9; 32], txs: vec![tx] }],
            receipts: BTreeMap::from([([1; 32], receipt)]), state: BTreeMap::from([(1, point)]),
            seats: vec![[6; 20]], code: BTreeMap::from([([3; 20], CodeHashes { admission: [4; 32], last: [4; 32] })]),
            rpc_calls: 7 }
    }

    #[test]
    fn capture_round_trips_and_rejects_unknown_keys_and_uppercase() {
        let capture = sample();
        let value = capture.to_json();
        assert_eq!(Capture::from_json(&value).unwrap(), capture);
        let mut extra = value.clone();
        extra["blocks"][1]["txs"][0]["value"] = json!("0");
        assert!(Capture::from_json(&extra).is_err());
        let mut upper = value.clone();
        upper["genesisHash"] = json!(hex_word(&[0xab; 32]).to_uppercase().replace("0X", "0x"));
        assert!(Capture::from_json(&upper).is_err());
        let mut format = value;
        format["format"] = json!("utopia-chain-capture/v2");
        assert_eq!(Capture::from_json(&format), Err("capture/format".to_owned()));
    }

    #[test]
    fn state_points_follow_touching_transactions() {
        let capture = sample();
        let admitted = BTreeSet::from([[3u8; 20]]);
        let points = required_state_points(&capture.blocks, &capture.receipts, &admitted, 1, Some(1), 1);
        assert_eq!(points, BTreeSet::from([0, 1]));
        let none = required_state_points(&capture.blocks, &capture.receipts, &BTreeSet::new(), 1, None, 1);
        assert_eq!(none, BTreeSet::from([0, 1]));
    }
}
