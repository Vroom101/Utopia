# Uniswap v4 verifier migration plan

Phase U1 analysis at repository revision `98cd82a` plus the uncommitted `contracts/uniswap-v4/` prototype. This document plans how the independent verifier (`crates/verifier`) could verify contract-backed economic execution. It changes no code, schema or contract. Every source claim carries a path and line. Anything not established from source is marked **UNVERIFIED**.

Status labels that stay in force: frozen B0 (`docs/normative/B0_FREEZE_HASHES.txt`), P20 ruleset **UNCALIBRATED** (`docs/normative/B04_P20_RULESET_SPEC.md:3`), `EXECUTION_NOT_VERIFIED` (`crates/verifier/src/lib.rs:78`, `schemas/retail/verification-report.schema.json:48`), and no frozen schema change without review. The price-impact gap (`P20_PRICE_IMPACT_ENFORCEMENT_GAP.md`) is unchanged: no component enforces `genesisImpactLimitBps`.

## 1. Statements that bound every later section

1. **A transaction hash alone does not prove correct economic execution.** A hash names a transaction. It does not show that the transaction ran against the intended pre-state, called the intended code, produced the amounts the Rust ledger later applied, or that no second, unreported transaction also changed the pool. A successful receipt proves only that some code at some address did not revert.
2. **Trusting producer-generated settlement records is not independent verification.** A `SettlementReceipt`, journal entry, relayer response or oracle vector produced by the same host that ran the match is a claim. It can be cross-checked, but it cannot be the source of any value the verifier then accepts as correct.
3. **A disposable local EVM is producer-controlled.** Block hashes, state roots and receipts from a single local node bind nothing outside the producer. Independence on a local chain can come only from the verifier re-executing the full ordered transaction history in its own EVM from deployment bytecode (section 7, stage V3). The `anvil-tests` harness (`contracts/anvil-tests/chain-harness.mjs`) is a precedent for local chains, not for verification.
4. **The current verifier verifies none of this.** It never reads chain market evidence. It emits `EXECUTION_NOT_VERIFIED` unconditionally (`crates/verifier/src/lib.rs:78`).

## 2. Four verification layers (never merged into one badge)

| Layer | What it establishes | What it cannot establish | Exists today |
| --- | --- | --- | --- |
| A. Native economic replay | Every Rust-ledger transition (swap, shock, fees, charges, clearing, marks) recomputed by the verifier's own code and compared with the trace event by event. | That any contract executed. Anything about EVM state. What an Agent actually sent. | Yes: `crates/verifier/src/replay.rs:127-160`, `replay/settlement.rs:165-224`. |
| B. Independent contract-state reconstruction | The pool reserve sequence, consumed-operation set and token balances implied by the deployed code and the ordered transactions, derived by the verifier without trusting producer receipts. Then agreement of that sequence with layer A. | That the deployment is the intended code (needs C identity evidence); that the chain history is complete (needs an anchor). | No. |
| C. Public-chain transaction and receipt verification | Inclusion and success of specific transactions under a finalized header (receipt-trie or state proofs against a header the verifier obtains independently). | Economic correctness. Inclusion proves execution happened, not that it was the right execution. | No. `crates/verifier/src/evidence.rs:68-126` anchors the registry commitment only. |
| D. Host execution trust | The host selected inputs, submitted only authorized operations, kept keys out of Agent processes, and classified infrastructure failures honestly. | Nothing the verifier can check offline. | Listed as trusted facts (`lib.rs:84-95`, `docs/VERIFICATION_MODEL.md:55-57`). |

A contract-backed match could reach A passed, B passed, C not applicable (local chain) and D trusted. Each dimension must be reported separately.

## 3. What the current verifier assumes (source-confirmed)

| Assumption | Evidence |
| --- | --- |
| The pool is two integers per resource inside the replay struct, mutated by verifier-owned arithmetic. No reserve is read from outside. | `replay.rs:83-92`, `replay.rs:171-175`, `replay/settlement.rs:188-219`. |
| Swap settlement is checked by recomputing the expected event and comparing it with the next trace event; a mismatch is a failure code. | `replay.rs:233-235`, `trace.rs:143-168` (retail path), `settlement.rs:220-222`. |
| Rejected actions are native: fee transfer then `ACTION_REJECTED` with a code, or `NO_FEE_CASH` without a transfer. | `settlement.rs:80-97`. |
| Shocks are regenerated from the scenario seed (streams 4-6) and clamped against reconstructed live reserve; the supplied trace event is only compared. | `retail_scenario.rs:163-179`, `replay/retail.rs:234-266`. |
| Evidence inputs are exactly the files listed in an evidence manifest whose digest equals the registry's committed `evidenceManifestSha256`; unlisted files are not read. | `evidence.rs:52-66`, `evidence.rs:86-92`, `contracts/src/TournamentRegistry.sol:253-300`. |
| Allowed dependencies are `canonical-codec`, `shared-schema`, `alloy-primitives` (no default features), `hex`, `serde_json`; CI forbids `economy-engine`, `agent-runtime`, `match-runner`, `tournament-runner`, `native-agent`. | `crates/verifier/Cargo.toml:7-11`, `tests/verifier/dependencies.test.cjs:24`. |
| The verification report is a closed document with `execution` fixed to `EXECUTION_NOT_VERIFIED`. | `schemas/retail/verification-report.schema.json:48`, `lib.rs:71-91`. |
| Externally referenced evidence has a closed `kind` enum; `contentVerification` is `VERIFIED` only for supplied native executables. | `schemas/common.schema.json:812-848`, `evidence.rs:315-325`. |
| An attempt is bound by its match manifest; the manifest schema is closed (`additionalProperties: false`). Up to 3 attempts per match, retries must be accounted. | `schedule.rs:106-168`, `schemas/retail/match-manifest.schema.json:75`. |
| There is a precedent for a separate evidence class verified against an out-of-band anchor, with its own operation. | `lib.rs:34-43` (`verifyOfflineCalibration`), `evidence.rs:77-78`. |

