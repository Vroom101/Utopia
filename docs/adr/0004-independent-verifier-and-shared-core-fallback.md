---
status: accepted (specification phase)
---

# Independent verifier with a labelled shared-core fallback

The trace verifier is a separately implemented Rust crate. If it shares authoritative economic code with the engine, a rule bug passes both and the check proves little. The verifier may share only schemas and types, canonical encoding, hash-domain definitions and golden vectors. It re-implements transitions, AMM settlement, NPC clearing, bankruptcy, scoring, bounded RNG and observation construction.

## Decision details

- **Boundary enforcement:** CI fails if `economy-engine`, `baselines`, `tournament-runner` or `agent-runtime` appear in the verifier's dependency tree.
- **Differential testing:** engine and verifier run over the same fuzz-generated traces and must agree; mutated traces must be rejected by both.
- **Completeness:** the verifier reconstructs the schedule, finalists and rankings and requires every expected Match exactly once; it never verifies only the organizer-supplied subset. A hash chain alone is insufficient, because a publisher can build a different self-consistent chain before committing.
- **Fallback:** if the independent implementation cannot be finished, reuse the engine core and label every result `TRACE_VERIFIED_SHARED_CORE`. The fallback still checks completeness, accounting, replay, scores and on-chain commitments, and it is never described as independently implemented.

## Considered options

- Shared transition crate with no label: rejected (overstates independence).
- A second implementation in TypeScript: workable, but a second Rust crate lets the team reuse the same tooling and fuzz harness.

## Consequences

Independence reduces shared-code risk but cannot remove shared-specification errors: both implementations follow the same Ruleset. The independent verifier is one of the two largest schedule risks (with calibration), which is why the labelled fallback exists. The report always lists the trusted facts (timeouts, crashes, Artifact-to-action attribution, isolation, availability, chain assumptions, organizer authority).
