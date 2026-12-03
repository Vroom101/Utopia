# Shared Schemas and Interfaces — v0.8

**Status:** interface specification, not implementation. Field lists are normative for design; exact JSON Schemas and Solidity code are written after the go-ahead. Rules follow [RULESET.md](RULESET.md).

## 1. ABI field widths and enums

| Field | Type | | Field | Type |
|---|---|---|---|---|
| chainId | uint256 | | participantId | uint32 |
| registryAddress | address | | slot | uint8 (0–2) |
| seasonId | uint64 | | submissionSeq | uint64 (starts at 1) |
| mode | uint8 (0 RANKED, 1 EXHIBITION) | | targetBlock | uint64 |
| stage | uint8 (0 QUALIFICATION, 1 FINAL, 2 CAL_DEV, 3 CAL_HELDOUT) | | turn | uint16 (1–60) |
| tierId | uint8 (0 Constrained, 1 Standard, 2 Expanded) | | streamId | uint8 |
| seatId | uint8 (0–5) | | drawIndex | uint32 |
| scenarioIndex, matchIndex | uint32 | | digests, domains, seeds | bytes32 |

All commitments use `abi.encode` (never `abi.encodePacked`). Rust and TypeScript implement identical ABI encoding. Domain constants are `keccak256(utf8("AGENTCAPITAL_<NAME>_V1"))` and the resulting `bytes32` goes into `abi.encode`.

Keccak domains: `SEASON`, `ROSTER`, `FINAL_ROSTER`, `MASTER_SEED`, `SCENARIO`, `MATCH`, `AGENT_SEED`, `BASELINE_SEED`, `RNG`, `CAL_DEV`, `CAL_HELDOUT`. SHA-256 domains (off-chain JSON): `EVENT`, `EVENT_GENESIS`, `MATCH_MANIFEST`, `STATE`, `RULESET`, `SEASON_MANIFEST`, `SCHEDULE_MANIFEST`, `STAGE_RESULT`, `RESULT_MANIFEST`, `EVIDENCE_MANIFEST`, `CALIBRATION_REPORT`, `OBSERVATION`.

## 2. Commitments

```
seasonCommitment = keccak256(abi.encode(SEASON_DOMAIN, chainId, registryAddress, seasonId, mode,
    rulesetSha256, calibrationReportSha256, rosterKeccak, schedulePolicySha256,
    baselineSetSha256, targetBlock))

rosterKeccak = keccak256(abi.encode(ROSTER_DOMAIN, seasonId, RosterEntry[] entries))
RosterEntry = (uint32 participantId, uint8 slot, uint64 submissionSeq, bytes32 artifactSha256, bytes32 sourceManifestSha256)
  -- approved Submissions only, ordered by (participantId, slot) ascending; computed from bounded contract storage, not mapping iteration

finalRosterKeccak = keccak256(abi.encode(FINAL_ROSTER_DOMAIN, seasonId, FinalEntrant[] entrants))
FinalEntrant = (uint8 kind /*0 participant, 1 baseline*/, uint32 participantId /*0 for baseline*/, uint8 slot, bytes32 artifactSha256)

masterSeed   = keccak256(abi.encode(MASTER_SEED_DOMAIN, seasonCommitment, targetBlockHash))
scenarioSeed = keccak256(abi.encode(SCENARIO_DOMAIN, masterSeed, stage, scenarioIndex))
matchSeed    = keccak256(abi.encode(MATCH_DOMAIN, scenarioSeed, tierId, matchIndex))
agentSeed    = keccak256(abi.encode(AGENT_SEED_DOMAIN, matchSeed, seatId))
baselineSeed = keccak256(abi.encode(BASELINE_SEED_DOMAIN, scenarioSeed, tierId, seatId, baselineArtifactSha256))
```

Exogenous conditions come from `scenarioSeed` only, so every Submission faces identical exogenous random draws and Tiers share paths. Identical draws do not guarantee identical economic outcomes: realized quantities such as shock sizes depend on live pool reserves. `baselineSeed` does not depend on the evaluated Submission. Calibration master seeds: development `keccak256(abi.encode(CAL_DEV_DOMAIN, uint32 devEpoch))`; held-out `keccak256(abi.encode(CAL_HELDOUT_DOMAIN, rulesetCandidateSha256, uint32 heldoutEpoch))`.

Off-chain: JSON digest `SHA256(UTF8(domain) || 0x00 || RFC8785 canonical JSON)`; binary Artifact digest `SHA256(exactBytes)`. Never conflate Keccak and SHA-256; contract fields are named for their algorithm (`artifactSha256`, `seasonCommitmentKeccak256`, …).

## 3. Canonical JSON rules

Schema validation precedes hashing. Reject duplicate keys, invalid UTF-8, non-canonical integers (decimal strings only; no leading zeros, no negative zero, no exponents), out-of-range values, invalid digest lengths (lowercase hex of exactly 32 bytes), unknown fields, missing schema version.

## 4. ACAR1 archive

