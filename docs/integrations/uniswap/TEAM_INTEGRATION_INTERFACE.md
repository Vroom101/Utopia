# Team integration interface (Uniswap settlement × ParticleCS × ENSv2)

Audience:
- Person B (ParticleCS).
- Person C (ENSv2 and frontend).
- Session 2 (Uniswap U3/U4).

This document is the shared contract. Background and rationale are in `PARTICLECS_INTEGRATION_BRIEF.md` and `ENSV2_INTEGRATION_BRIEF.md`; this document does not repeat them. Every item below is taken from the source at the qualified U2 commit. Any change to a shared item needs agreement from both sides.

Status labels that stay in force: `EXECUTION_NOT_VERIFIED`, `UNCALIBRATED`, `RANKED_NOT_AUTHORIZED`. Nothing here is deployed publicly.

## 1. Canonical identity formats

| Item | Format | Source |
|---|---|---|
| Words, hashes and digests on chain | `bytes32`. In JSON: lowercase `0x` + 64 hex | `identity-rs`, `OPERATION_IDENTITY.md` |
| Addresses | 20 bytes. In JSON: `0x` + 40 hex, compared case-insensitively | — |
| Integers in JSON | decimal strings | repo convention |
| `logicalMatchId` | V1 `logical_match_id(seasonId, stage, matchIndex)` | `identity-rs/src/lib.rs` |
| `attemptId` | V1 `attempt_id(logicalMatchId, attempt)`. `attempt` is zero-based; manifest attempt `"1"` maps to authority attempt `0` | same |
| `scenarioId` | `keccak256(abi.encode(SCENARIO_TYPEHASH_V1, scenarioSeedCommitment))`, where the commitment is the raw 32-byte `manifest.scenarioSeed` | `OPERATION_IDENTITY.md`, `engine_start.rs` |
| `seasonId` (bytes32) | big-endian uint256 word of the manifest's decimal `seasonId` | profile §2 |
| Deployment binding | **ExecutionBindingV2**, 27 fields; digest = `keccak256(abi.encode(TYPEHASH, b))` | `src/lib/ExecutionBindingV2.sol`, `identity-rs/src/binding.rs` |
| Swap logical key / payload commitment | V1 operation identity (chain, hook, matchDomain, scenarioId, Turn, Seat, intentIndex, type) | `src/OperationIdentity.sol` |
| Operation ordinal | `uint64`. ONE per-attempt sequence **shared by swaps and shocks**, starting at 1 (`custodian.lastOrdinal + 1`) | `SettlementCustodian.sol` |
| Seat | `uint8` 0..5. Six keyless Seat addresses registered and frozen in the router; `seatsHash` is in the binding | `AgentCapitalSwapRouter.seatAccount(uint8)` |
| ENS names | ENSIP-15 normalized, ENSIP-1 namehash. Records under `agentcapital.*` (ENSIP-5) | `ENSV2_INTEGRATION_BRIEF.md` |

Do not introduce a second encoding for any of these.

## 2. Exact settlement request interface (on chain)

`DeploymentAuthority.executeSwap(bytes32 attemptId, bytes32 bindingDigest, SettlementCustodian.CustodianOp op) returns (uint256 amountIn, uint256 amountOut)`

Selector source: `executeSwap(bytes32,bytes32,(((address,address,uint24,int24,address),uint32,uint8,uint32,bytes32,bytes32,bool,int256,uint256),uint256,uint256,uint256,uint256,uint64,uint64))`

```
CustodianOp {
  OperationSwap swap {            // AgentCapitalSwapRouter.OperationSwap
    PoolKey key;                  // (currency0, currency1, fee=0, tickSpacing=1, hooks=admitted hook)
    uint32  turn; uint8 seat; uint32 intentIndex;
    bytes32 logicalKey; bytes32 payloadCommitment;
    bool    zeroForOne; int256 amountSpecified /* < 0: exact input only */; uint256 minOut;
  }
  uint256 expectedPrevQty; uint256 expectedPrevMgc;     // pool pre-state
  uint256 expectedAmountIn; uint256 expectedAmountOut;  // exact
  uint64  deadlineBlock /* inclusive */; uint64 ordinal /* lastOrdinal + 1 */;
}
```

