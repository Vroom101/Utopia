# U2-D Fee and funding boundary: SPECIFICATION AND PLAN

**STATUS: PARTIAL RESULTS RECORDED.** Section 8 records the executed local-chain cases. The remaining matrix rows and full-Match criteria are requirements. Seat funding is journal-only, and action fees are owned by the unchanged Engine. The chain checks reserves, market GC backing, ERC-20 balances, ERC-6909 claims, and custody ordinals. Companion `U2_SETTLEMENT_JOURNAL_SPEC.md`.

## 1. Native rules to preserve (VERIFIED, `crates/economy-engine/src/actions.rs`, `collection.rs`)

| Rule | Native behaviour | Location |
| --- | --- | --- |
| Action fee | Every economic intent at resolution first pays `actionFeeMgc` (1 GC = 1,000 mGC) Seat to sink `FEE`, reason `ACTION_FEE`, before any validation. | `actions.rs:9-13` |
| `NO_FEE_CASH` | If Seat cash is below the fee: rejection, **no** fee transfer, intent not evaluated. | `actions.rs:10-11` |
| Precedence | `PARAMS`, then `QTY_CAP` (sell) or `INPUT_CAP` (buy), `INSUFFICIENT_BALANCE` (after the fee), `ZERO_OUTPUT`, `OUTPUT_QTY_CAP` (buy), `RESERVE_BOUND`, `SLIPPAGE`. | `actions.rs:58-104` |
| Rejection | Fee stays charged; pools, inventory and cash otherwise untouched; `ACTION_REJECTED` event with code. | `actions.rs:13,24-26` |
| Accept | `LEDGER_TRANSFER` (reason `SWAP`), pool reserve write, inventory write, `SWAP_EXECUTED` (with previous and new reserves), `ACTION_ACCEPTED`. | `actions.rs:113-121` |
| Attempt consumption | `attemptsUsed` incremented at **collection**, before resolution, for every economic or info intent; `BUDGET_EXHAUSTED` and `PROTOCOL_VIOLATION` are collection outcomes. A rejected, failed-to-settle or accepted intent consumes the same single attempt. | `collection.rs:102-109,128-130` |
| Order dependence | Seats resolve in cyclic priority; Seat k+1 reads state written by Seat k. | `actions.rs:6-7`, `lib.rs:279` |
| Other fees | Forecast fee at collection (`collection.rs:154-166`), mandatory charges; not market operations. | |

## 2. Where each duty lives (design)

| Duty | Owner | Reason |
| --- | --- | --- |
| Fee charge, `NO_FEE_CASH`, every rejection decision and code, attempt state, events, observations | Rust Engine (`step`), unchanged | A reverted EVM tx cannot preserve the 1 GC fee (design constraint 2); rows 1 and 4 of the precedence table have no hook analogue. |
| Executing the market legs of an **accepted** swap and the START shock | Hook via router (U2 orchestrator) | Only accepted swaps produce ops. |
| Funding the op input on chain | U2-B `CustodyPort` | Not an Agent concern; encumbers exactly the op amount. |
| Exactly-once | Journal (`opId`, `applicationId`) | Journal spec sections 6-7. |

Required invariants

- **F1 Fee once.** The fee is part of the plan output and is applied only by the single Turn checkpoint publication. No code path in `market-*` crates debits or credits a Seat; the orchestrator does not touch fees.
- **F2 Never charged twice.** Applying, recovering, resubmitting or replaying a Turn after any crash yields the same Seat cash as one uninterrupted native step. Recovery recomputes the plan from sealed frames and the Turn state is replaced once.
- **F3 No chain fee.** On-chain gas is paid by the execution account outside the GC ledger and never enters Seat cash or `FEE`.
- **F4 Chain legs exclude the fee.** The funded input of a buy is exactly the swap `amountIn`; the 1,000 mGC action fee is never moved on chain.
- **F5 Chain never decides economics.** The orchestrator does not reimplement precedence. A hook revert on an op the Engine accepted is never mapped to an `ACTION_REJECTED`.

