# U4 START gate: specification (market-settlement)

Status: implemented by Worker C (Session 3) on the qualified U2 base `da6b5df`. Not yet independently reviewed.
Scope: `src/journal.rs`, `src/orchestrator.rs`. No economic rule, Solidity, vector, identity encoding or frozen
schema changed. Journals and runs without START_SEALED behave exactly as before.

## 1. Why

The economic specification resolves a Turn's START-phase RAW shock before any Agent observation of that Turn.
U2 settled the shock inside `run_turn`, together with the swaps, after the Agent frames were sealed. The START
gate moves only the shock's settlement and reconciliation ahead of the observations:

1. The Engine's pure dry step (every ACTIVE Seat sends WAIT) computes START.
2. `START_SEALED` is journaled; the dry input is written once.
3. If the Turn is scheduled, the shock goes PREPARED -> RESERVED -> SUBMITTED -> CONFIRMED_SUCCESS through the
   unchanged `settle_op` path (`executeShock`, deadline, shared ordinal, `check_shocks_before_signing`, G1,
   receipt provenance).
4. Chain reconciliation: G1 (exactly the scheduled `ShockApplied` log, equal to the plan and to the confirmed
   receipt; none for an unscheduled Turn), the shared ordinal, and the chain's RAW and PART reserves equal the
   post-START pools (PART and GC never move at START).
5. Only then does the host build and deliver observations and collect Agent actions (outside this crate).
6. `run_turn(real request)`: FRAMES_SEALED -> PLAN_COMPUTED. The real plan must derive the identical shock
   operation (byte-identical op JSON, same id, commitment and ordinal) and the identical START; otherwise the
   attempt is quarantined (`PlanDigestMismatch`). The confirmed shock is not resubmitted. Swaps settle, then G2,
   the checkpoint, TURN_COMMITTED, and APPLIED for every operation of the Turn (shock included): the
   authoritative economic application of the whole Turn happens once, as before.

## 2. API for the runner (Worker B)

All in `market_settlement::orchestrator`.

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartSettled {
    pub turn: u32,
    pub shock_op: Option<OperationId>,   // None for an unscheduled Turn
    pub shock_tx: Option<Word>,          // tx hash of the shock settlement, when the journal knows it
    pub post_start: [Reserves; 2],       // [RAW, PART], reconciled against the chain
}

