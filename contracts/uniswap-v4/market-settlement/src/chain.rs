//! Provenance for mined chain receipts.
//!
//! Private fields and a private constructor restrict minting `ChainProvenance` to
//! `crate::chain`. The Anvil adapter mints it from a canonical mined receipt and its
//! correlated settlement logs. The type is cloneable, and the public `Receipt::new` can
//! attach previously minted provenance to another receipt body. Receipt verification compares
//! the attested operation to the plan. The orchestrator also checks the authorized attempt,
//! binding digest, chain view and the operation's journaled transaction before publication.
//!
//! Struct literals are refused outside the module:
//!
//! ```compile_fail,E0451
//! use market_settlement::core::ChainProvenance;
//! let _ = ChainProvenance { chain_id: 31337, chain_view_id: [0; 32], hook: [0; 20], tx_hash: [1; 32],
//!     block_hash: [2; 32], block_number: 1, log_index: 0, settlement: panic!() };
//! ```
//!
//! and so is the constructor:
//!
//! ```compile_fail,E0624
//! use market_settlement::core::ChainProvenance;
//! let _ = ChainProvenance::attest(31337, [0; 32], [0; 20], [1; 32], [2; 32], 1, 0, panic!());
//! ```
pub mod abi;
pub mod anvil;

use crate::core::{Address, Word};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainProvenance {
    chain_id: u64,
    /// Genesis hash of the node the receipt was read from; must equal the journaled submission's view.
    chain_view_id: Word,
    /// Address that emitted the settlement log.
    hook: Address,
    tx_hash: Word,
    block_hash: Word,
    settlement: SettlementIdentity,
    block_number: u64,
    log_index: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SettlementIdentity {
    attempt_id: Word,
    binding_digest: Word,
    operation_id: crate::core::OperationId,
    payload_commitment: Word,
    ordinal: u64,
}

impl SettlementIdentity {
    fn new(deployment: &crate::core::DeploymentIdentity, op: &crate::core::MarketOperation) -> Self {
        Self { attempt_id: deployment.attempt_id, binding_digest: deployment.deployment_record_digest(),
            operation_id: op.id, payload_commitment: op.payload_commitment, ordinal: op.ordinal }
    }
}

impl ChainProvenance {
    /// Minted only inside `crate::chain`, from a mined receipt and its settlement log.
    fn attest(
        chain_id: u64, chain_view_id: Word, hook: Address, tx_hash: Word, block_hash: Word, block_number: u64,
        log_index: u64, settlement: SettlementIdentity,
    ) -> ChainProvenance {
        ChainProvenance { chain_id, chain_view_id, hook, tx_hash, block_hash, block_number, log_index, settlement }
    }

    pub fn chain_id(&self) -> u64 {
        self.chain_id
    }

    pub fn chain_view_id(&self) -> &Word {
        &self.chain_view_id
    }

    pub fn hook(&self) -> &Address {
        &self.hook
    }

    pub(crate) fn matches_attempt(&self, id: &crate::core::DeploymentIdentity) -> bool {
        self.chain_id == id.chain_id && self.hook == id.hook && self.settlement.attempt_id == id.attempt_id
            && self.settlement.binding_digest == id.deployment_record_digest()
    }

    pub(crate) fn matches_operation(&self, op: &crate::core::MarketOperation) -> bool {
        self.settlement.operation_id == op.id && self.settlement.payload_commitment == op.payload_commitment
            && self.settlement.ordinal == op.ordinal
    }

    pub fn tx_hash(&self) -> &Word {
        &self.tx_hash
    }

    pub fn block_hash(&self) -> &Word {
        &self.block_hash
    }

    pub fn block_number(&self) -> u64 {
        self.block_number
    }

    pub fn log_index(&self) -> u64 {
        self.log_index
    }
}

/// The only place chain provenance can be minted in tests: a relabeling port that stands in for the
/// Checkpoint 4 adapter. It exercises the `RequireChain` path end to end; it is compiled for unit
/// tests only and is not part of the library.
#[cfg(test)]
mod tests {
    use super::{ChainProvenance, SettlementIdentity};
    use crate::core::*;
    use crate::engine_start::EngineStart;
    use crate::fixtures::{p20_genesis_request, swap};
    use crate::journal::QuarantineReason;
    use crate::orchestrator::*;
    use crate::port::{ExecutionCall, Lookup, PortError, SettlementPort, ShockLog, SignedTx};
    use crate::shocks::{ShockSchedule, StaticDerivation};
    use crate::testchain::TestChain;
    use std::collections::BTreeMap;
    use std::ops::Range;

    fn identity() -> DeploymentIdentity {
        let (binding, accounts) = crate::fixtures::test_binding(6);
        DeploymentIdentity::new(binding, accounts).unwrap()
    }

    struct Tmp(std::path::PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!("ms-unit-{}-{tag}-{}", std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&path).unwrap();
            Tmp(path)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum RelabelAs { Own, OtherOperation, OtherTurn, OtherAttempt, OtherBinding }

    /// Relabels the TEST DOUBLE's receipts with chain provenance carrying the given deployment fields.
    #[derive(Clone)]
    struct Relabel {
        inner: TestChain,
        chain_id: u64,
        hook: Address,
        view: Option<Word>,
        source: RelabelAs,
        identity: DeploymentIdentity,
        fixture: bool,
        signed: std::sync::Arc<std::sync::Mutex<Vec<(Word, SettlementIdentity)>>>,
    }

    impl SettlementPort for Relabel {
        fn is_test_double(&self) -> bool { self.fixture }
        fn chain_view_id(&self) -> Result<Word, PortError> {
            self.inner.chain_view_id()
        }
        fn last_ordinal(&self) -> Result<u64, PortError> { self.inner.last_ordinal() }
        fn head_block(&self) -> Result<u64, PortError> { self.inner.head_block() }
        fn reserves(&self, pool: Pool) -> Result<Reserves, PortError> {
            self.inner.reserves(pool)
        }
        fn sign(&self, op: &MarketOperation, call: &ExecutionCall) -> Result<SignedTx, PortError> {
            let mut tx = self.inner.sign(op, call)?;
            let mut signed = self.signed.lock().unwrap();
            let mut settlement = SettlementIdentity::new(&self.identity, op);
            if self.source == RelabelAs::OtherAttempt { settlement.attempt_id = [0xfc; 32]; }
            if self.source == RelabelAs::OtherBinding { settlement.binding_digest = [0xfa; 32]; }
            if self.source == RelabelAs::OtherTurn && op.turn() == 2 { tx.tx_hash = signed[0].0; }
            signed.push((tx.tx_hash, settlement));
            Ok(tx)
        }
        fn broadcast(&self, tx: &SignedTx, op: &MarketOperation) -> Result<(), PortError> {
            self.inner.broadcast(tx, op)
        }
        fn shock_logs(&self, turns: Range<u32>) -> Result<Vec<ShockLog>, PortError> {
            self.inner.shock_logs(turns)
        }
        fn lookup(&self, id: &OperationId) -> Result<Lookup, PortError> {
            Ok(match self.inner.lookup(id)? {
                Lookup::Confirmed(r) => {
                    let view = self.view.unwrap_or(self.inner.chain_view_id()?);
                    let signed = self.signed.lock().unwrap();
                    let ordinal = if matches!(self.source, RelabelAs::OtherOperation | RelabelAs::OtherTurn) {
                        1
                    } else {
                        r.metadata.ordinal
                    };
                    let (hash, settlement) = signed[usize::try_from(ordinal - 1).unwrap()];
                    let chain = ChainProvenance::attest(self.chain_id, view, self.hook, hash, [0xbc; 32], 7, ordinal, settlement);
                    Lookup::Confirmed(Receipt::new(Provenance::Chain(chain), r.op_id, r.payload_commitment, r.position,
                        r.body.clone(), r.metadata, None))
                }
                other => other,
            })
        }
    }

    fn run(tag: &str, chain_id: u64, hook: Address, view: Option<Word>, source: RelabelAs,
        fixture_policy: Option<ProvenancePolicy>)
        -> (Tmp, Result<CommittedTurn, SettleError>, TestChain) {
        let mut req = p20_genesis_request().unwrap();
        let mut intents = vec![swap("RAW", "buy", 100_400, 1)];
        if source == RelabelAs::OtherOperation { intents.push(swap("RAW", "buy", 200_000, 1)); }
        let frames = req["agentInputs"].as_array_mut().unwrap();
        frames.splice(0..0, intents.into_iter().enumerate().map(|(index, intent)| serde_json::json!({
            "seatId": "0", "message": {"schemaVersion": "0.9", "type": "INTENT", "id": (index + 1).to_string(),
                "turn": "1", "intent": intent}
        })));
        req["agentInputPayloadBytes"] = serde_json::json!(frames.iter()
            .map(|frame| frame["message"].to_string().len().to_string()).collect::<Vec<_>>());
        let [raw, part] = Pool::ALL.map(|pool| Reserves::from_json(&req["prevState"]["pools"][pool.name()]).unwrap());
        let (mut binding, accounts) = crate::fixtures::test_binding(6);
        let seed = hex::decode(req["prevState"]["scenarioSeed"].as_str().unwrap()).unwrap().try_into().unwrap();
        binding.scenario_id = agent_capital_identity::scenario_id(&typehashes(), &seed);
        binding.ruleset_sha256 = hex::decode(req["prevState"]["rulesetSha256"].as_str().unwrap()).unwrap().try_into().unwrap();
        binding.match_domain = agent_capital_identity::match_domain(&typehashes(), binding.chain_id, &binding.attempt_id,
            &binding.scenario_id, &binding.ruleset_sha256);
        binding.first_turn = 1;
        (binding.raw_genesis_qty, binding.raw_genesis_mgc) = (raw.qty, raw.mgc);
        (binding.part_genesis_qty, binding.part_genesis_mgc) = (part.qty, part.mgc);
        binding.gc_supply = dec(&req["prevState"]["expectedSupplyMgc"]).unwrap();
        let identity = DeploymentIdentity::new(binding, accounts).unwrap();
        let schedule = ShockSchedule::derive(60, &StaticDerivation(BTreeMap::new()));
        let start = EngineStart::verify(&identity, &schedule, 1..=60, &[], &req).unwrap();
        let chain = TestChain::new(31337, identity.hook, raw, part);
        let tmp = Tmp::new(tag);
        let cfg = Config {
            engine_start: Some(start), mode: MarketMode::UniswapV4Local,
            policy: fixture_policy.unwrap_or(ProvenancePolicy::RequireChain), identity: identity.clone(),
            schedule, root: tmp.0.clone(), first_turn: 1,
        };
        let port = Relabel { inner: chain.clone(), chain_id, hook, view, source, identity,
            fixture: fixture_policy.is_some(), signed: Default::default() };
        let orchestrator = if fixture_policy == Some(ProvenancePolicy::RequireChain) {
            Orchestrator::new_for_tests(cfg, port)
        } else {
            Orchestrator::create(cfg, port)
        };
        let mut orchestrator = orchestrator.unwrap();
        let mut result = orchestrator.run_turn(&req);
        if source == RelabelAs::OtherTurn {
            let first = result.unwrap();
            req["prevState"] = first.output["state"].clone();
            req["lastEventSequence"] = first.output["events"].as_array().unwrap().last().unwrap()["sequence"].clone();
            req["scenarioContext"]["turn"] = serde_json::json!("2");
            for frame in req["agentInputs"].as_array_mut().unwrap() {
                frame["message"]["turn"] = serde_json::json!("2");
            }
            result = orchestrator.run_turn(&req);
        }
        (tmp, result, chain)
    }

    fn turn_checkpoints(tmp: &Tmp) -> usize {
        std::fs::read_dir(tmp.0.join(hex::encode(identity().attempt_id)).join("turn")).map(|d| d.count()).unwrap_or(0)
    }

    #[test]
    fn chain_provenance_with_the_deployment_identity_passes_the_contract_backed_gate() {
        let (tmp, result, chain) = run("gate-ok", 31337, identity().hook, None, RelabelAs::Own, None);
        let committed = result.unwrap();
        let receipts = contract_backed_gate(&committed.evidence).unwrap();
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].chain().chain_id(), 31337);
        assert_eq!(receipts[0].chain().chain_view_id(), &chain.chain_view_id().unwrap());
        assert!(committed.evidence.claims_uniswap_execution());
        assert_eq!(turn_checkpoints(&tmp), 1);
    }

    #[test]
    fn a_chain_receipt_from_another_chain_id_or_emitter_is_quarantined_and_never_published() {
        for (tag, chain_id, hook) in [("chain-id", 1, identity().hook), ("hook", 31337, [0x99; 20])] {
            let (tmp, result, _) = run(tag, chain_id, hook, None, RelabelAs::Own, None);
            assert!(matches!(result, Err(SettleError::Quarantined { reason: QuarantineReason::ReceiptDivergence, .. })),
                "{tag}: {result:?}");
            assert_eq!(turn_checkpoints(&tmp), 0, "{tag}");
        }
    }

    #[test]
    fn a_chain_receipt_read_from_another_chain_view_is_quarantined() {
        let (tmp, result, _) = run("view", 31337, identity().hook, Some([0xee; 32]), RelabelAs::Own, None);
        assert!(matches!(result, Err(SettleError::Quarantined { reason: QuarantineReason::ChainViewMismatch, .. })),
            "{result:?}");
        assert_eq!(turn_checkpoints(&tmp), 0);
    }

    #[test]
    fn rejects_a_receipt_relabelled_with_another_operations_chain_provenance() {
        let (tmp, result, chain) = run("other-op-hash", 31337, identity().hook, None, RelabelAs::OtherOperation, None);
        assert_eq!(chain.last_ordinal().unwrap(), 2, "both operations must have mined");
        assert!(matches!(result, Err(SettleError::Quarantined {
            reason: QuarantineReason::ReceiptDivergence, ref detail, ..
        }) if detail.contains("journaled submission")), "unexpected result: {:?}", result.as_ref().err());
        assert_eq!(turn_checkpoints(&tmp), 0);
    }

    #[test]
    fn rejects_another_turn_hash_even_if_a_port_journals_it_twice() {
        let (tmp, result, _) = run("foreign-turn", 31337, identity().hook, None, RelabelAs::OtherTurn, None);
        assert!(matches!(result, Err(SettleError::Quarantined { reason: QuarantineReason::ReceiptDivergence, .. })),
            "unexpected result: {:?}", result.as_ref().err());
        assert_eq!(turn_checkpoints(&tmp), 1, "the second Turn must not publish a checkpoint");
    }

    #[test]
    fn rejects_another_attempt_or_binding_even_if_the_hash_is_journaled_for_this_op() {
        for source in [RelabelAs::OtherAttempt, RelabelAs::OtherBinding] {
            let (tmp, result, chain) = run("foreign-attempt", 31337, identity().hook, None, source, None);
            assert_eq!(chain.last_ordinal().unwrap(), 1);
            assert!(matches!(result, Err(SettleError::Quarantined { reason: QuarantineReason::ReceiptDivergence, .. })),
                "unexpected result: {:?}", result.as_ref().err());
            assert_eq!(turn_checkpoints(&tmp), 0);
        }
    }

    #[test]
    fn fixture_configurations_refuse_chain_provenance_even_with_verified_start() {
        for policy in [ProvenancePolicy::RequireChain, ProvenancePolicy::AllowTestDouble] {
            let (tmp, result, chain) = run("fixture-chain-label", 31337, identity().hook, None, RelabelAs::Own, Some(policy));
            assert_eq!(chain.last_ordinal().unwrap(), 1);
            assert!(matches!(result, Err(SettleError::Quarantined { reason: QuarantineReason::ProvenanceRejected, .. })));
            assert_eq!(turn_checkpoints(&tmp), 0);
        }
    }

    #[test]
    fn only_chain_provenance_becomes_a_confirmed_receipt() {
        let id = identity();
        let plan = TurnPlan::new(2, serde_json::json!({"state": {}, "stateDigest": "00", "events": [
            {"type": "INTENT_COLLECTED", "payload": {"seat": "0", "intentIndex": "0", "intent":
                {"type": "swap", "pool": "RAW", "direction": "buy", "amountIn": "10", "minOut": "0"}}},
            {"type": "SWAP_EXECUTED", "payload": {"seat": "0", "intentIndex": "0", "pool": "RAW", "direction": "buy",
                "amountIn": "10", "amountOut": "1",
                "previousReserves": {"reserveQty": "100", "reserveMgc": "1000"},
                "newReserves": {"reserveQty": "99", "reserveMgc": "1010"}}}]})).unwrap();
        let op = &derive_operations(&plan, None, &id).unwrap()[0];
        let receipt = |provenance| Receipt::new(provenance, op.id, op.payload_commitment, 1,
            ReceiptBody::Swap { seat: 0, token_in: id.gc, token_out: id.raw, amount_in: 10, amount_out: 1, previous: Reserves { qty: 100, mgc: 1000 },
                new: Reserves { qty: 99, mgc: 1010 } }, ReceiptMetadata { ordinal: 1, tx_index: 0, gas_used: 0 }, None);
        for provenance in [Provenance::Native, Provenance::Simulation, Provenance::TestDouble { label: "x" }] {
            let verified = verify_receipt(op, receipt(provenance)).unwrap();
            assert!(!verified.is_chain_execution());
            assert_eq!(ConfirmedReceipt::try_from_verified(verified), Err(ReceiptError::NotChainProvenance));
        }
        let chain = ChainProvenance::attest(31337, [3; 32], id.hook, [1; 32], [2; 32], 5, 0, SettlementIdentity::new(&id, op));
        let verified = verify_receipt(op, receipt(Provenance::Chain(chain.clone()))).unwrap();
        let other = ChainProvenance::attest(31337, [3; 32], id.hook, [9; 32], [2; 32], 5, 0, SettlementIdentity::new(&id, op));
        assert_eq!(ConfirmedReceipt::new(other, verified.clone()), Err(ReceiptError::NotChainProvenance));
        let confirmed = ConfirmedReceipt::try_from_verified(verified).unwrap();
        assert_eq!(confirmed.chain(), &chain);
        let evidence = ExecutionEvidence::UniswapChain(vec![confirmed.clone()]);
        assert_eq!(contract_backed_gate(&evidence).unwrap(), &[confirmed]);
    }
}
