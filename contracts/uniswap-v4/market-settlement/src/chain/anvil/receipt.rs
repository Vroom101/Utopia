use serde_json::{json, Value};

use super::{abi, block_tag, data, invalid, layout, log_topics, position, quantity, topic, AnvilPort};
use crate::chain::{ChainProvenance, SettlementIdentity};
use crate::core::{addr_hex, hex32, verify_receipt, Address, Direction, MarketOperation, OpBody,
    Provenance, Receipt, ReceiptBody, ReceiptMetadata, Word};
use crate::manifest::{address, word};
use crate::port::{ExecutionCall, Lookup, PortError, SettlementPort};

pub(super) fn event<'a>(logs: &'a [Value], emitter: Address, signature: &str) -> Result<&'a Value, PortError> {
    let signature = topic(signature);
    let address = addr_hex(&emitter);
    let mut matches = logs.iter().filter(|entry| entry["address"] == address && entry["topics"][0] == signature);
    let result = matches.next().ok_or_else(|| invalid("settlement receipt is missing an expected event"))?;
    if matches.next().is_some() { return Err(invalid("settlement receipt has a duplicate event")); }
    Ok(result)
}

fn tx_word(input: &[u8], index: usize) -> Result<Word, PortError> {
    let start = 4 + index * 32;
    input.get(start..start+32).and_then(|value| value.try_into().ok()).ok_or_else(|| invalid("truncated settlement calldata"))
}

impl AnvilPort {
    pub(super) fn settlement_receipt(&self, op: &MarketOperation, settlement: &Value) -> Result<Lookup, PortError> {
        match self.checked_receipt(op, settlement) {
            Ok(receipt) => Ok(Lookup::Confirmed(receipt)),
            Err(PortError::Rejected(detail)) => Ok(Lookup::Inconsistent(detail)),
            Err(error) => Err(error),
        }
    }

    fn checked_receipt(&self, op: &MarketOperation, settlement: &Value) -> Result<Receipt, PortError> {
        self.checked_settlement_receipt(op, settlement, None)
    }

