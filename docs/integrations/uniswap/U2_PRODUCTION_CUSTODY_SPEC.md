# U2-B production custody specification

Phase U2-B. Branch `feat/uniswap-v4-engine`, from U1 checkpoint `c3d9046`. Specification only: no contract, Engine, schema, Ruleset or P20 change is made by this document. Local EVM only; no public-chain claim.

Labels: **[M]** measured, read at the cited `file:line` during this specification. **[I]** inference from measured facts. **[U]** unverified or undecided. Paths: `H` = `contracts/uniswap-v4/src/AgentCapitalMarketHook.sol`, `R` = `.../AgentCapitalSwapRouter.sol`, `T` = `.../tokens/ControlledGameToken.sol`, `E` = `crates/economy-engine/src/`. Design C (Engine unchanged as pure planner, orchestrator settles, chain is a proven mirror) and the `CustodyPort` / `OperationAuthorizer` / `DeploymentRecord` interfaces of `U2_ENGINE_INTEGRATION_DESIGN.md` section 11 are taken as agreed.

## 0. Verdict

| Question | Answer |
| --- | --- |
| Recommended option | **Controlled per-Seat escrow, transient (zero balance between operations), funded from one controlled settlement buffer, with the settlement executor being a contract.** It is option 2 of the four, plus the buffer from option 4. It is not the persistent per-Seat account of U1 and not a full vault-as-payer model. |
| Change to the four audited U1 sources (`H`, `R`, `OperationIdentity.sol`, `T`) | **None.** No identity V2. U1 vectors stay valid. |
| New contracts needed (unaudited, need their own review) | `MarketController` (hook/router controller and token bootstrap authority), `SettlementCustodian` (buffer, RAW shock vault, router executor), `SeatEscrow` (one per Seat, about 2 functions). Estimated 300 to 450 lines in total [I]. |
| Deployment/orchestrator-only | Hook address mining, Merkle root, `DeploymentRecord`, journal, preflight, reconciliation, fencing procedure, all gates in section 9. |
| Where Rust stays authoritative | Every Agent cash and inventory balance, NPC treasury, customer wallets, sinks, production, retail, bankruptcy, scoring. The chain holds no per-Seat balance at rest. |
| Owner approval needed | Section 12 (O1 to O7). |

## 1. Measured facts that constrain the choice

| # | Fact | Source |
| --- | --- | --- |
| F1 | The router pays and pulls the **registered Seat account** for the submitted `seat`; payer and recipient are that account and the executor cannot choose them. | `R:96-97,103-111,123-138`; `SECURITY_NOTES.md` authorization root |
| F2 | Router registry: one account per Seat, no reuse, rejects router, manager, hook and `hook.vault()`. It does not reject the controller, executor or shock controller (L3). | `R:72-76` |
| F3 | `executor` is any address that is not the deployer; only `msg.sender == executor` may call `executeSwap`. It is immutable. A contract can be the executor. | `R:46,53-58,94` |
| F4 | Hook `controller = msg.sender` of the constructor (L4). The controller alone may initialize pools, seed, and is the payer of the seed deposit. | `H:139,159-168,191-203,266-267` |
| F5 | `seed` checks only `qty != 0 && mgc != 0`. Native bounds are not checked (L1). The comment at `H:199` states the bounds apply to later swaps. | `H:191-203` |
| F6 | Hook `vault` is immutable, must differ from manager, hook, router and shock controller. Injection pulls RAW from `vault` with the hook as spender; drain sends RAW to `vault`. | `H:134-138,268-273,277-284` |
| F7 | Hook reserves and consumed keys are public mappings, so on-chain pre-state and idempotency can be read. | `H:112,114` |
| F8 | Token: `setSystemAddress` and `mint` are `onlyBootstrap`; `freezeBootstrap` sets the minter to zero; there is **no burn function**; no event on `setSystemAddress`; transfers need `to` in the allow-list and, unless minting, `from` and `msg.sender` in it; approvals need owner and spender in it. | `T:27-46,48-50` (whole file is 55 lines) |
| F9 | After `freezeBootstrap` no allow-list change is possible, so a replacement hook/router cannot be admitted to move tokens (inference from F8: `bootstrapMinter == address(0)` makes every `onlyBootstrap` call revert). | `T:20-24,27-39` [I] |
| F10 | The only place the Engine moves cash between a pool and a non-pool account is `swap`; the only other pool write is the RAW shock on `reserveQty`. | `E/actions.rs:106-115`; `E/shock.rs:43`; grep of `Account::Pool` over `E` found only `actions.rs:106,108` and `lib.rs:101` |
| F11 | Engine supply check: Seats + pools + sinks + NPC (retail: customer wallets) must equal `expectedSupplyMgc`, before and after the Turn. | `E/lib.rs:230-244,290` |
| F12 | Action fee moves Seat to sink `FEE` before any swap check; rejected swaps keep the fee. | `E/actions.rs:8-13` |
| F13 | Non-market ledger movements: facility to `FACILITY`, recipe to `RECIPE`, charges to `FEE`, bankruptcy to `SEIZURE` plus inventory destruction, NPC and customer payments to Seats. All are between non-pool accounts. | `E/actions.rs:51`, `E/production.rs:55`, `E/charges.rs:4-27,40-58`, `E/market.rs:52`, `E/retail/clearing.rs:148-152` |
| F14 | Seat inventory is created by production and destroyed by consumption and bankruptcy; it is not tokenized and has no on-chain counterpart. | `E/production.rs`, `E/charges.rs:46-52`; custody design "Native accounting boundary" |
| F15 | Genesis: Seats 60,000,000 mGC (six), NPC wallets 75,000,000, RAW pool 40,000,000 mGC / 4,000 units, PART pool 43,200,000 mGC / 1,500 units, inert `GENESIS_PART` 10,800,000; total 229,000,000 mGC. Bounds RAW 1,000-16,000 units and 10,000,000-160,000,000 mGC; PART 375-6,000 units and 10,800,000-172,800,000 mGC. | `NATIVE_AMM_SPECIFICATION.md` "Genesis, units and limits"; hook constants `H:99-100,400-401` |
| F16 | RAW shock changes only RAW `reserveQty`, clamps to `[2,000, 16,000]`, and is applied before observations. | `E/shock.rs:29-49`; `H:205-253` |

