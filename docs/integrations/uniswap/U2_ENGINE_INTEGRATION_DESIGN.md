# U2-A Engine integration design

Phase U2-A architecture audit and recommendation. Branch `feat/uniswap-v4-engine`, from U1 checkpoint `c3d9046`. This document changes no code, schema, contract or Ruleset. Labels: **VERIFIED** = read in source at the cited `file:line` in this audit; **INFERENCE** = reasoned from verified facts; **UNVERIFIED** = not established. Status labels unchanged: P20 UNCALIBRATED, `EXECUTION_NOT_VERIFIED` (`crates/verifier/src/lib.rs:78`), `RANKED_NOT_AUTHORIZED` (`crates/shared-schema/src/lib.rs:84`).

## 0. Verdict

| Question | Answer |
| --- | --- |
| Recommended design | **C**: external settlement orchestration around the unmodified Engine. The Engine computes the Turn as a pure plan; an orchestrator settles every planned market operation on the Uniswap v4 hook, proves each result equal to the plan, and only then commits the Engine output. |
| Engine crate changed | **No.** Zero diff under `crates/economy-engine/`. The U1 oracle stays pinned to the original native behaviour with no extra mechanism. |
| Frozen schema change | **None.** Mode, journal and receipts live in versioned sidecars (section 9). |
| P20 / Ruleset / economic policy change | **None.** |
| OWNER DECISION REQUIRED (schema or P20) | **No.** |
| Owner decisions recommended (non-schema, non-P20) | D1: accept that under C the Engine's number is authoritative and the chain must equal it (a "confirmed mirror", section 4.4). D2: bump the source integrity manifest (V7) for the small `match-runner` edit (section 8). D3: whether to request an optional hook revision check (identity V2, section 11). |

## 1. Verified call graph (what the Engine actually does)

Entry: `economy_engine::step(&Value) -> Result<Value>` (`lib.rs:248`). It is a pure function of one JSON request. It validates, builds a private `Engine` (`lib.rs:286-289`), runs the phases in fixed order, and returns `{state, events, toolAccounting, stateDigest}` (`lib.rs:319-320`). Nothing is persisted and nothing is partially returned: an `Err` discards all work.

| Stage | Source | What it does |
| --- | --- | --- |
| Supply check | `lib.rs:290`, `lib.rs:230-244` | Cash conservation before the Turn. |
| START | `lib.rs:162-228`, called at `lib.rs:291` | Clears notices, activates facilities and stores, completes jobs (`lib.rs:163-184`). Retail: applies `context["rawShock"]` when not null (`lib.rs:185-189`), then demand (`lib.rs:190`). Sets phase SNAPSHOT and emits one `OBSERVATION_ISSUED` per ACTIVE Seat with the SHA-256 of the observation, whose `pools` field is the post-shock state (`lib.rs:199-225`). |
| Shock apply | `shock.rs:29-49` | `requested = floor(prev*mag/100)`; drain clamps to `prev - minDrainReserveQty`, inject clamps to `amm.pools.RAW.maxReserveQty`; writes `pools.RAW.reserveQty` (`shock.rs:43`), sets `shockNotices` (`shock.rs:44`), emits `SHOCK_APPLIED` (`shock.rs:45-48`). Touches RAW quantity only. Emitted even when realized is 0. |
| Collection | `collection.rs:6-124` | Frame limits, attempt budget, per-Seat `pending` queue; emits `INTENT_COLLECTED` with `seat`, `intentIndex`, the full `intent` (`collection.rs:118-122`). Attempts are spent here, before resolution. |
| Resolution | `actions.rs:4-30` | Seats in cyclic priority (`lib.rs:279`, `actions.rs:6-7`); per Seat, intents in order. **Fee first** (`actions.rs:9-13`): cash below `actionFeeMgc` gives `NO_FEE_CASH` and no transfer; otherwise `ACTION_FEE` transfer to sink `FEE`. Then `swap` / `build` / `produce` / `offer_goods` / retail actions (`actions.rs:14-22`). Rejection emits `ACTION_REJECTED` (`actions.rs:24-26`). |
| Swap | `actions.rs:58-123` | See precedence table (section 5). Accepted: `transfer` (`actions.rs:113`), writes `pools[pool].reserveQty` and Seat inventory (`actions.rs:114-115`), emits `SWAP_EXECUTED` with `previousReserves`/`newReserves` (`actions.rs:116-120`), then `ACTION_ACCEPTED` (`actions.rs:121`). Cash leg reserve `reserveMgc` is written by `transfer` (`lib.rs:155-156`, `Account::balance` `lib.rs:98-106`). |
| Clearing, charges, supply, marks, digest | `lib.rs:294-318` | Retail clearing, mandatory charges, bankruptcy, final marks, `TURN_STATE_DIGEST`, `MATCH_END`. |

