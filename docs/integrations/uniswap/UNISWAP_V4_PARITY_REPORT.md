# Uniswap v4 parity report (Phase U1)

Scope: comparison of the Solidity market (hook and router on a real Uniswap v4 PoolManager, local EVM) against the production Rust Engine's native AMM swap and RAW shock. Every number below is taken from `contracts/uniswap-v4/test-results/*.json`, the oracle README, `GAS.md`, or the full-suite run log (118 tests passed, 0 failed, 0 skipped, 14 suites). Derived figures are labeled as derived. Anything not established is marked **UNVERIFIED**.

## 1. Oracle design

| Item | Value | Source |
| --- | --- | --- |
| Oracle | Standalone crate `uniswap-v4-oracle` with its own `[workspace]`; path dependency on `crates/economy-engine` | `oracle/Cargo.toml` |
| Expected-value source | Production public step API `economy_engine::step` (`oracle/src/settlement.rs:185`). Admission and reason from the outcome event, fill amounts and reserves from `SWAP_EXECUTED`, the separate fee from `LEDGER_TRANSFER` reason `ACTION_FEE`. Agent quote helpers are only input selectors and cross-checks. | `oracle/README.md` line 25 |
| Ruleset and state | Fresh 0.9 RECORD state per isolated request with the golden P20 ruleset; no shock in swap scenarios | `oracle/README.md` line 25 |
| Global seed | `6138792565126750020` (`0x55315F5032305F44`), SplitMix64; per-row seed is the first draw from the global seed XOR the FNV-1a hash of the row ID | `oracle/README.md` line 3 |
| Encoding | All integers decimal strings; direction lowercase | `oracle/README.md` line 31 |
| Reproducibility | Two release runs gave identical SHA-256 per file; the handoff records a separate regeneration on a mirrored checkout with the same hashes for the three swap files | `oracle/README.md` lines 79-87, `UNISWAP_HANDOFF.md` line 37 |

### Vector files

SHA-256 values below were recomputed with `sha256sum` and match the oracle README and handoff.

| File | Bytes | SHA-256 | Cases |
| --- | ---: | --- | --- |
| `test/vectors/arithmetic_vectors.json` | 5,842,832 | `54bb4c1e2c506ffeb0ba803e417194d0537d55efee114bafc1c3a514c16eda0d` | 10,000 random arithmetic cases |
| `test/vectors/swap_vectors.json` | 902,433 | `a4965ba999148b8d0b7a0b5602568dbc7e4f965feffcd0594a93f17988038177` | 1,328 settled requests (derived: 11,328 isolated minus 10,000 arithmetic = 1,000 additional accepted + 120 boundary and funding probes + 208 target buys) plus 88 unreachable probes |
| `test/vectors/sequence_vectors.json` | 984,381 | `7729e92e1ef11752645fa7ca722ce27d77ab1cd033c5b7ee475dcc8f47f65fac` | 200 sequences, 1,500 actions (3 to 12 actions each) |
| `test/vectors/shock_vectors.json` | 1,744,574 | `e0ce89165b15b36b6fa82ed5fd1f1d3dde30aafe0cdd2d0c4b0ef692c1ca361d` | 244 isolated shocks, 100 two-Turn sequences, 4 unreachable probes |
| `test/vectors/historical/swap_vectors.v0_provisional_exact_out.json` | 3,265,211 | `71c429acc4f74b57e082f79e238b7f4375038abecf1fe197d21bf66d1b806602` | 11,318 (historical, see section 9) |

## 2. Comparison method

1. The oracle writes, per request, the initial reserves, the intent, and the Engine's expected status, code, amounts and new reserves, plus Seat balances before, after and at RECORD.
2. The Solidity runners (`test/NativeVectorParity.t.sol`, `test/RawShockParity.t.sol`) deploy a hook, router and controlled tokens, seed the pools to the vector's reserves, and submit each swap through the router to a real PoolManager.
3. For accepted cases the runner compares the settled input, output and both reserves with the Engine's. For rejected cases it requires the matching revert code from the hook and that no state changed.
4. After each case the reserve-backing invariants of section 8 are checked.
5. Counters are written as shards under `test-results/` and combined by `scripts/summarize-parity.ps1` and `scripts/summarize-shocks.ps1` into `parity_summary.json` and `shock_summary.json`. The shard files are git-ignored (`contracts/uniswap-v4/.gitignore`).

## 3. Coverage tables (kept separate; populations overlap and must not be added across tables)

### 3.1 Arithmetic comparisons