## 2. Options compared

"Seat account" below always means the address returned by `router.seatAccount(seat)`.

| Criterion | 1. Per-Seat settlement accounts (U1 shape, persistent balances) | 2. Controlled per-Seat escrow, transient | 3. Shared vault, separately tracked entitlements | 4. Controlled settlement buffers (custody design B) |
| --- | --- | --- | --- | --- |
| Idea | Each Seat has an account holding its GC/RAW/PART. Router pays and pulls it directly. | Seat account is a contract with zero balance at rest. Funded with exactly the op input inside the op transaction, swept after. Source is one buffer. | One vault is payer and recipient for all Seats. Entitlements kept in a separate ledger (on-chain or off-chain). | Aggregate buffers per asset in a vault; pool books back the hook; operation-scoped custody capabilities. |
| Change to audited U1 contracts | None | **None** (F3 lets a contract be executor; F2 lets escrow contracts be registered) | **Router change** (F1: payer and recipient are `seatAccount[seat]`; F2 forbids registering the vault, and forbids repeating an account). Payload commits payer/recipient, so identity V2 and all vectors change [I]. | **Router change and identity V2**, same reason. |
| Dual ledger / duplicate-spend risk | **High.** A persistent chain balance per Seat mirrors the Rust cash. Two stores of one value; funding drift is the normal case. This is what the custody design calls a fixture simplification (`SECURITY_NOTES.md` "Fixture simplification"). | Low. No chain balance exists per Seat between operations. Aggregate buffer only (proved in section 7). | Medium to high if on-chain entitlements exist (second ledger). Low if entitlements stay in Rust only, but then it is option 4. | Low. |
| Blast radius of a compromised executor key | Any funded Seat's whole balance, any unused slot, any pool. | Bounded to one op input funded atomically; custodian additionally checks expected pre-state, expected output and pool/seat sets (section 5). | Whole vault. | Whole buffer. |
| ParticleCS fit | A governed account can be the Seat account, but it would hold the balance (needs per-op spend limits inside the account). | **Good.** The escrow is an interface: "account that approves the router only inside a custodian-driven transaction". A governed account can implement it; the custodian's `authorizer` can be a governed account or a signature verifier. | Needs governed vault. | Needs governed vault. |
| Crash/unknown-outcome complexity | Funding is a separate tx per op; stranded funds on crash. | Fund, execute, sweep are one atomic tx. A revert strands nothing. | Entitlement writes need their own atomicity. | Same as 2 if router changes are made. |
| Match with Design C `CustodyPort::fund(op)` | `fund` is a separate transfer. | `fund` = preflight; funding is inside the atomic settlement (section 5.4). | `fund` is an entitlement write. | `fund` is capability issue. |
| Verdict | Reject for production (it is the U1 fixture). | **Recommend.** | Reject: either a second ledger or option 4. | Defer as upgrade path (needs router + identity V2, a reviewed U3 change). |

## 3. Architecture of the recommended option

