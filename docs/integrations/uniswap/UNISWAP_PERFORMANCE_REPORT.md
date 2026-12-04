# Uniswap v4 performance report (Phase U1, local EVM only)

All measurements here come from the local Foundry EVM on the development host: `contracts/uniswap-v4/GAS.md`, the full `forge test` run log (118 passed, 0 failed, 0 skipped; 14 suites) and the `forge build --sizes` output. **Nothing was measured on a public network. No public deployment occurred and no funds were spent.** Local execution does not prove public-network performance. Items not found in the evidence are marked **NOT MEASURED** or **UNVERIFIED**.

Build settings: Forge 1.10.0, Solidity `0.8.26+commit.8a97fa7a`, Cancun, via IR, optimizer 200 runs, IPFS metadata hash, default size limits, default test gas limit 1,073,741,824 (`GAS.md` line 7, `foundry.toml`).

## 1. Contract sizes (`forge build --sizes`)

The limits are 24,576 bytes runtime and 49,152 bytes initcode (derived from the margin columns: runtime size + margin = 24,576; initcode size + margin = 49,152). Initcode excludes constructor arguments.

| Contract | Runtime (B) | Initcode (B) | Runtime margin (B) | Initcode margin (B) |
| --- | ---: | ---: | ---: | ---: |
| AgentCapitalMarketHook | 10,757 | 12,281 | 13,819 | 36,871 |
| AgentCapitalSwapRouter | 4,477 | 4,785 | 20,099 | 44,367 |
| ControlledGameToken | 2,353 | 3,310 | 22,223 | 45,842 |
| PoolManager (pinned v4-core) | 17,151 | 17,336 | 7,425 | 31,816 |
| CallbackProbeToken (test only) | 3,079 | 3,924 | 21,497 | 45,228 |
| SecuritySecondRouter (test only) | 1,491 | 1,625 | 23,085 | 47,527 |
| Libraries (BalanceDelta, BeforeSwapDelta, Currency, LPFee, ProtocolFee, State) | 111 to 269 | 139 to 299 | n/a | n/a |

Source: a fresh `forge build --sizes` run (exit 0) and `GAS.md` lines 9-20; both agree on the four production contracts.

Hook runtime size across checkpoints (all from the handoff or the run log): 6,864 B at basic-settlement acceptance, 8,455 B at shock acceptance, 10,757 B in the current run. Earlier handoff text also lists 8,471 B for a mid-checkpoint build. The growth comes from the operation identity, Merkle schedule and shock logic added after those checkpoints. The PoolManager measured 17,151 B with the optimizer and via IR (19,766 B optimizer without IR; 34,623 B unoptimized and over the limit), per the dependency report.

## 2. Per-operation gas (local EVM)

Only figures found in `GAS.md` are given. Gas is EVM gas units, not cost.

| Operation | Gas | Basis | Source |
| --- | --- | --- | --- |
| `executeSwap` (router, one swap through PoolManager and hook) | 89,616 | one measurement in the shock-control gas run | `GAS.md` line 26 |
| `applyRawShock` minimum | 67,057 | gas report across three calls (positive drain, zero drain, positive injection), each with a 4-level Merkle proof | `GAS.md` line 26 |
| `applyRawShock` average | 117,559 | same | `GAS.md` line 26 |
| `applyRawShock` median | 139,514 | same | `GAS.md` line 26 |
| `applyRawShock` maximum | 146,108 | same | `GAS.md` line 26 |
| `applyRawShock` earlier range, before the Merkle proof | 52,293 to 111,372 | the proof adds roughly 15,000 gas (as stated in the source) | `GAS.md` line 26 |
| Seed (`seed`, one pool) | NOT MEASURED as a separate figure | seeding is inside fixture-setup test totals only | no isolated gas-report row |
| Hook and router deployment (CREATE2 with mining) | NOT MEASURED | only bytecode size is recorded | no gas-report row |
| Pool initialization | NOT MEASURED | | no gas-report row |
| Swap gas per rejected case | NOT MEASURED | | |
| Per-swap gas inside the parity batches | NOT MEASURED | batch totals include JSON decoding setup, and metering is paused during decoding (`GAS.md` line 38) | |

Notes:

- The `executeSwap` figure is a single sample from one test, not a distribution. No minimum, median or maximum swap gas is recorded.
- Batch parity tests (about 763M to 775M gas per arithmetic shard) are fixture-and-loop totals, not per-operation gas, and are not reported here as per-swap costs. The largest parity batch is about 862M gas (handoff) against the 1,073,741,824 gas test limit; `RawShockParityTest::testEngineIsolatedRawShocks` is 868,461,984 in the run log.

### Selected per-test gas (full run; includes local fixture deployment and seeding)

| Suite | Test | Gas |
| --- | --- | ---: |
| MarketControlsTest | testControllerInitializesAndSeedsOnlyOnce | 790,844 |
| MarketInvariantsTest | testPinnedHookPermissionMaskExactly | 12,549 |
| RawShockControlsTest | testDrainClampsAt2000WithRealBacking | 17,867,619 |
| SecurityMarketTest | testIsolationTwoMatchesOnOnePoolManager | 29,705,673 |
| SecurityMarketTest | testReplayRecoveryRederivesSameDomainAndNewAttemptGetsFreshDomain | 201,089,956 |
| NativeSequenceParityTest | testStatefulEngineSequencesIncludingReverts | 564,914,973 |
| NativeVectorParityTest | testEngineSwapBoundaryAndProvisionalV4ExactOutFirstHalf | 520,012,623 |
| NativeVectorParityTest | testEngineSwapBoundaryAndProvisionalV4ExactOutSecondHalf | 616,712,411 |
| RawShockParityTest | testEngineIsolatedRawShocks | 868,461,984 |
| NativeArithmeticParityTest | testArithmetic00 to testArithmetic09 | 763,568,525 to 775,248,884 |