Checks run in this order and are all atomic:
1. The attempt is `ADMITTED` and on the right chain.
2. `msg.sender == attempt.swapOperator`.
3. The binding digest equals the admitted digest.
4. `turn >= firstTurn`.
5. The hook equals the admitted hook.
6. The swap is exact-input.
7. The custodian checks the deadline, the ordinal, the pre-state and the exact amounts, does the Seat round trip, checks zero Seat residue and buffer conservation, and the router and hook operation identities are consumed.

Shocks (`executeShock(ShockOp)`) are a separate entry point with a separate `shockOperator`. **No Seat or governed account ever submits shocks.**

Events:
- `SettlementCustodian.Settled(bytes32 indexed logicalKey, bytes32 indexed payloadCommitment, uint64 indexed ordinal, uint8 seat, address tokenIn, uint256 amountIn, address tokenOut, uint256 amountOut)`.
- `DeploymentAuthority.ShockSettled(...)`, `AttemptAdmitted(...)`, `OperatorsRotated(bytes32 indexed attemptId, address swapOperator, address shockOperator)`, `AttemptFenced(bytes32 indexed attemptId, bytes32 journalDigest)`, `AttemptCompleted(bytes32 indexed attemptId, bytes32 journalDigest)`.

Admin (owner only; never reachable from any adapter): `admit(Binding, AuthRef)`, `rotateOperators(attemptId, newSwap, newShock)`, `fence(attemptId, journalDigest)`, `complete(attemptId, journalDigest)`.

## 3. ParticleCS — exact governed path and required changes

Intended flow: Engine sealed plan → governed `BasicAccount` → `GovernedMarketAdapter` → `DeploymentAuthority.executeSwap` → `SettlementCustodian` → router/hook/PoolManager.

| # | Requirement | Concrete consequence |
|---|---|---|
| G1 | The adapter IS the attempt's `swapOperator` **at admission**. It is a field of the V2 binding, so it is covered by `bindingDigest`. | Deploy the adapter before `admit`, and put its address in the deployment input `swapOperator`. Do **not** reach the adapter by `rotateOperators` after admission. Rotation keeps the admitted digest while the live operator diverges from it, which weakens binding evidence. |
| G2 | No residual unrestricted path. | No EOA holds the swap operator role. The separation check (`_checkSeparation`) already requires the operator to be distinct from every Seat and U2 role. The adapter has no admin selectors, no generic call, no approvals, and zero value. |
| G3 | Two necessary conditions. | The adapter requires both: (a) the calling Account is the one associated with `op.swap.seat`, and (b) an Engine authorization of the exact `CustodianOp` digest. Neither alone suffices. (b) is the plan-attester signature over the canonical op envelope, per the ParticleCS brief "Typed operation and evidence" (1)–(2). |
| G4 | Four typed operations (RAW buy, RAW sell, PART buy, PART sell). | Each typed function fixes the pool and the direction and builds or validates the `CustodianOp`. It forwards byte-identical `attemptId`, `bindingDigest` and `op` to the authority. |
| G5 | Account-to-Seat association. | The tuple `(chainId, authority, attemptId, bindingDigest, agentId, governedAccount, seatIndex, seatAddress)`, six unique entries, frozen per attempt. `seatAddress` must equal `router.seatAccount(seatIndex)`. |
| G6 | **Shared-file change required (Rust).** | `AnvilPort::connect` rejects any `swapOperator` other than Anvil account 2 (`market-settlement/src/chain/anvil/mod.rs`, `SWAP_OPERATOR`). `ExecutionCall::for_operation` encodes a direct `executeSwap` call to the authority, signed by the operator. A governed run needs a **new port variant** that signs the Account → adapter call, plus receipt handling for an outer success with a failed inner call. This change is in U2-qualified code. Person B proposes the adapter ABI. Session 2 implements the port variant, with targeted regression and focused review. Until then, the U4 Match runs with the U2 EOA operator and is labeled "governance not integrated". |
| G7 | Recovery ownership. | The Rust journal stays the single recovery owner. The governed path adds the Bloxchain operation id and the outer tx hash to the journal's SUBMITTED record. Unknown-outcome lookup still uses the consumed logical key and `custodian.lastOrdinal`. |
| G8 | Native semantics are unchanged. | A native economic rejection (fee-only, caps, slippage) never produces a transaction. A contract or governance revert is NOT an economic rejection. It quarantines the operation, and there is no fallback. Exact-input only. Gas is outside GC. |
| G9 | Size. | `DeploymentAuthority` has 2,920 bytes of runtime margin. It is not extended; all ParticleCS logic lives in the adapters. |