```text
                      Rust (authoritative)                         Chain (controlled backing, local EVM)
  Agent cash/inventory, NPC treasury,                  +-----------------------------------------------+
  customer wallets, sinks, jobs, scoring               | SettlementCustodian  (executor of router,      |
  (Engine state, committed once per Turn)              |   hook.vault, buffer for GC / RAW / PART)      |
              |                                        |   settleSwap(op)  <- authorizer only           |
   orchestrator + journal                              |   fence()                                      |
   (plan, op ids, receipts, encumbrances)  --------->  +--------+--------------------+-----------------+
                                                                |fund/sweep (in-tx)  | RAW approval to hook
                                                       +--------v-------+   +--------v--------+
                                                       | SeatEscrow x6  |   | Hook (ERC-6909  |
                                                       | zero at rest   |   | claims = pool   |
                                                       +--------+-------+   | books, U1 code) |
                                                                |           +--------+--------+
                                              Router (U1) ---- PoolManager (U1, pinned) ---+
  MarketController: hook/router controller, token deployer and bootstrap minter, checked seed.
  Shock controller: a separate key (calls hook.applyRawShock only), not the custodian, not the authorizer.
```

| Component | Role | New? | Authority |
| --- | --- | --- | --- |
| `MarketController` | Deploys the three tokens (so it is `bootstrapMinter`), the custodian and escrows, the router and the hook (CREATE2 with the mined salt), registers and freezes Seats, sets the token allow-list, initializes the pools, performs the **checked seed**, mints once, freezes. Exposes no unchecked seed and no arbitrary call. One-way phases, ends in `FINAL`. | New | Constructor args are the genesis commitment. After `FINAL` it holds no tokens and exposes no entry point; its residual `controller` rights in the hook (initialize, seed, liquidity guards) are unreachable because the controller code never calls them again [I]. |
| `SettlementCustodian` | `router.executor`, `hook.vault`, and holder of the GC/RAW/PART buffer. `settleSwap(op)` and `fence()`. Approves the hook for RAW. | New | `authorizer` address (immutable in tranche 1; a governed account later). |
| `SeatEscrow` (x Seats) | The registered Seat account. `open(token, router, amount)` and `sweep(token)`, both `onlyCustodian`. No other function, no receive hook. | New | Custodian only. |
| Hook, router, tokens, `OperationIdentity` | Unchanged U1 code. | Audited, unchanged | As in U1. |
| Shock controller | The existing immutable hook role. A distinct key, authorized only for `applyRawShock`; it cannot touch tokens (the hook pulls from the custodian by allowance). | Key only | Orchestrator. |

## 4. Asset movement matrix