The full per-test table is in `GAS.md` lines 40-159. The large figures in the isolation tests probably come from deploying additional hook instances with address mining (hook addresses are mined per constructor arguments per `GAS.md` line 22); the per-test breakdown was not inspected, so this attribution is **UNVERIFIED**.

## 3. Local execution time

Measured by an independent re-run of the full suite after hardening (`forge test`, exit 0, 118 passed). Suites run concurrently, so wall times do not add up.

| Suite | Tests | Wall time | CPU time |
| --- | ---: | ---: | ---: |
| MarketControlsTest | 3 | 269.16 ms | 10.56 ms |
| MarketInvariantsTest | 7 | 285.00 ms | 17.28 ms |
| MarketGcFirstTest | 9 | 333.35 ms | 67.27 ms |
| OperationIdentityVectorTest | 14 | 581.88 ms | 580.63 ms |
| SecurityRegressionTest | 3 | 715.97 ms | 713.36 ms |
| MarketGcLastTest | 9 | 1.81 s | 82.90 ms |
| RawShockControlsTest | 9 | 2.20 s | 2.20 s |
| SecurityReentrancyTest | 3 | 3.98 s | 3.99 ms |
| NativeVectorParityTest | 2 | 14.11 s | 14.11 s |
| SecurityShockScheduleTest | 19 | 15.77 s | 30.26 s |
| SecurityMarketTest | 25 | 21.00 s | 20.75 s |
| NativeSequenceParityTest | 1 | 23.52 s | 23.52 s |
| RawShockParityTest | 4 | 105.82 s | 32.98 s |
| NativeArithmeticParityTest | 10 | 107.46 s | 923.13 s |
| **Total, 14 suites** | **118** | **107.51 s** | **297.87 s** |

The 107 s total is wall time for the whole run. The dominant suites are the 10-shard arithmetic parity run (10,000 comparisons) and the shock parity run. The CPU figure for the arithmetic suite exceeds its wall time because its shards ran in parallel; the run-level CPU total (297.87 s) is the figure reported by Forge for the whole run. The two CPU figures are as printed and are not reconciled further here.

Compile time: the implementation engineer reported that a full via IR rebuild takes on the order of 11 minutes on this host. That is a reported estimate and was **not independently measured**; the re-runs in this phase compiled incrementally from a warm cache ("No files changed, compilation skipped") and therefore do not confirm it. Incremental builds are effectively instant.

Other local timings: the Rust identity check (`identity-rs`, 12 tests) passed; its duration is **NOT MEASURED** in the files. Oracle generation time is **NOT MEASURED** in the files.

## 4. Two deployment environments (assessment)

| Aspect | Deterministic local EVM (measured or designed in U1) | Public Sepolia (chain id 11155111) |
| --- | --- | --- |
| Transaction latency | Immediate inclusion in the test EVM; swap execution is part of the 107 s suite. Per-transaction wall latency NOT MEASURED. | **UNVERIFIED, not measured.** Depends on block time, inclusion and the finality rule chosen. |
| Gas | Local gas units as in section 2. | **UNVERIFIED, not measured.** Gas units should be reproducible for identical bytecode and state, but this was not tested. Gas prices and fees are not part of U1. |
| Deployment cost | Bytecode sizes known (section 1). Gas for deployment NOT MEASURED. | **UNVERIFIED, not measured.** Requires gas price and deployment gas. |
| Match initialization | Fixture deploys a fresh hook per match domain by CREATE2 address mining, then initializes and seeds two pools. Cost NOT MEASURED. | **UNVERIFIED.** One hook and two pools per attempt means one deployment per attempt; the cost and time budget are an open owner item (damage matrix section 7). |
| Isolation | Fresh EVM per test. Isolation between two matches on one PoolManager is tested (`testIsolationTwoMatchesOnOnePoolManager`). | **UNVERIFIED.** Official PoolManager is shared; match isolation would rely on the same hook-level mechanisms. |
| State reset | Possible with snapshot and revert on a disposable node (custody design line 63). Not exercised by U1 contract tests. | Not possible. A mined transaction cannot be rolled back; a fresh domain and a new hook are required. |
| Recovery | Chain preserved across a simulated crash; recovery proof is a U2 test (custody design). Not built. | **UNVERIFIED.** Requires finality integration, reorg handling and reconciliation by operation ID; none built. |
| Independent replay | A verifier-owned EVM can re-execute the full ordered history from deployment bytecode (verifier plan stage V3). Not built. Local chain is producer-controlled. | Receipt and state proofs against a finalized header (stage V5). Not scheduled in U1. |

Official Sepolia contract addresses (PoolManager, PositionManager, routers, Quoter, StateView, Permit2) are listed in `UNISWAP_V4_DEPENDENCY_REPORT.md` and are not repeated here. The dependency report states that on-chain code, version equivalence with the source pins, router integration and Sepolia quoting were **UNVERIFIED**.

## 5. What these measurements do not show

- Local execution does not prove public-network performance. Latency, throughput, fees, finality, reorgs, RPC availability, mempool behavior and block gas limits were not tested.
- Gas figures come from a Foundry test EVM with default settings. They have not been compared with a public client.
- Per-operation gas for swaps is a single sample. No distribution, no rejected-case cost, no seed or deployment cost.
- No cost estimate in currency is given; none can be made from the evidence.
- The 107 s wall time is dominated by large parity batches and depends on this host.
