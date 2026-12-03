# AgentCapital test interface freeze

Seams 3 and 5 of [TEST_SEAMS.md](../docs/TEST_SEAMS.md) use [shared schema names](../schemas/) with semantics from [SCHEMAS_AND_INTERFACES.md](../docs/SCHEMAS_AND_INTERFACES.md), [RULESET.md](../docs/RULESET.md), and [VERIFICATION_MODEL.md](../docs/VERIFICATION_MODEL.md). `schemas/Name` denotes a type supplied by the schema owner. It is a namespace reference, independent of the eventual file extension. See the fixture files for concrete examples. Integers cross the wire as canonical decimal strings and SHA-256 digests as lowercase, unprefixed 64-character hex.

## Economy engine (Revision 3)

Tests call `call("step", input)` from `tests/_adapters/engine.mjs` using the CLI envelope in [Test Adapter Strategy](TEST_ADAPTER_STRATEGY.md). The `economy-engine` binary receives this input record.

```text
StepInput = {
  prevState: schemas/GameState,
  ruleset: schemas/Ruleset,
  scenarioContext: ScenarioContext,
  agentInputs: List<RecordedAgentInput>,
  agentInputPayloadBytes: List<UInt32>,
  runtimeFailureObservations: List<RuntimeFailureObservation>,
  lastEventSequence: UInt64
}
StepOutput = {
  state: schemas/GameState,
  events: List<schemas/Event>,
  toolAccounting: List<SeatToolAccounting>,
  stateDigest: Digest32
}

ScenarioContext = {
  tierId: common#tier,
  priorityBaseSeat: common#seat,
  regime: common#regime,
  demandQty: Quantity,
  demandCapMgc: Mgc,
  forecastSignal: Null | common#regime
} & (
  { rawShock: Null | { direction: common#shockDirection, magnitudePercent: UInt8 } }
  | { scenarioSeed: Digest32 }
)
RecordedAgentInput = { seatId: common#seat, message: runtime-message#agentMessage }
RuntimeFailureObservation = {
  seatId: common#seat,
  beforeInput: UInt32,
  reason: common#runtimeFailureCode
}
SeatToolAccounting = {
  seatId: common#seat,
  usedBefore: UInt128,
  usedAfter: UInt128,
  collectionRejections: List<{ inputIndex: UInt32, code: common#collectionCode }>
}
```

`prevState` is the state before START. The output is the state at RECORD, ordered events for this Turn, one accounting row per Seat in Seat order, and the canonical `STATE` digest of the returned state. Turn 60 also emits final marks. `step` treats inputs as immutable and calls neither the Runtime nor the chain. The seed-to-Scenario adapter supplies this Turn's regime, demand and forecast signal. Context Tier and priority agree with `prevState`.

<!-- SPEC-GAP: The design describes granular engine calls and RNG but leaves step's context, recorded input, counters, and failure positions open. -->

With `scenarioSeed`, the engine and independent verifier use the canonical [RNG preimage](HASH_PREIMAGES.md) with the current Turn and per-stream draw index starting at zero. Stream 4 draws occurrence with bound 100. For a triggered shock, stream 5 draws direction with bound 2, where 0 yields `DRAIN` and 1 yields `INJECT`. Stream 6 draws magnitude uniformly within the Ruleset range. The `rawShock` form supplies a resolved draw for isolated step fixtures.

<!-- SPEC-GAP: Use mutually exclusive seeded and resolved shock inputs at this seam. -->

During START, compute `requestedQty = floor(previousReserveQty * magnitudePercent / 100)`. For DRAIN, `availableDrain = max(0, previousReserveQty - drainFloor)`, `realizedQty = min(requestedQty, availableDrain)` and `newReserveQty = previousReserveQty - realizedQty`, so a DRAIN never increases the reserve. For INJECT, `availableInject = max(0, rawCeiling - previousReserveQty)` and `realizedQty = min(requestedQty, availableInject)`. Record `realizedQty`, with the previous and new reserves. Shock application preserves every cash balance. `SHOCK_APPLIED` uses uppercase directions and the public notice retains lowercase directions. A triggered shock at a reserve boundary records both the event and notice with realized quantity zero.

<!-- SPEC-GAP: The Ruleset does not explicitly say whether a zero-realized shock emits a notice. Record triggered shocks even when the clamp allows no reserve change. -->

`agentInputs` follows the entry shape in `schemas/agent-inputs.schema.json` and preserves the order of accepted frames. The corresponding `agentInputPayloadBytes` entry gives the received UTF-8 byte count including whitespace and excluding framing. Byte-limit fixtures record trailing space counts separately to reconstruct frames. Transport failures contribute no accepted-frame counters.

<!-- SPEC-GAP: The recorded-input schema omits raw payload lengths. The step envelope supplies them by index from the byte-counter sidecar. The state schema omits the event cursor, so the step envelope carries it separately. -->

`beforeInput` is a zero-based cursor in the current Turn's accepted inputs. The list length means after collection and before resolution. Failures at the same cursor retain list order. The Runtime records one failure reason per rejected frame. Collection checks the cumulative message count (`MESSAGE_LIMIT`), Turn bytes then Match bytes (`BYTE_LIMIT`), then individual frame size and well-formedness (`MALFORMED`). A fatal failure sets the affected Seat INACTIVE and discards its pending economic intents with the named cause. Previously consumed attempts and committed transitions are retained. Action fees become due during resolution, so discarded intents incur no fee. Infrastructure failures void whole attempts at the runner boundary.

