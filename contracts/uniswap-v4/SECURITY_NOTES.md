# U1-F security notes

## Authorization root

The authenticated request is `msg.sender == immutable executor` calling the typed router function. The payer and the recipient are both the frozen seat-registry account for the submitted `seat`, so the executor cannot choose either. The hook accepts a swap only from the router, recomputes the logical key and payload commitment from its own address, the chain id, `matchDomain`, `scenarioId`, the actual `PoolKey` and `SwapParams`, and the carried fields, and reverts on any mismatch. The commitments are integrity checks and receipts. They are not signatures, and nothing recovers a signer.

**Not implemented: governed-account authorization.** A future extension point is a signature by the Seat's governed account over `payloadCommitment`, verified in the router before `poolManager.unlock`. The commitment already binds every economic field, so no hook change would be needed. Until then, admission rests on the executor key. Anyone holding it can submit any unused slot with any payload for any registered Seat whose allowance is open.

## Two-level identity

The logical key (chain, hook, match domain, scenario, turn, seat, intent index, op type) is consumed once, on success only. The payload commitment adds pool, direction, amount, minimum output, payer, and recipient and is emitted in `OperationSettled`. Changing any economic field cannot reopen a consumed slot. Shocks use the same split with `(chain, hook, domain, scenario, turn, pool)` as the slot and `(inject, magnitudePercent)` as the payload. A failed settlement reverts the consumption. Exact layouts and vectors are in [OPERATION_IDENTITY.md](OPERATION_IDENTITY.md).

## Scenario-bound shock schedule

The hook has two immutables, `scenarioId` and `shockScheduleRoot`, set at construction with no setter. `applyRawShock(key, turn, inject, magnitudePercent, proof)` takes no identifier. It requires the shock controller, no active unlock, a seeded RAW pool, magnitude 5 to 10, and a Merkle proof of the derived leaf against the root. The proof is verified before anything is consumed.

What this proves and what it does not:

- It proves that this tuple was scheduled in the tree whose root the deployer committed. It does not prove the schedule is complete, and the contract does not enumerate it.
- An omitted or delayed shock is not blocked by the contract. The verifier must compare the chain's `ShockApplied` events `(turn, inject, magnitudePercent, realizedQty)` with the schedule recomputed from the scenario seed. The Rust journal must refuse to run a Turn's swaps before that Turn's START shock is observed as applied.
- Out-of-order shocks are not blocked on-chain. A guard needs per-Turn on-chain schedule state, which would change the leaf design. Order is detected by the verifier from log order, and reordering changes realized quantities.
- A Turn's swaps are accepted even when a scheduled shock for that Turn is pending. A characterization test records this.
- The leaf names the chain, domain, scenario, turn, RAW token, direction, and magnitude, but not the hook address or pool id, because those are derived from the root through CREATE2. Two hook instances deployed with identical root, domain, and scenario accept the same proof. Each consumes only its own logical keys. Nothing on-chain requires a distinct `matchDomain` per instance, and a same-domain redeployment starts with empty consumed keys (see the next section). Giving each instance a distinct domain and allowing only one authoritative hook per domain is a future coordinator requirement.
- The contract cannot establish that a root faithfully encodes the seed schedule, or that `scenarioId` and `matchDomain` are the intended values. The verifier must derive them independently and the deployer must publish them before play.

## Trust assumptions