Callers of `step` (grep of the whole repository): `crates/match-runner/src/play.rs:75`, `crates/economy-engine/src/main.rs` (CLI adapter, `request.op == "step"`), `contracts/uniswap-v4/oracle/src/settlement.rs:185`, `oracle/examples/shock_vectors/generator.rs:1`, and three test files (`match-runner/tests/differential_retail.rs:185`, `retail_final_coverage.rs:60`, `coordinator/native/formal/tests/synthetic.rs:33`). `Cargo.toml` of the oracle path-depends on `../../../crates/economy-engine` (VERIFIED, `oracle/Cargo.toml:10`).

### Match loop (the only production caller)

`play_checked` (`play.rs:102-353`). Per Turn (`play.rs:211-313`):

1. Draw the Scenario context (`play.rs:212-224`; retail `RetailScenario::draw`, `retail_scenario.rs:133-169`). The RAW shock draw `raw_shock` (`retail_scenario.rs:172-179`) reads only the seed and Ruleset stream draws, never the Engine state.
2. **Dry step** with every ACTIVE Seat sending WAIT (`play.rs:227-236`). Its events give START output including any `SHOCK_APPLIED` and `OBSERVATION_ISSUED` digests. Nothing from it is kept except those.
3. Rebuild each Seat's Observation outside the Engine from the prior RECORD state plus the dry START events (`play.rs:239-243`, `state.rs:60` finds `SHOCK_APPLIED`), and require the digests to equal the Engine's (`play.rs:252-266`).
4. Deliver observations to live Agent processes, accept frames, per-Seat host digest check (`play.rs:268-303`).
5. **Real step** over the accepted frames (`play.rs:305`), observation digests re-compared (`play.rs:307-310`), then `events.extend` and `state = real["state"]` (`play.rs:311-312`). This is the only place a Turn is committed.

Errors: `EngineError` converts to `RunnerError` (`util.rs:36-37`); every `?` in the loop aborts the Match (`play.rs:236,305`). There is no per-Turn durable checkpoint in `play_checked`: state, events and Agent processes are in memory (INFERENCE from `play.rs:205-209,311-312`; no write in the loop).

### Coordinator and replay export

- `Coordinator::run_key` (`coordinator.rs:295-384`) writes `reserved.json` (`:309-311`) and `launched.json` (`:330`) before `adapter.execute`. If `launched.json` exists on restart it calls `adapter.recover` and returns `Interrupted` when that yields nothing (`:318-322`); it never relaunches a launched attempt. An `execute` error becomes `Interrupted` (`:331-337`). Up to `MAX_ATTEMPTS = 3` attempts (`:17,300`), but only after a candidate is void-sealed (`:375-381`). The `Adapter` trait (`:37-53`) already has `recover`.
- Evidence is built from `Played` (`play.rs:45-59`, `evidence::match_files`, `evidence.rs:145`). Replay export `to_replay_retail` requires a verified report with `evidence COMPLETE`, `commitment COMMITMENT_VERIFIED`, `ruleset NOT_CALIBRATED`, `mode EXHIBITION` (`replay/retail.rs:20-33`).
- Offline calibration reuses the loop via `play_offline` (`play.rs:98-100`, `offline.rs:284`) and stays native-only.
- Verifier: independent native replay (`verifier/src/replay.rs:127-160`, `replay/settlement.rs:73-97`, shocks `replay/retail.rs:234-266`). Report `execution` is fixed to `EXECUTION_NOT_VERIFIED` (`lib.rs:78`). Ops are only `verifyEvidence` and `verifyOfflineCalibration` (`lib.rs:25-27`); the latter is a precedent for a separate evidence class anchored out of band (`lib.rs:34-43`). Match manifest schema is closed (`schemas/retail/match-manifest.schema.json:75`).

## 2. Exactly where external settlement replaces the native state transition

Native transitions that move market state (all VERIFIED):

| Transition | Native write | Replaced by (in design C) |
| --- | --- | --- |
| RAW START shock | `shock.rs:43` (`pools.RAW.reserveQty`), event `shock.rs:45-48`; trigger `lib.rs:185-189` | Hook `applyRawShock` (`AgentCapitalMarketHook.sol:205-253`) settled **between the dry step and observation delivery** (`play.rs:236` to `play.rs:271`). The Engine's `SHOCK_APPLIED` stays the canonical event. |
| Accepted swap, reserve and cash legs | `actions.rs:113-115` (`transfer` writes `reserveMgc`, then `reserveQty`, inventory) | Router `executeSwap` -> `PoolManager.swap` -> hook `_beforeSwap` (`:286-325`), settled **between plan computation and commit** (`play.rs:305` to `play.rs:312`). |
| Rejected swap | Fee transfer persists (`actions.rs:13`), pools untouched, `ACTION_REJECTED` (`actions.rs:24-26`) | **Nothing.** Never submitted. The fee stays in the Rust ledger. |
| Observation pools | `lib.rs:215` (`self.state["pools"]`) | Stay native. Chain reserves are only compared to them. |

