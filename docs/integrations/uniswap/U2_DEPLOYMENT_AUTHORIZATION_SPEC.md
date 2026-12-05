# U2-C deployment authorization specification

Phase U2-C security gate. Branch `feat/uniswap-v4-engine`, from U1 checkpoint `c3d9046`. Specification only: no contract, schema, Engine, P20 or Ruleset change is made by this document. Local EVM only; no public-chain claim. Labels: **VERIFIED** = read in source or reproduced in a scratch copy in this audit; **DESIGN** = specified here, not built; **ONCHAIN** / **OFFCHAIN** = where the control is enforced. Status labels unchanged: P20 UNCALIBRATED, `EXECUTION_NOT_VERIFIED`, `RANKED_NOT_AUTHORIZED`. Builds on [U2-A](U2_ENGINE_INTEGRATION_DESIGN.md) (design C; `OperationAuthorizer` and `DeploymentRecord` of its section 11 are kept, with fields only added).

## 0. Verdict

| Question | Answer |
| --- | --- |
| Chosen combination | **(1) Per-attempt, route-restricted, born-finalized game tokens** (deployment-specific backing, immutable account restrictions) **plus (2) a singleton `DeploymentAuthority`** that is the router's immutable `executor` and the hook's immutable `shockController` and holds a write-once on-chain registry of one authoritative binding per attempt, a revocable operator and a one-way fence. |
| Audited U1 contract changes | **None.** `AgentCapitalMarketHook.sol`, `AgentCapitalSwapRouter.sol`, `OperationIdentity.sol`, `tokens/ControlledGameToken.sol` stay byte-identical. U1 fixtures and vectors keep running on them. |
| New contracts | `DeploymentAuthority`, `AttemptToken`, two small libraries (match identity V1 promoted from `test/MatchIdentity.sol`; binding and route derivation). Section 6. |
| Same-domain redeployment RED | **Reproduced for real** against the current contracts (section 9.1). |
| What stays offchain | Schedule-root faithfulness, audited-bytecode identity, operator key custody, journal reconciliation content, event filtering by the verifier (section 8). |
| Owner decisions | Section 11. |

## 1. Problem, restated against the source

Verified: the hook accepts a swap only from its immutable `router` (`AgentCapitalMarketHook.sol:291`) and the router accepts only its immutable `executor` (`AgentCapitalSwapRouter.sol:94`). Consumed keys live in the hook's own `consumed` mapping and the logical key contains `address(this)` (`:332-334`), so a second hook with the same domain, scenario and root has empty consumed state. Nothing in either contract binds a domain to one hook, and neither has a pause. The reviewer's double settlement therefore needs only (a) a second router and hook and (b) the ability to move the same Seat and vault tokens. (b) is the real precondition, and it is a property of the token, not of the hook. That is why the fix lives in the token and the admission root, not in the audited hook.

Complete list of state-changing entry points that can move value or consume a slot (VERIFIED by reading both contracts):

| Entry point | Caller allowed by U1 | After the proposed admission |
| --- | --- | --- |
| `router.executeSwap` | immutable `executor` | the authority contract only |
| `hook.applyRawShock` | immutable `shockController` | the authority contract only |
| `hook.seed` | `controller`, once per pool (`AlreadySeeded`, reserves can never return to 0: minimum 375, drain floor 2,000) | exhausted at admission |
| `router.bindHook`, `registerSeat`, `freezeSeatRegistry` | `controller` | one-shot or frozen at admission (admission requires `registryFrozen`) |
| hook `beforeInitialize` | `controller` | `PoolAlreadyInitialized` for the same key; other keys fail `_limits` |
| hook add and remove liquidity | `controller` | always reverts `ConcentratedLiquidityDisabled` |
| `unlockCallback` (both) | PoolManager, with a pending flag | internal only |

So once admission has verified the state in section 4, the only live admission root of an attempt is the authority contract. A control on the authority is therefore a control on the whole deployment, and no hook or router change is needed.

## 2. Options compared