| Actor | Trusted for | Not trusted for, and what bounds it |
| --- | --- | --- |
| Executor (immutable on router) | Submitting each swap exactly once with correct Turn, seat, intent index, and amounts. Authentic Turn assignment and entitlement. | Cannot choose payer or recipient, cannot call the hook directly, cannot submit an operation whose commitments mismatch. A compromised executor can still submit any unused slot for any funded Seat. |
| Controller (deployer of hook and router) | Initializing the two pools, seeding each once with real backing, binding the router, registering and freezing Seats. | Cannot change liquidity, cannot apply shocks, cannot replace the root, scenario, or domain. Seeding pulls real tokens from the controller. |
| Shock controller (immutable on hook) | Submitting only the scheduled shocks, in time, in order. | Cannot submit an unscheduled, modified, or repeated shock. May withhold or delay a scheduled shock, which the verifier detects. |
| Seat registry administrator (router controller until freeze) | Mapping each Seat to its real account before freezing. | After `freezeSeatRegistry` no change is possible. Accounts cannot repeat and cannot be the router, manager, hook, or vault. The registry does not exclude the hook controller, the executor or the shock controller (a hygiene gap recorded in the independent review). A wrong mapping before freeze is not detectable on-chain. |
| Vault (immutable on hook) | Holding RAW and keeping the hook's allowance open for injections. | Cannot be a Seat account or shock controller. A short balance or allowance reverts the shock and leaves its key unconsumed. Drains go to the vault. |
| Token authorities (bootstrap minter, system allow-list) | Freezing minting after bootstrap. Allow-listing only the manager, hook, router, vault, the hook controller (which seeds the pools and must approve the hook), and Seat accounts. The allow-list is per address, not per route: a Seat can transfer game tokens to another allow-listed address directly. | A token that keeps minting or that allows transfers outside the allow-list breaks the custody invariant. The controlled token fixture has no hooks. Arbitrary ERC-20 behavior is **UNVERIFIED**. |
| Deployer (provenance of root and scenario) | Supplying `matchDomain`, `scenarioId`, and `shockScheduleRoot` derived from the match manifest and scenario seed, and publishing them before play. Mining a hook address with the required permission bits. | The contract only checks that the root and scenario are non-zero. A wrong root is not detectable on-chain. Immutable once deployed. |
| PoolManager | Correct v4-core accounting, calling hooks only for the pool's hook, and reverting unsettled deltas. | The hook and router reject callers other than the manager in callbacks. The pinned v4-core revision is in `DEPENDENCIES.lock.md`. |

## Attempts, recovery, and domain rotation

`matchDomain` is derived from the logical Match, the attempt number, the chain, the scenario, and the ruleset (see [OPERATION_IDENTITY.md](OPERATION_IDENTITY.md)). Recovering an existing attempt re-derives the same domain. It meets the same consumed logical keys only if the coordinator keeps using the same hook instance: nothing in the contracts ties a domain to one hook address. A separately authorized new attempt increments `attempt`, gets a distinct domain, and needs a new hook instance with fresh consumed keys.

**The contracts cannot prevent domain rotation or same-domain redeployment.** An independent review reproduced both on the local EVM: a second hook with the same domain, scenario and root, at another address, executes an already-settled `(turn, seat, intentIndex)` slot again, and the same shock proof applies again. Both require a second router and hook allow-listed on the tokens and the Seat and vault allowances granted to them, which are acts of the owner or the token authority. A same-domain redeployment is therefore a double-settlement vector, not only a domain-rotation concern. The domain is an immutable of one hook, and the hook cannot know whether the deployer abandoned another hook and deployed a new one with another domain. A rotated domain gives a fresh set of consumed keys, so rotation would let a slot execute again on the new hook. Preventing this is a **future coordinator responsibility**, not a property of the prototype.

| Protection | Prototype enforces | Needs the future coordinator |
| --- | --- | --- |
| Domain cannot change after deployment | Yes, immutable with no setter. | |
| Consumed keys are per domain and per hook | Yes. | |
| Domain, scenario, chain, and hook are in every commitment | Yes. | |
| No acceptance across domains, scenarios, or hook instances | Yes. | |
| One authorized active attempt per `logicalMatchId` | | Attempt ledger. |
| New attempt only after the previous attempt is fenced and reconciled | | Fencing of the old executor and shock controller, and reconciliation. |
| Owner authorization record for each new attempt | | Authorization record. |
| An attempt number is never reused | | Attempt ledger. |
| Publication of `matchDomain`, `scenarioId`, and `shockScheduleRoot` before play | | Deployer and coordinator publication step. |
| One authoritative hook per `matchDomain`, with the hook, router, executor, vault and token addresses published | | Attempt ledger and publication step. The contracts do not bind a domain to a hook address. |
| Revoking Seat and vault allowances to a fenced router and hook | | Coordinator fencing step. This is the only on-chain fence: a replaced router stays fully live (immutable executor, no pause or kill switch). |
| Independent recomputation of identities and schedule root | | Verifier. |

## Custody boundaries

PoolManager owns the underlying tokens. The hook holds ERC-6909 claims and accounts reserves independently per pool. GC claims are shared, and the shared aggregate equals the sum of both pool obligations. One pool cannot spend another pool's reserves because every fill uses that pool's reserve record. Each callback requires the manager as caller and an outstanding unlock started by that contract, and consumes the flag before moving tokens. A failed settlement rolls back reserves and consumption.

Fixture simplification: the tests register Seat accounts that hold real tokens and approve the router, so the router pulls from and pays the Seat account directly. The custody design describes a vault or buffer model for production. This is a prototype fixture simplification. It does not establish compatibility with the vault or buffer custody model, and the production custody model is not implemented. [Custody design](../../docs/integrations/uniswap/ECONOMIC_LEDGER_CUSTODY_DESIGN.md)

