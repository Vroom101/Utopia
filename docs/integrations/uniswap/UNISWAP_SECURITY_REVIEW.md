# Phase U1 independent security review

Reviewer: one independent high-effort Claude reviewer, with no part in writing the contracts. Scope: `contracts/uniswap-v4/src/`, the identity design, the Merkle shock schedule and the deployment and custody boundaries. Local EVM only.

## Result

No material defect in the U1 contracts (no finding classified ACTUAL_U1 at medium or higher). No contract source was changed after the review. The reviewer's executable proofs of concept (9 tests, all passing against the unmodified sources) are kept as text in `evidence/ReviewPoC.t.sol.txt`; they are not part of the Foundry project.

## Findings

| ID | Severity | Class | Finding | Disposition |
| --- | --- | --- | --- | --- |
| L1 | Low | ACTUAL_U1, documented | `seed` does not check the native reserve bounds. A pool seeded outside them is permanently unusable, and a pool can be seeded once. Controller-only. | Not changed: some Engine-derived vectors start outside the bounds, so a check would break parity. Documented in `SECURITY_NOTES.md`. A production seeding path must enforce bounds (U2). |
| L2 | Low | Accepted limitation | For exact-output (the optional contract extension), `minOut` is not applied. | Documented. Native has no exact-output action. |
| L3 | Low | Hygiene | The seat registry does not exclude the hook controller, executor or shock controller. | Documented. |
| L4 | Low | Informational | Hook and router set `controller = msg.sender`. Deployment through a CREATE2 factory makes the factory the hook controller. | Documented. |
| L5 | Low | DEFERRED_U2 | The token allow-list is per address, not per route. | Documented. |
| L6 | Low | DEFERRED_U2 | No on-chain check that the token's `freezeBootstrap()` was called. | Documented. |

## Owner questions on the Merkle schedule

| Question | Answer |
| --- | --- |
| Separate deployments | Independent backing and isolated consumed keys. |
| Unauthorized deployment reaching funds | Cannot, when the tokens are frozen `ControlledGameToken` instances (not verified for arbitrary ERC-20 tokens). |
| Same-domain replacement hook | Reproduced: it settles an already-settled `(turn, seat, intentIndex)` slot and the same shock proof again, and the old router stays live (immutable executor, no pause). This needs a second hook and router allow-listed on the tokens and Seat and vault allowances, which are owner or token-authority acts. |

DEFERRED_U2 coordinator requirements: one authoritative hook per `matchDomain` with published hook, router, executor, vault and token addresses; an attempt ledger; revoking Seat and vault allowances as the only on-chain fence. They are recorded in `SECURITY_NOTES.md` and `OPERATION_IDENTITY.md`.

## Documentation corrections made after the review

- Recovery of an attempt meets the same consumed keys only if the same hook instance is reused.
- The distinct-domain requirement is not enforced on-chain.
- Coordinator table: added one hook per domain with published addresses, and allowance revocation as the fence.
- Token authority list now includes the hook controller. Seat registry overlap and the seed-bounds and exact-output notes were added.