| Measure | Count | Source |
| --- | ---: | --- |
| Arithmetic comparisons (random cases from `arithmetic_vectors.json`) | 10,000 | `parity_summary.json` |

These are a subset of the contract-backed settlement and rejection populations below, not an addition to them.

### 3.2 Contract-backed PoolManager settlements

| Measure | Count |
| --- | ---: |
| Accepted swaps settled through a real PoolManager | 7,816 |
| Total successful PoolManager settlements, including the separate provisional exact-output episode | 7,942 |
| Hook executions (accepted plus rejected that reached the hook) | 11,818 |

Consistency with the oracle (derived): oracle accepted 6,667 isolated + 1,149 sequence = 7,816, equal to the contract-backed count. The difference 7,942 minus 7,816 equals the 126 provisional exact-output comparisons, which the runner executes in an independent episode (`test/NativeVectorParity.t.sol:89`).

### 3.3 Accepted and rejected swaps by code

| Code | Rejected (contract) | Oracle isolated | Oracle sequences |
| --- | ---: | ---: | ---: |
| PARAMS | 1,000 | 800 | 200 |
| QTY_CAP | 472 | 472 | 0 |
| INPUT_CAP | 436 | 436 | 0 |
| INSUFFICIENT_BALANCE | 6 | 6 | 0 |
| ZERO_OUTPUT | 247 | 247 | 0 |
| OUTPUT_QTY_CAP | 1,417 | 1,417 | 0 |
| RESERVE_BOUND | 644 | 644 | 0 |
| SLIPPAGE | 786 | 635 | 151 |
| NO_FEE_CASH | 4 | 4 | 0 |
| **Rejected total** | **5,012** | **4,661** | **351** |
| **Accepted total** | **7,816** | **6,667** | **1,149** |

Of the 5,012 rejections, not all reached the hook. Excluded from hook execution (`parity_summary.json`):

| Reason | Count |
| --- | ---: |
| Router rejects zero input before calling PoolManager | 1,000 |
| Game Seat funding gate rejects before submission | 6 |
| Game fee cash gate rejects before submission | 4 |

Derived reconciliation: accepted 7,816 + rejected 5,012 = 12,828 settled comparisons; minus 1,010 excluded = 11,818 hook executions, equal to the recorded figure. The 1,000 router zero-input rejections are PARAMS cases that never exercise hook settlement (handoff limitation 3). The 10 game-ledger rejections come from the test-side harness (section 7).

All 351 sequence rejections paid the action fee in the oracle trace. The four `NO_FEE_CASH` cases paid zero, with the earlier fee guard masking PARAMS or QTY_CAP (`oracle/README.md` line 55).

### 3.4 Stateful sequence steps

| Measure | Count |
| --- | ---: |
| Sequences | 200 (oracle) |
| Stateful sequence steps compared | 1,500 (1,149 accepted, 351 rejected) |

Each sequence runs against a single pool, both directions per sequence, honoring the three-intent-per-Seat-per-Turn cap, checking that the reserve product never decreases on accepted swaps.

### 3.5 Excluded and unreachable swap probes

| Class | Count | Reason |
| --- | ---: | --- |
| Excluded from hook execution | 1,010 | see table in 3.3 |
| Unreachable probes | 88 | not executable as intents; reasons below |

| Unreachable reason (`parity_summary.json`) | Count |
| --- | ---: |
| Native quote returned an error before a swap could be submitted | 68 |
| INPUT_CAP returned before RESERVE_BOUND could be reached | 2 |
| INPUT_CAP returned before SLIPPAGE could be reached | 2 |
| NO_FEE_CASH returned before PARAMS could be reached | 2 |
| NO_FEE_CASH returned before QTY_CAP could be reached | 2 |
| OUTPUT_QTY_CAP returned before RESERVE_BOUND could be reached | 2 |
| OUTPUT_QTY_CAP returned before SLIPPAGE could be reached | 2 |
| QTY_CAP returned before INSUFFICIENT_BALANCE could be reached | 2 |
| RESERVE_BOUND returned before SLIPPAGE could be reached | 2 |
| ZERO_OUTPUT returned before RESERVE_BOUND could be reached | 2 |
| ZERO_OUTPUT returned before SLIPPAGE could be reached | 2 |
| **Total** | **88** (68 quote-stage, 20 masked-guard) |

Masked-guard probes record that a lower-precedence code cannot be observed because an earlier code controls; they test precedence only through the earlier code.

## 4. Shock populations