Consequences:

- Chain evidence cannot be added to an existing frozen document (manifest, report, event) without a schema review.
- A bundle that simply omits chain evidence is indistinguishable from a native match. The "this match was contract-backed" declaration must come from an anchor the producer cannot remove (section 9, I-4).
- The verifier's swap logic is already the independent native oracle for layer B comparison. It should not be modified to read chain data. New code sits beside it.

## 4. Native settlement versus contract settlement: gaps the verifier must close

| Topic | Native (verified in source) | Contract prototype (verified in source) | Verifier consequence |
| --- | --- | --- | --- |
| Curve and rejection order | `Engine::swap` `actions.rs:58-123`; `Replay::swap` `settlement.rs:165-224` | `_fill` `AgentCapitalMarketHook.sol:306-341`, same checks except fee/balance which are outside the hook | Layer A already mirrors native; layer B compares hook output to layer A. |
| Limits and bounds | Read from the Ruleset `amm.pools` (`actions.rs:67-73`) | Hard-coded constants in `_limits` (`AgentCapitalMarketHook.sol:349-356`), `MIN_DRAIN_RESERVE_QTY`, `RAW_MAX_QTY` (lines 87-88), shock magnitude 5..10 (line 208) | The verifier must prove hook limits equal the anchored Ruleset, by code identity plus a limits table check. A different Ruleset silently diverges. |
| Pre-state binding | Implicit (state is in-process) | No expected reserve revision in the operation identity or hook data (`OPERATION_IDENTITY.md` swap fields; `AgentCapitalMarketHook.sol:263-266`). Custody design requires one (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:50`) | Pre-state must be established by reconstruction, not by an in-contract check. |
| Operation identity | None | Keccak ID over chain, hook, domain, turn, seat, intent, pool, direction, amount, minOut, recipient; one-time consumption (`OperationIdentity.sol`, `_consumeSwap` lines 288-304) | Verifier recomputes IDs from native intents (section 6). |
| Token custody | Integers in the Rust ledger | Seat accounts pay and receive directly through the router (`AgentCapitalSwapRouter.sol:123-139`); the custody design describes a vault and buffers instead | **UNVERIFIED which custody model is final.** The reconciliation rules in section 5.9 are written for both. |
| Action fee and `NO_FEE_CASH` | Engine (`actions.rs:8-14`) | Test-side harness only (`test/GameLedgerBoundaryHarness.sol`; `UNISWAP_HANDOFF.md` limitation 2) | Rust-ledger concern, section 5.7. |
| Swap events | `SWAP_EXECUTED` with `previousReserves` and `newReserves` | `CustomSwap(pool, buy, amountIn, amountOut, qty, mgc)` carries post-state only (`AgentCapitalMarketHook.sol:73,274`); previous reserves are not logged | Previous reserves must come from the prior verified state, which is why a full ordered history is required. |
| Shock authorization | Scenario context from the runner; engine applies it (`lib.rs:185-190`, `shock.rs:29-49`) | `applyRawShock` accepts any in-range magnitude from the immutable `shockController` (`AgentCapitalMarketHook.sol:188-224`); no scenario or schedule binding | Section 5.8. |
| Exact-output | None | Provisional, not an authorized amendment (`UNISWAP_HANDOFF.md`, design decision 2) | Verifier must reject exact-output operations in any ranked-class evidence. |

## 5. Evidence required

For each item: the claim, the independent derivation or source, what the producer supplies, and what is only trusted.

### 5.1 Contract deployment identity

| Claim | Evidence | Independent check | Failure code (PROPOSED) |
| --- | --- | --- | --- |
| The bytecode that ran is the intended code | Deployment transaction (or CREATE2 factory call) with constructor arguments, the deployed runtime code, and the compiler metadata used | Verifier hashes the runtime code with immutable slots masked and compares with a pinned expected hash, or rebuilds the creation code from pinned inputs (Solidity 0.8.26, Cancun, via-IR, 200 optimizer runs, v4-core `d153b048868a60c2403a3ef5b2301bb247884d46`, periphery `7ebd04b161745b75ed0c24ba2df3bc7c25f65606`: `contracts/uniswap-v4/DEPENDENCIES.lock.md`, `foundry.toml`) | `CHAIN_CODE_MISMATCH` |
| Immutable wiring is as claimed | The hook embeds `controller`, `router`, `shockController`, `vault`, `matchDomain`, `gc`, `raw`, `part` as immutables (`AgentCapitalMarketHook.sol:89-96`); the router embeds `poolManager`, `controller`, `executor` (`AgentCapitalSwapRouter.sol:44-46`) | Decode immutables from the proven runtime code and compare with the evidence's declared addresses and with the match manifest's Seat/executor policy | `CHAIN_WIRING_MISMATCH` |
| Deployment happened on the claimed chain | Chain ID, genesis or fork identity, deployer, nonce | Local chain: chain ID is producer-chosen, so it is declared, not proven. Public chain: header and proof anchoring (layer C) | `CHAIN_BINDING_MISMATCH` |
| Token contracts are the intended controlled tokens | Runtime code hashes of GC, RAW and PART; decimals (3, 0, 0), no transfer taxes, mint frozen before play (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:44`) | Same code-hash method; mint-freeze state read from proven storage | `CHAIN_TOKEN_MISMATCH` |
| PoolManager is the pinned implementation | Runtime code hash against the pinned v4-core build | Same method. An unpinned manager voids every other check | `CHAIN_MANAGER_MISMATCH` |