Everything else (fees, builds, production, retail, clearing, charges, bankruptcy, marks) has no market leg and stays Rust (custody design, "All other activity").

Consequence (INFERENCE): the Engine contains no seam today. Swap and shock are inline private methods on a monolithic in-memory struct; resolution of Seat k+1 reads state written by Seat k (`actions.rs:76-78` reads live `cashMgc`/inventory), so the economy is order-dependent within a Turn and settlement order must equal resolution order.

## 3. Hard constraints applied to every design

1. No network or RPC inside a deterministic economic function. `step` is such a function (VERIFIED pure; only `serde_json`, `alloy_primitives` without default features, `canonical-codec`, `hex`: `economy-engine/Cargo.toml`).
2. A reverted EVM transaction cannot preserve the 1 GC fee. The fee is a Rust ledger transfer (`actions.rs:13`) and must be committed by Rust only.
3. No automatic fallback to native. No simulated or native-computed number may be recorded as Uniswap execution.
4. Native rejection precedence (section 5) must be decided exactly once, by the Engine.

## 4. Design comparison

### 4.1 A: synchronous `MarketBackend` trait inside the Engine

Replace `actions.rs:82-121` and `shock.rs:29-49` with `backend.settle(...)` / `backend.apply_shock(...)` (the U1 sketch, `MARKET_BACKEND_INTERFACE.md` "Proposed trait").

### 4.2 B: prepare / settle / apply state machine

Split `step` into resumable phases: `prepare` (validate, START, collect, then per-op `Pending(op)` outputs), `settle` outside, `apply(receipt)` resumes. The U1 interface's `Settlement::Pending` and `reconcile` assume this.

### 4.3 C: external orchestration around an unchanged Engine

The Engine runs unmodified as a pure planner. A new orchestrator derives the ordered market operations from the plan's events, settles them, verifies equality, and commits.

### 4.4 Comparison

| Criterion | A: in-Engine trait | B: prepare/settle/apply | C: orchestration around Engine |
| --- | --- | --- | --- |
| Determinism impact | **Breaks** `step` purity: blocking RPC inside a deterministic function (violates constraint 1) unless the trait is a replay-from-journal object, which then needs C's journal anyway. All 8 `step` callers see a new signature or a default backend. | `step` splits in two pure halves plus external settle. Pure if carefully built, but intermediate `Engine` state must become serializable: `pending`, `seen_requests`, `offers`, `events`, `accounting`, `sequence`, `priority` are private non-serializable fields (`lib.rs:119-134`). | **None.** `step` is untouched and pure. RPC lives only in the orchestrator, outside any function that decides economics. |
| Crash recovery | Poor. Chain ops for Seats 1..k are mined while the in-memory step is lost; resume would need replaying the step up to op k with recorded receipts. | Good in principle (resume at the pending op) but requires persisting engine mid-state, a new frozen-ish format. | **Good.** A Turn is atomic in Rust (`play.rs:311-312` replaces state in one assignment). Recovery re-derives the same plan from sealed inputs, reconciles each op by operation ID, submits only unsettled ones, then commits once (section 7). |
| Exact parity | By construction if backend returns equal numbers, but Engine order-dependence (section 2) makes mid-step failure leave a half-settled Turn. | Same as A with explicit state. | **Exact by construction**: the committed bytes are the Engine's own output. The chain must match each plan event or the Turn is quarantined. U1 vectors prove equivalence for the accepted domain (U1 parity report). |
| Fee on rejection | Fee transfer occurs at `actions.rs:13` before the backend call. A backend failure errors the step (nothing kept); a native rejection never reaches the backend. Correct. | Correct if the fee is part of the prepared prefix. | **Correct and trivial.** The plan already contains the fee and the rejection event; rejected intents produce no op. A reverted native-valid op is infrastructure failure, never a game rejection (custody design, `RELEASED` row). |
| Frozen schema impact | `GameState`/events unchanged, but `step` input (frozen `INTERFACE_FREEZE` Revision 3 `StepInput`/`StepOutput`) must grow a backend/receipt channel, or backend travels out of band. | `StepInput/StepOutput` need a resume token or partial-state type: **frozen-interface change** (`interfaces/INTERFACE_FREEZE.md`). | **None.** |
| Size of change | Engine edits in `actions.rs`, `shock.rs`, `lib.rs` (about +250/-60 lines, INFERENCE) plus 8 call sites. Engine source hashes are pinned in `interfaces/INTEGRITY_MANIFEST_V3..V6.json` (e.g. V6 lines 62-69). | Engine refactor, new serializable phase state, new tests: largest (INFERENCE: >1,500 lines). | New crates (INFERENCE: 1,500 to 2,500 lines) plus about 40 lines in `match-runner/src/play.rs`. |
| Risk to U1 oracle | **High.** Oracle path-depends on the Engine and reads expected values from `step` (`oracle/src/settlement.rs:185`). Any Engine edit can move vector hashes (`swap a4965ba9`, `arithmetic 54bb4c1e`, `sequence 7729e92e`, `shock e0ce8916`). | High, same reason. | **None.** No Engine diff. |
| Oracle pin recommendation | If chosen: a frozen reference copy of the pre-change Engine would be required, creating two engines to keep equal. | Same. | Keep the path dependency as is. Add a CI guard that `crates/economy-engine/` is byte-identical to the U1 checkpoint (section 10). |
| Verifier independence | Verifier still replays natively; unchanged. | Same. | Same. |
| Honest weakness | none structural beyond above | complexity | The Engine, not the chain, produces the number; the chain is a proven mirror. See D1 below. |