## Independent review findings (summary)

An independent reviewer found no material defect (see `docs/integrations/uniswap/UNISWAP_SECURITY_REVIEW.md`). Low and informational items, none changed in U1:

- `seed` does not check the native reserve bounds. The Engine-derived vectors deliberately start some cases outside the bounds, so a bounds check would break parity. A controller-seeded out-of-bounds pool is permanently unusable, and a pool can be seeded once. A production seeding path must enforce bounds (U2).
- For exact-output (the optional contract extension) `minOut` is not applied, so there is no maximum-input bound other than the input cap and the Seat allowance.
- The hook and router each set `controller = msg.sender`. If the hook is deployed through a CREATE2 factory, the factory becomes the hook controller.
- Nothing in the hook or router checks that the token's `freezeBootstrap()` has been called. The token trust row above depends on it.

## Residual risks

- A compromised executor or shock controller can submit self-consistent requests for unused coordinates. Turn assignment, entitlement, START ordering, reserve revision, expiry, and finality are Rust and governed-adapter responsibilities. Integration with that adapter remains **UNVERIFIED**.
- Deployment must choose a distinct match domain per attempt and scope Seat allowances and vault backing to one match. Delegating allowances for the same real account to several routers creates a shared funding dependency.
- Reverted operations stay retryable. Rust must reconcile receipts and durable ledger state before retrying. Public deployment, crash recovery, and finality remain **UNVERIFIED**.

## U2 production authorization and custody (Checkpoint 2, local EVM only)

Implemented and tested in `src/DeploymentAuthority.sol`, `src/SettlementCustodian.sol`, `src/tokens/AttemptToken.sol`, `src/lib/ExecutionBindingV2.sol` (admission; `src/lib/ExecutionBindingV1.sol` is historical and superseded) and `src/lib/MatchIdentityV1.sol`. The four audited U1 sources (hook, router, `OperationIdentity.sol`, `ControlledGameToken.sol`) are byte-identical to the U1 checkpoint. The new contracts are **not independently reviewed** and the claims below hold for the code as tested, on a local EVM, with the owner account as a trusted root. Specifications: `docs/integrations/uniswap/U2_DEPLOYMENT_AUTHORIZATION_SPEC.md`, `U2_PRODUCTION_CUSTODY_SPEC.md`, reconciled in `U2_HANDOFF.md`.

What changed against the rows above, for an attempt that was admitted by the authority with `AttemptToken` triples:

| Earlier statement | In integrated mode |
| --- | --- |
| "Executor (immutable on router)" is a key | The router executor is the per-attempt `SettlementCustodian`, which accepts only the `DeploymentAuthority`. The authority accepts only the attempt's swap operator (rotatable) and only while the attempt is `ADMITTED`. |
| Shock controller is a key | The hook shock controller is the authority, callable only by the attempt's shock operator while `ADMITTED`, and only through `executeShock(ShockOp)` with the F-2 bindings below. |
| Token authority is a per-address allow-list (L5, L6) | `AttemptToken` is born finalized: no mint, burn, allowance or setter, supply fixed in `finalize`, deployer cleared. The only authorization is a route table `(caller, from, to)` whose hash is recomputed at admission. A Seat cannot send tokens to another Seat or to the controller. |
| "A same-domain redeployment is a double-settlement vector" | Still true for the legacy `ControlledGameToken` fixture and kept as a labeled characterization test. Not possible on admitted attempts: a replacement hook or router is in no route table, cannot be seeded, and holds no authority. |
| "Fencing is a future coordinator responsibility" | `fence` is an on-chain one-way switch. Because the router executor and hook shock controller are the authority-controlled custodian and the authority, a fenced attempt is inert. Allowance revocation is moot: no allowance exists. |
| One active attempt per Match, never reused numbers, previous attempt fenced | Enforced in `admit` (dense counter, previous attempt `FENCED`, single-use hook, router, vault, tokens and domain). |
| L1 seed bounds, L3 role overlap, L4 controller read-back | Checked at admission (copied bounds with a parity test against the hook; every role and Seat non-zero and pairwise distinct; `hook.controller()` and `router.controller()` read back). The hook's own `seed` is unchanged, so an out-of-bounds pool can still be created but is never admitted and the authority cannot reach it. |
| L2 exact-output ignores `minOut` | The authority and the custodian accept exact-input only. |

