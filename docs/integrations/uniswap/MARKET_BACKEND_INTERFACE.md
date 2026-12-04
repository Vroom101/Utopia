# Market backend interface

**Phase U1 proposal.** Put a match-scoped `MarketBackend` at the engine's market execution boundary. `NativeAmm` preserves the Rust transition and serves as the economic oracle. `UniswapV4Amm` submits the same authorized transition to a controlled hook and returns verified settlement evidence. Rust owns fees, attempts, account and inventory writes, event order, scoring and recovery of the Turn cursor. The custody and journal protocol is defined in the [custody design](ECONOMIC_LEDGER_CUSTODY_DESIGN.md). `crates/economy-engine/src/actions.rs:4–33,58–122`, `crates/economy-engine/src/lib.rs:230–242,286–320`, `docs/SCHEMAS_AND_INTERFACES.md:57–73`.

## Preserve the existing Tool path

1. Keep `INTENT { swap { pool, direction, amountIn, minOut } }`, decimal-string quantities, existing attempt accounting and collection ACKs. Keep the observation projection of cash, inventory, pools and shock notices. Agents continue to plan from Rust observations and never receive wallet credentials, signing access, settlement receipts, or a new chain-specific Tool. Wave 3's `buy_exact_units` computes inputs for this exact-in path and can produce more than the requested minimum. `docs/SCHEMAS_AND_INTERFACES.md:47–63`, `crates/agent-runtime/src/lib.rs:349–407`, `crates/agent-runtime/src/process.rs:57–98`, `crates/economy-engine/src/lib.rs:199–225`, `crates/native-agent/src/wave3/amm.rs:94–122`, `crates/native-agent/src/wave3/book.rs:293–306`.
2. Resolve in the engine's cyclic Seat and intent order. Charge `ACTION_FEE` once when due. After parameter and input-cap checks, verify spendable Seat balance, then check the native output, bounds and slippage in their existing order. Precompute the checked Rust writes, including the recipient cash or inventory cap, before authorizing a chain operation. Reserve only a native-valid input at the current reserve revision. Apply in order so a subsequent action uses the preceding committed fill. `crates/economy-engine/src/actions.rs:4–25,58–122`, `crates/economy-engine/src/lib.rs:17–18,146–159,278–299`.
3. Keep preview and replay free of side effects. Today `match-runner` calls a dry `step` with wait inputs and later calls the real `step` with collected frames. In U1, use a pure native projection for the dry path. Gate delivery of real observations on applying any designated START shock once and checking agreement with the projected observation digests. Only real resolution may submit swaps. Persist accepted frames and the engine cursor before side-effecting resolution. Resume a paused Turn from its sealed inputs. Keep the existing native `step` entry point usable for its current callers. `crates/match-runner/src/play.rs:69–78,211–267,268–312`, `crates/economy-engine/src/lib.rs:162–225,247–272,286–320`.
4. Emit the canonical ledger transfer, swap or shock event and action disposition from the engine after validated apply. Keep backend selector, operation journal, and chain proofs in U1 internal records. Do not add fields or event types to frozen schemas. Keep the verifier's independent native replay. For U1 evidence, independently correlate each canonical successful swap and each applied shock to its matching verified proof and flag any extra successful settlement. Existing verifier output alone establishes economic replay under its current model. It supplies no U1 receipt assurance. `crates/economy-engine/src/actions.rs:105–122`, `crates/economy-engine/src/shock.rs:43–48`, `crates/verifier/src/replay.rs:127–159`, `crates/verifier/src/replay/settlement.rs:165–223`, `crates/match-runner/src/replay.rs:56–104`, `docs/VERIFICATION_MODEL.md:25–64`, `docs/SCHEMAS_AND_INTERFACES.md:47–49,69–77`.

## Proposed trait

One method serves both swap modes for quote and settle. Recovery uses the operation ID and can return the same receipt after a restart. These are internal domain types and signatures for discussion. The inputs retain the existing match, Turn, and intent binding, and the receipt reflects the native event payload plus separate backend evidence. `crates/economy-engine/src/collection.rs:108–123`, `crates/economy-engine/src/actions.rs:58–122`, `crates/match-runner/src/offline.rs:241–261`, `docs/SCHEMAS_AND_INTERFACES.md:57–77`.