**D1 (owner-visible, non-schema).** Under C the committed amounts are the Engine's, asserted equal to the on-chain amounts through a type that can only be constructed on exact equality. If the owner requires the chain value to be the value the Engine consumes, A or B is the only way, and each costs an Engine change and a frozen-interface change. Because U1 proved bit-exact parity for the supported domain, the consumed value is identical; C preserves the property "the chain cannot silently diverge" because divergence quarantines the Match. This is the main judgement call in this document.

## 5. Native rejection precedence and its mapping

The Engine plan is the single decision point; the orchestrator never re-implements precedence (avoids a second implementation drifting; the hook already mirrors the curve checks, U1 parity report). All rows VERIFIED in `actions.rs`.

| Order | Native outcome | Source | Decided by | Chain op? | Hook error if (wrongly) submitted |
| ---: | --- | --- | --- | --- | --- |
| 1 | `NO_FEE_CASH` (cash < 1,000 mGC), no fee transfer | `actions.rs:10-11` | Plan | No | n/a (not in hook) |
| 1b | Fee transferred to `FEE`, attempt kept | `actions.rs:13` | Plan | No | n/a |
| 2 | `PARAMS` (pool, direction, zero amount) | `actions.rs:63-65` | Plan | No | `PARAMS` |
| 3 | `QTY_CAP` (sell) / `INPUT_CAP` (buy) | `actions.rs:69-75` | Plan | No | `QTY_CAP` / `INPUT_CAP` |
| 4 | `INSUFFICIENT_BALANCE` (post-fee cash or inventory) | `actions.rs:76-81` | Plan | No | n/a (Seat funding is custody) |
| 5 | `ZERO_OUTPUT` | `actions.rs:89-91` | Plan | No | `ZERO_OUTPUT` |
| 6 | `OUTPUT_QTY_CAP` (buy) | `actions.rs:92-94` | Plan | No | `OUTPUT_QTY_CAP` |
| 7 | `RESERVE_BOUND` | `actions.rs:97-101` | Plan | No | `RESERVE_BOUND` |
| 8 | `SLIPPAGE` (output < minOut) | `actions.rs:102-104` | Plan | No | `SLIPPAGE` |
| - | Accepted | `actions.rs:105-121` | Plan | **Yes, one op** | n/a |

Hook error names are declared in `AgentCapitalMarketHook.sol:30-36`. Rows 1 and 4 have no hook analogue (U1 handoff limitation 2); they are Rust-ledger duties. A chain op is submitted only for an accepted swap, so a hook revert on a native-accepted op is by definition a divergence or infrastructure fault.

Optional defence in depth (PREFLIGHT, section 6.2): an `eth_call` simulation of the exact op against the live chain before broadcast, compared with the plan. A simulation consumes no key and is not execution evidence.

## 6. Recommended design C: components

### 6.1 Crates (new names; none replaces existing code)