A runtime code hash is not a single constant across matches because immutables (including `matchDomain`) are embedded in the code. The verifier must either mask immutable regions using the compiler's immutable reference map, or compute the expected code from the pinned compiler output plus the constructor arguments it independently derives. **UNVERIFIED:** whether the build output is reproducible byte-for-byte across toolchain hosts.

### 5.2 Pool identity and hook code identity

| Claim | Evidence | Independent check |
| --- | --- | --- |
| Pool IDs are the two intended pools | `PoolKey` (currency0 < currency1, `fee = 0`, `tickSpacing = 1`, `hooks = hook`; enforced at `AgentCapitalMarketHook.sol:350`) for RAW/GC and PART/GC | Verifier builds both keys from token addresses and computes `poolId = keccak256(abi.encode(key))` (`OPERATION_IDENTITY.md:13`), then checks the initialization log and hook `_initialized` state |
| Hook address encodes exactly the permitted callbacks | Hook address | `address & 0x3FFF == 0x2a88` (bits 13, 11, 9, 7, 3: beforeInitialize, beforeAddLiquidity, beforeRemoveLiquidity, beforeSwap, beforeSwapReturnDelta; `UNISWAP_HANDOFF.md`, `test/MarketFixture.sol:25`). The 14-bit mask is the v4 convention; **UNVERIFIED** against the pinned library in this report |
| The hook code implements that mask | Runtime code | `getHookPermissions()` (`AgentCapitalMarketHook.sol:134-140`) is code, so identity of the runtime hash covers it. The address check alone proves nothing about the code |
| Concentrated liquidity and donation are disabled | Code identity plus negative evidence (no `ModifyLiquidity` or `Donate` logs on the pool) | Scan the full log history of the manager for those events on both pool IDs |

### 5.3 Initial reserves

Evidence: the seed transaction(s) (`seed(key, qty, mgc)`, `AgentCapitalMarketHook.sol:174-186`), the manager's resulting balances and the hook's stored reserves.

Independent check: the verifier derives genesis reserves from the anchored Ruleset (`replay.rs:171-175`, RAW 4,000 / 40,000,000 mGC; PART 1,500 / 43,200,000 mGC) and requires the seed amounts to equal them. It also requires:

- the seed was called once per pool (the `AlreadySeeded` guard is code, but the log history must show exactly one);
- the token balances moved match the amounts (ERC-20 `Transfer` logs from the controller or vault to the manager);
- total GC base units equal the Ruleset's `expectedSupplyMgc` under the custody model in use (`replay.rs:182-185`). **UNVERIFIED** which model.

### 5.4 Authorized action (executor, seat registry, operation identity)

Evidence per swap: the router `executeSwap` call (sender, calldata), the Seat registry state (`registerSeat`, `freezeSeatRegistry` events and the frozen flag, `AgentCapitalSwapRouter.sol:28-30,69-86`), the hook's `OperationConsumed(operationId, turn, seat, intentIndex)` log (`AgentCapitalMarketHook.sol:74,303`), and the swap's decoded `hookData`.

Checks:

1. Caller was the router's immutable `executor`, and the registry was frozen before the first swap.
2. The Seat account in the identity equals the registry's account for that Seat, and the registry maps Seats 0-5 to six distinct accounts, none of them the vault (`AgentCapitalSwapRouter.sol:69-79`).
3. Operation identity is recomputed from the verifier's native intent (section 6). The logical key `(turn, seat, intentIndex)` and the payload commitment (`operationId`) must both match.
4. Each logical key appears at most once in `OperationConsumed` logs. A repeated key under a different payload is an integrity failure (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:50`; `SECURITY_NOTES.md` residual risk 1).
5. The executor and shock controller are trusted to submit only operations authorized by Rust. The contract cannot tell an authentic Turn assignment from a self-consistent forged one (`SECURITY_NOTES.md:19`). The verifier's compensating control is layer A: every consumed operation must correspond to a native accepted action.

### 5.5 Pre-state, swap execution, receipt and relevant logs

| Item | Evidence | Independent check |
| --- | --- | --- |
| Pre-state | The verified post-state of the preceding operation, or seed state | Reserve pair carried forward by the verifier's own reconstruction. Never read from the producer's receipt |
| Swap execution | Full transaction (to, calldata, status), trace of internal calls if available | Decode the call; recompute the fill with the verifier's own 997/1000 floor arithmetic; require `amountIn`, `amountOut` and next reserves to match `CustomSwap` and layer A's `SWAP_EXECUTED` |
| Receipt | Receipt with `status = 1`, ordered logs | Require, for one native accepted swap: exactly one `OperationConsumed`, one `CustomSwap`, the manager `Swap` log, and ERC-20/ERC-6909 movement logs. Reject extra settlement-class logs in the same transaction. The manager `Swap` log reports the inner pool delta before hook adjustment and must not be read as the economic fill (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:42`) |
| Relevant logs only | A defined log filter: hook address, router address, manager `Swap`/`Initialize`/`ModifyLiquidity`/`Donate`, token `Transfer` | Log completeness requires the receipts root of the block (layer C) or full-history re-execution (layer B). A list of logs supplied alone proves nothing about omissions |

### 5.6 Settlement balances and post-state

After every operation the verifier reconstructs:

