# Engine fixture conflicts, Revision 3

| Source | SPEC-GAP | Fixture interpretation |
|---|---|---|
| Game State | Event cursor is outside committed state | The step envelope carries the prior sequence. |
| Agent Inputs | Decoded messages omit the received byte lengths | Pass byte-counter sidecar lengths to the step envelope by input index. |
| Game State | Class counters on budget rejection are unspecified | Class counters track successful collection. Transport counters track accepted frames. |
| Step seam | No seed input for testing the shock derivation was defined | Seeded shock cases supply `scenarioContext.scenarioSeed` as a mutually exclusive alternative to resolved `rawShock`. Other Scenario draws stay resolved at this seam. |
| RULESET §6 | A drain can begin below the drain floor, and zero-realized shock behavior is implicit | A triggered shock with zero headroom emits the event and notice with realized quantity zero and preserves the reserve. |
| RULESET §1 and Action rejection codes | Counter overflow has no Action rejection code | The synthetic uint64 overflow vector expects atomic CLI failure with `ARITHMETIC_OVERFLOW`. |

The full Game State SHA-256 uses the published `STATE` preimage, including `nextJobId` in RFC 8785 JSON. The shock RNG uses the published `RNG` ABI Keccak-256 preimage. Both encodings agree with Revision 3.

## A01 manager amendment

Replace the START shock paragraph in `interfaces/INTERFACE_FREEZE.md` with the following wording and apply the same rule to the RAW supply shocks paragraph in `docs/RULESET.md` §6.

> During START, compute `requestedQty = floor(previousReserveQty * magnitudePercent / 100)`. For `DRAIN`, `availableDrain = max(0, previousReserveQty - drainFloor)`, `realizedQty = min(requestedQty, availableDrain)`, and `newReserveQty = previousReserveQty - realizedQty`. For `INJECT`, `availableInject = max(0, ceiling - previousReserveQty)`, `realizedQty = min(requestedQty, availableInject)`, and `newReserveQty = previousReserveQty + realizedQty`. Use the Ruleset drain floor and RAW ceiling. Shock application preserves every cash balance. `SHOCK_APPLIED` uses uppercase directions and records the requested and realized quantities and both reserves. The public notice uses lowercase directions and records the realized quantity. Every triggered shock records both the event and notice, including when `realizedQty` is zero because the reserve is at or below the drain floor or at or above the ceiling.

## A08 documentation conflicts

- `docs/PROJECT_SPECIFICATION.md` §5 presents 10,000 GC per Seat without marking it as the default. Identify the committed Ruleset as the source of starting cash.
- `docs/CALIBRATION_SPECIFICATION.md` §§4–8 should use the committed starting cash for mean return and identify which thresholds are fixed GC amounts and which are capital-relative when starting cash changes.
- `schemas/ruleset.schema.json` permits zero starting cash. The return percentage is undefined at zero. The manager must decide whether zero starting cash is valid for percentage reporting or needs a future schema constraint. The scoring fixture needs no schema change.

## Engine adapter conflict

With the workspace present and the `economy-engine` crate absent, Cargo 1.100.0 reports ``package(s) `economy-engine` not found in workspace``. The matcher in `tests/_adapters/engine.mjs` expects a different diagnostic and throws a generic error. The adapter should classify this diagnostic as `RED_MISSING_IMPLEMENTATION`.

## Action event order (resolved by manager)

Within ACTION_RESOLUTION an accepted economic Action emits its LEDGER_TRANSFER events (fee and cost) first, then the state-transition event (`FACILITY_BUILT`, `JOB_STARTED`, `SWAP_EXECUTED`, `OFFER_RESERVED`), then `ACTION_ACCEPTED`, matching `crates/verifier` and `fixtures/verifier`.
The engine and `cases.json` previously emitted `ACTION_ACCEPTED` before the transition event; the engine, `generate.py` and `cases.json` now follow the verifier order, and the order cases assert `ACTION_ACCEPTED` after the transition event.