| Crate | Role |
| --- | --- |
| `market-settlement-core` | Pure, no I/O. Types: `MarketOperation`, `OperationId`, `TurnPlan`, `ConfirmedTurn`, `OpState`, `MarketMode`, `ShockSchedule`; `derive_operations(plan_events, intents, deployment) -> Vec<MarketOperation>`; `verify_receipt(op, receipt) -> Result<VerifiedReceipt>`; identity derivation compatible with `contracts/uniswap-v4/identity-rs`. |
| `market-journal` | Durable append-only journal. Uses the same write-once-then-rename discipline as `coordinator/storage.rs:34-46`. |
| `market-evm` | Chain adapter implementing `SettlementPort` (RPC, signing handoff, log decoding). The only crate with network code. |
| `market-orchestrator` | The state machine and recovery logic. Implements the `TurnSettlement` trait that `match-runner` calls. |
| (existing) `match-runner` | Gains an optional `Option<&dyn TurnSettlement>` in `MatchSetup` and the two call sites below. |

### 6.2 Traits

```rust
/// Called by match-runner. None means native reference mode, behaviour byte-identical to today.
trait TurnSettlement {
    /// After the dry step, before observations are delivered. Settles the START shock, if scheduled.
    fn settle_start(&mut self, turn: u16, dry_events: &[Value], prev_state: &Value) -> Result<StartSettled>;
    /// After the real step computed the plan, before it is committed. Settles swaps in plan order.
    fn settle_turn(&mut self, turn: u16, plan: &TurnPlan) -> Result<ConfirmedTurn>;
    /// Called once at match end. Completeness checks (section 6.5).
    fn finish(&mut self, final_state: &Value) -> Result<MarketEvidence>;
}

trait SettlementPort {                       // implemented by market-evm
    fn deployment(&self) -> &DeploymentRecord;
    fn reserves(&self, pool: Pool, at: BlockRef) -> Result<OnChainReserves, PortError>;
    fn simulate(&self, op: &AuthorizedOp) -> Result<SimResult, PortError>;          // eth_call, PREFLIGHT
    fn submit(&self, op: &AuthorizedOp) -> Result<SubmissionRef, PortError>;
    fn lookup(&self, id: &OperationId) -> Result<OpStatus, PortError>;              // None | Pending | Confirmed(receipt) | Reverted
    fn shock_slots(&self, turn_range: Range<u32>) -> Result<Vec<ShockLog>, PortError>;
}

trait MarketJournal {                        // implemented by market-journal
    fn append(&mut self, entry: JournalEntry) -> Result<()>;        // durable (fsync) before return
    fn view(&self, attempt: &AttemptRef) -> Result<JournalView>;
}
```

### 6.3 Turn state machine

```text
TurnOpened -> StartSettled -> ObservationsDelivered -> FramesSealed -> PlanComputed
  -> Settling(op_1..op_n) -> AllConfirmed -> Committed
                    \-> Quarantined (terminal for the attempt)
Per op:  Planned -> Preflighted(optional) -> Submitted -> Confirmed -> (Committed with the Turn)
                                              \-> Unknown | Reverted -> reconcile -> Confirmed | Quarantined
```

Rules:

- `FramesSealed` writes the accepted frames, sizes and failure observations, the Scenario context and the previous state digest to the journal **before** any swap op is submitted. These are exactly the inputs of the real step (`play.rs:73-79`).
- `PlanComputed` runs the unchanged `step` and stores the plan digest (output state digest plus the ordered event digest).
- Ops are derived only from plan events: every `SWAP_EXECUTED` (`actions.rs:116`) correlated by `(seat, intentIndex)` with its `INTENT_COLLECTED` intent (`collection.rs:118-122`) for `minOut`, plus the START `SHOCK_APPLIED`. Order is the plan's event order (cyclic Seat priority).
- An op is submitted only after the previous op is `Confirmed` (one outstanding op per attempt, custody design).
- `Committed` is the single atomic step that executes the existing `events.extend` and `state = ...` (`play.rs:311-312`) and journals `Committed`.
- Nothing returns to native on any failure. Quarantine ends the attempt (section 7).

### 6.4 Journal records (internal sidecar, not frozen)

`JournalEntry` is versioned (`market-journal/v1`): attempt ref, `matchDomain`, Turn, op id, state transition, evidence (signed-tx hash and nonce before broadcast, receipt, block hash, log index, finality reference), plan digest, previous and next state digests. Write-once, hash-chained. Raw RPC responses are stored beside, never inside, canonical events.

### 6.5 Shock scheduling and "exactly one required shock per slot"

Facts: the RAW shock draw is state-independent (`retail_scenario.rs:172-179`); the hook consumes a slot per `(chain, hook, domain, scenario, turn, pool)` including zero-realized shocks (U1 `SECURITY_NOTES.md` shock section) but does **not** block swaps while a shock is pending and does not enumerate the schedule (`SECURITY_NOTES.md`, schedule section). So enforcement is the orchestrator's and verifier's job.