Person B delivers:
- The adapter ABI: four typed functions, plus an event carrying `logicalKey`, `ordinal` and the Account.
- The Account and adapter deployment script for local Anvil.
- The permission configuration readback.
- The local evidence for the eight-point qualification in the ParticleCS brief.

Session 2 delivers:
- This document.
- The port variant described in G6, once the ABI is agreed.
- A deployment input carrying `swapOperator = adapter`.

## 4. ENSv2 — boundary for Match integration

- ENS is identity and discovery only. It never authorizes a financial operation and never selects a settlement destination.
- The admitted roster is immutable for an attempt. The U4 Match manifest's six Seats are fixed before deployment; `seatsHash` is in the binding.
- An ENS record changed after admission has no effect on the running attempt or its evidence.
- The Match evidence needs, per Seat, a reference to the frozen identity snapshot: `{seatIndex, agentId, participantId, ensName, namehash, governedAccount, accountChainId, artifactSha256, snapshotSha256}`. U4 accepts this as an optional input file `match/identity-roster.json` (format `utopia-identity-roster/v1`). It is copied into the bundle and hashed in `bundle.json`. U3 checks only that its Seat count and order match the manifest Seats. It does not resolve ENS.
- Shared-file changes: none required for U3/U4. If Person C wants the replay to show names, the viewer reads `identity-roster.json` next to the replay. That is a frontend change in Person C's files, at their discretion.

Person C delivers:
- The repository/branch reference.
- The snapshot schema matching the fields above.
- Normalization and namehash vectors.

Session 2 does not modify ENS code or `apps/web`.

## 5. Replay and verifier evidence formats (for the frontend)

- `replay/replay-viewer-input.json`: the FROZEN `schemas/retail/replay-viewer-input.schema.json`. The existing viewer loads it with its file picker, unchanged.
- `replay/contract-evidence-ref.json`: `{bundleSha256, attemptId, bindingDigest, chainId, turns:[{turn, txHashes[], shock:{inject,magnitudePercent,realizedQty}|null}], completionTxHash, verificationReport}`. This is an optional overlay for showing on-chain evidence; the viewer works without it.
- Verification report: `utopia-contract-verification-report/v1` (profile §4). Show `overall`, the A/B/C results and the fixed labels. "Verified" in the UI may mean only `overall == CONTRACT_BACKED_VERIFIED`, with the `TRUSTED_LOCAL_RPC` caveat displayed.

## 6. Deployment manifest requirements

The U2 manifest format (`script/u2-attempt.manifest*.json`) is kept. It holds the binding (27 fields), `bindingDigest`, both PoolKeys and pool IDs, the deployment tx hash per contract, the admission tx hash, owner and roles, and the CREATE2 factory.

Additions for governed or public runs:
- `network` (`anvil-local` or `sepolia`).
- `adapter` address and code hash (ParticleCS).
- `poolManagerSource` (`deployed-pinned` or `official`, with the address).
- `confirmationPolicy`.

## 7. Version compatibility

| Component | Version pinned |
|---|---|
| Binding | ExecutionBindingV2 (V1 superseded; historical V1 kept as evidence only) |
| Journal | `market-journal/v1` |
| Match bundle | `utopia-contract-match/v1` |
| Verifier report | `utopia-contract-verification-report/v1` |
| Ruleset | P20 retail 0.9 (UNCALIBRATED) |
| Toolchain | Solidity 0.8.26, Cancun, via-IR, Forge 1.10.0 |
| Uniswap | v4-core 1.0.2 at `d153b048…` |

A version change in any row requires a new format version, not an in-place edit.

## 8. Dependencies between workstreams

1. U4's real bundle feeds U3 qualification, which feeds the frontend replay.
2. Person B's adapter ABI feeds the G6 port variant, which feeds a governed U4 rerun.
3. Person C's snapshot schema feeds `identity-roster.json`, then the viewer labels.

None of these blocks the ungoverned local U4/U3 qualification.