All multi-byte integers big-endian. Header: ASCII `ACAR1`, `u32` file count. Each entry: `u16` path length, UTF-8 path, `u8` mode enum (0 = permission 0644, 1 = permission 0755), `u64` content length, exact content. Entries sorted by raw UTF-8 path bytes.

Reject: empty or duplicate paths, absolute paths, `.` or `..` segments, backslashes, null bytes, symlinks or special files, unknown mode, trailing bytes, over-limit archives. Candidate limits [P]: path ≤ 255 bytes, ≤ 256 files, archive ≤ 4 MiB. Portable path subset `[A-Za-z0-9._/-]`. Extraction stays confined to its destination. No timestamps, ownership or compression.

## 5. Runtime protocol (stdio, canonical JSON, versioned)

Host → Agent: `INIT` (match configuration, Tier, `agentSeed`, limits), `OBSERVATION`, `INFO_RESPONSE`, `INTENT_ACK` (attempt accepted or rejected-at-collection), `SHUTDOWN`. Agent → Host: `INFO_REQUEST{forecast}`, `INTENT{build|produce|swap|offer_goods}`, `WAIT`, `ERROR`. Every message has `id`, `type`, `turn`. `WAIT` terminates the Agent's Turn.

Intents: `build{role}`, `produce{role, qty}`, `swap{pool, direction, amountIn, minOut}`, `offer_goods{qty, askMgc}`. All quantities are decimal strings.

The `Runtime` boundary (`initialize`, `observe`, `requestTool`, `receiveToolResult`, `endTurn`, `shutdown`) hides native versus WASM execution. The engine is authoritative for state, Tool execution, fees, attempt counting and scoring.

## 6. Engine interface (design sketch)

`Match::genesis(manifest, ruleset)`; `start_turn()`; `observations()`; `info_request(seat, request)`; `collect_intent(seat, intent)`; `collect_wait(seat)`; `resolve_actions()`; `clear_goods()`; `apply_charges()`; `record_turn()`; `mark_failure(seat, reason)`; `final_marks()`. Each call returns the ordered events it produced. The renderer consumes only events.

## 7. Event catalogue

`MATCH_START`; `FACILITY_ACTIVATED`; `JOB_COMPLETED`; `SHOCK_APPLIED` (requested, realized, previous and new reserves); `REGIME_UPDATED`; `DEMAND_DRAWN`; `OBSERVATION_ISSUED` (digest); `INFO_REQUESTED`; `INFO_RESPONDED`; `INTENT_COLLECTED` (seat, index, canonical intent, attempt counters); `WAIT_RECEIVED`; `INTENT_DISCARDED` (reason); `ACTION_ACCEPTED`; `ACTION_REJECTED` (code); `LEDGER_TRANSFER` (from, to, amountMgc, reason); `SWAP_EXECUTED`; `FACILITY_BUILT`; `JOB_STARTED`; `OFFER_RESERVED`; `GOODS_FILLED`; `RESERVATION_RELEASED`; `CHARGES_APPLIED`; `BANKRUPTCY`; `RESOURCE_DESTROYED`; `PROTOCOL_VIOLATION`; `RUNTIME_FAILURE` (trusted); `TURN_STATE_DIGEST`; `MATCH_END` (final marks).

Viewer mapping: `FACILITY_BUILT` → facility appears; `JOB_STARTED` → activity begins; `JOB_COMPLETED` → inventory rises; `GOODS_FILLED` → sale and cash update; `BANKRUPTCY` → facility inactive.

## 7a. Manifests

`SeasonManifest`, `ScheduleManifest` (all Matches with ids, Seats, Artifacts, seeds), `MatchManifest`, `MatchTrace` (event list + terminal balances), `StageResult` (scores, rankings), `ResultManifest`, `CalibrationReport`, `EvidenceManifest`, `VerificationReport`. Every file has a schema version and a stable path in the bundle.

## 8. TournamentRegistry external interface (names, not code)

Roles: `ADMIN` (organizer) and `PUBLISHER` (separate key); everything else is permissionless. Role rotation is out of P0 scope (redeploy).