```rust
enum SwapAmount {
    ExactIn { amount_in: u128, min_out: u128 },
    ExactOut { amount_out: u128, max_in: u128 },
}

trait MarketBackend {
    fn read_reserves(
        &self,
        pool: Pool,
        at: &MarketCheckpoint,
    ) -> Result<ReserveSnapshot, MarketFailure>;

    fn quote(
        &self,
        reserves: &ReserveSnapshot,
        direction: Direction,
        amount: SwapAmount,
    ) -> Result<SwapQuote, MarketFailure>;

    fn settle(&mut self, swap: &AuthorizedSwap) -> Result<Settlement, MarketFailure>;

    fn apply_shock(&mut self, shock: &AuthorizedShock) -> Result<Settlement, MarketFailure>;

    fn reconcile(&mut self, operation: &OperationId) -> Result<Settlement, MarketFailure>;
}

enum Settlement {
    Pending,
    Confirmed(SettlementReceipt),
    NoSettlement(NonExecutionProof),
}

enum MarketFailure {
    RuleRejected(NativeReject),
    ExactOutputUnavailable,
    NativeArithmetic,
    Unauthorized,
    StaleRevision,
    Unavailable,
    OutcomeUnknown,
    BackendFailure,
    IntegrityMismatch,
}
```

## Method contracts

