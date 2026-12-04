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