From `shock_summary.json`, `UNISWAP_HANDOFF.md` and `oracle/README.md`. Shocks are RAW quantity shocks applied at START through `applyRawShock`.

| Population | Events | Detail |
| --- | ---: | --- |
| Isolated shock cases | 244 | 144 boundary cases (both directions at every integer magnitude from 5% to 10%) plus 100 random |
| Sequences | 100 | each two consecutive Turns |
| Sequence shock events | 200 | one START shock per Turn |
| Sequence swaps | 500 | 476 accepted, 24 rejected |
| Total shock events | 444 | 244 + 200 |
| Drain | 221 | isolated 121, sequences 100 |
| Inject | 223 | isolated 123, sequences 100 |
| Realized positive | 404 | isolated 211, sequences 193 |
| Realized zero | 40 | isolated 33, sequences 7; all 40 emitted `SHOCK_APPLIED` and consume identity |
| Unreachable | 4 | magnitude 4 and 11, both directions; the retail validator returns `RULESET_RANGE` before START; on-chain the hook reverts `PARAMS` |
| Rejected shocks (on chain) | 4 | the four range probes |
| Backing invariant checks | 1,148 | after each applied shock, each sequence swap, each Turn RECORD, each range probe (derived: 244 + 200 + 500 + 200 + 4) |

Additional facts: 356 non-exact request divisions; every emitted shock agreed with the documented P20 clamps (`oracle/README.md` line 139); every shock in the Engine-derived tests carries a 4-level Merkle proof against an immutable root built from the 444 vector shocks, and every proof verified (`GAS.md` line 28). The step count in the summary is 700 (200 shocks + 500 swaps).

## 5. Exact-output findings

1. The native Engine has no exact-output action. A "target buy" is a normal BUY exact-input with `minOut` equal to the target (`oracle/COUNTEREXAMPLES.md` line 3).
2. Target-buy population in the oracle: 208 target buys. Ceiling quote: 62 accepted, 22 rejected by the Engine (14 `INPUT_CAP`, 8 `RESERVE_BOUND`), 0 overshoot. Padded 0 bps: 62 accepted, 0 overshoot. Padded 200 bps: 62 accepted, 8 overshoot. Total accepted 186, overshoots 8 (`oracle/README.md` lines 70-77).
3. In the accepted P20 domain, the unpadded ceiling input delivers exactly the target. The argument is in `COUNTEREXAMPLES.md` lines 9: an added mGC raises forward output by less than one, so the floor crosses a positive target one unit at a time.
4. Padded inputs overshoot (example: 52 RAW target, 200 bps padded, pays 65,233 mGC, receives 53 RAW).
5. Outside the accepted domain (RAW pool 1,002 qty and 333 mGC, target 1) the ceiling forward quote overshoots; the Engine rejects `RESERVE_BOUND` and still charges the 1,000 mGC fee. The PART pool reproduces this at 377 and 125.
6. The hook's exact-output branch (`src/AgentCapitalMarketHook.sol:372-380`) delivers exactly the target and charges `ceil(1000*C*t/(997*(Q-t)))`. It rejects exact-output sells as `PARAMS` (line 374), since there is no native analogue.
7. The provisional rule matched the Engine in **126** comparisons, all equal (`parity_summary.json`). This is a consistency result in the accepted domain only. **It is not an authorized rule**: native target buys stay exact-input and padded buys are not converted to exact-output (owner clarification in `UNISWAP_HANDOFF.md`).

## 6. Zero-mismatch statement and its precise scope

Recorded result: no mismatches between the Engine-derived expected values and the contract in any of the populations in sections 3 and 4 (`UNISWAP_HANDOFF.md`; GAS.md line 30, "no Engine mismatches"; run log 118 passed, 0 failed).

Scope of that statement:

- It covers the specific generated populations above, from one seed, against the Engine under the golden P20 ruleset. It is not a proof over all inputs.
- It compares accepted and rejected outcomes, amounts, reserves and the reserve-backing invariants of section 8. It does not cover the game ledger, Seat entitlements, the action fee in production code, or any Rust integration.
- The 1,010 excluded cases are not hook-settlement coverage; their outcome comes from the harness (6 funding, 4 fee cash) or the router (1,000 zero input).
- The exact-output comparison (126) tests a provisional rule, not native behavior.
- Local EVM only. No public-chain run.
- The Engine itself and the verifier agree on the swap rules and share the absence of price-impact enforcement (`P20_PRICE_IMPACT_ENFORCEMENT_GAP.md`). A specification error common to Engine, verifier and hook would not be detected.
- Orchestrator re-run counts recorded in the handoff at acceptance were 41 tests (basic settlement) and 54 tests (shock stage). The current full suite is 118 tests.