| Duty | Mechanism |
| --- | --- |
| Schedule derivation | At attempt start, derive `ShockSchedule` for Turns 1..N with an independent `RetailScenario::new(seed, rules)` and `draw(turn)` (`retail_scenario.rs:133`), never from the chain. Compute the Merkle root and compare with the hook's `shockScheduleRoot` and the published `DeploymentRecord`. Mismatch is refusal to start. |
| Ordering | `settle_start` is called after the dry step (`play.rs:236`) and before observation delivery (`play.rs:271`). Swap ops are not submittable in a Turn until `StartSettled`. |
| Exactly one per scheduled slot | Gate G1 (before delivering observations): if `schedule[t]` is some, a `ShockApplied(turn=t)` log with the scheduled direction and magnitude must be confirmed, and `(requested, realized, previous, new)` must equal the dry step's `SHOCK_APPLIED` payload (`shock.rs:45-48`). Hook rejects a duplicate (`DuplicateShock`), so at most one. Gate G2 (before `Committed`): if `schedule[t]` is none, no shock log exists for `t`. Gate G3 (`finish`): number of `ShockApplied` logs equals the number of scheduled slots, and each Turn has exactly one or zero. |
| Late or reordered shock | Detected by G1 (a Turn cannot advance past `StartSettled` without it) and by the verifier comparing log order. |
| Pre-turn reserve check | After shock and before observations: chain RAW and PART reserves must equal the Engine's `pools` for that Turn (prior RECORD state with the shock applied). Same check before `Committed` against the plan's final `pools`. |

### 6.6 Events and observations stay native

The committed `events` are the Engine's, unmodified, including `LEDGER_TRANSFER`, `SWAP_EXECUTED`, `SHOCK_APPLIED` and the `OBSERVATION_ISSUED` digests. The runner's existing observation rebuild and three digest checks (`play.rs:252-266,274-277,307-310`) remain. Chain receipts never enter `events`, `Played`, or any frozen schema; they go to the market sidecar (section 9). "Simulated receipt counts as Uniswap execution" is prevented by type: `ConfirmedTurn` can only be built from `VerifiedReceipt`s whose provenance is `Chain{chainId, hook, txHash, blockHash, logIndex}`; a `Native` or `Simulation` provenance cannot construct one.

## 7. Crash recovery (design C)

Recovery uses the coordinator's existing hook: `Adapter::recover` (`coordinator.rs:46-48`, `:318-322`), which already refuses to relaunch a launched attempt. The market `recover` additionally replays the journal.

| Crash point | State found | Recovery |
| --- | --- | --- |
| Before `PlanComputed` | Sealed frames, no ops | Recompute the plan from the sealed inputs (deterministic), continue. |
| After `PlanComputed`, before any submit | Plan digest only | Recompute, require equal digest, submit op 1. |
| After signing, before broadcast, or after broadcast before receipt | Op `Submitted` with tx ref | `lookup(op_id)` by operation ID and known tx hashes. `Unknown` keeps the Turn fenced. Resubmit only the identical authorized op, only after reconcile proves no success. |
| After mining op k, before journaling | Op k on chain, journal at k-1 | `lookup` finds it `Confirmed`; verify against the plan; continue with op k+1. One chain swap, one ledger application. |
| After all confirmed, before `Committed` | All `Confirmed` | Recompute plan, equality checks, commit once. |
| After `Committed`, before next Turn | Committed state digest | Read-only check; continue. |
| Op conclusively reverted although native-valid | Unexplained | **Quarantine.** Ops 1..k-1 are settled and cannot be undone, so the attempt ends; no native completion, no compensating swaps (custody design, "Reconciliation and failure"). |

Not solved by this design (UNVERIFIED, open question O1): Agent processes are in-memory (`play.rs:63-67`), so resuming a Match mid-Turn needs either deterministic Agent fast-forward by replaying recorded observations (the native agent uses `agentSeed`, `native-agent/src/lib.rs`; determinism of its full state is **UNVERIFIED**) or finishing only the open Turn and then ending the attempt. Public-chain finality (re-org before finality) is out of U2-A scope; the journal reserves a `finality_ref` field.

## 8. Change footprint and oracle protection