- hook reserves per pool (the sequence the verifier computed);
- manager-held ERC-20 balances per game token;
- hook ERC-6909 claims: GC claim equals RAW pool mgc plus PART pool mgc, resource claims equal pool quantity (`UNISWAP_HANDOFF.md` invariants);
- no residual transient deltas (an unlock with residual deltas reverts in the manager; this is code behaviour, evidenced by code identity);
- Seat account (or vault/buffer) balances, per the custody model.

Each is compared with the native post-state (layer A) and with the chain-proven value where proofs exist. The comparison runs after every operation, not only at the end, because compensating errors can cancel at the terminal.

### 5.7 Rejected actions

The 1 GC action fee and all native rejections (`PARAMS`, `QTY_CAP`, `INPUT_CAP`, `INSUFFICIENT_BALANCE`, `ZERO_OUTPUT`, `OUTPUT_QTY_CAP`, `RESERVE_BOUND`, `SLIPPAGE`, `NO_FEE_CASH`) are Rust-ledger matters. An EVM revert undoes every effect of the transaction including any fee transfer, so the fee cannot live on-chain (`UNISWAP_HANDOFF.md`, owner interim review). The verifier already replays the fee and rejection natively (`settlement.rs:80-97`).

Chain-side evidence needed per native rejection:

- **Absence of settlement:** the logical key `(turn, seat, intentIndex)` has no `OperationConsumed` log and the slot is unconsumed at the end state. A revert, dropped transaction or missing receipt is not proof of non-execution until finality or non-executability is established (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:58`).
- **Native-valid action that reverted on chain:** the verifier's layer A says "accepted" but the chain shows no settlement. This is not a game rejection. It is a divergence that must void or quarantine the attempt. The evidence bundle must name it; the verifier must never convert it into an `ACTION_REJECTED`.
- **Native rejection that settled on chain:** a consumed key for an action layer A rejected. Failure `CHAIN_UNAUTHORIZED_SETTLEMENT`.

Reverted-transaction records are retained as diagnostics. They are not economic events and are not matched to trace events.

### 5.8 Supply shocks

What exists:

- The verifier regenerates the RAW shock for every Turn from the scenario seed: occurrence on stream 4 against `occurrencePct`, direction on stream 5, magnitude on stream 6 (`retail_scenario.rs:163-179`), then clamps against its reconstructed live reserve (`replay/retail.rs:247-258`).
- The hook's `applyRawShock` takes `(key, domain, turn, shockId, inject, magnitudePercent)` from the immutable shock controller, enforces domain, ID recomputation, magnitude 5..10, one application per `(turn, pool)` and the 2,000/16,000 clamp (`AgentCapitalMarketHook.sol:188-224`). Zero-realized shocks still consume the slot and emit `ShockApplied`.
- No contract, script or test contains a Merkle root, schedule commitment or membership check (a search of `contracts/uniswap-v4/src`, `scripts` and `test` for `merkle`, `shockRoot`, `scheduleRoot` finds nothing). The shock controller is therefore the only authority for which shocks happen. This is the distinction the owner recorded: controller trust is not independently verified scenario authorization (`UNISWAP_HANDOFF.md`, shock clarifications).

Proposed evidence (a design sketch; no contract change is made by this document):

| Element | Definition | Verifier action |
| --- | --- | --- |
| Shock schedule | One entry per Turn 1..60 for the RAW pool, including "no shock" Turns: `(turn, occurs, inject, magnitudePercent)` derived only from `(scenarioSeed, anchored Ruleset)` | Verifier regenerates all 60 entries itself. It never accepts a supplied schedule as a source |
| Schedule Merkle root | Root over the 60 canonical leaves, with a domain tag, chain-independent leaf encoding and fixed leaf order by Turn | Verifier recomputes the root from its own schedule and compares it with the root in the chain evidence and, if committed, with the root bound into the hook or domain. A producer-supplied root is a claim |
| Membership proof | For each applied shock, a Merkle proof of its leaf under the root | Verifier checks the proof, and independently checks the leaf against its regenerated entry. The proof is useful for an on-chain enforcement variant (the hook rejects non-member shocks) and for a third party who does not regenerate the schedule. It does not replace regeneration |
| Schedule completeness | Every Turn with `occurs = true` has exactly one consumed shock slot; every Turn with `occurs = false` has none | Verifier compares the regenerated schedule with the set of `(turn, poolId)` slots in `ShockApplied` logs. A missing shock (suppressed by the controller) is as serious as an extra one |
| Realized quantity | Depends on live reserve, not on the schedule | Verifier recomputes `requested = floor(previous * magnitude / 100)` and the clamp against its reconstructed reserve (`replay/retail.rs:248-258`) and compares with `ShockApplied.requestedQty`, `realizedQty`, `previousQty`, `newQty` |
| Hook constants | Floor 2,000, ceiling 16,000, magnitude 5..10 | Compare with the anchored Ruleset (`rules["shock"]`, `amm.pools.RAW.maxReserveQty`); mismatch fails |
| Ordering | Shocks apply at START, before SNAPSHOT observations and before any swap in the Turn (`economy-engine/src/lib.rs:181-199`) | Verify the chain operation order within the Turn, by block and transaction index, matches native event order |
| Backing | Injection draws RAW from the vault; drain returns it | Verify vault and pool-book balance changes equal `realizedQty` (`AgentCapitalMarketHook.sol:239-244`) |

A mismatch between the hook's clamp constants and the Ruleset would show only when a shock reaches a boundary. The hook's own parity vectors test boundaries (`UNISWAP_HANDOFF.md`: 444 shocks, 40 zero-realized). Verifier tests must reproduce them independently of those vectors.

### 5.9 Economic ledger reconciliation

The Rust ledger stays authoritative for Seat entitlements, NPC wallets, sinks and all non-market movements. The chain holds token custody and the two pool books. Reconciliation is a set of equalities checked at each Turn boundary (matching `TURN_STATE_DIGEST`) and at the terminal.

| Invariant | Source of truth on each side | Reference |
| --- | --- | --- |
| Pool reserves: chain book per pool equals native `pools[RAW\|PART]` quantity and mGC | Hook `reserves(poolId)` (proven or reconstructed) vs layer A state | `replay.rs:229-231` |
| Terminal `rawPoolMgc` and `partPoolMgc` equal chain pool mGC | `replay.rs:388-389` vs hook reserves | `trace.rs:216-226` |
| GC conservation: pool books plus buffer (or Seat accounts) plus sinks equals `expectedSupplyMgc` | Chain token supply vs `replay.rs:182-185` | `ECONOMIC_LEDGER_CUSTODY_DESIGN.md:46` |
| Resource conservation: pool book plus buffer equals bootstrap token supply per resource | Chain only | same |
| Per-operation: native debit to the Seat equals the settled `amountIn`; native credit equals `amountOut` | Layer A transfer vs `CustomSwap` | `settlement.rs:210-218` |
| Unapplied operations: none. Every consumed operation has an applied native event; every native accepted swap has a consumed operation | Both | section 5.4 |
| Manager-held game tokens, transient debts, issued claims: zero outside an unlock | Chain only | `SECURITY_NOTES.md:15` |

Resource inventory on the chain side is a pooled buffer; its quantity need not equal physical stock held in Rust Seat inventories (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:46`). The verifier must therefore not require equality between chain resource balances and Rust inventories, only the equalities above.