| Surface | Proposed semantics |
| --- | --- |
| `read_reserves` | Return both legs and the version of the matching pool at the requested match checkpoint, using a pinned/finalized chain view or the equivalent native state. The snapshot carries pool identity, reserve revision and Ruleset binding. Compare this with the ledger before authorizing execution. A stale/disagreeing revision fences the match. Observation values come from the applied Rust projection. `crates/economy-engine/src/lib.rs:199–225`, `crates/economy-engine/src/actions.rs:82–104`, `docs/VERIFICATION_MODEL.md:40–50`. |
| `quote` | Pure calculation from the supplied snapshot and bound Ruleset. Return both actual amounts and previous/next reserves. Mirror the engine's checked integer operations, floor, caps and inclusive bounds. The retail Wave 3 fee constants are 997/1000, and the gross input increases the reserve in full. The engine owns Seat balance and fee checks and preserves rejection precedence when calling the pure quote logic. `crates/economy-engine/src/lib.rs:44–73`, `crates/economy-engine/src/actions.rs:58–111`, `crates/native-agent/src/wave3/amm.rs:1–5,36–92`, `crates/native-agent/src/wave3/rules.rs:80–98`. |
| `settle` | Accept only an opaque, host-created `AuthorizedSwap` bound to a durable input reservation, operation ID, nonce, immutable payload and exact expected fill against the snapshot revision. Native execution produces a receipt staged with the engine's ledger transaction, so it needs no separate async commit. The v4 adapter returns `Pending` or a verified `Confirmed` receipt. Repeating the same invocation is idempotent. Receipts alone do not change Seat entitlements. `crates/economy-engine/src/actions.rs:76–122`, `crates/economy-engine/src/lib.rs:146–159,286–320`, [Uniswap v4-core v4.0.0, PoolManager](https://github.com/Uniswap/v4-core/blob/v4.0.0/src/PoolManager.sol#L97-L107). |
| `apply_shock` | Accept an `AuthorizedShock` only from the engine's scenario START path. Bind the distinguished operation ID, nonce, direction, magnitude, expected revision, requested and clipped realized quantity. Change the RAW quantity reserve alone and produce a receipt even when realization is zero. Use the same journal and finality rules. `crates/economy-engine/src/lib.rs:181–200`, `crates/economy-engine/src/shock.rs:21–48,51–85`. |
| `SettlementReceipt` | Include operation ID and commitment, pool, operation kind, actual amounts/direction or shock amounts, and previous and final reserves/revisions. Native provenance ties it to the committed Rust checkpoint and canonical inputs. EVM provenance carries chain ID, target contracts and pool key, successful transaction hash, block number/hash, log locator and finality reference. Validate stored operation data, receipt provenance, custody and the exact native result. The v4 `Swap` event precedes final hook-delta accounting. `crates/economy-engine/src/actions.rs:105–121`, `crates/economy-engine/src/shock.rs:43–48`, `docs/VERIFICATION_MODEL.md:38–50`, [Uniswap v4-core v4.0.0, PoolManager](https://github.com/Uniswap/v4-core/blob/v4.0.0/src/PoolManager.sol#L201-L231). |
| `reconcile` | Query the durable operation record and canonical evidence by ID, even if the submitter's response was lost. Return `Pending` when evidence remains ambiguous, the identical verified receipt for an already settled operation, or `NoSettlement` only with proof of no success and durable non-executability. This method never issues a fresh swap. Rust consumes the receipt once or releases an input only with the proof described in the custody design. `crates/match-runner/src/coordinator.rs:295–371`, `docs/VERIFICATION_MODEL.md:44–57`, [Ethereum consensus-specs v1.5.0, finalization](https://github.com/ethereum/consensus-specs/blob/v1.5.0/specs/phase0/beacon-chain.md#weigh_justification_and_finalization). |

### Exact-output contract

For the internal exact-output method, derive the lowest input that can reach the specified output. For input reserve `Rin`, output reserve `Rout`, requested output `y`, fee numerator `f` and denominator `d`, the generalized inverse is `ceil(d * Rin * y / (f * (Rout - y)))` for `0 < y < Rout`. Check intermediate widths and verify the candidate using the native forward transition, including both legs, min/max bounds and caller `max_in`. Accept only if its forward result equals `y` exactly. A floor step can skip a requested output, particularly with mGC on the output leg. Return `ExactOutputUnavailable` for a skipped output or an unattainable request under the input limit, without debiting input. Never truncate a native fill to match `y`. U1 uses exact output only for internal parity exercises. The new mode and generalized inverse are **UNVERIFIED** against differential vectors. `crates/economy-engine/src/actions.rs:58–112`, `crates/economy-engine/src/lib.rs:63–73`, `crates/native-agent/src/wave3/amm.rs:94–122`.

### Failure classification and evidence

- **Native rejection or arithmetic.** `RuleRejected` maps to the existing engine outcome only after the native validation path agrees, including its fee behavior. Preserve engine arithmetic errors as engine failures. `ExactOutputUnavailable` is an internal outcome. `Unauthorized` is an execution failure for rejected or out-of-scope authorization. `StaleRevision` requires reconciliation against the exact intended pre-state, with no re-quote at a new economic price. `crates/economy-engine/src/actions.rs:4–25,58–122`, `crates/economy-engine/src/lib.rs:44–73`, `crates/verifier/src/replay/settlement.rs:165–223`.
- **Pending or unavailable.** Pause the match on `Pending`, `Unavailable` or `OutcomeUnknown` while the operation could still settle. Reconcile by ID and keep the reservation. If resubmission is appropriate, use the identical authorized operation only after reconciliation. Release on conclusive `NoSettlement` evidence, never just an RPC failure or reverted transaction. A released native-valid attempt requires infrastructure recovery or quarantine. `crates/match-runner/src/coordinator.rs:295–371`, `docs/VERIFICATION_MODEL.md:44–57`, [Ethereum consensus-specs v1.5.0, finalization](https://github.com/ethereum/consensus-specs/blob/v1.5.0/specs/phase0/beacon-chain.md#weigh_justification_and_finalization).
- **Mismatch or backend failure.** Unexpected execution failure, unauthorized mutation, incompatible arithmetic, mismatched reserves or token movement, conflicting receipts for the same ID, or lost canonical finality stops admission pending reconciliation or quarantine. Retain diagnostics in internal evidence and preserve the frozen game event semantics. Proof packaging and verifier admission for U1 are **UNVERIFIED**. `crates/match-runner/src/coordinator.rs:340–371`, `crates/verifier/src/replay.rs:127–159`, `docs/VERIFICATION_MODEL.md:25–68`.

## Local acceptance criteria

**UNVERIFIED until exercised.** Require identical per-action accept/reject outcomes, integer in/out, reserves, cash, inventory, fees, canonical events, Turn digests and terminal marks from identical rules, genesis, scenario frames and intents. Cover both pairs and directions, exact-output skips, both reserve legs at bounds, fee/balance/rejection precedence, zero output, caps, slippage, arithmetic conversion, RAW inject/drain and zero-realized shock, same-Turn spending and bankruptcy. Assert zero chain writes in preview, exact custody flows in real swaps, and rejection of unauthorized callers, recipients, duplicated IDs and unexpected pool revisions. Interrupt before send, after broadcast, after mining, and after ledger apply. The mined-before-apply test must recover a single chain swap, a single ledger application and one ordered event sequence. Test local snapshot rollback separately and emulate pre-finality reorg recovery. `crates/economy-engine/src/actions.rs:4–25,58–122`, `crates/economy-engine/src/lib.rs:286–320`, `crates/economy-engine/src/shock.rs:29–48`, `crates/economy-engine/src/charges.rs:40–84`, `crates/match-runner/src/play.rs:227–242,305–312`, `docs/VERIFICATION_MODEL.md:44–74`, `contracts/anvil-tests/full-lifecycle.mjs:224–239`.