## 3. Failure classes

| Class | Definition | Examples | Handling | Fee, attempt, events |
| --- | --- | --- | --- | --- |
| **A** Economic rejection (native) | The Engine plan rejects the intent. | `NO_FEE_CASH`, `PARAMS`, `QTY_CAP`, `INPUT_CAP`, `INSUFFICIENT_BALANCE`, `ZERO_OUTPUT`, `OUTPUT_QTY_CAP`, `RESERVE_BOUND`, `SLIPPAGE`, collection `BUDGET_EXHAUSTED` | Decided once by `step`. **No op, no chain call, no journal op record.** Committed with the Turn exactly as native. | Fee retained where native retains it (all except `NO_FEE_CASH`); attempt consumed; `ACTION_REJECTED` emitted by Engine. |
| **B** Infrastructure failure | The op is native-valid but could not be executed for non-economic reasons, with no evidence of success. | RPC down, node restart, nonce too low, underpriced, out of gas without a hook selector, funding transient failure | Fence the Turn (no commit). Journal `OUTCOME_UNKNOWN` until lookup decides. Retry only the **identical** op (journal R4, budget 3). Exhaustion or operator stop: `QUARANTINED` or, if no success proven and fence proof exists, `RELEASED` and void the attempt. | Nothing applied. No Seat-visible rejection. No Agent re-decision. Fee not charged in committed state because the Turn is not committed. |
| **C** Unknown settlement outcome | Outcome of a submitted tx cannot be established. | Crash after broadcast, timeout, dropped receipt | `OUTCOME_UNKNOWN`. Never release funds, never resubmit before a fresh lookup shows `consumed == false` with no pending tx. Chain success found later becomes `CONFIRMED_SUCCESS` without resubmission. | Nothing applied until confirmed. |
| **D** Unexpected contract rejection | The Engine accepted the op but the hook reverted (preflight or real), or the chain result differs from the plan. | Hook `SLIPPAGE`, `RESERVE_BOUND`, `InvalidOperationIdentity` on an accepted swap; `RECEIPT_DIVERGENCE` | `QUARANTINED` (`CONTRACT_REJECTED_NATIVE_VALID` or `RECEIPT_DIVERGENCE`). **Never** converted into an Agent rejection, never retried, **never** native fallback, never a compensating swap. Attempt ends, evidence frozen, owner review. | No `ACTION_REJECTED` is created for it. Committed state excludes the failed Turn. |

Boundary notes: class A versus D is decided by the plan, not by the chain. A swap the plan rejected is never submitted, so the hook's own copies of the checks (`PARAMS` etc.) are defence in depth only. Preflight `eth_call` (optional) is not execution evidence and consumes no key.

## 4. Funding plan

| Item | Requirement |
| --- | --- |
| Rust cash is authoritative | Seat GC and inventory entitlements stay in the Engine state. Chain balances may lag or lead by exactly the confirmed-but-unapplied ops of the open Turn (custody design "Conservation check"). |
| Reservation | Buy: gross `amountIn` GC after the fee (the fee is Rust-side). Sell: `amountIn` items. The reserved amount equals the op's input and nothing more. |
| Funding idempotent by `opId` | `fund(op)` twice yields one encumbrance. Recovery at boundary 2 must not double-fund. |
| Fee and funding separation | Fee funding is never on chain. If Seat cash is below fee plus input, the Engine rejects (`NO_FEE_CASH` or `INSUFFICIENT_BALANCE`) and no funding occurs. |
| Release | Only per journal R1 and the `RELEASED` rule; releases the encumbrance, credits nothing. |
| Settle out | Proceeds go to the designated book per receipt; Rust applies the credited output via the plan at commit. |
| Per-Turn reconciliation (B3 proposed minimum) | Before commit: chain reserves equal plan `pools`; custody conservation holds modulo the one confirmed delta. |
| Open | B1 (vault versus fixture Seat-account model) and B2 (who funds, and whether funding has its own journal state) decide the exact `fund` semantics. This plan holds under either. |

## 5. Test matrix requirements