## 6. Operation identity check (per OPERATION_IDENTITY.md)

The verifier implements the identity independently, not by calling the Solidity library or the host's code.

| Item | Rule | Source |
| --- | --- | --- |
| Hash | Keccak-256 over `abi.encode`, one 32-byte word per field | `contracts/uniswap-v4/OPERATION_IDENTITY.md:3` |
| Swap type string | `AgentCapitalSwap(uint256 chainId,address hook,bytes32 matchDomain,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address recipient)`; typehash `0xde739ae9...c8a5` | `OPERATION_IDENTITY.md:8-11` |
| Shock type string | `AgentCapitalShock(uint256 chainId,address hook,bytes32 matchDomain,uint32 turn,bytes32 poolId,bool inject,uint256 magnitudePercent)`; typehash `0xc04fe0b1...84fa` | `OPERATION_IDENTITY.md:18-21` |
| Logical key | Swap: `(turn, seat, intentIndex)`. Shock: `(turn, poolId)`. Both are consumed in addition to the ID | `OPERATION_IDENTITY.md:23` |
| Payload commitment | The ID itself commits direction (`zeroForOne`), `amountSpecified` (negative for exact-input), `minOut` and recipient | same |
| Fixed vectors | Three swap and two shock vectors with hook `0x1111...`, domain `0x2222...`, pool ID `0x3333...` | `OPERATION_IDENTITY.md:27-37` |

Verifier derivation for each native `SWAP_EXECUTED`:

- `turn`, `seat`, `intentIndex`: from the event payload (`actions.rs:116-120`). `intentIndex` is the count of the Seat's collected intents (`collection.rs:116`), which equals the resolution index (`actions.rs:8`).
- `poolId`: from the pool name through the verifier-built pool key.
- `zeroForOne` and `amountSpecified`: from direction and `amountIn`. A buy spends GC (the cash leg); a sell spends the resource. Currency order depends on the token addresses. The verifier derives it from sorted addresses rather than trusting the host.
- `minOut`: from the native intent. Recipient: the registry account for the Seat.
- `chainId`, `hook`, `matchDomain`: from the declared deployment evidence. **UNVERIFIED:** how `matchDomain` is derived from match manifest fields. No definition exists in the documents read; it must bind season, stage, match index, attempt and the Ruleset digest, or a replayed domain across attempts becomes possible.

The identity hash is an integrity check, not authentication. A producer that controls the executor can compute valid IDs for any payload (`SECURITY_NOTES.md:5`). The verification value comes from comparing the ID set with layer A, not from the hash validating itself.

## 7. Staged migration plan

Each stage has an exit gate. No stage changes a frozen schema; stages that require a schema addition stop at a review gate.

| Stage | Scope | Deliverable | Exit gate |
| --- | --- | --- | --- |
| V0 Baseline freeze | Record the current verifier behaviour as the regression baseline. No new code | Golden verdicts for the existing 0.8 and 0.9 fixtures; dependency test green | Existing verifier tests pass unchanged (`tests/verifier/*`, `crates/verifier` unit tests) |
| V1 Identity and vector library | A contract-evidence crate separate from `verifier` internals: Keccak, ABI encoding, operation ID recomputation, pool ID, address-flag check. Test against `OPERATION_IDENTITY.md` fixed vectors and an independent encoder | Pure functions, no network, no EVM | All five fixed vectors reproduce; mutation of each field changes the hash |
| V2 Offline log-and-receipt verification | Parse a supplied evidence file; verify identity, absence/presence of consumed keys, ordering and amounts against layer A output. Chain is a dataset, not an oracle | New evidence class and report section (separate from the frozen `execution` field); local-chain only | Tamper catalogue C1-C12 (section 10.3) rejected; a clean fixture accepted with explicit "producer-supplied, not independently reconstructed" label |
| V3 Independent state reconstruction | Re-execute the complete ordered transaction history from deployment in a verifier-owned EVM, and compare reconstructed reserves, balances and logs with layer A after every operation | Independent EVM re-execution on a pinned fork configuration | Reconstruction equals layer A for all parity and shock vector populations; any single bit flip in any transaction is detected |
| V4 Anchoring | Bind the chain evidence digest into the committed evidence manifest and into an out-of-band anchor requested at verification time | Declared market-profile anchor (see I-4); downgrade tests | Removal of chain evidence from a contract-backed bundle fails rather than falling back to native |
| V5 Public-chain receipts (future) | Receipt-trie or state proofs against a finalized header that the verifier obtains independently | Light-client or trusted-header interface | Not scheduled in U1. Network, finality integration and recovery timing are **UNVERIFIED** |
| V6 Reporting and consumers | Separate report dimension for chain-backed execution; viewer and exporter changes | Report schema addition under review | Frozen B0 hashes either unchanged (preferred, side-car file) or a recorded owner approval |

