# Verification Model — v0.8

**Status:** specification. No verifier exists and no verification has been run. Terms follow [GLOSSARY.md](../GLOSSARY.md); rules follow [RULESET.md](RULESET.md); types follow [SCHEMAS_AND_INTERFACES.md](SCHEMAS_AND_INTERFACES.md).

## 1. What verification claims

P0 can establish **commitment verification** and **trace verification**. It cannot establish that a committed Artifact produced the recorded Actions, that isolation held, or that a reported timeout happened. No claim of trustless execution, secure compute metering or full execution replay is made (see ADR-0002 and ADR-0004).

## 2. Status model (never collapse into one badge)

| Dimension | Values |
|---|---|
| Ruleset | `CALIBRATION_PASSED`, `CALIBRATION_FAILED`, `CALIBRATION_INCOMPLETE`, `NOT_CALIBRATED` |
| Mode | `RANKED`, `EXHIBITION` |
| Evidence | `COMPLETE`, `INCOMPLETE` |
| Commitment | `COMMITMENT_VERIFIED`, `COMMITMENT_UNVERIFIED`, `COMMITMENT_FAILED` |
| Transitions | `TRACE_VERIFIED`, `TRACE_VERIFIED_SHARED_CORE`, `VERIFICATION_FAILED` |
| Execution | `EXECUTION_NOT_VERIFIED`, `NATIVE_REPLAY_MATCHED` (P1), `EXECUTION_VERIFIED` (P1) |
| Validity | `NOT_INVALIDATED`, `INVALIDATED_ON_CHAIN` (from `RESULT_INVALIDATED` or an `InvalidityRecorded` event) |

An immutable result is not an eternally valid one: the verifier and frontend must read invalidity events and show an invalidated result as invalidated.

A technically correct Exhibition trace does not show the economy passed calibration. `TRACE_VERIFIED_SHARED_CORE` is the weaker fallback and is **never** described as independently implemented.

## 3. Evidence Bundle contents

`EvidenceManifest` listing, by path and SHA-256: `SeasonManifest`, `ScheduleManifest`, Ruleset, `CalibrationReport`, roster and Artifact archives (ACAR1), baseline Artifacts, one `MatchManifest` and one `MatchTrace` per Match attempt (voided attempts included), `StageResult` files, `ResultManifest`, and chain receipts. The bundle's manifest digest is what the contract commits. Bundle size must be measured; state snapshots alone are about 4 KB per Turn, which is only an estimate of one component.

## 4. Event chain

```
eventHash_0 = SHA256(UTF8("AGENTCAPITAL_EVENT_GENESIS_V1") || 0x00 || matchManifestSha256)
eventHash_i = SHA256(UTF8("AGENTCAPITAL_EVENT_V1") || 0x00 || eventHash_{i-1} || canonicalEventBytes_i)
```

`matchManifestSha256 = SHA256(UTF8(MATCH_MANIFEST_DOMAIN) || 0x00 || RFC8785(matchManifest))`. The manifest holds season, stage, Scenario, Tier and Match ids, Seat mapping, Artifact digests, Ruleset digest, runtime-configuration digest, genesis state digest and the relevant seeds. Events carry contiguous sequence numbers.

**A hash chain only proves internal consistency.** A publisher can build a different consistent chain before committing. Verification therefore always replays transitions independently and compares the result with on-chain commitments.

## 5. Turn state digest

`stateDigest = SHA256(UTF8(STATE_DOMAIN) || 0x00 || RFC8785(stateAfterTurn))`. It is a digest of the whole state, not a Merkle root, and commits to everything that affects future transitions or scoring: all account balances (including sinks and seizure), inventories and reservations, facilities and jobs, pool reserves and treasury, current demand regime, Agent statuses, Tool and protocol counters, Turn counters.

## 6. Verification procedure

1. **Chain.** Read Season configuration and events; check chain id, contract address, Season id and lifecycle state; recompute `seasonCommitment`, `rosterKeccak`; fetch the target block hash independently where feasible and recompute `masterSeed`; apply the finality and confirmation policy.
2. **Bundle.** Recompute the evidence-manifest digest and compare with the on-chain stage commitment. Recompute every listed file digest.
3. **Artifacts.** Recompute ACAR1 digests and compare with on-chain `artifactSha256`. Check baseline digests against `baselineSetSha256`.
4. **Schedule.** Independently reconstruct the Qualification schedule from the policy, roster and master seed. Require **every expected Match exactly once** as a valid accepted result, and all voided attempts accounted for. Never verify only the subset the organizer supplied.
5. **Matches.** For each Match: check the manifest digest and chain from genesis; regenerate exogenous events (regime, demand, shocks, forecast signals) from the Scenario seed; replay every transition with the verifier's own implementation; recompute each Agent's observation digest from reconstructed state; reconstruct Tool attempts, per-Turn caps, budgets and protocol violations; require 60 Turns with all eight phases and contiguous sequence numbers; compare state digests; check conservation, bankruptcy, charges, clearing and final marks.
6. **Scores.** Recompute profits, Tier sums, stage scores, tie-breaks and Qualification rankings; derive finalists, the Final roster and the Final schedule, including Seat assignments; recompute Final rankings over Participants only. Reference Baselines get no championship rank, and physical Seats are kept distinct from ranking positions.
7. **Commitments.** Compare the derived Qualification result, Final roster, Final matrix and result manifest with the digests committed in the required lifecycle states.
8. **Report.** Emit a `VerificationReport` with every status dimension, every failed check, and the trusted-facts list.

## 7. Trusted facts (always listed in the report)

Runtime timeouts and crashes; infrastructure-failure classification; attribution of actions to Artifacts; best-effort isolation; absence of secure compute metering; absence of full execution replay; evidence availability; chain assumptions (finality, block-hash integrity, proposer influence); organizer approval and publication authority; and that a shared specification error would pass both implementations.

## 8. Independence rules

Preferred option: a separately implemented Rust verifier.

- **Permitted shared dependencies:** `shared-schema` (types), `canonical-codec` (canonical JSON, ABI encoding, ACAR1, hash wrappers and domain definitions), golden vectors.
- **Not shared:** economic transitions, AMM settlement, NPC clearing, bankruptcy, scoring, bounded-RNG implementation and observation construction. The verifier implements these itself and is checked against golden vectors.
- CI check: the verifier's dependency tree must not contain `economy-engine`, `baselines`, `tournament-runner` or `agent-runtime`.
- Differential testing: run engine and verifier over fuzz-generated traces and require identical verdicts; mutate traces and require both to reject.
- Independence cannot remove **shared-specification errors**; both implementations follow RULESET.md.
- **Fallback:** if the independent verifier is incomplete, reuse the engine core and label every result `TRACE_VERIFIED_SHARED_CORE`. The fallback must still check completeness, accounting, replay, scores and on-chain commitments.

## 9. Required negative tests

Each of these must be rejected: altered score; missing Match, Turn or phase; duplicate or reordered events; modified payload; invalid transfer; incorrect production; duplicate sale; invalid swap; incorrect bankruptcy; budget violation; incorrect shock; wrong finalists; unaccounted retry; wrong Artifact reference; commitment mismatch.

## 10. Demo proof points

Evidence digest matches the on-chain commitment; a tampered score or omitted event fails verification; the report shows the trusted-facts list.