Reference: the unchanged native run, same seed, same Agents, same intents, `market = None` (design 10). Mirror run: market mode on a local EVM. **Compared for every row:** per-Seat cash, inventory, pools (`reserveQty`, `reserveMgc`), `FEE` sink and all ledger balances, `LEDGER_TRANSFER` set and order, `SWAP_EXECUTED` input, output and previous/new reserves, `ACTION_ACCEPTED`/`ACTION_REJECTED` with code, `attemptsUsed` and `attemptsRemaining`, `toolAccounting`, `OBSERVATION_ISSUED` digests, observation-visible state, `stateDigest`, `finalMarks`. Required result: byte-identical events and state digests; chain ops recorded count equals accepted swaps plus scheduled shocks.

| # | Scenario | Expected (native) | Required chain-mode assertion |
| ---: | --- | --- | --- |
| M1 | Accepted buy, RAW | fee charged, accepted, reserves move | 1 op, receipt equals plan, fee once |
| M2 | Accepted sell, RAW | same | same |
| M3 | Accepted buy and sell on PART | same | same |
| M4 | `NO_FEE_CASH` (cash below fee) | no fee, `ACTION_REJECTED NO_FEE_CASH` | 0 ops, cash unchanged, no journal op, no chain tx |
| M5 | `INSUFFICIENT_BALANCE` (buy cash short after fee; sell inventory short) | fee charged, rejected | 0 ops, fee charged exactly once |
| M6 | Cash exactly equal to fee, then any swap | fee charged, cash 0, `INSUFFICIENT_BALANCE` | 0 ops |
| M7 | Cash equal to fee plus input exactly | accepted, cash 0 | 1 op, no off-by-one in funding |
| M8 | `PARAMS` (bad pool, bad direction, zero amount) | fee charged, rejected | 0 ops |
| M9 | `QTY_CAP` and `INPUT_CAP` at, below and above the limit | boundary exact | 0 ops above; op at the limit succeeds |
| M10 | `ZERO_OUTPUT` | fee charged, rejected | 0 ops |
| M11 | `OUTPUT_QTY_CAP` | rejected | 0 ops |
| M12 | `RESERVE_BOUND` min and max, both pools | rejected | 0 ops; chain reserves unchanged |
| M13 | `SLIPPAGE` (`minOut` just above output) and equality case (`minOut == output` accepted) | exact | 0 ops / 1 op accordingly |
| M14 | Rejection precedence: intents violating several rules at once | first rule in the table wins | same code; 0 ops |
| M15 | Several intents in one Turn, multiple Seats, mixed accepted and rejected, order dependence | cyclic priority state flow | ops in plan order, one outstanding at a time; final digest equal |
| M16 | Attempt budget: `BUDGET_EXHAUSTED`, rejected and accepted intents each consume one attempt | counters native | `attemptsUsed` equal in every case; no extra attempt on retry or recovery |
| M17 | START shock, drain and inject, clamped and zero-realized | `SHOCK_APPLIED` before observations | 1 shock op per scheduled slot, realized equals plan, observation digest equal |
| M18 | Seat inactive or WAIT-only Turn | no ops | 0 ops, 0 chain tx |
| M19 | Full Match, many Turns, mixed outcomes | native digest | identical `finalMarks`, state digests per Turn, chain reserves equal pools each Turn |

Fault matrix (each of M1, M5, M15, M17 under each journal boundary 1 to 7 and each class):