| Item | Change | Notes |
| --- | --- | --- |
| `crates/economy-engine/**` | **None** | Oracle (`oracle/Cargo.toml:10`) still drives the original `step`. Vector hashes unchanged. |
| `crates/match-runner/src/play.rs` | About 40 lines | `settle_start` call at `play.rs:236-271`; `settle_turn` between `play.rs:305` and `:311`; `finish` after the loop. |
| `crates/match-runner/src/lib.rs` | `MatchSetup` gains `market: Option<..>` and call sites pass `None`: `lib.rs:208`, `tournament.rs:91`, `offline.rs:284` | `play_offline` must reject `Some`. |
| Verifier | None in U2-A | See section 9. |
| `interfaces/INTEGRITY_MANIFEST_V6.json` | Pins `play.rs` (line 78) and `match-runner/src/lib.rs` (line 75) | **D2:** a V7 manifest is needed after the edit (INFERENCE that the V6 verifier tool then fails otherwise). |
| Oracle guard | CI check that `git diff c3d9046 -- crates/economy-engine` is empty and the six vector hashes match | Cheap and sufficient. If the owner ever wants an Engine change, pin the oracle first to a vendored read-only copy (`crates/economy-engine-reference`, hashes recorded) and diff-test both. |

## 9. Sidecars, modes and verifier safety (no frozen-schema change)

Frozen documents cannot carry the mode: the manifest is closed (`match-manifest.schema.json:75`), external references use a closed enum (`schemas/common.schema.json`, per migration plan section 3), the report is closed with `execution` fixed (`lib.rs:78`). Therefore:

| Sidecar | Content |
| --- | --- |
| `market-mode.v1.json` | `{ mode: NATIVE_REFERENCE \| UNISWAP_V4_LOCAL, deployment digest, attempt ref, journal digest }`. Native runs carry `NATIVE_REFERENCE` explicitly so absence is never read as "native". |
| `market-journal.v1.jsonl` | Section 6.4. |
| `market-receipts.v1.json` | Verified receipts, block and log references. |
| `deployment-record.v1.json` | U2-C output (section 12). |

The old verifier ignores unlisted files and would return `TRACE_VERIFIED` with `EXECUTION_NOT_VERIFIED` for a market-mode trace, which is true but silent about the mode (INFERENCE from migration plan section 3). Controls:

1. Admission gate in the coordinator adapter (`coordinator.rs:358`, `Adapter::replay`): a `UNISWAP_V4_LOCAL` attempt is not admitted on the legacy `verifyEvidence` result alone.
2. A new verifier operation `verifyMarketExecution`, a separate evidence class following the `verifyOfflineCalibration` precedent (`lib.rs:34-43`), anchored by an out-of-band digest. Its output never upgrades `execution` for the legacy op. Implemented in a later tranche (U2-D); UNVERIFIED until then.
3. Fail-closed hardening (small verifier change, later tranche): `verifyEvidence` rejects a bundle containing `market-*` sidecar paths, as it already does for `offline-calibration` paths (`crates/verifier/src/evidence.rs:76-78`, `OFFLINE_EVIDENCE_IN_TOURNAMENT_BUNDLE`).
4. Replay export (`replay/retail.rs:20-33`) stays unchanged; a market badge is a sidecar overlay, never a new field in the frozen replay input.

## 10. Test and acceptance plan (summary)

- Native mode byte-identity: with `market = None`, bundle bytes equal today's (existing e2e tests).
- Dual-run parity: same seed, same Agents, market mode on local EVM vs native: identical `events`, `finalMarks`, state digests; chain reserves equal state pools at every Turn.
- Fault injection (extend `Checkpoint` style, `coordinator.rs:56-63`): kill before submit, after broadcast, after mining, before commit, after commit; assert single chain swap, single ledger application, one event sequence.
- Adversarial: dropped shock, delayed shock, duplicate shock, reordered ops, hook revert on a native-valid op (must quarantine, never fall back).
- Rejection coverage: every row of section 5, asserting no op and fee retained.
- Confirm `crates/economy-engine` diff is empty and the oracle vector hashes are unchanged.

## 11. Dependencies on custody (U2-B) and authorization (U2-C): proposed shared interfaces

Facts these depend on (VERIFIED): the fixture router pays and pulls from registered Seat accounts directly (`SECURITY_NOTES.md` "Fixture simplification"); the hook has no pre-state check (`AgentCapitalMarketHook.sol:286-325`, identity fields in `OPERATION_IDENTITY.md`); the executor is the sole admission root and anyone holding its key can submit any unused slot (`SECURITY_NOTES.md` authorization root); seed does not check bounds (U1 review L1); domain rotation is not prevented on-chain.