| Option | What it stops | What it does not stop | Enforceable on-chain? | Audited-code change | Verdict |
| --- | --- | --- | --- | --- | --- |
| A. Immutable account restrictions (frozen allow-list on existing `ControlledGameToken`) | Rogue router or hook moving frozen tokens (reproduced in `ReviewRogueTest`, VERIFIED) | Cannot be audited: `setSystemAddress` emits no event and the allow-list is not enumerable, so extra pre-freeze entries are invisible on-chain. Per-address, not per-route (L5: a Seat can send GC to another allow-listed address, VERIFIED PoC). No freeze witness besides `bootstrapMinter()==0` | Partly | None | Necessary idea, insufficient form |
| B. Revocable executor authority (a contract as executor and shock controller) | Obsolete or rotated operators, kill switch for a fenced attempt, key rotation without redeploy | A replacement hook and router with an attacker-chosen executor on shared tokens | Yes | None (executor and shock controller are constructor arguments) | Chosen, with D |
| C. Registry consulted by hook and router | Same as B plus replacement deployments that consult it | Replacement deployments that do not consult it (an attacker's own hook simply omits the call); still needs token isolation | Yes | **Yes**: new constructor argument and call sites in both audited contracts, new bytecode, new addresses, re-audit | Rejected: no additional protection over B+D because section 1 shows the executor and shock controller are the only live roots |
| D. Deployment-specific backing (per-attempt tokens a bound hook alone can move) | Any replacement or obsolete deployment: it cannot pull a single token. Token reuse across attempts. Allowance replay | Compromised operator inside the live attempt (bounded, section 7) | Yes | New token contract, `ControlledGameToken` untouched | Chosen |
| E. Allowance revocation (Seat and vault `approve(0)`) | Nothing alone: it needs the Seat and vault keys, races in-flight transactions, and is an offchain act. The old router stays live | Everything above | No | None | Rejected as a control. Moot for `AttemptToken` (no allowances exist) |

**Minimal enforceable combination: B + D**, with admission performed on-chain by the same contract that is the executor. Dropping D leaves the reviewer attack open on shared tokens. Dropping B leaves a compromised or rotated executor key, and an abandoned attempt, uncontrollable because `router.executor` is immutable. C is not needed. A is subsumed by D.

## 3. The authoritative execution binding

One struct, one digest, one record. Versioned typehash (preimages never change; a field change is a new version, matching `OPERATION_IDENTITY.md` versioning).

**Current version: V2 (authoritative; `src/lib/ExecutionBindingV2.sol`).** `admit` accepts only V2. V1, below for the record, is SUPERSEDED: the F-1 fix changed the meaning of its `genesisHash` under the unchanged V1 type string.

```text
AgentCapitalExecutionBindingV2(
  bytes32 logicalMatchId, uint32 attempt, bytes32 attemptId, bytes32 scenarioId, bytes32 rulesetSha256,
  uint256 chainId, bytes32 matchDomain, uint32 firstTurn, address poolManager, address hook, address router,
  address gc, address raw, address part, address vault,
  address controller, address authority, address swapOperator, address shockOperator,
  bytes32 shockScheduleRoot, bytes32 seatsHash, bytes32 routesHash,
  uint256 rawGenesisQty, uint256 rawGenesisMgc, uint256 partGenesisQty, uint256 partGenesisMgc, uint256 gcSupply)
bindingDigest = keccak256(abi.encode(BINDING_TYPEHASH_V2, ...fields))
```

V2 replaces `genesisHash` with the four individual genesis reserve obligations (RAW pool qty and mGC, PART pool qty and mGC) and the GC total supply (not derivable from the reserves; RAW and PART supplies are the fixed constants 16,000 and 6,000), and adds `firstTurn` (the first Turn the attempt's journal may commit, non-zero, the external anchor of the journal start; both execution entry points refuse a Turn below it). The aggregate GC backing `rawGenesisMgc + partGenesisMgc` and the three token genesis hashes are derived, never carried. Every other field keeps its V1 meaning. Vectors: `test/vectors/binding_v2_vectors.json` (authoritative), generated by `identity-rs/examples/gen_binding_v2_vectors.rs`.

Superseded V1 (historical; `test/vectors/binding_vectors.json` is NON-AUTHORITATIVE, the original pre-F-1 vectors are in `test/vectors/historical/binding_vectors.v1_original_pre_f1.json`):

```text
AgentCapitalExecutionBindingV1(
  bytes32 logicalMatchId, uint32 attempt, bytes32 attemptId, bytes32 scenarioId, bytes32 rulesetSha256,
  uint256 chainId, bytes32 matchDomain, address poolManager, address hook, address router,
  address gc, address raw, address part, address vault,
  address controller, address authority, address swapOperator, address shockOperator,
  bytes32 shockScheduleRoot, bytes32 seatsHash, bytes32 routesHash, bytes32 genesisHash)
bindingDigest = keccak256(abi.encode(BINDING_TYPEHASH_V1, ...fields))
```

| Required item | Field | Notes |
| --- | --- | --- |
| Logical Match identity | `logicalMatchId` | derived from season, stage, index (`OPERATION_IDENTITY.md`), never asserted |
| Execution attempt identity | `attempt`, `attemptId` | dense counter from 0 per logical Match, recomputed on-chain |
| Scenario, ruleset | `scenarioId`, `rulesetSha256` | scenario also read back from the hook |
| Deployment domain | `chainId`, `hook` | the domain pair that is already inside every commitment |
| `matchDomain` | `matchDomain` | recomputed on-chain from chain, `attemptId`, `scenarioId`, ruleset and compared with `hook.matchDomain()` |
| PoolManager, hook, router | `poolManager`, `hook`, `router` | read back from both contracts and cross-checked |
| GC, RAW, PART | `gc`, `raw`, `part` | read back from the hook |
| Shock vault | `vault` | read back from the hook |
| Executor, controllers | `authority` (is the router's executor and the hook's shock controller), `controller` (hook and router controller), `swapOperator`, `shockOperator` | operators are the revocable keys behind `authority` |
| Scenario shock Merkle root | `shockScheduleRoot` | equality with the hook immutable is on-chain; faithfulness to the seed is not (section 8) |
| Seats | `seatsHash` | hash of the ordered Seat accounts read from `router.seatAccount` |
| Backing | `routesHash`; V2: `rawGenesisQty`, `rawGenesisMgc`, `partGenesisQty`, `partGenesisMgc`, `gcSupply` (V1: `genesisHash`) | routes per token, recomputed and compared with the token; each genesis field compared with the live reserves or supply; token genesis hashes derived |
| Journal anchor (V2) | `firstTurn` | stored at admission, immutable; swaps and shocks with `turn < firstTurn` revert `TurnBeforeFirstTurn` |

**Genesis hash (V1 only, historical; exact per-pool starting reserves; review finding F-1).** In V2 the same per-token genesis hashes are DERIVED from the explicit fields and the live state, and each field is compared with the live value on its own. `genesisHash = keccak256(abi.encode(gcGenesis, rawGenesis, partGenesis))`, where each per-token hash is `keccak256(abi.encode(address[] holders, uint256[] amounts))`, the same value `AttemptToken.finalize` stores:

| Token | holders | amounts |
| --- | --- | --- |
| GC | `[controller, controller, vault]` | `[rawMgc, partMgc, supply - rawMgc - partMgc]` |
| RAW | `[controller, vault]` | `[rawQty, supply - rawQty]` |
| PART | `[controller, vault]` | `[partQty, supply - partQty]` |

The GC hash lists the controller once per pool seed (`finalize` sums repeated holders, so the controller still receives `rawMgc + partMgc`), so `genesisHash` fixes both starting pairs `(rawQty, rawMgc)` and `(partQty, partMgc)` exactly. An earlier draft hashed only the GC sum `rawMgc + partMgc`; any in-bounds split of that sum between the two pools then gave the same `genesisHash` and the same binding digest and was admitted (F-1). Vectors: `test/vectors/binding_vectors.json` sections `genesis` (two-holder) and `gcGenesis` (three-holder), checked by both `identity-rs` and Solidity.

`DeploymentRecord` (U2-A section 11) becomes a superset: the new fields are `logical_match_id`, `attempt_id`, `ruleset`, `authority`, `controller`, `swap_operator`, `shock_operator`, `seats_hash`, `routes_hash`, `genesis_hash`, `binding_digest`, `admit_tx`. Nothing is removed. The sidecar `deployment-record.v1.json` is not a frozen schema.

**One authoritative binding per admitted attempt, persisted durably.** Chain copy: `DeploymentAuthority` stores `bindingDigest[attemptId]` write-once and emits the full struct. Offchain copy: the coordinator writes `deployment-record.v1.json` write-once-then-rename (`coordinator/storage.rs:34-46` discipline) before the first operation. Before every Match start and every recovery the orchestrator requires the file's digest to equal the chain's. The chain is authoritative: a lost file is rebuilt from the chain event, never from a new deployment.

## 4. Contract design (new code only)

### 4.1 `AttemptToken` (deployment-specific backing, L5, L6)

An ERC-20 with no bootstrap phase.

| Property | Specification |
| --- | --- |
| Creation | `constructor(name, symbol, decimals)` records `deployer = msg.sender`. No mint, no allow-list setter, no burn. |
| One-shot `finalize(Route[] routes, address[] holders, uint256[] amounts)` | Callable once by `deployer`. In one transaction it stores the route table, mints the genesis allocation to `holders`, sets `finalized = true`, stores `routesHash` and `genesisHash`, and clears `deployer`. Afterwards no function can change supply or routes. Emits `Finalized(routesHash, genesisHash, totalSupply)`. |
| Route | `(caller, from, to)`. `transfer` is route `(from, from, to)`. `transferFrom` is route `(msg.sender, from, to)`. A transfer not in the table reverts `RouteDenied`. The table is the only authorization: `transferFrom` does not use allowances. |
| Allowances | `approve` always reverts. No allowance exists, so there is nothing to replay or revoke, and Seat accounts need no key and no approval transaction. |
| Views | `finalized()`, `routesHash()`, `genesisHash()`, `totalSupply()`. |

Canonical route set, derived by the library from the binding (the same code the authority uses to verify):

| Token | Routes (caller, from, to) | Source of the need |
| --- | --- | --- |
| all three | `(router, seat_i, manager)` per Seat | input leg, `AgentCapitalSwapRouter.sol:136` |
| all three | `(manager, manager, seat_i)` per Seat | output leg, `:138` |
| all three | `(hook, controller, manager)` | pool seed, `AgentCapitalMarketHook.sol:266-267` |
| RAW only | `(hook, vault, manager)`, `(manager, manager, vault)` | inject and drain, `:269-272` |
| any, U2-B | custody funding routes declared in the binding (for example `(treasury, treasury, seat_i)`) | designed in U2-B; every route is inside `routesHash` |

Seat to Seat, Seat to vault, Seat to controller, and any transfer from an unbound router or hook are not in the table. This closes L5 (the PoC `testPoC_SeatCanTransferGcOutsideRouterRoute` becomes `RouteDenied`) and gives L6 a witness that cannot be forged: `finalized()` is true by construction before any holder has a balance.

Legacy `ControlledGameToken` stays for historical fixtures only. A binding that names a token without `finalized()` is rejected at admission.

### 4.2 `DeploymentAuthority` (singleton, registry plus revocable executor)

Constructor fixes `authority` (the governing account; an EOA now, a ParticleCS smart account later, section 10). Deployed once; its address is passed as `executor_` to every attempt's router and as `shockController_` to every attempt's hook.

State: per `attemptId`: `bindingDigest`, `status` (`ADMITTED`, `FENCED`, `COMPLETED`), `router`, `hook`, `swapOperator`, `shockOperator`, `journalDigest`. Per `logicalMatchId`: `admittedCount`, `activeAttemptId`. Global write-once sets: `hookUsed`, `routerUsed`, `vaultUsed`, `tokenUsed`, `domainUsed`.

| Function | Caller | Effect |
| --- | --- | --- |
| `admit(Binding b, AuthRef ref)` | `authority` only | Runs every admission check (section 4.3), then writes the binding, marks the unique sets, sets status `ADMITTED`, emits `AttemptAdmitted(logicalMatchId, attemptId, bindingDigest, ref, binding)`. `ref` is a 32-byte pointer to the owner authorization record (digest only, stored for audit). |
| `executeSwap(attemptId, bindingDigest, CustodianOp op)` | `swapOperator` of that attempt | Requires `status == ADMITTED`, `block.chainid == b.chainId`, `bindingDigest` = the admitted V2 digest (`BindingMismatch`), `op.swap.turn >= firstTurn` (`TurnBeforeFirstTurn`), `op.key.hooks == b.hook`, `op.amountSpecified < 0` (exact-input only, L2). Calls `custodian.settleSwap(op)` (deadline, next ordinal of the shared sequence, expected pre-state, exact amounts). nonReentrant. |
| `executeShock(ShockOp op)` | `shockOperator` of that attempt | Replaces `applyRawShock` (removed; F-2). `ShockOp = (attemptId, bindingDigest, logicalKey, turn, key, inject, magnitudePercent, expectedPrevQty, expectedPrevMgc, expectedNextQty, ordinal, deadlineBlock, proof)`. Requires `ADMITTED` and chain, the admitted digest (`BindingMismatch`), `key.hooks == b.hook` (`WrongHook`) and `key.toId()` = the admitted RAW pool (`WrongPool`), `turn >= firstTurn` (`TurnBeforeFirstTurn`), `logicalKey` = the recomputed logical shock key (`BadShockKey`), RAW `reserves` = `(expectedPrevQty, expectedPrevMgc)` (`StaleState`); then `custodian.consumeShockOrdinal(ordinal, deadlineBlock, logicalKey)` (`BadOrdinal`, `Expired`), `hook.applyRawShock(...)` (proof, magnitude, `DuplicateShock`), and RAW `reserves` = `(expectedNextQty, expectedPrevMgc)` afterwards (`ShockMismatch`). One transaction; emits `ShockSettled`. nonReentrant. |
| `rotateOperators(attemptId, newSwap, newShock)` | `authority` | Only while `ADMITTED`. Re-runs the separation checks. Old keys revert immediately. No redeployment. |
| `fence(attemptId, journalDigest)` | `authority` | `ADMITTED -> FENCED`, irreversible. Both entry points revert from then on. Because the router and hook accept only this contract, a fenced attempt is fully inert on-chain. |
| `complete(attemptId, journalDigest)` | `authority` | `ADMITTED -> COMPLETED`, irreversible, same inertness. A completed logical Match accepts no further attempt. |

No function un-fences, edits a binding, or changes a router, hook or token of an existing attempt.

### 4.3 Admission checks, all read on-chain

`admit` reverts unless every row holds. Rows marked "recomputed" use only chain state, never the supplied values.

| # | Check | Closes |
| --- | --- | --- |
| 1 | `msg.sender == authority`; `b.chainId == block.chainid` | wrong chain id |
| 2 | `logicalMatchId` recomputed from season, stage, index; `attempt == admittedCount[logicalMatchId]` (dense, never reused); if `attempt > 0` the previous attempt is `FENCED` (not `COMPLETED`); a `COMPLETED` Match admits nothing; `attemptId`, `scenarioId`, `matchDomain` recomputed and equal to `hook.matchDomain()` and `hook.scenarioId()` | wrong domain, attempt reuse, two active attempts |
| 3 | Wiring: `hook.router()==router`, `router.hook()==hook`, `hook.poolManager()==router.poolManager()==b.poolManager`, `router.executor()==address(this)`, `hook.shockController()==address(this)`, `hook.controller()==router.controller()==b.controller`, `hook.vault()==b.vault`, hook currencies equal `b.gc/raw/part`, `router.registryFrozen()` | replaced hook or router, unauthorized controller (L4) |
| 4 | Seats: `seatAccount(i)` non-zero and pairwise distinct for `i < seatCount`, `seatAccount(seatCount)==0`; `hash == b.seatsHash` | wrong Seat map |
| 5 | Separation (L3): the Seat set is disjoint from `{controller, authority contract, swapOperator, shockOperator, vault, hook, router, poolManager, treasury}`; the two operators are distinct and disjoint from `{controller, vault, Seats, owner}`; `controller` is none of the roles above | Seat as controller, executor or shock controller (VERIFIED PoC) |
| 6 | Tokens: each of GC, RAW, PART has `finalized()`; `routesHash()` equals the hash of the route set derived from this binding; `genesisHash()` equals the hash derived from the genesis state (V2: from the live reserves and supply after each binding field was compared with them; V1: `b.genesisHash` entry); all three, and `vault`, are not in `tokenUsed` or `vaultUsed` | L5, L6, token reuse, shared backing |
| 7 | Genesis state (L1): both pools seeded; `hook.reserves(id)` equals the declared genesis pair (implemented by deriving every per-token genesis hash, GC per pool, from the live reserves of both pools and requiring equality with each token's `genesisHash()` and with `b.genesisHash`; F-1) and lies inside the native bounds (RAW qty 1,000 to 16,000 and mGC 10M to 160M; PART qty 375 to 6,000 and mGC 10.8M to 172.8M; copied from `AgentCapitalMarketHook.sol:400-401`, tested for parity with the hook); `manager.balanceOf(hook, currencyId)` and the token balance of the PoolManager equal the reserves; each token's `balanceOf(controller)==0`, hook balance 0, router balance 0; RAW `balanceOf(vault)` equals the declared vault funding | L1: an out-of-bounds seed or inexact funding is never admitted |
| 8 | Uniqueness: `hookUsed`, `routerUsed`, `domainUsed`, `attemptId` all unused, then set | second binding for the same domain or attempt |

The bounds are copied, not read, because the hook's `_limits` is private. A parity test keeps the copy honest (section 9.3). If the owner prefers zero duplication the only alternative is a view on the hook, an audited-code change (decision D6).

### 4.4 L1 to L6 coverage

| Finding | Closed by | Where enforced |
| --- | --- | --- |
| L1 `seed` accepts any reserves | Admission row 7: production attempts are executable only if the seeded state is inside the bounds and funded exactly. `hook.seed` itself is unchanged, so the test-only isolated seeding of out-of-bounds Engine vectors remains for historical fixtures, which are never admitted. An unadmitted pool cannot be reached by the authority | ONCHAIN (fail closed at admission) |
| L2 exact-output ignores `minOut` | `executeSwap` accepts only `amountSpecified < 0`. Native target buys are exact-input BUY with `minOut`; the adapter's `derive_operations` emits nothing else. The hook's exact-output path becomes unreachable in integrated mode because the authority is its only caller | ONCHAIN for the authority path; adapter mapping OFFCHAIN |
| L3 role overlap | Admission row 5, re-run on `rotateOperators`. Seat accounts are keyless derived addresses (decision D5) so no human or process holds a Seat key; tokens need no Seat approval | ONCHAIN |
| L4 CREATE2 makes the factory the controller | Admission row 3 reads `hook.controller()` and `router.controller()` back and requires equality with the binding's `controller` and row 5 separation. A hook whose controller is a CREATE2 proxy cannot seed, so row 7 rejects it | ONCHAIN |
| L5 per-address token allow-list | `AttemptToken` route table, recomputed at admission | ONCHAIN |
| L6 no freeze evidence | `finalized()` is the freeze: there is no minter after finalization. Admission row 6 | ONCHAIN |

## 5. Why obsolete, unauthorized and replacement deployments cannot settle

**Claim.** After a binding `B` for attempt `n` is admitted, no contract other than `B.hook` and `B.router`, driven by `authority` while `status == ADMITTED`, can change any balance of `B.gc/raw/part` or consume a slot of `B.matchDomain`, and there is at most one such `B` per logical Match at a time.

**Argument.**
1. *Backing.* Supply of each token is fixed at `finalize` and never changes (no mint, no burn). A balance moves only by a route-table entry. By admission row 6 the table equals the canonical set derived from `B`, so every moving party is one of `B.router`, `B.hook`, `B.poolManager` acting on `B.controller`, `B.vault`, or `B`'s Seats. There are no allowances to grant, so no later act by an owner or token authority can add a route (the deployer is cleared at `finalize`).
2. *Replacement hook or router, same attempt or same domain.* A second hook `h2` and router `r2` are not in the table. `h2.seed` needs a transfer `(h2, controller, manager)`; denied. Its pool stays at reserves 0, so every swap reverts `PARAMS` (`AgentCapitalMarketHook.sol:297`). `r2` cannot pull from a Seat: `(r2, seat, manager)` is denied. `h2.applyRawShock` cannot draw the vault: `(h2, vault, manager)` is denied (the PoC `ReplacementHookCannotUseVaultWithoutAllowance` already shows this effect for a hook without an allowance). So `h2` cannot execute the admitted slot even though its key space is empty.
3. *Replacement with new attacker-made tokens.* It can settle only attacker-minted balances, which are not the admitted entitlement: no Rust cash, inventory or vault balance is backed by them. Admission never accepts them (row 8 uniqueness, row 2 attempt dense, `domainUsed`). The verifier and coordinator read only logs of the hook named by the admitted binding (OFFCHAIN, section 8). No admitted value is at risk.
4. *Obsolete attempt.* `fence` or `complete` sets a terminal status. Every path that can reach `B.router` or `B.hook` goes through the authority (section 1 table), so both are inert. The old router "stays live" only in the sense that it exists; nobody can call it.
5. *Rotated or compromised operator.* `rotateOperators` changes who may call the authority; `router.executor` is the authority and never changes, so rotation never needs a replacement deployment.
6. *Uniqueness.* `admittedCount` plus the `FENCED`-before-next rule give at most one `ADMITTED` attempt per Match; `hookUsed`, `routerUsed`, `tokenUsed`, `vaultUsed`, `domainUsed` make every artifact single-use across attempts.

**Isolated backing for a new attempt.** Attempt `n+1` uses a new token triple, a new vault, a new hook and router, a new domain. Attempt `n`'s backing is stranded by design: it cannot be moved by anyone, which is acceptable because on-chain balances are a mirror of the Rust ledger (custody design) and local-EVM only. Any release path for a fenced attempt is a U2-B decision (decision D4).

## 6. Exact change list

| Item | Change |
| --- | --- |
| `src/AgentCapitalMarketHook.sol`, `src/AgentCapitalSwapRouter.sol`, `src/OperationIdentity.sol`, `src/tokens/ControlledGameToken.sol` | **None** (CI check: byte-identical to `c3d9046`, like the Engine guard in U2-A section 8) |
| `src/DeploymentAuthority.sol` | new, section 4.2 and 4.3 |
| `src/tokens/AttemptToken.sol` | new, section 4.1 |
| `src/lib/MatchIdentityV1.sol` | promote `test/MatchIdentity.sol`; same hashes, checked against `identity-rs/vectors.json` by the existing vector suite |
| `src/lib/ExecutionBindingV1.sol` | binding struct, typehash, `bindingDigest`, canonical route derivation (`routesHash`), `seatsHash`, `genesisHash` |
| `identity-rs` | add binding typehash and vectors (cross-language, as for U1) |
| `OPERATION_IDENTITY.md`, `SECURITY_NOTES.md` | add the binding and the production authorization section; correct the "future coordinator" rows that this spec moves on-chain |
| Rust `market-orchestrator` (U2-D) | implements `OperationAuthorizer` as "build the call to `authority.executeSwap`/`executeShock` (with the binding digest, ordinal, deadline and, for shocks, the expected pre- and post-state), signed by the operator key", and the deployment procedure in section 7 |

## 7. Lifecycle, recovery and operator rules

| Step | Rule | Enforced |
| --- | --- | --- |
| Deploy intent | Before any deployment transaction the coordinator journals `DeployIntent(attempt, predicted addresses, salts, tx hashes)`. Addresses are deterministic (CREATE2 salts derived from `attemptId`) so recovery can find them | OFFCHAIN |
| Deployment order | tokens, router (`executor = authority`), hook (`shockController = authority`), `bindHook`, `registerSeat`, `freezeSeatRegistry`, `finalize` x3 (genesis to controller, vault, Seats or treasury), `initialize` both pools, `seed` both pools, `admit` | `admit` verifies the result ONCHAIN |
| RPC failure or unknown result before `admit` | Look up predicted addresses and `bindingDigest[attemptId]`; resume the same step idempotently. **Never** deploy a replacement because a call failed or timed out. A half-deployed, unadmitted set is inert (the authority executes only admitted bindings, and its tokens are unusable by anything else); it is abandoned, never admitted | coordinator rule OFFCHAIN; inertness ONCHAIN |
| RPC failure or unknown result at `admit` | Read the chain. If `bindingDigest[attemptId]` exists, it is the binding; persist it. If not, resubmit the identical `admit`; a different artifact set for the same `attemptId` or domain would revert (`domainUsed`, `attemptId` used) | ONCHAIN |
| Admitted attempt crashes | Recovery reads the binding from the chain, reuses the same hook and router, and reconciles operations by `hook.consumed(logicalKey)` and `OperationSettled` logs (U2-A section 7). The consumed state is the original, not a fresh one | ONCHAIN state, OFFCHAIN procedure |
| Quarantine, abandon or operator key loss | `fence(attemptId, journalDigest)`; the attempt is dead on-chain regardless of what any offchain record says | ONCHAIN |
| New attempt | Distinct `authority` transaction `admit` (the authorization), new isolated backing, previous attempt `FENCED`. Reconciliation of the previous attempt (Rust journal equals chain consumed set) is recorded as `journalDigest` and required by coordinator policy before the request | `FENCED` ONCHAIN; reconciliation content OFFCHAIN |

An unadmitted orphan sharing a domain with the admitted attempt is exactly the same-domain redeployment of the review. It is safe here because its safety does not depend on the coordinator remembering it: it has no authority and no movable backing.

## 8. On-chain versus offchain, honestly

| Control | Where | Residual dependence |
| --- | --- | --- |
| Replacement, obsolete, unfinalized, shared-backing deployments cannot move value | ONCHAIN | none beyond the audited hook, router and token logic |
| One active binding per Match, dense attempts, single-use artifacts, domain recomputation, chain id | ONCHAIN | none |
| Seat, controller, executor, operator separation (L3), controller read-back (L4) | ONCHAIN at admission | none |
| Fence and operator rotation | ONCHAIN | the `authority` key is a trusted root |
| Reserve bounds and exact genesis funding (L1) | ONCHAIN at admission | bounds copied into the authority, parity-tested |
| Exact-input only (L2) | ONCHAIN on the authority path | the adapter must also never request exact output |
| `shockScheduleRoot` equals the hook immutable | ONCHAIN | **the root faithfully encoding the seed schedule is OFFCHAIN** (independent derivation by coordinator and verifier, as in `SECURITY_NOTES.md`) |
| The deployed bytecode is the audited U1 code | OFFCHAIN | runtime code embeds immutables, so a fixed on-chain code hash is not possible; the coordinator recomputes the expected runtime code and records `runtime_code_hashes` in the record; a malicious `authority` could admit lookalike code |
| Operator submits every slot once with correct content | OFFCHAIN (Rust journal, verifier) | a compromised operator can still submit any unused slot for any funded Seat of the live attempt; bounded by fence, rotation, and in future per-operation authorization (section 10) |
| Shock bound to the plan: binding digest, logical key, RAW pool, expected pre- and post-state, next ordinal of the one swap-and-shock sequence, deadline, `turn >= firstTurn` (F-2) | ONCHAIN (`executeShock`) | the operator supplies the plan: a self-consistent op for a scheduled unconsumed slot at the next ordinal is accepted |
| Shock completeness, logical Turn order, START ordering | OFFCHAIN (journal and verifier) | |
| Verifier ignores logs from non-admitted hooks | OFFCHAIN | |
| Reconciliation content before a new attempt | OFFCHAIN | the on-chain gate is only "previous attempt is `FENCED`" |
| Stranded value on a fenced attempt | accepted, local-EVM mirror | decision D4 |

Not claimed: public-chain deployment, finality, upgradeability, or that arbitrary ERC-20 tokens are safe. The authority is a single trusted contract and a single trusted governing account; their audit is part of U2-C.

## 9. TDD plan

### 9.1 RED: reproduced against the current contracts (VERIFIED)

Method: scratch copy of `contracts/uniswap-v4` at `C:\Users\avane\AppData\Local\Temp\claude\s\980089717682\scratchpad\u2c_copy` (repo untouched), `forge` from `C:\Users\avane\.foundry\bin` (not on PATH), reviewer PoCs copied as `test/ReviewPoC.t.sol`, plus a new behavioural test `test/U2CRed.t.sol` in the scratch copy.

The RED test uses the U1 `MarketFixture` as is: settle `(turn 4, seat 0, intentIndex 2)` on the authoritative hook; then build a replacement router and hook with identical domain, scenario and root (`_otherMarket`), and assert that the same slot **cannot** settle again and that the Seat is not debited twice.

```solidity
(bool ok,) = address(r2).call(abi.encodeCall(r2.executeSwap, (op2)));   // op2 = same turn/seat/index on h2
assertFalse(ok, "RED: replacement deployment settled an already-settled slot");
assertEq(gc.balanceOf(PAYER), gcAfterFirst, "RED: seat paid twice");
```

Exact result against the current contracts:

```text
[FAIL: RED: replacement deployment settled an already-settled slot]
  test_RED_replacementDeploymentMustNotSettleSettledSlot() (gas: 55634286)
Suite: 10 tests, 9 passed, 1 failed   (the 9 passing are the unmodified reviewer PoCs)
```

So the second settlement succeeds today. The passing PoCs confirm the same facts independently: `testPoC_SameDomainReplacementHookSettlesSameSlotTwice` (the Seat paid `2 * 100_400` GC), `testPoC_SameProofShockAppliesOnReplacementHook` (RAW vault drawn twice), `testPoC_OldRouterNotFencedByReplacement` (old router still executes), `testPoC_SeatMayBeShockControllerExecutorOrController` (L3), `testPoC_SeatCanTransferGcOutsideRouterRoute` (L5), `testPoC_ExactOutputIgnoresMinOut` (L2), `testPoC_SeedOutsideBoundsBricksPool` (L1), and `testPoC_RogueDeploymentAfterFreezeCannotMoveFunds` (frozen tokens already stop a rogue router, which is why backing is the correct place to fix). Behaviour that is already correct and is **not** presented as a failure: the rogue deployment against frozen tokens, the replacement hook without a vault allowance, and duplicate slots on the same hook.

In the repo, the RED test lands first as `test/U2CDeploymentAuthorization.t.sol` against the U1 fixture and is committed failing, with the PoCs moved into the same file as legacy characterization tests.

### 9.2 GREEN expectations (after section 6 is built)

The same scenario on an attempt fixture (`AttemptFixture`: `AttemptToken` triple, authority as executor and shock controller, `admit`ed):

| Test | Expected |
| --- | --- |
| `green_replacementCannotSettleSettledSlot` | `r2.executeSwap` reverts; the Seat balance equals the value after the first settlement; `h2` reserves are 0 |
| `green_replacementCannotBeSeeded` | `h2.seed` reverts `RouteDenied` |
| `green_sameDomainAdmitReverts` | admitting a binding with the same `matchDomain` or `attemptId` reverts |
| `green_firstSettlementUnchanged` | all U1 vectors on the admitted hook give identical `amountIn`, `amountOut`, reserves and logs (U1 parity suites re-run through the authority) |

### 9.3 Adversarial test list

| # | Attack | Expected |
| --- | --- | --- |
| 1 | Stale deployment: operate after `fence` or `complete` | `executeSwap` and `executeShock` revert, no consumption |
| 2 | Rotated executor: old operator after `rotateOperators` | revert; new operator works; `router.executor` unchanged |
| 3 | Replaced hook: `key.hooks` of another hook; second `bindHook` | authority revert; `bindHook` `Unauthorized` |
| 4 | Replaced router: call the real hook from another router | hook `Unauthorized`; other router cannot pull (route) |
| 5 | Allowance replay: `approve` on `AttemptToken`; reuse attempt `n` approvals on attempt `n+1` tokens | `approve` reverts; no allowance exists; other token contract has its own table |
| 6 | Token reuse across attempts (and vault reuse) | `admit` reverts (`tokenUsed`, `vaultUsed`) |
| 7 | Wrong chain id: binding `chainId` differs from `block.chainid`; operate after `vm.chainId` change | revert at admit and at execution |
| 8 | Wrong domain: binding `matchDomain` not equal to the recomputed value or to the hook's | `admit` reverts |
| 9 | Wrong schedule root: binding root differs from the hook immutable; shock proof for another root | `admit` reverts; `InvalidShockProof` |
| 10 | Unauthorized controller: controller equals a Seat, operator or the authority; controller is a CREATE2 proxy; `seed` by a non-controller | `admit` reverts (rows 3, 5, 7); `Unauthorized` |
| 11 | Unfinalized token (L6); token with extra route; wrong route set | `admit` reverts |
| 12 | Out-of-bounds or inexact seed (L1); leftover controller balance | `admit` reverts |
| 13 | Exact-output op (L2) | authority reverts; hook exact-output still covered by its U1 test |
| 14 | Seat to Seat transfer (L5) | `RouteDenied` |
| 15 | Second active attempt for one Match; attempt number skipped or reused; attempt after `COMPLETED` | `admit` reverts |
| 16 | Non-authority calls `admit`, `fence`, `rotateOperators` | revert |
| 17 | Reentrancy through the authority | `ReentrancyGuard` revert |
| 18 | Binding digest parity | Solidity digest equals `identity-rs` vector |
| 19 | Bounds parity | the copied bounds equal the hook's reverts at each edge (`RESERVE_BOUND` boundaries) |
| 20 | Gas | `admit`, `executeSwap` overhead recorded in `GAS.md` |

Regression: all U1 suites unchanged and green; the byte-identity check of the four audited files.

## 10. Future ParticleCS (document only)

No redesign is required. Two existing extension points:
1. `authority` (the governing account) can be a ParticleCS smart account: `admit`, `fence`, `rotateOperators`, `complete` check `msg.sender`, so a contract account works with no signature scheme in the authority.
2. A per-attempt `swapOperator` and `shockOperator` can be a governed smart account that accepts only the narrowly scoped call `authority.executeSwap(attemptId, bindingDigest, op)` (or `executeShock(op)`), for exactly one `OperationId` and its `payloadCommitment`, with target and selector allow-list, one-use nonce and validity window held in the account. The account is installed with `rotateOperators`, and removed the same way. The Agent runtime never holds a key. The U1 extension (a Seat-account signature over `payloadCommitment`, verified before `unlock`) remains a router-side alternative that would need a router change and is not part of this spec.

## 11. Owner decisions needed

| # | Decision | Recommendation |
| --- | --- | --- |
| D1 | Accept a new token family (`AttemptToken`) for integrated mode, with `ControlledGameToken` kept for historical fixtures only | Yes. The frozen allow-list is unverifiable (no event, no enumeration) and per-address |
| D2 | Accept one singleton `DeploymentAuthority` as executor and shock controller of every attempt, rather than changing the audited hook and router to consult a registry | Yes. No audited bytecode change, equal strength by section 1 |
| D3 | Who is `authority` now (EOA, multisig) and who holds operator keys | Owner. The authority key is a trusted root and the main residual |
| D4 | Stranded on-chain backing of a fenced or completed attempt is accepted (Rust ledger authoritative, local EVM) | Yes for U2. Release routes are a U2-B question |
| D5 | Seat accounts are keyless derived addresses, and custody funding is expressed as routes in the binding | Yes. It removes Seat keys and approvals; requires U2-B agreement |
| D6 | Copy the native reserve bounds into the authority (parity-tested) versus adding a view to the audited hook | Copy; avoids touching audited code |
| D7 | Bump the source integrity manifest and add the "audited files unchanged" CI guard | Yes, with the V7 bump already proposed in U2-A |

## 12. What is not claimed

No contract in this document exists yet. The RED test was run in a scratch copy only. No Uniswap execution is wired into the Engine, no verifier change is made, `EXECUTION_NOT_VERIFIED` stands, P20's `genesisImpactLimitBps` stays unenforced, and nothing here touches P20, policy or frozen schemas.
