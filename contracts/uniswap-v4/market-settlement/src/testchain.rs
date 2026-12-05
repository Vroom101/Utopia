//! TEST DOUBLE. An in-memory stand-in for a settlement chain, used only by the tests.
//!
//! Every receipt it returns carries `Provenance::TestDouble`, so none of its results can ever be
//! counted as Uniswap execution (`ConfirmedReceipt` refuses them). It mirrors the plan: the numbers
//! it settles are the numbers of the operation it is given, and it only checks that its own book
//! equals the operation's expected pre-state. It therefore proves orchestration, journaling and
//! recovery plumbing, and nothing about the hook, the router or the AMM.
//!
//! The handle is `Clone` and shares its state, so a chain survives a "crashed" orchestrator.
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::canon::{canon, sha256};
use crate::core::{
    Address, MarketOperation, OpBody, OperationId, Pool, Provenance, Receipt, ReceiptBody, ReceiptMetadata, Reserves, Word,
};
use crate::port::{ExecutionCall, Lookup, PortError, Preflight, RevertInfo, SettlementPort, ShockLog, SignedTx};

pub const LABEL: &str = "TEST DOUBLE: not Uniswap execution";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mine {
    /// A broadcast transaction executes at once.
    Instant,
    /// A broadcast transaction waits in the mempool until `mine_pending`.
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShockTamper {
    /// `shock_logs` returns nothing (an omitted shock).
    Hide,
    /// Every shock log is returned twice (a duplicated shock).
    Duplicate,
    /// Shock logs appear to be positioned long after the Turn's swaps (a delayed shock).
    Delay,
    /// Reverse the reported settlement positions while keeping each Turn label.
    ReversePositions,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallCounts {
    pub chain_view: usize,
    pub reserves: usize,
    pub preflight: usize,
    pub sign: usize,
    pub broadcast: usize,
    pub lookup: usize,
    pub shock_logs: usize,
}

impl CallCounts {
    pub fn total(&self) -> usize {
        self.chain_view + self.reserves + self.preflight + self.sign + self.broadcast + self.lookup + self.shock_logs
    }
}

struct Inner {
    initial: [Reserves; 2],
    reserves: [Reserves; 2],
    epoch: u64,
    mine: Mine,
    consumed: BTreeSet<OperationId>,
    receipts: BTreeMap<OperationId, Receipt>,
    executions: BTreeMap<OperationId, usize>,
    failed: BTreeMap<OperationId, RevertInfo>,
    mempool: Vec<(SignedTx, MarketOperation)>,
    accepted: Vec<Word>,
    nonce: u64,
    last_ordinal: u64,
    block: u64,
    position: u64,
    shock_logs: Vec<ShockLog>,
    tx_count: usize,
    calls: CallCounts,
    drop_next: bool,
    fail_next: bool,
    timeout_next: bool,
    revert_next: Option<Option<String>>,
    perturb_out: Option<i128>,
    offline: bool,
    preflight_revert: Option<String>,
    tamper: Option<ShockTamper>,
}

#[derive(Clone)]
pub struct TestChain {
    inner: Arc<Mutex<Inner>>,
}

fn index(pool: Pool) -> usize {
    match pool {
        Pool::Raw => 0,
        Pool::Part => 1,
    }
}

fn raw_tx(op: &MarketOperation, nonce: u64, deadline: u64) -> Vec<u8> {
    canon(&json!({"op": op.id.hex(), "commitment": crate::canon::hex32(&op.payload_commitment), "nonce": nonce, "ordinal": op.ordinal, "deadlineBlock": deadline}))
        .into_bytes()
}

impl Inner {
    fn view(&self) -> Word {
        sha256(&[b"testchain-view", &self.epoch.to_be_bytes()])
    }

    /// Execute `op` on the book. Returns a revert selector when the operation reverts.
    fn execute(&mut self, op: &MarketOperation, commitment: Option<Word>, deadline: u64) -> Result<(), Option<String>> {
        if self.consumed.contains(&op.id) {
            return Err(Some("OperationAlreadyConsumed".into()));
        }
        if self.block > deadline {
            return Err(Some("Expired".into()));
        }
        if self.last_ordinal.checked_add(1) != Some(op.ordinal) {
            return Err(Some("WrongOrdinal".into()));
        }
        if let Some(revert) = self.revert_next.take() {
            return Err(revert);
        }
        let book = index(op.pool());
        let delta = self.perturb_out.take().unwrap_or(0);
        let body = match &op.body {
            OpBody::Swap(s) => {
                if self.reserves[book] != s.previous {
                    return Err(Some("StaleReserves".into()));
                }
                self.reserves[book] = s.new;
                ReceiptBody::Swap {
                    seat: s.seat, token_in: s.token_in, token_out: s.token_out,
                    amount_in: s.amount_in,
                    amount_out: (s.expected_out as i128 + delta) as u128,
                    previous: s.previous,
                    new: s.new,
                }
            }
            OpBody::Shock(s) => {
                if self.reserves[book] != (Reserves { qty: s.previous_qty, mgc: s.previous_mgc }) {
                    return Err(Some("StaleReserves".into()));
                }
                self.reserves[book].qty = s.new_qty;
                ReceiptBody::Shock {
                    requested: s.requested, realized: s.realized, previous_qty: s.previous_qty, previous_mgc: s.previous_mgc, new_qty: s.new_qty,
                }
            }
        };
        self.position += 1;
        self.last_ordinal = op.ordinal;
        self.consumed.insert(op.id);
        *self.executions.entry(op.id).or_default() += 1;
        self.failed.remove(&op.id);
        if let OpBody::Shock(s) = &op.body {
            self.shock_logs.push(ShockLog {
                turn: s.turn, inject: s.inject, magnitude_percent: s.magnitude_percent, requested: s.requested,
                realized: s.realized, previous_qty: s.previous_qty, new_qty: s.new_qty, position: self.position,
            });
        }
        self.receipts.insert(op.id, Receipt::new(
            Provenance::TestDouble { label: LABEL },
            op.id,
            commitment.unwrap_or(op.payload_commitment),
            self.position,
            body,
            ReceiptMetadata { ordinal: op.ordinal, tx_index: 0, gas_used: 0 },
            None,
        ));
        Ok(())
    }

    fn mine(&mut self, tx: &SignedTx, op: &MarketOperation) {
        self.block += 1;
        let result = self.execute(op, None, tx.deadline_block);
        self.nonce += 1;
        if let Err(selector) = result {
            self.failed.insert(op.id, RevertInfo { tx_hash: Some(tx.tx_hash), selector, proven_not_executable: true });
        }
    }
}

impl TestChain {
    pub fn new(chain_id: u64, hook: Address, raw: Reserves, part: Reserves) -> TestChain {
        let _ = (chain_id, hook);
        TestChain {
            inner: Arc::new(Mutex::new(Inner {
                initial: [raw, part], reserves: [raw, part], epoch: 0, mine: Mine::Instant,
                consumed: BTreeSet::new(), receipts: BTreeMap::new(), executions: BTreeMap::new(),
                failed: BTreeMap::new(), mempool: Vec::new(), accepted: Vec::new(), nonce: 0, block: 0, last_ordinal: 0, position: 0,
                shock_logs: Vec::new(), tx_count: 0, calls: CallCounts::default(), drop_next: false,
                fail_next: false, timeout_next: false, revert_next: None, perturb_out: None, offline: false, preflight_revert: None,
                tamper: None,
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("test chain lock")
    }

    // ---- inspection ----------------------------------------------------------------------------
    pub fn reserves_of(&self, pool: Pool) -> Reserves {
        self.lock().reserves[index(pool)]
    }

    pub fn execution_count(&self, id: &OperationId) -> usize {
        self.lock().executions.get(id).copied().unwrap_or(0)
    }

    pub fn consumed(&self, id: &OperationId) -> bool {
        self.lock().consumed.contains(id)
    }

    /// Accepted broadcasts (reverted ones included, dropped ones not).
    pub fn tx_count(&self) -> usize {
        self.lock().tx_count
    }

    pub fn accepted_tx_hashes(&self) -> Vec<Word> {
        self.lock().accepted.clone()
    }

    pub fn nonce(&self) -> u64 {
        self.lock().nonce
    }

    pub fn calls(&self) -> CallCounts {
        self.lock().calls
    }

    pub fn position_of(&self, id: &OperationId) -> Option<u64> {
        self.lock().receipts.get(id).map(|r| r.position)
    }

    /// The untampered shock logs.
    pub fn all_shock_logs(&self) -> Vec<ShockLog> {
        self.lock().shock_logs.clone()
    }

    // ---- fault injection -----------------------------------------------------------------------
    pub fn set_mine_mode(&self, mine: Mine) {
        self.lock().mine = mine;
    }

    /// Execute everything waiting in the mempool.
    pub fn advance_blocks(&self, blocks: u64) {
        self.lock().block += blocks;
    }

    pub fn mine_pending(&self) {
        let mut inner = self.lock();
        for (tx, op) in std::mem::take(&mut inner.mempool) {
            inner.mine(&tx, &op);
        }
    }

    /// The next broadcast returns `Ok` but the transaction is lost.
    pub fn drop_next_broadcast(&self) {
        self.lock().drop_next = true;
    }

    /// The next broadcast fails with an RPC error and sends nothing.
    pub fn fail_next_broadcast(&self) {
        self.lock().fail_next = true;
    }

    /// The next broadcast is accepted (and mined or queued) but the RPC call fails with a timeout:
    /// the caller cannot know whether the transaction was submitted.
    pub fn timeout_next_broadcast_after_accept(&self) {
        self.lock().timeout_next = true;
    }

    /// The next executed transaction reverts: `Some(name)` is a decoded hook error, `None` an
    /// infrastructure revert (out of gas).
    pub fn revert_next(&self, selector: Option<&str>) {
        self.lock().revert_next = Some(selector.map(str::to_string));
    }

    /// The next swap or shock settles with `amountOut` (or `realized`) off by `delta`.
    pub fn perturb_next_out(&self, delta: i128) {
        self.lock().perturb_out = Some(delta);
    }

    pub fn set_offline(&self, offline: bool) {
        self.lock().offline = offline;
    }

    pub fn set_preflight_revert(&self, selector: Option<&str>) {
        self.lock().preflight_revert = selector.map(str::to_string);
    }

    pub fn tamper_shock_logs(&self, tamper: ShockTamper) {
        self.lock().tamper = Some(tamper);
    }

    /// A node restart that lost its state: new chain view, empty history, genesis reserves.
    pub fn reset_unpersisted(&self) {
        let mut inner = self.lock();
        inner.epoch += 1;
        inner.reserves = inner.initial;
        inner.last_ordinal = 0;
        inner.block = 0;
        inner.consumed.clear();
        inner.receipts.clear();
        inner.failed.clear();
        inner.mempool.clear();
        inner.shock_logs.clear();
    }

    /// Execute `op` directly, outside any journal (executor key misuse or a forged log). With a
    /// commitment override the consumption carries a different payload.
    pub fn inject_executed(&self, op: &MarketOperation, commitment: Option<Word>) {
        let mut inner = self.lock();
        let mut op = op.clone();
        op.ordinal = inner.last_ordinal + 1;
        inner.block += 1;
        let _ = inner.execute(&op, commitment, u64::MAX);
    }

    /// Submit the operation a second time. Returns the revert selector the contract answers with.
    pub fn force_duplicate(&self, op: &MarketOperation) -> Option<String> {
        let mut inner = self.lock();
        if inner.consumed.contains(&op.id) {
            inner.nonce += 1;
            Some("OperationAlreadyConsumed".to_string())
        } else {
            None
        }
    }
}

impl SettlementPort for TestChain {
    fn is_test_double(&self) -> bool { true }
    fn chain_view_id(&self) -> Result<Word, PortError> {
        let mut inner = self.lock();
        inner.calls.chain_view += 1;
        if inner.offline {
            return Err(PortError::Unavailable("offline".into()));
        }
        Ok(inner.view())
    }

    fn last_ordinal(&self) -> Result<u64, PortError> {
        let inner = self.lock();
        if inner.offline { return Err(PortError::Unavailable("offline".into())); }
        Ok(inner.last_ordinal)
    }

    fn head_block(&self) -> Result<u64, PortError> {
        let inner = self.lock();
        if inner.offline { return Err(PortError::Unavailable("offline".into())); }
        Ok(inner.block)
    }

    fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> {
        let mut inner = self.lock();
        inner.calls.reserves += 1;
        if inner.offline {
            return Err(PortError::Unavailable("offline".into()));
        }
        Ok(inner.reserves[index(pool)])
    }

    fn preflight(&self, _op: &MarketOperation, _call: &ExecutionCall) -> Result<Preflight, PortError> {
        let mut inner = self.lock();
        inner.calls.preflight += 1;
        if inner.offline {
            return Err(PortError::Unavailable("offline".into()));
        }
        Ok(match &inner.preflight_revert {
            Some(selector) => Preflight::Reverted { selector: selector.clone() },
            None => Preflight::Agrees,
        })
    }

    fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> {
        let mut inner = self.lock();
        inner.calls.sign += 1;
        if inner.offline {
            return Err(PortError::Unavailable("offline".into()));
        }
        let raw = raw_tx(op, inner.nonce, call.deadline_block);
        Ok(SignedTx {
            signer: call.operator, nonce: inner.nonce, tx_hash: sha256(&[b"testchain-tx", &raw]), raw_tx: raw,
            max_fee_per_gas: 1_000_000_000, gas_limit: 500_000, deadline_block: call.deadline_block, chain_view_id: inner.view(),
        })
    }

    fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> {
        let mut inner = self.lock();
        inner.calls.broadcast += 1;
        if inner.offline {
            return Err(PortError::Unavailable("offline".into()));
        }
        if tx.raw_tx != raw_tx(op, tx.nonce, tx.deadline_block) {
            return Err(PortError::Rejected("transaction does not encode this operation".into()));
        }
        if std::mem::take(&mut inner.fail_next) {
            return Err(PortError::Unavailable("connection reset".into()));
        }
        if std::mem::take(&mut inner.drop_next) {
            return Ok(());
        }
        if tx.nonce < inner.nonce {
            return Err(PortError::Rejected("nonce too low".into()));
        }
        inner.tx_count += 1;
        inner.accepted.push(tx.tx_hash);
        match inner.mine {
            Mine::Instant => inner.mine(tx, op),
            Mine::Manual => inner.mempool.push((tx.clone(), op.clone())),
        }
        if std::mem::take(&mut inner.timeout_next) {
            return Err(PortError::Unavailable("rpc timeout after the node accepted the transaction".into()));
        }
        Ok(())
    }

    fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> {
        let mut inner = self.lock();
        inner.calls.lookup += 1;
        if inner.offline {
            return Err(PortError::Unavailable("offline".into()));
        }
        if let Some(receipt) = inner.receipts.get(id) {
            return Ok(Lookup::Confirmed(receipt.clone()));
        }
        if inner.mempool.iter().any(|(_, op)| op.id == *id) {
            return Ok(Lookup::Pending);
        }
        if let Some(info) = inner.failed.get(id) {
            return Ok(Lookup::Reverted(info.clone()));
        }
        Ok(Lookup::NotSeen)
    }

    fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> {
        let mut inner = self.lock();
        inner.calls.shock_logs += 1;
        if inner.offline {
            return Err(PortError::Unavailable("offline".into()));
        }
        let mut logs: Vec<ShockLog> = inner.shock_logs.iter().filter(|l| turns.contains(&l.turn)).cloned().collect();
        match inner.tamper {
            Some(ShockTamper::Hide) => logs.clear(),
            Some(ShockTamper::Duplicate) => logs = logs.iter().flat_map(|l| [l.clone(), l.clone()]).collect(),
            Some(ShockTamper::Delay) => logs.iter_mut().for_each(|l| l.position += 1000),
            Some(ShockTamper::ReversePositions) => {
                let positions: Vec<_> = logs.iter().rev().map(|log| log.position).collect();
                for (log, position) in logs.iter_mut().zip(positions) {
                    log.position = position;
                }
            }
            None => {}
        }
        Ok(logs)
    }
}