Events follow `schemas/event.schema.json` with a nested `payload`. `FACILITY_BUILT.payload.seat` identifies the builder. The trace writer records `MATCH_START` at genesis with Turn `1` and sequence `1`. Each step starts at `lastEventSequence + 1` and assigns contiguous Match-wide sequences, which the trace writer preserves. ACTION_RESOLUTION uses cyclic Seat priority. MANDATORY_CHARGES visits Seats in ascending order. Turn 60 cancels unfinished jobs before `TURN_STATE_DIGEST` and emits `MATCH_END` after it.

The Match-wide `nextJobId` starts at `"1"` at genesis. Successful production requests assign its current value and advance it with checked uint64 arithmetic. Within each Seat's resolution, IDs follow Action submission order. Rejected requests, completion and cancellation preserve the counter. START emits completions by ascending Seat and then ascending job ID, before shock application and observations. The full-state digest includes `nextJobId`.

<!-- SPEC-GAP: The Action-code enum has no counter-overflow code. For a synthetic exhausted counter, the fixture expects an atomic CLI failure with error.code ARITHMETIC_OVERFLOW. -->

The digest covers the full returned state at phase `RECORD`. Its wire field is `TURN_STATE_DIGEST.payload.stateSha256`. Fixtures store the full post-state, its RFC 8785 canonical JSON and its expected digest under the `STATE` preimage in [Hash preimages](HASH_PREIMAGES.md#typed-json-sha-256). The state retains this Turn's demand, shock notices, wait flags and counters, and contains the latest public NPC result. Empty phases may have no event. Collection rejections use `toolAccounting`. Action rejections use `ACTION_REJECTED` and `common#actionCode`.

<!-- SPEC-GAP: The state schema names class counters without stating whether budget-rejected requests increment them. These fixtures count successfully collected requests in the class counters and every accepted frame in the transport counters. -->

## Independent verifier

Production component: the Rust `verifier` crate, exercised in tests through its command-line adapter (see TEST_ADAPTER_STRATEGY.md). The pseudo-signature below is language-neutral.

```text
verifyEvidence(
  bundle: EvidenceFiles,
  chain: ChainEvidence
) -> schemas/VerificationReport

EvidenceFiles = ReadOnlyMap<BundleRelativePath, Bytes>
ChainEvidence = schemas/chain-evidence.schema.json document (Schema Revision 3)
  -- authoritative field list is the locked schema; it includes the Season facts,
     lifecycle and commitment records, invalidity events and, from Qualification onward,
     submissionClose (seasonId, callerAddress, transactionHash, blockHeight, blockHash,
     blockTimestamp, submissionDeadline, previousState, resultingState, receiptReference).
     The verifier checks the permissionless-close boundary (every close, including by an administrator, requires block timestamp >= submissionDeadline; submission requires timestamp < submissionDeadline)
     and the lifecycle transition against independently supplied chain facts. The
     contract emits SubmissionsClosed(seasonId indexed, caller indexed, previousState,
     resultingState); the transaction hash, block height, block hash and timestamp
     come from the receipt and block.
```

The command-line adapter transports `EvidenceFiles` as a map from bundle-relative path to base64 string. Paths are relative to the Season root, with `/` separators. `chain` carries independently supplied Season lifecycle facts, block hash and the required commitment records. The bundled `chain/receipts.json` is evidence subject to validation against those facts. Verification is offline and emits a report for invalid content. The report follows `schemas/verification-report.schema.json`, including string diagnostics in `failedChecks`. Sharing is limited to shared schema types, canonical codec, and golden vectors. The verifier independently reconstructs RNG, observations, schedule, settlement, scores and finalist selection. A shared-core result uses `TRACE_VERIFIED_SHARED_CORE`.

<!-- SPEC-GAP: The shared schemas leave evidence file digest selection, chain facts, publication snapshots, byte-counter evidence, observation preimages, and diagnostic codes open. -->

For the fixture corpus, manifest entries hash exact file bytes. Typed manifest commitments use domain-separated canonical JSON digests. The receipt file contains pre-publication facts to avoid a circular dependency on its own evidence digest. The Qualification manifest snapshot lives at `stages/qualification-evidence-manifest.json`. The final `evidence-manifest.json` lists that snapshot and the complete evidence. Each trace follows `schemas/match-trace.schema.json`. In an `EVENT` line, the canonical `event` is the JSON part of the event hash preimage. `OBSERVATION_ISSUED` commits to the Runtime message’s `observation` payload. Each attempt has an `agent-inputs.json` sidecar containing `{schemaVersion, inputs}` with `RecordedAgentInput` entries in Match order. The fixtures use canonical messages as the raw bytes, excluding framing, for the GameState byte counters. `fixtures/verifier/variants.json` lists the diagnostics exercised by the corpus. A semantic variant can have valid byte digests and event hashes and still fail independent verification.

<!-- SPEC-GAP: The docs allow a declared Exhibition schedule but leave its policy schema open. -->

The synthetic Exhibition corpus declares one Scenario per stage across all three Tiers, with six Seats and 60 Turns per Match. Qualification places the evaluated Submission in Seat 0 and indexes each Match as `submissionOrdinal * 3 + tierId`. The Final follows the standard rotation formula for the declared Scenario count. Two approved Slots belong to one Participant so the finalist check can distinguish eligible Submissions. The bundle and supplied chain facts are synthetic.

Generate the vectors with `python fixtures/engine/generate.py` and `python fixtures/verifier/generate.py`. `fixtures/verifier/bundle.cjs` materializes the compressed golden records and the variants as byte maps. The semantic variants rebuild event links, file digests and synthetic publication anchors. The commitment variant changes the supplied results anchor alone.