| Function | Caller | State change / guard |
|---|---|---|
| `createSeason(config)` | admin | stores mode, digests, deadlines, `minParticipants`, target distance D (≥ 20), `confirmDepth`, stage durations, challenge window |
| `registerParticipant(seasonId, participantId, wallet)` | admin | one wallet per Participant per Season; before registration deadline |
| `openRegistration` / `closeSubmissions` | admin / admin or anyone after deadline | `CREATED → REGISTRATION_OPEN → SUBMISSIONS_CLOSED` |
| `submit(seasonId, artifactSha256, sourceManifestSha256)` | registered wallet | next free Slot in order (max 3; a consumed Slot is never reused, even if the Submission is rejected); duplicate digest within the Season rejected; before submission deadline; assigns `submissionSeq`; status `PENDING` |
| `reviewSubmission(seasonId, participantId, slot, approved, evidenceSha256)` | admin | `PENDING → APPROVED` or `PENDING → REJECTED`; both terminal and immutable; before freeze. A mistaken rejection cannot be reversed: cancel the Season and create a new one (deliberate trade-off) |
| `freeze(seasonId)` | admin | `PENDING` Submissions are ineligible and simply excluded; approved Participants ≥ `minParticipants` (config must set ≥ 3 when mode is RANKED; Exhibition ≥ 1); computes `rosterKeccak`; `targetBlock = block.number + D`; stores `seasonCommitment` |
| `finalizeSeed(seasonId)` | anyone | `targetBlock < block.number <= targetBlock + 256`, non-zero hash; stores hash, `masterSeed`, block; `FROZEN → SEEDED` |
| `startQualification` | admin | `SEEDED → QUALIFICATION` |
| `commitQualification(...)` | publisher | posts qualification-result digest, `finalRosterKeccak`, final-matrix digest, evidence-manifest digest, URI; `→ QUALIFICATION_COMMITTED` |
| `startFinal` | publisher | `block.number >= commitBlock + confirmDepth` |
| `commitResults(...)` | publisher | one immutable result commitment; `FINAL → RESULTS_COMMITTED` |
| `finalize(seasonId)` | anyone | challenge window elapsed; `→ FINALIZED` |
| `cancel*` | see below | `→ CANCELLED` with reason code, evidence digest, caller, state, block |
| `recordInvalidity(seasonId, evidenceSha256)` | admin | evidence digest required. In `RESULTS_COMMITTED`: `→ CANCELLED(RESULT_INVALIDATED)`, original result commitment preserved. After `FINALIZED`: the Season is not mutated; an `InvalidityRecorded` event references the affected result and the evidence digest. The frontend and verifier must read it and show the result as invalidated |

**Cancellation authority:** admin before freeze (`ORGANIZER_ABORT_PRE_FREEZE`, or `MIN_PARTICIPANTS_NOT_MET` when fewer than three Participants qualify for a Ranked Season); anyone when the seed window is missed (`SEED_WINDOW_MISSED`) or a stage deadline passes (`STAGE_TIMEOUT`); admin after freeze only with an enumerated reason and evidence digest (`ARTIFACT_UNAVAILABLE`, `INFRA_RETRY_EXHAUSTED`, `RULESET_DEFECT`). No cancellation after `RESULTS_COMMITTED` except invalidation inside the challenge window. Administrative powers are documented trust assumptions, not decentralized dispute resolution.

**Result policy:** one immutable commitment, no silent overwrite and no supersession in P0. A correction after finalization requires a new Season. Results go to `FINALIZED` (P0 distributes no prizes).

States: `CREATED → REGISTRATION_OPEN → SUBMISSIONS_CLOSED → FROZEN → SEEDED → QUALIFICATION → QUALIFICATION_COMMITTED → FINAL → RESULTS_COMMITTED → FINALIZED`; `CANCELLED` terminal.

Events: `SeasonCreated`, `ParticipantRegistered`, `SubmissionAccepted` (participantId, slot, submissionSeq, digests, block), `SubmissionReviewed`, `SeasonFrozen`, `SeedFinalized`, `QualificationCommitted`, `ResultsCommitted`, `SeasonFinalized`, `SeasonCancelled`, `InvalidityRecorded`. The receipt log index and transaction hash are off-chain evidence only; the contract cannot read the log index, so tie-breaks use `submissionSeq`.

## 9. Evidence Bundle layout

```
evidence/<seasonId>/
  evidence-manifest.json   season-manifest.json   schedule-manifest.json
  ruleset.json   calibration-report.json
  artifacts/<sha256>.acar1
  matches/<stage>-<matchIndex>/attempt-<n>/{match-manifest.json, trace.jsonl}
  stages/{qualification-result.json, final-roster.json, final-matrix.json, result-manifest.json}
  chain/receipts.json
```

## 10. Crates and dependency rules

| Crate | Depends on |
|---|---|
| `shared-schema` | none |
| `canonical-codec` | `shared-schema` |
| `economy-engine` | `shared-schema`, `canonical-codec` |
| `agent-runtime` (modules `host`, `client`, `protocol`, `process`; Cargo features `host` and `client`) | `shared-schema`, `canonical-codec` |
| `baselines` | `shared-schema`, `agent-runtime` (feature `client` only) |
| `tournament-runner` | `economy-engine`, `agent-runtime` (feature `host`), `canonical-codec`, `shared-schema` |
| `verifier` | `shared-schema`, `canonical-codec` only |
| `cli` | everything, including the calibration subcommand |

**`agent-runtime` layout.** `host`: runtime initialization, native process management, message validation, Tool request handling, timeout enforcement, protocol limits, process termination. `client`: observation decoding, Tool-request construction, intent submission, response decoding, `wait` termination, Participant-facing helpers. `protocol`: versioned message definitions, serialization interfaces, error types, validation (canonical schemas stay in `shared-schema` where appropriate). Participant Agents enable only the `client` feature so they do not pull in process-management dependencies. There is no separate Rust SDK crate in P0. The verifier and `economy-engine` never depend on `agent-runtime`. A future WASM host keeps the same logical protocol.

`packages/sdk` (TypeScript): AMM helpers, protocol types. `packages/blockchain`: viem bindings. Synthetic fixtures are labelled apart from real tournament evidence.