The prototype and the Rust-side integration (journal, backend seam) are outside this document. The verifier stages assume a bundle can be produced; they can start at V1 and V2 with synthetic fixtures before the host exists.

## 8. Evidence bundle schema sketch (not a frozen schema change)

A proposed side-car `chain-market-evidence.json` per match attempt, listed in the existing evidence manifest as an ordinary file by path and SHA-256 (`evidence.rs:52-66`). It would carry its own new schema and never alter a frozen one. Field names are placeholders. All integers are decimal strings, digests lowercase hex, matching the project convention (`docs/SCHEMAS_AND_INTERFACES.md:3`).

| Section | Field | Type | Provenance and verifier use |
| --- | --- | --- | --- |
| header | `profile` | string | Market profile id. Compared with the out-of-band anchor, never trusted alone |
| header | `matchManifestSha256` | digest | Binds to the attempt's match manifest (`trace.rs:23-26`) |
| header | `chainId`, `chainKind` (`LOCAL` or `PUBLIC`) | string | Declared. Local chain ID is not an anchor |
| deployment | `poolManager`, `hook`, `router`, `executor`, `controller`, `shockController`, `vault`, `gc`, `raw`, `part` | address | Immutable wiring; checked against decoded immutables |
| deployment | `deployTransactions[]` | raw signed transactions | Needed for V3 re-execution from genesis |
| deployment | `runtimeCodeSha256` per contract; `immutableMask` | digest / ranges | Compared with expected code for the pinned build |
| deployment | `compiler` (solc, evm version, optimizer runs, via-IR), `sourceRevisions` | strings | Pins used for the reproducibility check |
| pools | `poolKeys[2]`, `poolIds[2]` | key / bytes32 | Recomputed by the verifier |
| pools | `hookAddressFlags` | integer | Must equal `0x2a88` under the 14-bit mask |
| seed | `seedTransactions[]`, `initialReserves` (qty, mgc per pool) | tx / integers | Compared with the Ruleset genesis |
| seats | `seatRegistry[0..5]`, `registryFrozenAtBlock` | address / integer | Compared with logs and manifest Seat policy |
| operations | `operations[]` ordered by block, tx index, log index | array | Each entry below |
| operations | `kind` (`SWAP` or `SHOCK`), `logicalKey`, `operationId`, `payloadCommitment` | various | Recomputed from native intent or schedule |
| operations | `txHash`, `rawTransaction`, `blockNumber`, `blockHash`, `txIndex`, `status` | various | Raw bytes feed V3; hashes are labels, not proof |
| operations | `receipt` (status, logs with indices) | structure | Cross-checked against re-execution output |
| operations | `preReserves`, `postReserves` | integers | Producer claim, compared with verifier reconstruction |
| operations | `nativeEventSequence` | integer | Joins the operation to the trace event |
| rejected | `rejectedLogicalKeys[]`, `nonExecutionBasis` | keys / enum | Per native rejection: `NEVER_SUBMITTED`, or `SUBMITTED_REVERTED` with finality note |
| divergences | `nativeValidButChainFailed[]` | keys | Must be empty for an accepted attempt; otherwise the attempt is void/quarantined |
| shocks | `scheduleRoot`, `scheduleLeaves[60]`, `membershipProofs[]` | digest / array | Root and leaves are claims; verifier regenerates both |
| anchors | `finalityPolicy`, `headerSource`, `anchorDigest` | strings | Distinguishes layer C (proven header) from producer-controlled local chain |
| reconciliation | `turnBoundaryBalances[]`, `terminalBalances` | integers | Compared with layer A digests and terminal balances |
| trust | `hostAttestations[]` | free structured text | Explicitly listed as host trust. Never an input to a pass |

## 9. Independence requirements

| Id | Requirement | Reason |
| --- | --- | --- |
| I-1 | The verifier must not depend on `economy-engine`, `match-runner`, `tournament-runner`, `agent-runtime`, `native-agent`, the U1 oracle crate (`contracts/uniswap-v4/oracle`, which imports `economy-engine`: `oracle/Cargo.toml`), or the host execution adapter | Same rule as today (`tests/verifier/dependencies.test.cjs:24`). The oracle derives expected values from the engine and is a producer-side tool |
| I-2 | Contract evidence verification code must not reuse the host's EVM, RPC client, ABI bindings or the Solidity `OperationIdentity` library at runtime | A shared library hides shared defects. Reimplement Keccak/ABI encoding from the specification text and test against the fixed vectors |
| I-3 | Verifier EVM (V3) must be a separately sourced implementation from the node that produced the evidence, or at least a separately built and version-pinned engine | A bug in the producing client would otherwise reproduce identically. Full independence from every EVM implementation is not possible. State it as a residual |
| I-4 | Whether a match is contract-backed must be declared out of band at verification time (as `planSha256` is in `lib.rs:34-43`), or anchored in a committed document whose presence is required | Otherwise omission downgrades a contract-backed match to native without detection (section 3) |
| I-5 | Expected values for pre-state, amounts and post-state are produced by verifier-owned arithmetic (already present in `settlement.rs`). The chain evidence is compared against them, never the reverse | Prevents a producer from defining correctness |
| I-6 | No chain-supplied value (reserve, supply, schedule, domain) may be used as an input to layer A | Layer A must stay valid when chain evidence is absent or wrong |
| I-7 | The verifier makes no network call during verification. Evidence is a closed bundle | Matches the existing offline model (`verify_evidence(bundle, chain)`, `lib.rs:52`) |
| I-8 | Layer A and layer B verdicts, and the existing `EXECUTION_NOT_VERIFIED` field, remain separate. A pass in B must not change `execution` | The field is a schema constant (`verification-report.schema.json:48`) |
| I-9 | The shared-specification risk remains: the verifier, hook and Rust engine all follow the same written curve. A specification error would pass all three (`docs/VERIFICATION_MODEL.md:67`) | Stated, not removed |