```rust
// U2-B owns. Moves value so the chain can execute a Rust-valid op. Rust stays authoritative.
trait CustodyPort {
    fn fund(&self, op: &MarketOperation) -> Result<FundingReceipt>;     // exact input for exactly this op id, idempotent
    fn settle_out(&self, op: &MarketOperation, rec: &VerifiedReceipt) -> Result<()>;  // proceeds to the designated book
    fn conservation(&self, at: BlockRef, rust_state: &Value) -> Result<ConservationReport>; // equalities from custody design "Conservation check"
    fn fence(&self, attempt: &AttemptRef) -> Result<FenceReceipt>;      // revoke allowances, the only on-chain fence
}

// U2-C owns. Produces the executable authorization; scope is typed, never calldata.
trait OperationAuthorizer {
    fn authorize(&self, op: &MarketOperation, ctx: &AuthzContext) -> Result<AuthorizedOp>;
}
// AuthzContext: attempt ref, deployment digest, turn, plan digest, validity window.
// Permitted calls: router.executeSwap(OperationSwap), hook.applyRawShock(key,turn,inject,magnitude,proof). Nothing else.

// U2-C output.
struct DeploymentRecord {
    chain_id, hook, router, executor, shock_controller, vault, tokens: [gc, raw, part],
    pool_ids: [raw, part], match_domain, scenario_id, shock_schedule_root,
    runtime_code_hashes, attempt_ref, authorized_by: AuthorizationRef, published_at,
}
```

### ParticleCS boundary (documented, not implemented)

A governed smart account may later execute a narrowly scoped market operation by implementing `OperationAuthorizer` (a `GovernedAccountAuthorizer`). Required properties: (1) no unrestricted key in any Agent process, the Agent runtime sees only observations and emits the existing INTENT wire shape; (2) authorization covers exactly one `OperationId` and its payload commitment, which already binds pool, direction, amount, `minOut`, payer, recipient (`OPERATION_IDENTITY.md`); (3) target and selector allow-list limited to the two typed entry points above; (4) the recipient is bound to the Seat account; (5) validity window and one-use nonce independent of transaction nonces; (6) no arbitrary calldata, no token approvals beyond the custody model, no other pools. The U1 extension point is a signature by the Seat's governed account over `payloadCommitment`, verified in the router before `unlock` (`SECURITY_NOTES.md` "Not implemented: governed-account authorization"); this needs no hook change.

### Open questions

**U2-B custody**

| # | Question |
| --- | --- |
| B1 | Vault/buffer (custody design) versus fixture Seat-account model: which is final? Under the fixture model Seat on-chain balances must be topped up per op from Rust cash, and chain and Rust balances diverge by design. |
| B2 | Who funds a Seat's op input and when (before `Submitted`, inside the same Turn)? Is funding itself an op with a journal state? |
| B3 | Reconciliation cadence: per op, per Turn, or per match? Proposed minimum: per Turn before `Committed`. |
| B4 | Production `seed` must enforce native reserve bounds (U1 review L1). Where does the check live (hook change versus deployment script)? |
| B5 | Token freeze evidence (U1 review L6): who proves `freezeBootstrap()` ran? |
| B6 | Per-route token allow-list (U1 review L5). |

**U2-C deployment authorization**

| # | Question |
| --- | --- |
| C1 | One authoritative hook per `matchDomain`, attempt ledger, and publication of addresses and the schedule root before play (`SECURITY_NOTES.md` coordinator table). Who writes and signs the record? |
| C2 | Fencing procedure for an abandoned attempt (allowance revocation is the only fence; the old router stays live). |
| C3 | Executor and shock-controller key custody and rotation; their relation to ParticleCS accounts. |
| C4 | Is the `OperationAuthorizer` key the executor itself or a delegate of it? Hook admission is `msg.sender == executor` today. |
| C5 | Local-only for U2, or a public testnet? Finality rules (`finality_ref`) depend on it. |
| C6 | Optional **D3**: add an expected-reserve (revision) field to the swap payload. That is an identity V2 (new typehash domain, `OPERATION_IDENTITY.md` versioning) and a hook change. Not needed for correctness under C (the orchestrator checks pre-state off-chain), but it closes the stale-state race on-chain. |

**Engine/runner (U2-A)**

| # | Question |
| --- | --- |
| O1 | Mid-match recovery scope: Agent fast-forward by replaying recorded observations (requires Agent determinism proof) versus end-attempt-after-open-Turn. |
| O2 | `tournament-runner` use of market mode (it runs `play::play` at `tournament.rs:91`); keep market mode to exhibition runs first? |
| O3 | Legacy 0.8 economy (`step` supports it, `lib.rs:249`, and its shock may use `scenarioSeed`, `shock.rs:66-83`): out of scope, native only. |

## 12. What is not claimed

No Uniswap execution has been wired in this phase. No contract-backed verification exists (`EXECUTION_NOT_VERIFIED` stands). Custody, authorization, public deployment and finality remain UNVERIFIED. P20's `genesisImpactLimitBps` remains unenforced everywhere (`P20_PRICE_IMPACT_ENFORCEMENT_GAP.md`); this design neither adds nor depends on an impact check.