Residual, unchanged or new:

- The owner (`authority` account) is a single trusted root: it admits, rotates, fences and completes. Operator keys are bounded by rotation and fence, not by per-operation authorization.
- A compromised swap operator can still settle any unused slot of the live attempt for any registered Seat, as long as its own expected values are self-consistent and the custodian buffer suffices. The custodian binds each operation to the supplied pre-state, amounts, ordinal and deadline, but those values come from the same operator. Detection is the Rust journal and verifier gate (OFFCHAIN), as in U1. This is tested and documented, not closed.
- The root faithfully encoding the shock schedule, the deployed bytecode being the audited code (runtime embeds immutables), the verifier ignoring logs of non-admitted hooks, and the reconciliation content before a new attempt remain OFFCHAIN.
- Single-use sets for tokens, vault, hook, router and domain are defense in depth: every reachable reuse is already rejected earlier by the wiring, identity or route checks, so `AlreadyUsed` is not separately reachable in tests.
- Seat accounts are keyless derived addresses. Seat count is limited to 16. Admission reads the whole `uint8` Seat index space: the dense prefix must be followed by no registration at all (Checkpoint 2 defect D2, below).
- Stranded backing on a fenced or completed attempt is accepted (local EVM mirror).
- `MarketController` and `SeatEscrow` of the custody spec were dropped by the Checkpoint 1 reconciliation. The checked seed is replaced by admission-time verification of the genesis state (exact per-pool starting reserves since the F-1 fix, below); the unchecked `hook.seed` remains.

### Checkpoint 2 qualification (recovery session)

Two admission defects were found while tracing every requirement to a test, reproduced RED, and fixed narrowly in `src/DeploymentAuthority.sol`:

| Id | Defect | Smallest counterexample | Fix | Test |
| --- | --- | --- | --- | --- |
| D1 | The binding field `authority` was never compared with the admitting contract, so the write-once binding and its digest could name another authority. | Honest attempt with `binding.authority = OUTSIDER`: `admit` succeeded. | Row 3 now requires `b.authority == address(this)` (`BadWiring`). | `U2CQualificationTest.test_D1_bindingAuthorityFieldMustBeThisAuthority` |
| D2 | Admission read the Seat registry only up to the first empty index. The audited router accepts any `uint8` index, so a registration after a gap was a Seat for the hook and router but invisible to `seatsHash`, the route tables and the L3 separation check. | Seats 0 to 5 plus Seat 7 = the swap operator (or Seat 255 = the controller): `admit` succeeded. Value was not reachable (no route names the hidden account), but the binding misstated the registry and L3 was bypassed. | Row 4 now requires every index after the dense prefix to be empty (`BadSeats`); admission reads all 256 indices. | `U2CQualificationTest.test_D2_registrationAfterAGapIsRejected` |