## 10. Test strategy

### 10.1 Regression (unchanged behaviour)

- All existing verifier tests, schema tests and fixtures continue to pass with no chain evidence present. A native match must produce the identical report as before. The dependency test continues to pass.
- Existing 0.9 tamper cases (`INDEPENDENT_VERIFIER_DESIGN_REV4.md` T1-T42) remain rejected.
- Differential check between `Replay::swap` and `Engine::swap` on the same inputs remains the first oracle for layer A (`P20_PRICE_IMPACT_ENFORCEMENT_GAP.md`).

### 10.2 New positive tests

- Operation identity fixed vectors (5) plus randomized cross-implementation comparison.
- Clean local-chain bundle with swaps in both directions on both pools, zero-realized and positive shocks, accepted and rejected native actions, reconstructed and compared after every operation.
- Re-execution reproducibility: V3 result independent of host platform.

### 10.3 Tamper catalogue for chain evidence (PROPOSED codes; each corrupts one cause and rebuilds every dependent digest)

| # | Tamper | Expected detection |
| --- | --- | --- |
| C1 | Different hook runtime code, correct hash re-stated in the evidence | Code identity check against pinned build |
| C2 | Hook address lacking the `0x2a88` bits, or with an extra bit | Flag check |
| C3 | Wrong pool key (fee, tick spacing, hooks) with a consistent pool ID | Pool ID recomputation, hook `_limits` check |
| C4 | Seed reserves differ from the Ruleset genesis | Genesis comparison |
| C5 | Swap executed for an operation not in layer A (extra consumed key) | Consumed-set equality |
| C6 | Native accepted swap with no consumed key, evidence claims "applied" | Consumed-set equality; divergence list must be empty |
| C7 | Same logical key consumed twice under different payloads | Logical key uniqueness |
| C8 | Altered `amountIn` or `minOut` with recomputed identity | Layer A intent comparison |
| C9 | Receipt claims a different `amountOut` than re-execution | V3 mismatch |
| C10 | Omitted `OperationConsumed` log (relayer drops it) | Re-execution log set vs supplied set |
| C11 | Reordered operations preserving each hash | Order is by transaction order, compared with native event order |
| C12 | Suppressed scenario shock (controller never submits) | Schedule completeness |
| C13 | Extra shock outside the regenerated schedule | Schedule membership |
| C14 | Shock magnitude outside the realized clamp or altered floor constant in a rebuilt hook | Realized quantity recomputation; code identity |
| C15 | A settlement from a different match domain replayed into this bundle | Domain binding |
| C16 | Evidence from a voided attempt presented as the accepted attempt's | Attempt binding (`schedule.rs:126-137`) |
| C17 | Bundle omits chain evidence and claims native execution for a contract-backed match | Anchor check (I-4) |
| C18 | Seat account swapped for another Seat's account in the registry | Registry vs manifest Seat policy |
| C19 | Token supply minted after the freeze | Token supply history |
| C20 | Chain-side GC total differs from `expectedSupplyMgc` by one mGC | Reconciliation |

### 10.4 Negative tests the verifier must pass without a false accept

- A reverted transaction followed by a successful retry of the same operation (identity retryable after revert: `SECURITY_NOTES.md:21`). Accept only one consumed key.
- Native `NO_FEE_CASH` with no chain activity.
- Native rejection (`SLIPPAGE`) paired with a reverted chain transaction: accept as consistent. The same pairing with a settled transaction: reject.
- Exact-output operation present: reject in ranked-class evidence.

### 10.5 Cross-population checks

Reuse the U1 parity populations (10,000 arithmetic comparisons; 7,816 contract-backed settlements; 444 shocks) only as test inputs. Verifier expected values must come from `settlement.rs`, never from the oracle vectors (I-1, I-5).

## 11. What remains trusted or unverified