Notation: `x` = GC input in mGC, `y` = output, `b_GC, b_RAW, b_PART` = custodian buffer balances, `(q_p, m_p)` = hook book for pool `p` (qty, mGC), `PM` = PoolManager ERC-20 holdings (equal to the hook's ERC-6909 claims; the claims are the reserves).

| # | Movement | Rust ledger (authoritative) | Chain (mirror) | Authority that moves it |
| --- | --- | --- | --- | --- |
| M0 | Genesis | Engine state with `expectedSupplyMgc` (F11, F15). | `MarketController` mints once: GC total supply = `expectedSupplyMgc`; RAW supply = 16,000; PART supply = 6,000 (the pool `maxReserveQty`). Pool seed amounts go to the controller and are seeded (checked). The remainder goes to the custodian: GC `229,000,000 - 83,200,000 = 145,800,000`; RAW `12,000`; PART `4,500` [I, arithmetic from F15]. Then freeze. | Bootstrap minter, once. |
| M1 | Buy `y` units for `x` mGC (accepted) | Seat cash -x, pool `reserveMgc` +x, pool `reserveQty` -y, Seat inventory +y (`actions.rs:106,113-115`). Committed with the Turn. | In one tx: custodian sends `x` GC to the Seat's escrow, escrow approves router for `x`, router pulls `x` to PM, PM pays `y` to escrow, escrow sweeps `y` to the custodian. Net: `b_GC -= x`, `m_p += x`, `q_p -= y`, `b_p += y`. | Authorizer, via `settleSwap` only. |
| M2 | Sell `x` units for `y` mGC (accepted) | Seat inventory -x, pool `reserveQty` +x, pool `reserveMgc` -y, Seat cash +y. | Net: `b_p -= x`, `q_p += x`, `m_p -= y`, `b_GC += y`. | Same. |
| M3 | RAW shock inject `r` | Pool RAW `reserveQty` +r (`shock.rs:43`); no Seat change. | Hook pulls `r` RAW from the custodian by allowance: `b_RAW -= r`, `q_RAW += r`. | Shock controller via the hook; custodian only grants the allowance. |
| M4 | RAW shock drain `r` | Pool RAW `reserveQty` -r. | Hook takes `r` RAW to the custodian: `q_RAW -= r`, `b_RAW += r`. | Same. |
| M5 | ACTION_FEE 1,000 mGC (accepted or rejected action) | Seat cash -1,000, `FEE` +1,000 (`actions.rs:13`). | **None.** Non-pool to non-pool, aggregate `b_GC` unchanged. The fee stays in the Rust ledger. | Engine only. |
| M6 | Facility, recipe, store, upkeep, holding, forecast fees | Seat to `FACILITY` / `RECIPE` / `FEE` sinks (F13). | None (aggregate-neutral). | Engine only. |
| M7 | NPC treasury / customer wallet payments, online fulfilment fee | Customer wallet to Seat, Seat to `FEE` (F13). | None. | Engine only. |
| M8 | Bankruptcy | Cash to `SEIZURE`; inventory destroyed; jobs and facilities cleared (`charges.rs:40-58`). | None. A bankrupt Seat's escrow is zero and no further op is derived for it. | Engine only. |
| M9 | Production, manufacturing, consumption, retail stock | Inventory created or destroyed; GOODS in warehouse and outlets (F14). | **None, and no mint or burn.** Inventory is not tokenized. | Engine only. |
| M10 | Match end, salvage, marks | Score computed (`charges.rs:70-84`). No transfer. | None. | n/a |
| M11 | Fence / abandon | n/a | `custodian.fence()` revokes the hook RAW allowance, disables `settleSwap` forever. Tokens stay in closed contracts. | Authorizer (or owner key) once. |

Settlement **entitlements** are therefore not a separate on-chain ledger. The only entitlement-like object is the funding of one escrow for one op, which exists inside a single transaction. Production, retail, manufacturing and bankruptcy update nothing on the chain because they move value only inside the non-pool Rust set (F10, F13), and the buffer is the aggregate of that set (equation E3 below). [I]

## 5. Contract and operation specification

### 5.1 `settleSwap` (custodian), typed, no arbitrary calldata

```text
struct CustodianOp {
  AgentCapitalSwapRouter.OperationSwap swap;   // exact router struct, identity unchanged
  uint256 expectedPrevQty, expectedPrevMgc;    // read from hook.reserves(poolId) before the swap
  uint256 expectedAmountIn, expectedAmountOut; // from the Engine plan (SWAP_EXECUTED)
  uint64  deadlineBlock;                       // authorization validity, not part of identity
  uint64  ordinal;                             // journal sequence, strictly last+1
}
settleSwap(CustodianOp op)   // msg.sender == authorizer, not fenced
```

Checks, in order (all revert the whole transaction; nothing is persisted on revert):

1. `msg.sender == authorizer`, `!fenced`, `block.number <= deadlineBlock`, `ordinal == lastOrdinal + 1`.
2. Exact-input only: `amountSpecified < 0` (the L2 exact-output extension is unreachable). Pool id is one of the two constructor pool ids. `seat < SEATS`. Input token derived from `key` and `zeroForOne`.
3. `hook.reserves(poolId) == (expectedPrevQty, expectedPrevMgc)` (on-chain pre-state; closes the stale-state race without identity V2, because `reserves` is public: F7).
4. Send exactly `amountIn = -amountSpecified` of the input token from the buffer to the Seat escrow; `escrow.open(input, router, amountIn)`.
5. `router.executeSwap(op.swap)` returns `(in, out)`. Require `in == amountIn`, `in == expectedAmountIn`, `out == expectedAmountOut`.
6. Require escrow input balance zero and allowance zero; `escrow.sweep(output)`; require escrow balances of all three tokens zero.
7. Buffer conservation: `b_in` decreased by exactly `in`, `b_out` increased by exactly `out`. Set `lastOrdinal = ordinal`. Emit `Settled(logicalKey, payloadCommitment, seat, tokenIn, in, tokenOut, out)`.

Idempotency by operation id: the hook consumes `logicalKey` on success only (`H:349-350`). A repeated submission of the same slot reverts with `OperationAlreadyConsumed`, which rolls back the funding. The custodian adds no second idempotency store. The ordinal gives no-skip, no-reorder. [I: the ordinal check is new design, not yet implemented or tested.]

### 5.2 Hook-side requirements (unchanged hook)

The hook reverts on identity mismatch, reuse, slippage, caps and bounds (`H:286-351,353-388`). Those reverts are infrastructure failures here, because Design C submits only plan-accepted swaps (section 5 of the integration design).

### 5.3 RAW shock

`applyRawShock` is called directly by the shock controller (`H:205-253`). The custodian is `vault` and holds a standing RAW approval to the hook (granted by `MarketController` in bootstrap, revoked by `fence()`). Inject cannot exceed the hook clamp (`H:233-238`), and the buffer always has at least that much (E4). Zero realized shocks still consume the slot (`H:230-231`, event `H:240-251`).

### 5.4 Mapping to the agreed `CustodyPort`

| Port method | Production meaning |
| --- | --- |
| `fund(op)` | **Preflight only**: `eth_call` of `settleSwap` plus read checks (buffer sufficient, escrows zero, pre-state equal, not fenced). The actual funding happens atomically inside the settlement tx. Returns the `FundingPlan` and records the exact `amountIn`. This refines section 11 of the integration design (a separate funding step would strand funds on a crash); owner decision O1. |
| `settle_out(op, receipt)` | Done in the same tx (sweep). The port verifies the `Settled` and `OperationSettled` logs. |
| `conservation(at, rust_state)` | Evaluates E1 to E6 below at a block. |
| `fence(attempt)` | `custodian.fence()`; also verifies zero allowances. This replaces "revoke Seat allowances" as the on-chain fence: the router stays live but its sole executor refuses (F3). |

## 6. Mint, burn, authority

| Item | Rule | Basis |
| --- | --- | --- |
| Mint | Only `MarketController` (bootstrap minter), only in `bootstrap()`, amounts fixed by constructor args that are in the `DeploymentRecord`: GC = `expectedSupplyMgc`, RAW = RAW `maxReserveQty`, PART = PART `maxReserveQty`. Then `freezeBootstrap()` in the same transaction sequence. | F8 |
| Burn | None. The token has no burn (F8). No retirement path is added. A finished match ends by `fence()`; the disposable local chain is discarded. | F8 |
| Supply change during a match | Impossible: after freeze `mint` and `setSystemAddress` revert. A replacement hook or router cannot be admitted (F9). | F8, F9 [I] |
| Rust-side creation (production) | Never mints. Seat inventory has no token (F14). | F14 |
| Allow-list | Exactly: PoolManager, hook, router, custodian, controller, the six escrows. Not enumerable on-chain (no event, F8): completeness rests on the pinned `MarketController` code hash plus probing `systemAddress(a)` for the expected set and for any address the verifier sees in token `Transfer` logs. [I] |

## 7. Conservation equations and proof of no double spendability

### 7.1 Equations (quiescent block, no op in flight)

| Id | Equation |
| --- | --- |
| E1 | `PM_GC == claims_hook_GC == m_RAW + m_PART`; `PM_RAW == q_RAW`; `PM_PART == q_PART`. |
| E2 | For each pool: `(q_p, m_p) == (rust.pools[p].reserveQty, rust.pools[p].reserveMgc)`. |
| E3 | `b_GC == expectedSupplyMgc - (m_RAW + m_PART)` and, by Engine supply check F11, `b_GC == Rust non-pool GC` (Seats + sinks + NPC/customer wallets). |
| E4 | `q_RAW + b_RAW == 16,000`; `q_PART + b_PART == 6,000`. |
| E5 | Escrow balances of GC, RAW, PART are 0; allowance escrow to router is 0; `PM` native balance and ERC-6909 transient deltas are 0. |
| E6 | `totalSupply(GC) == expectedSupplyMgc`, `totalSupply(RAW) == 16,000`, `totalSupply(PART) == 6,000`; `bootstrapMinter == 0` for all three. |

Per match: E1 to E6 hold at genesis, after every Committed Turn and at the end. Per Turn, with the confirmed ops `i`: `sum_i (b_GC change) = -(sum buys x) + (sum sells y)` and equals the change in Rust non-pool GC for the same Turn; `E` supply check F11 holds at start and end. Per op (buy): `delta b_GC = -x`, `delta m = +x`, `delta q = -y`, `delta b_p = +y`; sells mirror. **Fee neutrality:** M5 changes neither side's aggregate (non-pool to non-pool).

### 7.2 Why the buffer can never be short

RAW: total supply is the pool maximum, and holders are only PM and the custodian at rest (E5, E6). So `b_RAW = 16,000 - q_RAW`. A sell is accepted only if `q_RAW + x <= 16,000` (`RESERVE_BOUND`, `actions.rs:97-101`, `H:405-410`), hence `x <= b_RAW`. An inject is clamped to `16,000 - previous` (`H:233-237`), hence `r <= b_RAW`. PART is the same without shocks. GC: `b_GC` equals Rust non-pool GC (E3), and a buy requires `x <=` Seat cash (`actions.rs:76-81`), which is a part of that total. [I, from F8, F11, F15]

### 7.3 Proof that no unit is independently spendable in Rust and Solidity

Definitions. A unit is *Rust-spendable* if the Engine can debit it in some `step`. It is *Solidity-spendable* if some on-chain path can move it out of its holder without a Rust-derived authorization. The two representations of one economic unit (a Seat's cash, and buffer tokens) are never two claims, because the chain tokens are backing, not a balance a party can use.

| Premise | Why it holds |
| --- | --- |
| P1 Closed route set | Tokens move only among allow-listed addresses (F8), and the set is fixed after freeze (F9). No Agent, no external address, no redemption exists. |
| P2 No free key over holders | Holders are contracts with fixed code: custodian, escrows, hook, PM. `SeatEscrow` moves tokens only on a custodian call. Agent processes see only observations and send intents (`U2_ENGINE_INTEGRATION_DESIGN.md` section 11, ParticleCS boundary). |
| P3 Chain spend needs a Rust-derived op | Buffer tokens leave the custodian only in `settleSwap` (authorizer, bound to one plan op by `expectedAmountIn/Out`, pre-state, ordinal, deadline) or as the hook's inject, which needs a Merkle-proven scheduled shock (`H:221-227`). |
| P4 Rust spend needs no chain state | The Engine never reads a chain balance as an input (`step` is pure, integration design section 1). It can only be forced to match the chain by the equality gates, which fail closed. |
| P5 One ledger application per op | An op is applied in Rust exactly when its Turn is committed, and the Turn is committed only after every op is `Confirmed` and equal to the plan; consumed keys make the chain side single-use (`H:349-350`). |
| P6 Sealed plan | From `FramesSealed` to `Committed`, the only Rust computation allowed is the deterministic re-derivation of the same plan; no new input is accepted for the attempt (integration design section 6.3). The plan has already debited each op input sequentially, so the plan cannot spend an input twice. |

Argument. Take any unit `u` of Seat cash. (a) Rust can spend `u` only through the Engine, only through the sealed plan, and the plan spends it at most once (P6, `actions.rs:76-81` checks live balance). (b) The chain has an image of `u` only in the aggregate buffer. It can move buffer value only in a transaction that realizes a plan op, converting GC to pool GC and moving resource tokens the other way (M1, M2); the receiver set is closed (P1), so no on-chain path transfers value to a party that could spend it outside the Engine. (c) The chain never credits a Rust balance (P4), so a chain event alone creates no Rust spending power. Rust credits come only from the plan, which is applied only if equal to the verified receipt (P5). Hence any extra movement on the chain, by a compromised key within its bounded authority, shows up as an equality failure at a gate (section 9) and quarantines the attempt; it cannot raise any Rust balance. The residual risk is loss of the attempt, not creation of spendable value. [I]

### 7.4 State table for one buy of `x` (`c` = Seat cash before)

| State | Rust committed ledger | Journal | Chain | Rust-spendable `x`? | Solidity-spendable `x`? |
| --- | --- | --- | --- | --- | --- |
| S0 Planned | Seat cash `c`, pool unchanged | `Planned`, plan digest | `x` inside `b_GC`; escrow 0 | Only by the sealed plan | No path (no authorization issued) |
| S1 Authorized / Submitted | unchanged | `Submitted` (tx ref and nonce before broadcast) | unchanged (no tx mined) | Only by the sealed plan | Only via this exact op, until `deadline` or `fence` |
| S2 Settlement tx in flight | unchanged | `Submitted` | `x` moves buffer, escrow, PM, atomically; never observable between txs | n/a | n/a (atomic) |
| S3 Confirmed, unapplied | still `c` (pre-Turn) | `Confirmed`, verified receipt | pool `m + x`, `b_GC - x`, `b_p + y`; E1-E6 hold on chain; Rust holds the plan delta `-x/+y` as pending | No: the plan already debited `x`; next input waits for commit (P6) | No: `x` is now pool GC; only a new authorized op moves it |
| S4 Committed | Seat `c - x`, inventory `+y`, pool `+x/-y`; E2 equal | `Committed` | same as S3 | Yes, as the new balance `c - x` only | Same as S3 |
| S5 Reverted | unchanged | `Reverted`, then reconcile | unchanged (revert rolled back funding and consumption) | Only by the sealed plan | Same as S1 |
| S6 Unknown | unchanged | `Unknown`, Turn fenced | possibly S1 or S3 | Only by the sealed plan | Only this op until fenced |
| S7 Quarantined | last committed Turn | `Quarantined` | custodian fenced; closed contracts | Last committed state only | None (`fence()` revokes the RAW allowance; `settleSwap` reverts) |

S3 is the only state where the same economic value appears in both views; it is explained, not double: the conservation check in S3 is `chain = Rust committed + sum of verified in-flight plan deltas`, and the value is spendable only through the plan commit.

## 8. Funding and release conditions

| Event | When | Exact amounts | Idempotency |
| --- | --- | --- | --- |
| Authorization issued | After the previous op is `Confirmed`, `PlanComputed` stored, and gates G1/G2 passed. | One `CustodianOp` from one `SWAP_EXECUTED` event (amounts and previous reserves from the plan) plus `INTENT_COLLECTED` for `minOut`. | Op id = hook `logicalKey`; consumed on success only. |
| Funding | Inside `settleSwap`, never earlier. | Escrow receives exactly `-amountSpecified` of the input token. Allowance equals the same amount. | Atomic; revert rolls back. Same op re-submitted after success reverts `OperationAlreadyConsumed`. |
| Release (sweep) | Same tx, after `executeSwap`. | The output token balance of the escrow, equal to `expectedAmountOut`. | Atomic. |
| Release of an unexecuted authorization | Only after `deadlineBlock` has passed on the canonical chain and `consumed[logicalKey] == false` and the pending tx is excluded, **or** `fence()` is mined. A revert, RPC timeout or missing receipt alone is not release. | n/a | Re-issue with the same op id and a new deadline, only after reconciliation. |
| Fence | Any quarantine, abandoned attempt, or end of match. | n/a | One way. |

## 9. Reconciliation and gates

| Gate | When | Check |
| --- | --- | --- |
| G0 Deployment | Before the first Turn | Section 11 (L1, L3, L4, L5, L6) and E5, E6; `DeploymentRecord` digest published. |
| G1 Start | After START shock, before observations | Shock log equals the dry-step `SHOCK_APPLIED`; E2 and E4 equal Rust pools with the shock applied. |
| G-op | After each op | `Settled` and `OperationSettled` logs equal the plan event: `(in, out, previous, next)`; escrow zero; ordinal advanced. |
| G2 Pre-commit | After all ops, before `Committed` | E1 to E6 against the plan's final state; the final pools equal the plan's final `pools`; count of shock logs for the Turn matches the schedule. |
| G3 Final | `finish` | E1 to E6 against the final Rust state; shock-log count equals the schedule; supply unchanged; `fence()` executed; evidence sidecars sealed. |

Reconciliation cadence is per op and per Turn (answers custody question B3). Rust never accepts a chain-derived number into the ledger; the numbers stay the Engine's and are asserted equal.

## 10. Failure behaviour

| Failure | Detection | Action |
| --- | --- | --- |
| Native rejection (any row of integration design section 5) | Plan | No op, no fee reversal. The 1 GC fee is a Rust ledger transfer (M5) committed with the Turn. |
| `eth_call` preflight differs from plan | Preflight | Do not submit. Quarantine (divergence). |
| Revert of a plan-valid op | Receipt status or `eth_call` | State unchanged on chain (atomic). Diagnose; if transient (RPC, nonce), re-submit the identical op after reconcile. If a hook error (`SLIPPAGE`, `RESERVE_BOUND`, `InvalidOperationIdentity`, etc.), it is a divergence: **quarantine**, never a game rejection, never native fallback. |
| Unknown outcome (broadcast, no receipt; crash) | `consumed[logicalKey]` and the `Settled` log by key | Found: verify against the plan, mark `Confirmed`. Not found: wait for the deadline or `fence()`, then either re-issue with a new deadline or quarantine. |
| Divergence of reserves, supply, escrow, ordinal, or conflicting receipts | Gates | Quarantine. |
| Quarantine | n/a | `fence()`, preserve the journal and chain evidence, no Rust commit of the open Turn, attempt void, new attempt needs a new domain and a new deployment (integration design C2). |
| Crash after `Confirmed`, before `Committed` | Recovery | Recompute the plan from sealed inputs, require equal digest, equality gates, commit once. |

## 11. U1 review items

| Item | Production resolution | Where it lives |
| --- | --- | --- |
| **L1** seed bounds, exact genesis funding | `MarketController.seedChecked(pool)` is the only path to `hook.seed` (F4: the controller is the contract). It requires `qty` and `mgc` inside the pool's native inclusive bounds (F15), equal to the immutable genesis constants, requires its own token balances equal exactly `qty` and `mgc` before, and zero after. A second, independent orchestrator check reads `hook.reserves` and PM claims and compares them to the Ruleset B04 genesis, not to the deployment config. The unchecked hook `seed` remains by design (F5; U1 vectors seed out of bounds), unreachable in production. The bound constants are duplicated from `H:400-401` and need a parity test. | New contract plus orchestrator |
| **L3** Seat accounts vs controller, executor, shock controller | `MarketController.registerSeat` refuses any escrow equal to the controller, custodian (executor and vault), authorizer, shock controller, router, hook, manager. Roles are distinct contracts or keys. `DeploymentRecord` lists every role and the verifier recomputes distinctness. | New contract plus orchestrator |
| **L4** controller after CREATE2 | The controller is intended to be the `MarketController` contract that deploys hook and router with `new{salt}`. After deployment the orchestrator reads `hook.controller()`, `router.controller()`, `router.executor()`, `hook.vault()`, `hook.router()`, `router.hook()`, `hook.shockController()`, `matchDomain`, `scenarioId`, `shockScheduleRoot`, `extcodehash` of every contract against `runtime_code_hashes`, and the hook address mask `0x2a88` (`MarketFixture.sol:21`). Any mismatch refuses the attempt. | Orchestrator (and controller emits the addresses) |
| **L5** per-route token authority | Not enforced by the token (per address, F8). Mitigated: every allow-listed address is a fixed-code contract with no free transfer entry point; allowances to the router exist only inside `settleSwap`; the only standing allowances are controller-to-hook (consumed at seed, then zero) and custodian-to-hook RAW (revoked by `fence`). The list is frozen (F9). Residual: allow-list completeness is argued from the controller code hash, not enumerated (F8). A route-pair token (V2) would close it and is an owner decision (O5). | New contracts, deployment |
| **L6** bootstrap freeze | The controller deploys the tokens and calls `freezeBootstrap()` before `FINAL`; `finalize()` reverts unless `bootstrapMinter() == address(0)` for all three. The orchestrator re-checks at G0, plus `totalSupply` equals E6, before every Match. | New contract plus orchestrator |
| L2 exact-output | Unreachable: the custodian accepts exact-input only. | New contract |

## 12. Tests the first tranche must pass

Local EVM (Foundry plus an orchestrator harness), each asserting E1 to E6 with a recorded Rust state where relevant.

| # | Test | Assertion |
| --- | --- | --- |
| T1 | Genesis | Supply equals E6; seeded books equal Ruleset B04; buffers `145,800,000 / 12,000 / 4,500`; controller balances zero; allow-list probe set exact. |
| T2 | Seed with out-of-bounds or off-by-one qty/mGC, or short or extra funding | `MarketController` reverts; hook untouched. |
| T3 | After each of the six Engine-derived op families (buy, sell, both pools, boundary cases from the U1 vectors) | E1 to E5 after each op; escrow zero; Rust and chain per-op deltas equal the plan; fee not on chain. |
| T4 | After a rejected op | Per rejection row: no tx, no chain change, Rust fee retained, `lastOrdinal` unchanged. |
| T5 | Preflight mismatch, wrong expected pre-state, wrong expected out | `settleSwap` reverts; nothing consumed; buffer unchanged. |
| T6 | Hook revert on a plan-valid op (forced via a stale pre-state or altered `minOut`) | Whole tx reverts, escrow zero, quarantine, no native fallback. |
| T7 | After shock (inject, drain, zero-realized, clamp at 2,000 and 16,000) | E2, E4; slot consumed; duplicate shock reverts; scheduled slot missing fails G1. |
| T8 | Crash matrix: before submit, after broadcast, after mining before journal, before `Committed`, after `Committed` | One chain swap, one Rust application, equal event sequence; E1 to E6 after recovery. |
| T9 | Duplicate submission, reordered ordinal, skipped ordinal | Revert. |
| T10 | Unknown outcome then `fence()` | A late mined authorization reverts; `consumed` false; reconcile reports `NoSettlement`. |
| T11 | Compromised executor/authorizer key simulation: swap wrong pool, wrong amount, wrong seat, unfunded seat, other Seat's escrow | Rejected or bounded; any success detected by G-op and quarantines; no Rust balance can rise. |
| T12 | Unauthorized callers: escrow `open/sweep`, custodian `settleSwap`/`fence`, controller functions, direct hook/router calls, token transfer by any address | All revert. |
| T13 | After `freezeBootstrap`: `mint`, `setSystemAddress`, a replacement hook/router attempting to pull | Revert (F9). |
| T14 | Non-market ledger flows (fees, build, production, retail, bankruptcy, match end) in a full dual-run | `b_GC`, `b_RAW`, `b_PART` unchanged; E3 holds; Rust `verify_supply` holds. |
| T15 | Native-mode byte identity and Engine diff | `crates/economy-engine` unchanged versus `c3d9046`; six vector hashes unchanged. |
| T16 | Gas, ordering and a full 6-Seat Match at maximum intents | Measured, not assumed (nothing is measured today [U]). |

## 13. Not proved, undecided, and owner approval

| Item | Status |
| --- | --- |
| The three new contracts | Specified, **not written or reviewed**. The proofs above hold for the specification, not for code. |
| Allow-list completeness | Not enumerable on-chain (F8); argued from code hash [I]. |
| PoolManager and token behaviour beyond the pinned fixture token | Unverified for arbitrary tokens. |
| Custodian ordinal, deadline and expected-pre-state checks | New design, untested. |
| Agent mid-Turn resume (O1 of the integration design), finality, public-chain behaviour, gas and throughput | Not addressed or measured. |
| P20 `genesisImpactLimitBps` | Still unenforced everywhere (`P20_PRICE_IMPACT_ENFORCEMENT_GAP.md`); not touched. |
| Legacy 0.8 economy | Out of scope. |
| ParticleCS | Boundary only; the custodian `authorizer` and escrow interface are the plug points. Real account policy untested. |

Owner approval needed:

| # | Decision |
| --- | --- |
| O1 | Accept the refinement that `fund` is a preflight and funding is atomic inside the settlement tx (differs from the section 11 sketch of a separate step). |
| O2 | Approve adding three new contracts (controller, custodian, escrow) to the contract set and a review for them; confirm the four U1 sources stay frozen. |
| O3 | Approve the custodian as sole router executor and `hook.vault`, with the `fence()` kill switch and a single authorizer key in tranche 1. |
| O4 | Approve token supply policy: GC = `expectedSupplyMgc`, RAW = 16,000, PART = 6,000, no burn, no retirement. |
| O5 | Whether to take a token V2 (route pairs, burn-free) for L5, or accept the mitigation in section 11. |
| O6 | Whether to schedule the upgrade path (vault as payer, identity V2, optional hook revision field and seed bounds in a hook V2) as a later reviewed phase. |
| O7 | Confirm local-only scope for U2 (finality and public chains are deferred). |