| # | Fault | Required result |
| ---: | --- | --- |
| X1 | Crash at journal boundaries 1 to 7 | After recovery state digest equals the uninterrupted native run; fee charged once; one chain execution per op |
| X2 | Recovery executed twice | No change on the second pass |
| X3 | Class B: node down, then up | Identical op retried; no Agent rejection; digest equal |
| X4 | Class B: out-of-gas then retry | Same opId, new tx; one success |
| X5 | Class C: tx dropped, no receipt | `OUTCOME_UNKNOWN` held, no release; resolved by lookup |
| X6 | Class C: chain success while journal `SUBMITTED` | `CONFIRMED_SUCCESS`, no resubmission |
| X7 | Class D: forced hook revert (e.g. reserves manipulated, wrong payload) on an Engine-accepted swap | `QUARANTINED`; no `ACTION_REJECTED`; no native commit; no state change; no compensating tx |
| X8 | Class D: chain output differs from plan by 1 unit | `QUARANTINED` `RECEIPT_DIVERGENCE` |
| X9 | Class A op wrongly submitted by a test harness | Hook reverts; orchestrator never does this; assert 0 submissions in all A rows |
| X10 | Fee double-charge probe: count `ACTION_FEE` transfers per `(seat, intentIndex)` over a crashed and recovered Match | Exactly 1 per intent that reached resolution with cash at or above the fee |
| X11 | Engine immutability | `git diff c3d9046 -- crates/economy-engine` empty; oracle vector hashes unchanged (design 10) |

## 6. Full-matrix acceptance criteria

1. All of M1 to M19 produce identical native and chain-mode events, balances, rejection codes, attempt state and digests.
2. For every class A row: zero submissions, zero journal ops, fee behaviour equal to native.
3. For every class D row: terminal `QUARANTINED`, nothing committed for the Turn, no fallback.
4. X1 to X11 pass; `ACTION_FEE` per intent never exceeds 1.
5. Evidence recorded per row: seed, intents, native digest, chain-mode digest, journal export, chain logs, gas.

## 7. Open decisions for the owner

| # | Decision |
| --- | --- |
| F-1 | Class B policy: automatic identical-op retry (budget 3) or operator confirmation. |
| F-2 | Class B exhaustion: `QUARANTINED` only, or allow `RELEASED` plus void-and-restart when fence proof exists. |
| F-3 | Whether an optional preflight `eth_call` mismatch is class D (recommended, quarantine before spending a tx). |
| F-4 | B1/B2 funding model (affects only `fund` mechanics, not fee semantics). |
| F-5 | Which gas payer and funding for the execution account (outside GC ledger, F3). |

## 8. Executed local-chain results

- `live_insufficient_capital_and_no_fee_cash_preserve_native_accounting` checked that two insufficient-balance actions retained their Engine action fees and the subsequent NO_FEE_CASH action charged no fee. The rejection Turn advanced neither the block nor the custody ordinal. [Cash and fees](evidence/U2_C4B_evidence/run-46968/cash-and-fees/insufficient-and-no-fee-cash.json)
- `live_engine_swaps_shocks_and_economic_rejections` checked accepted RAW and PART swaps and rejected actions, including slippage and rejection precedence. The economic-rejection Turn produced no transaction and retained the Engine action fees. `live_later_first_turn_zero_realized_consecutive_shocks_and_duplicate_revert` checked that RESERVE_BOUND produced no swap transaction. [Accepted swap](evidence/U2_C4B_evidence/run-46968/engine/minimum-max-and-padded-buy-op-1.json), [Economic rejections](evidence/U2_C4B_evidence/run-46968/engine/economic-rejections-without-tx.json), [Reserve-bound rejection](evidence/U2_C4B_evidence/run-46968/later-first-turn/reserve-bound-without-transaction.json)
- `c4b2::live_recovery_keeps_pending_entitlement_and_reconciles_original_transaction` checked that a pending transaction kept its journal-only entitlement and that recovery used the original mined transaction. The Engine applied its action fee once. `c4b2::live_stateful_production_retail_and_shocks_reconcile_every_turn` reconciled chain reserves, backing, balances, claims, and shared custody ordinals after each Turn. [Pending recovery](evidence/U2_C4B_evidence/run-53080/recovery-pending/pending-recovery.json), [Turn 2 reconciliation](evidence/U2_C4B_evidence/run-53080/stateful-five-turns/turn-02-reconciliation.json)

Seat funding and Engine fees in these cases were verified through the committed Engine output and journal. The local chain enforces market backing and settlement, while Seat balances and action fees are tracked by the Engine. The full test matrix, sustained funding across a complete Match, and on-chain Seat funding remain unverified.