Further adversarial cases now tested (all in `test/U2CQualification.t.sol` unless noted): direct PoolManager use by an arbitrary account (unsettled `take` to a Seat or to itself, `sync`/`settle`, `clear`, `mint` of claims, a permissionless hookless pool on the same currencies with liquidity, `donate`, moving or burning the hook's ERC-6909 claims) cannot fund a Seat or take backing; keys that name the admitted hook but not one of its pools; another attempt's pool; `type(int256).min`, positive and oversized amounts at the authority and custodian; deadline and ordinal edges; the same Seat twice in one transaction through a contract operator; a custodian that is unbound, bound to another router, bound by a third party, or has another authorizer; 16 and 17 Seats; rotation to every role, a Seat, zero, and after the fence; rollback of every failure class with every balance, book, claim, Seat, ordinal and consumed key compared; recovery keeping the original binding and consumed state. The U1 RAW-shock vectors now also run through `applyRawShock` and the custodian (`test/U2CShockVectorsThroughAuthority.t.sol`).

### Independent Checkpoint 2 review findings

| Id | Finding | Status |
| --- | --- | --- |
| F-1 | Admission did not check each pool's starting reserves exactly. The GC genesis hash covered only the sum `rawMgc + partMgc`, so any in-bounds split of that sum between the RAW and PART pools gave the same `genesisHash` and binding digest and was admitted (spec U2-C 4.3 row 7 requires `hook.reserves(id)` to equal the declared pair). The first settlement planned from the intended genesis then failed with `StaleState`. | **Fixed.** `ExecutionBindingV1.gcGenesisHash` hashes holders `[controller, controller, vault]` with amounts `[rawMgc, partMgc, rest]`, and `_checkBacking` derives every genesis hash from the live `hook.reserves` of both pools, so the token's stored genesis and `b.genesisHash` must both equal the exact starting pairs (`BadGenesis` otherwise). The meaning of the V1 `genesisHash` field changed before any deployment; `binding_vectors.json` was regenerated (binding digests and the new `gcGenesis` section), Rust and Solidity agree. RED/GREEN: `U2CAttemptReplayTest.test_F1_rejectsDifferentPerPoolGcGenesisSplit`, `test_F1_rejectsSeedThatDiffersFromDeclaredTokenGenesis`. |
| F-2 | A shock carried no expected pre-state, deadline or ordinal on-chain: `applyRawShock` required only `ADMITTED`, the shock operator and a valid Merkle proof for a scheduled leaf. A scheduled shock could be applied early, late or out of order relative to swaps, and its realized amount then differed from the plan. | **Closed on-chain** (section "Shock execution boundary (F-2 closed)" below). RED: `docs/integrations/uniswap/evidence/U2_F2_red_before_fix.log.txt` (5 invalid executions accepted by the pre-fix code); GREEN: `test/U2CShockOp.t.sol`. |

Residual risks recorded, not closed: admission does not check contract code identity (a lookalike custodian, hook, router or token admitted by the trusted owner is not detected on-chain; `U2CAttemptReplayTest.test_adv17_reentrancyThroughAuthority` admits a mock custodian, which shows this). This is the OFFCHAIN row "deployed bytecode is the audited code" of the authorization spec, and it extends to the two new U2 contracts.

### Shock execution boundary (F-2 closed)

`DeploymentAuthority.applyRawShock` is removed. The only shock path is `executeShock(ShockOp)`, callable by the attempt's shock operator while `ADMITTED` (the hook accepts shocks only from the authority, its immutable `shockController`; the custodian's `consumeShockOrdinal` accepts only the authority). In one transaction it requires, in order: the admitted V2 binding digest (`BindingMismatch`), the attempt's hook and exact RAW pool id (`WrongHook`, `WrongPool`), `turn >= firstTurn` (`TurnBeforeFirstTurn`), the logical shock key equal to the key recomputed from chain id, hook, `matchDomain`, `scenarioId`, Turn and pool (`BadShockKey`), the live RAW pre-state equal to the planned qty and mGC (`StaleState`), the next ordinal of the attempt's single swap-and-shock sequence and an unexpired inclusive block deadline (custodian: `BadOrdinal`, `Expired`), the hook's own checks (magnitude 5 to 10, Merkle proof, `DuplicateShock`), and afterwards the RAW post-state equal to the planned qty with mGC unchanged (`ShockMismatch`). The hook alone adjusts the reserves; the shock formula is unchanged. Any failure reverts everything, including the ordinal. A zero-realized shock consumes its ordinal and its logical key. Receipts: authority `ShockSettled(attemptId, ordinal, logicalKey, turn, inject, magnitudePercent, prevQty, prevMgc, nextQty)`, custodian `ShockOrdinalConsumed(ordinal, logicalKey)`; the custodian `Settled` event now carries the ordinal (informational finding I-1).

Swaps likewise require the admitted digest and `turn >= firstTurn` (the operation carries its Turn and the hook binds it into the logical key).

Residual: as for swaps, the operator supplies the plan. A compromised shock operator can still submit a self-consistent op for a scheduled, unconsumed slot at the next ordinal (for example a later Turn's shock before an earlier one, with pre- and post-states that match the chain). It cannot apply a shock against a state other than the one it names, at an ordinal other than the next one, after its deadline, before `firstTurn`, or with a realized amount other than the one it names. Schedule completeness and logical Turn order remain the journal's and the verifier's (OFFCHAIN); block deadlines are an execution guard, not part of the economic Ruleset.

### Execution binding V2

V1's `genesisHash` changed meaning in the F-1 fix without a version bump (RED: `docs/integrations/uniswap/evidence/U2_V2_red_before_fix.log.txt`). Admission now accepts only `AgentCapitalExecutionBindingV2`, which carries the four genesis reserve obligations, `gcSupply` and `firstTurn` explicitly (see `OPERATION_IDENTITY.md`). Each field is compared with its live counterpart on its own (`BadGenesis`); the token genesis hashes and the exact funding are derived from the live state. The aggregate GC backing is derived, never a field. `test/vectors/binding_vectors.json` is SUPERSEDED and NON-AUTHORITATIVE; `test/vectors/binding_v2_vectors.json` is authoritative.