    pub(super) fn checked_settlement_receipt(&self, op: &MarketOperation, settlement: &Value,
        governed: Option<&ExecutionCall>) -> Result<Receipt, PortError>
    {
        let id = &self.identity;
        let hash = word(&settlement["transactionHash"], "settlement tx hash").map_err(invalid)?;
        let receipt = self.raw_receipt(&hash)?;
        let receipt_hash = word(&receipt["transactionHash"], "receipt tx hash").map_err(invalid)?;
        let block = quantity(&receipt["blockNumber"])?;
        let block_hash = word(&receipt["blockHash"], "receipt block hash").map_err(invalid)?;
        let tx_index = quantity(&receipt["transactionIndex"])?;
        let gas_used = quantity(&receipt["gasUsed"])?;
        if hash != receipt_hash || quantity(&receipt["status"])? != 1 || gas_used == 0
            || block == 0 || receipt["blockHash"] != settlement["blockHash"]
            || receipt["blockNumber"] != settlement["blockNumber"]
            || receipt["transactionIndex"] != settlement["transactionIndex"]
            || settlement["removed"] == true
        {
            return Err(invalid("settlement event and successful receipt disagree"));
        }
        let canonical = self.rpc.call("eth_getBlockByNumber", json!([block_tag(block), false]))?;
        if canonical["hash"] != receipt["blockHash"] || canonical["transactions"] != json!([hex32(&hash)])
            || tx_index != 0 || self.chain_view_id()? != self.genesis
        {
            return Err(invalid("settlement was not isolated in a canonical local Anvil block"));
        }
        let tx = self.rpc.call("eth_getTransactionByHash", json!([hex32(&hash)]))?;
        let input = data(&tx["input"])?;
        let expected = match governed {
            Some(call) => call.clone(),
            None => {
                let deadline = abi::uint64(tx_word(&input, if op.is_shock() { 16 } else { 19 })?).map_err(layout)?;
                ExecutionCall::for_operation(id, &self.schedule, op, deadline)?
            }
        };
        let deadline = expected.deadline_block;
        if input != expected.calldata || block > deadline || tx["hash"] != hex32(&hash)
            || address(&tx["from"], "transaction sender").map_err(invalid)? != expected.operator
            || address(&tx["to"], "transaction destination").map_err(invalid)? != expected.authority
        {
            return Err(invalid("mined calldata or signer differs from the authorized operation"));
        }
        let logs = receipt["logs"].as_array().ok_or_else(|| invalid("receipt has no event logs"))?;
        let hook_signature = if op.is_shock() { abi::ShockApplied::SIGNATURE } else { abi::OperationSettled::SIGNATURE };
        let hook_log = event(logs, id.hook, hook_signature)?;
        if ["address", "topics", "data", "logIndex", "blockHash", "transactionHash"]
            .into_iter().any(|key| hook_log[key] != settlement[key])
        {
            return Err(invalid("receipt does not include the indexed hook settlement event"));
        }

        let previous = self.reserves_at(op.pool(), &block_tag(block - 1))?;
        let new = self.reserves_at(op.pool(), &block_tag(block))?;
        let ordinal_before = self.amount_at(id.vault, "lastOrdinal()", &[], &block_tag(block - 1))?;
        let ordinal_after = self.amount_at(id.vault, "lastOrdinal()", &[], &block_tag(block))?;
        let pool_id = id.pool(op.pool()).pool_id;
        let (payload_commitment, ordinal, body) = match &op.body {
            OpBody::Swap(swap) => {
                let a = abi::OperationSettled::decode(&log_topics(hook_log)?, &data(&hook_log["data"])?).map_err(layout)?;
                let cash_log = event(logs, id.vault, abi::Settled::SIGNATURE)?;
                let b = abi::Settled::decode(&log_topics(cash_log)?, &data(&cash_log["data"])?).map_err(layout)?;
                let book_log = event(logs, id.hook, abi::CustomSwap::SIGNATURE)?;
                let c = abi::CustomSwap::decode(&log_topics(book_log)?, &data(&book_log["data"])?).map_err(layout)?;
                if a.logical_key != op.id || a.logical_key != b.logical_key || a.payload_commitment != b.payload_commitment
                    || (a.turn, a.seat, a.intent_index) != (swap.turn, b.seat, swap.intent_index)
                    || (a.amount_in, a.amount_out) != (b.amount_in, b.amount_out)
                    || (a.amount_in, a.amount_out) != (c.amount_in, c.amount_out)
                    || c.pool_id != pool_id || c.buy != (swap.direction == Direction::Buy) || c.post != new
                {
                    return Err(invalid("custodian and hook swap events disagree"));
                }
                (a.payload_commitment, b.ordinal, ReceiptBody::Swap { seat: b.seat, token_in: b.token_in,
                    token_out: b.token_out, amount_in: a.amount_in, amount_out: a.amount_out, previous, new })
            }
            OpBody::Shock(_) => {
                let hook = abi::ShockApplied::decode(&log_topics(hook_log)?, &data(&hook_log["data"])?).map_err(layout)?;
                let authority_log = event(logs, id.authority, abi::ShockSettled::SIGNATURE)?;
                let authority = abi::ShockSettled::decode(&log_topics(authority_log)?, &data(&authority_log["data"])?).map_err(layout)?;
                let ordinal_log = event(logs, id.vault, abi::ShockOrdinalConsumed::SIGNATURE)?;
                let ordinal = abi::ShockOrdinalConsumed::decode(&log_topics(ordinal_log)?, &data(&ordinal_log["data"])?).map_err(layout)?;
                if authority.attempt_id != id.attempt_id || hook.pool_id != pool_id
                    || hook.logical_key != op.id || authority.logical_key != op.id || ordinal.logical_key != op.id
                    || authority.ordinal != ordinal.ordinal || authority.turn != op.turn()
                    || (authority.turn, authority.inject, authority.magnitude_percent) != (hook.turn, hook.inject, hook.magnitude_percent)
                    || authority.previous != previous || hook.previous_qty != previous.qty
                    || new != (crate::core::Reserves { qty: authority.next_qty, mgc: previous.mgc }) || hook.new_qty != new.qty
                    || !(position(ordinal_log)? < position(hook_log)? && position(hook_log)? < position(authority_log)?)
                {
                    return Err(invalid("authority, custodian and hook shock events disagree"));
                }
                (hook.payload_commitment, ordinal.ordinal, ReceiptBody::Shock { requested: hook.requested_qty,
                    realized: hook.realized_qty, previous_qty: hook.previous_qty, previous_mgc: previous.mgc,
                    new_qty: hook.new_qty })
            }
        };
        if ordinal_before.checked_add(1) != Some(u128::from(ordinal)) || ordinal_after != u128::from(ordinal)
            || self.amount_at(id.hook, "consumed(bytes32)", &[op.id.0], &block_tag(block))? != 1
            || self.amount_at(id.hook, "consumed(bytes32)", &[op.id.0], &block_tag(block - 1))? != 0
        {
            return Err(invalid("settlement did not consume exactly the next ordinal and logical key"));
        }
        self.backing_at(&block_tag(block))?;
        let provenance = ChainProvenance::attest(id.chain_id, self.genesis, id.hook, hash, block_hash,
            block, quantity(&settlement["logIndex"])?, SettlementIdentity::new(id, op));
        let receipt = Receipt::new(Provenance::Chain(provenance), op.id, payload_commitment, position(settlement)?,
            body, ReceiptMetadata { ordinal, tx_index, gas_used }, None);
        verify_receipt(op, receipt.clone()).map_err(|e| invalid(format!("receipt differs from plan: {e:?}")))?;
        Ok(receipt)
    }
}