| Item | State |
| --- | --- |
| Which agent produced an action; that recorded Agent inputs are what the Agent sent | Trusted. `EXECUTION_NOT_VERIFIED` (`lib.rs:93-94`, `INDEPENDENT_VERIFIER_DESIGN_REV4.md:11,82`) |
| Host kept keys out of Agent processes, used only authorized operations, classified infrastructure failures honestly | Trusted host behaviour |
| Local-chain block hashes, state roots, receipts, timestamps | Producer-controlled; not an anchor |
| Correctness of the verifier's EVM, and of Keccak/ABI code | Trusted implementation. Only independent re-implementation reduces the risk |
| Compiler reproducibility | **UNVERIFIED** |
| Public-chain finality, reorg handling, RPC availability | **UNVERIFIED**; not in U1 scope |
| Which custody model is final (vault/buffer versus Seat accounts) | **UNVERIFIED**; the contracts read use Seat accounts, the design documents a vault |
| `matchDomain` derivation | **UNVERIFIED**; not defined in the documents read |
| Hook hard-coded limits versus Ruleset | Code-identity check only; no mechanism for a different Ruleset |
| Reserve revision binding and expiry in operations | Not present in the contract identity; **UNVERIFIED** how Rust enforces it |
| Rust integration: journal, backend seam, fee/rejection boundary | **UNVERIFIED**; prospective design only (`ECONOMIC_LEDGER_CUSTODY_DESIGN.md:60`) |
| Exact-output rule | Provisional; no native analogue |
| Price-impact enforcement | None anywhere; `genesisImpactLimitBps = 350` is declared and unenforced. The verifier reproduces the same absence. Not a divergence between components, but a stated ruleset gap |
| Calibration | P20 is uncalibrated. Chain-backed execution neither adds nor removes calibration evidence. Parity with native does not carry calibration over unless parity itself is established on the evaluated population |
| ParticleCS adapter, authorization policy | **UNVERIFIED**; not exercised |
| Licensing (BUSL-1.1) | Not established by a successful build |
| A shared specification error | Passes verifier, hook and engine alike |
| Gas, latency, throughput, live finality performance | **UNVERIFIED** |

## 12. Questions for owner review

1. Which anchor declares a match contract-backed: an out-of-band request parameter, or a committed document? The second may need a schema review.
2. Is a side-car file listed only in the evidence manifest acceptable under the freeze, given that the verifier ignores unlisted files today?
3. Is the report to carry a separate chain-backed dimension, and does that require changing the frozen `verification-report` schema (`execution` is a constant today)?
4. Is the shock schedule Merkle root to be committed in the hook (on-chain enforcement) or only in evidence?
5. Are the hook limits to be tied to the Ruleset through constructor arguments, or by code identity only?
6. Final custody model: vault with buffers, or Seat-held tokens?
7. Does V3 re-execution use a second EVM implementation, and which?

## Appendix: classification of the 15 UNVERIFIED markers

Classification by the orchestrator for owner review. Markers are identified by line number at the time of classification. U2 and U3 requirements are recorded, not implemented in U1. `EXECUTION_NOT_VERIFIED` is preserved.

| # | Line | Marker | Class | Rationale and U1 action |
| ---: | ---: | --- | --- | --- |
| 1 | 3 | Document convention: anything not established from source is UNVERIFIED | ACCEPTED_LIMITATION | Statement of method, not a finding. |
| 2 | 54 | Which token custody model is final (prototype uses registered Seat accounts as payer and recipient; custody design describes vault and buffers) | FUTURE_MIGRATION_REQUIREMENT | The prototype's Seat-account model is a test-fixture simplification of Option B. U1 action: the final report and custody design must state this difference explicitly. The final choice belongs to U2. |
| 3 | 74 | Runtime-code hash with immutables embedded; byte-for-byte build reproducibility | FUTURE_MIGRATION_REQUIREMENT | Verifier work (immutable-region masking or independent derivation) belongs to the migration. |
| 4 | 81 | 0x2a88 mask against the pinned library | ACCEPTED_LIMITATION | Resolved in the prototype: `testPinnedHookPermissionMaskExactly` checks the deployed address against the pinned v4-core `Hooks` constants. The marker is stale in this document and is superseded by that test. |
| 5 | 93 | Total GC supply equality under the custody model in use | FUTURE_MIGRATION_REQUIREMENT | Depends on item 2. |
| 6 | 198 | Derivation of `matchDomain` from match manifest fields | U1_BLOCKER | The Rust-compatible identity specification is a U1 deliverable. It must define `matchDomain` normatively (season, stage, match index, attempt, Ruleset digest) with fixed cross-language vectors, or a domain could repeat across attempts. This is a specification task, not an economic or Engine change. |
| 7 | 213 | Public-chain receipt and state proofs, finality integration | FUTURE_MIGRATION_REQUIREMENT | Explicitly outside U1. |
| 8 | 320 | Compiler reproducibility | FUTURE_MIGRATION_REQUIREMENT | Same as item 3. |
| 9 | 321 | Public-chain finality, reorg handling, RPC availability | FUTURE_MIGRATION_REQUIREMENT | Outside U1 (local EVM only). |
| 10 | 322 | Final custody model | FUTURE_MIGRATION_REQUIREMENT | Same as item 2. |
| 11 | 323 | `matchDomain` derivation | U1_BLOCKER | Same as item 6. One underlying issue, two markers. |
| 12 | 325 | Reserve-revision binding and operation expiry | FUTURE_MIGRATION_REQUIREMENT | Replay is already prevented by consuming the logical key. Stale-operation protection matters with a Rust journal and public-chain latency (U2). The security reviewer is asked to confirm no local-EVM defect results from its absence. |
| 13 | 326 | Rust integration: journal, backend seam, fee/rejection boundary | FUTURE_MIGRATION_REQUIREMENT | U2 implementation. The fee boundary stays a documented U2 requirement. |
| 14 | 330 | ParticleCS adapter and authorization policy | FUTURE_MIGRATION_REQUIREMENT | Not in this phase. |
| 15 | 333 | Gas, latency, throughput, live finality performance | ACCEPTED_LIMITATION | Local gas and execution time are measured in U1 and are not claimed for a public network. |

Totals: U1_BLOCKER 2 markers (1 underlying issue), FUTURE_MIGRATION_REQUIREMENT 10, ACCEPTED_LIMITATION 3.