## 7. Fee and funding boundary

The 1 GC (1,000 mGC) action fee, `NO_FEE_CASH` and `INSUFFICIENT_BALANCE` are Rust game-ledger concerns. An EVM revert cannot preserve the fee, so the fee and the rejection event stay in the ledger boundary. In U1 they are modeled **only in the test harness** `test/GameLedgerBoundaryHarness.sol` (`ACTION_FEE = 1_000`, line 18) and are not production code. The real integration, including the no-double-charge rule, is a **U2 requirement** (`UNISWAP_IMPLEMENTATION_PLAN.md` section 5).

## 8. Reserve-backing invariants (checked after cases)

From `UNISWAP_HANDOFF.md` and `GAS.md`: RAW and PART reserves are independent; the hook's aggregate GC claim equals the RAW pool mGC plus the PART pool mGC; resource claims equal pool quantity; PoolManager ERC-20 balances equal claims; no residual deltas; short settlement reverts `CurrencyNotSettled`; reverts roll back claims, reserves and balances; one pool cannot use the other's GC backing; donate and core liquidity changes revert (donate reverts when there is no core liquidity); shocks move RAW between the PoolManager and the immutable vault with ERC-6909 mint and burn. Relevant tests: `test/MarketInvariants.t.sol` (7 tests), `test/RawShockControls.t.sol` (9 tests).

Caveat: GC backing is one aggregate claim held by the hook; isolation relies on per-pool reserve records bounding outputs, and is tested by the invariants above.

## 9. Hook permission mask 0x2a88

`getHookPermissions` (`src/AgentCapitalMarketHook.sol:151-157`) enables beforeInitialize (bit 13), beforeAddLiquidity (11), beforeRemoveLiquidity (9), beforeSwap (7) and beforeSwapReturnDelta (3): 0x2000 + 0x0800 + 0x0200 + 0x0080 + 0x0008 = `0x2a88`. The test `testPinnedHookPermissionMaskExactly` (`test/MarketInvariants.t.sol:48`) asserts equality with `0x2a88`; the fixture mines hook addresses against `HOOK_FLAGS = 0x2a88` (`test/MarketFixture.sol:25`). `GAS.md` records that every mined address carries the mask. The test passed in the run log.

## 10. Historical vector file status

`test/vectors/historical/swap_vectors.v0_provisional_exact_out.json` (11,318 cases, SHA-256 `71c429ac...6602`) is the first oracle output. Exact-input rows were Engine-derived. Exact-output rows applied the provisional rule "deliver exactly the requested output", which is not native behavior. It was used for the first local run (22 of 22 tests, 11,318 cases through a real PoolManager) and is kept unmodified as historical evidence. It is **non-authoritative** and must not be presented as independent Engine-derived exact-output coverage. A search of `test/*.sol`, `scripts/`, `oracle/src` and `oracle/examples` finds no reference to the `historical` directory or this file name, so no current test or generator reads it.

## 11. Limitations

1. Local EVM only. Gas, latency, finality, reorgs and public-chain behavior are not covered.
2. Generated populations from one seed; no formal proof.
3. Exact-output rule is provisional and has no native analogue.
4. The fee, funding and rejection boundary exists only in the test harness (U2).
5. No price-impact check in either the Engine or the hook (documented gap).
6. Production custody (vault and buffers) is not exercised. The fixture registers Seat accounts that hold real tokens and approve the router.
7. Shock completeness and ordering are not enforced on-chain; they are verifier and Rust journal duties (`SECURITY_NOTES.md`).
8. Arbitrary ERC-20 behavior (fee-on-transfer, rebasing, hooks) is **UNVERIFIED**; the fixture token is controlled.
9. Operation identity is an integrity check, not authentication; the executor key is the admission root.
10. BUSL-1.1 licensing for production use is not established.
11. The summary JSON files were last written earlier than the shard files from the final run (file timestamps: `parity_summary.json` and `shock_summary.json` 10:21, shards 12:04 to 12:06). The figures in the summaries agree with the oracle totals derived in this report, but the summaries were not regenerated from the final shards in the evidence read: **UNVERIFIED** that they are the output of the final run.
12. Compiler reproducibility and bytecode reproduction against deployed Sepolia contracts are **UNVERIFIED** (dependency report).