impl<P: SettlementPort> Orchestrator<P> {
    /// Call once, right after `Orchestrator::create` / `resume`. No `Config` change.
    pub fn require_start_gate(&mut self);
    /// Call right after the dry step and BEFORE any observation of the Turn is built or delivered.
    pub fn settle_start(&mut self, dry_request: &Value) -> Result<StartSettled, SettleError>;
    /// Unchanged signature. Call with the real step request after the Agents replied.
    pub fn run_turn(&mut self, request: &Value) -> Result<CommittedTurn, SettleError>;
}
```

Runner sequence per Turn: `dry_request` = the exact JSON given to the dry `economy_engine::step`;
`settle_start(&dry_request)`; (optionally check `post_start` == dry output `state.pools`, which `settle_start`
already enforces); build and deliver observations; collect actions; `run_turn(&real_request)`.

`dry_request` requirements: the same `ruleset`, `prevState`, `scenarioContext` and `lastEventSequence` as the
real request; every `agentInputs[*].message.type == "WAIT"`; `runtimeFailureObservations == []`.

### Errors (`SettleError`) and what they mean for the runner

| Situation | Variant | Journal effect |
|---|---|---|
| Orchestrator in `NativeReference` mode | `ExecutionAuthorization` | none |
| Turn outside the scenario / authorized range; first Turn not the verified Engine start | `ExecutionAuthorization` | none |
| `dry_request` carries a non-WAIT frame or a runtime failure; the dry plan derives a swap | `ExecutionAuthorization` | none |
| The Turn's FRAMES_SEALED or TURN_COMMITTED already exists (its START is closed) | `Continuity` | none |
| New START that does not continue the committed ledger (earlier Turn open, Turn skipped, prior state or event cursor not the committed one) | `Continuity` | none |
| Dry output pools differ from the post-START pools (Engine inconsistency) | `Derive(Malformed)` | none |
| Chain reserves differ from `prevState` pools before START, or the shock slot is already pending/consumed | `Quarantined { ReserveDivergence / UnjournaledSubmission }` | attempt fenced |
| START shock missing / unscheduled / mismatching the schedule | `Quarantined { ShockGateFailed }` | attempt fenced |
| A different dry request for a sealed START, or the recomputed START differs from START_SEALED | `Quarantined { PlanDigestMismatch }` | attempt fenced |
| G1 fails after the shock (log missing, duplicated, or not the confirmed receipt) | `Quarantined { ShockGateFailed }` | attempt fenced |
| Post-START chain reserves differ from the post-START pools | `Quarantined { ReserveDivergence }` | attempt fenced |
| Shock settlement failures | the existing classes: `Infrastructure` (B), `OutcomeUnknown` (C), `Quarantined` (D) | as in U2 |
| Simulated crash (`set_checkpoint`) | `Interrupted(point)` | as in U2 |
| `run_turn` with the gate and no START_SEALED for the Turn | `ExecutionAuthorization` (text contains `START_SEALED`) | none |
| `run_turn` on a Turn with START_SEALED whose shock is not CONFIRMED_SUCCESS (gate or not) | `ExecutionAuthorization` (text contains `not confirmed`) | none |
| `run_turn` whose prior state, START events, post-START pools or shock op differ from START_SEALED | `Quarantined { PlanDigestMismatch }` | attempt fenced |
| `finish` while a Turn has START_SEALED but no TURN_COMMITTED | `Unfinished { turn }` | none |

`Infrastructure`/`OutcomeUnknown`/`Interrupted`: call `settle_start` again with the SAME dry request (the
journal continues; at most one shock transaction is ever mined). A host-loss policy (fence) is the runner's
decision, unchanged from U2.

### Recovery

- `settle_start` is idempotent. After success, calling it again appends nothing and returns the same
  `StartSettled` (after re-reconciling the chain). After a crash at any `MarketCheckpoint` inside it
  (BeforeReserve, AfterReserve, BeforeJournalSubmitted, BeforeBroadcast, AfterBroadcast, AfterMined), calling it
  again with the same dry request finishes the shock with exactly one on-chain submission.
- A crash after START_SEALED and before FRAMES_SEALED: `settle_start(same dry)` then `run_turn(same real)`.
- A torn PREPARED record of the START shock (lost tail): `settle_start` re-registers it.
- After FRAMES_SEALED: recover with `run_turn` / `resume_turn` as in U2 (`settle_start` returns `Continuity`).
- `Orchestrator::resume` recovering an outstanding START shock with an advanced custodian ordinal
  reconstructs the operation from `evidence/turn-XXXXXX-start-input.json` (checked against `dryInputSha256`
  and `startDigest`) instead of the frames input.
- Through `settle_start`, a shock cannot confirm on chain before `START_SEALED` is persisted. The
  orchestrator first checks that the shock slot is unconsumed and that the reserves match the prior
  Engine state. It writes the dry input, persists `START_SEALED`, and then records `PREPARED` and
  `RESERVED`. It signs the transaction, persists `SUBMITTED` with the signed bytes, and broadcasts.
  After verifying the mined receipt, it persists `CONFIRMED_SUCCESS`. If an external shock operator
  consumes the slot before its START is sealed, the pre-START lookup fences the attempt with
  `UNJOURNALED_SUBMISSION`. The journal records the fence without registering or adopting the shock.

## 3. Journal record START_SEALED (`market-journal/v1`)

Envelope: `kind = "START_SEALED"`, `turn` required (the Turn), `opId`/`from`/`to` must be null (A-3).

Body (required fields, value may be null only where stated):

| Field | Value |
|---|---|
| `dryInputSha256` | `0x` + SHA-256(`"market-start-input/v1"` ‖ canon(dry request)) |
| `prevStateDigest` | `0x` + SHA-256(canon(dry request `prevState`)) (same encoding as FRAMES_SEALED) |
| `startDigest` | `0x` + SHA-256(`"market-start/v1"` ‖ canon({`startEvents`, `postStart`:{`RAW`,`PART`}})) where `startEvents` = the plan's events up to and including the last `OBSERVATION_ISSUED` (the Engine's START phase; it does not depend on Agent inputs) |
| `chainViewId` | the port's chain view at sealing (the attempt's chain view if this is its first contact) |
| `shockOpId` | the START shock's operation id, or `null` for an unscheduled Turn |

Informational fields also written: `dryPlanDigest`, `postStart`. The dry request is stored write-once at
`<attempt>/evidence/turn-XXXXXX-start-input.json`. The START shock's PREPARED body has the same fields
`register` writes (`op`, `planDigest`, `planOpIndex`, `prevStateDigest`, `nextStateDigest`, here of the DRY
plan) plus `startDigest`.

### Ordering rules (writer, reload and strict verifier share `Model::check`)

1. START_SEALED(t) is refused once the attempt is quarantined or fenced (`Quarantined`; a closed journal
   refuses everything: `AttemptClosed`).
2. At most one per Turn (`DuplicateTurnRecord`).
3. Refused after TURN_COMMITTED(t) or FRAMES_SEALED(t) (`StartOrder`).
4. Allowed only where FRAMES_SEALED(t) would be: no other Turn sealed and uncommitted
   (`MissingTurnRecord{TURN_COMMITTED}`), t = last committed + 1, or `firstTurn` when nothing is committed
   (`TurnOutOfOrder` / `FirstTurnMismatch`).
5. `shockOpId` must be null or a 32-byte hex id (`Corrupt`).
6. PREPARED of Turn t:
   - the op START_SEALED(t) names may be registered without FRAMES_SEALED/PLAN_COMPUTED; it must be the Turn's
     first operation and a shock (`opType` 2), else `IllegalTransition`;
   - while START_SEALED(t) names an op that is not yet registered, any other op is `IllegalTransition`;
   - every other op (swaps) still needs FRAMES_SEALED(t) and PLAN_COMPUTED(t) (`MissingTurnRecord`);
   - under START_SEALED(t), no other shock may be registered (`IllegalTransition`).
7. FRAMES_SEALED(t) with a START_SEALED(t) that names a shock requires that shock CONFIRMED_SUCCESS or
   APPLIED (`StartOrder`). (Added beyond the dispatch text: it makes "shock confirmed before frames" a
   journal invariant that reload and the strict verifier enforce.)
8. ATTEMPT_CLOSED FINISHED with a START_SEALED Turn not committed: `MissingTurnRecord{TURN_COMMITTED}`.
9. Journals without START_SEALED: unchanged.

New error variant: `JournalError::StartOrder { turn: u32, reason: &'static str }`.
New record kind: `RecordKind::StartSealed`.

## 4. Orchestrator details

- `settle_start` preconditions, in order: `UniswapV4Local` mode; `refuse_if_ended`; `validate_live_identity`;
  Turn in the scenario; `EngineStart::check`; dry request shape; FRAMES_SEALED/TURN_COMMITTED absent;
  `check_continuity` (fresh START only); chain-view fence; sealed dry input equal (if sealed); first-Turn genesis
  reserves; operation derivation with `derive_operations_from` (only a shock may be derived).
- The ordinal stays `committed + ops.len()` for the Turn: the START shock is the Turn's first op, ordinal
  `committed + 1`, and the swaps follow.
- `run_turn` with START_SEALED: before FRAMES_SEALED it checks the request's `prevStateDigest`, the shock id and
  op JSON, and the real plan's `startDigest` (quarantine `PlanDigestMismatch`), then requires the shock
  confirmed (`ExecutionAuthorization`). The untouched-reserve check excludes the confirmed START shock and
  compares the chain with the post-START pools. `settle_op` on the CONFIRMED_SUCCESS shock returns at once
  (no resubmission). G2 then proves the shock log precedes the first swap.
- The attempt's chain view is fixed by its first START_SEALED, FRAMES_SEALED or SUBMITTED record.
- `require_start_gate` affects `UniswapV4Local` only; `NativeReference` is unchanged.

## 5. Evidence

See the Worker C report (commands, counts, mutants, hashes). Fixture tests: `tests/start_gate.rs` (TestChain,
TEST DOUBLE, not Uniswap execution). Live: `tests/anvil_live/start_gate.rs`
(`live_start_gate_settles_and_reconciles_the_shock_before_frames_then_swaps`, Anvil on 8621-8629).
