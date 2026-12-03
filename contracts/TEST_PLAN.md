# Seam 4 contract lifecycle test plan (Revision 4)

The suite follows [TEST_SEAMS.md, seam 4](../docs/TEST_SEAMS.md#seams). It imports only the registry interface and a local cheatcode declaration. The fixture loads creation bytecode for `src/TournamentRegistry.sol:TournamentRegistry` and passes distinct admin and publisher addresses. The implementation artifact is required at runtime. An all-reverting stub fails the fixture or the positive path, and no-op transitions fail the state and payload assertions or the expected-revert checks.

Run `~/.foundry/bin/forge build`, `~/.foundry/bin/forge test` and `~/.foundry/bin/forge test --list` from `contracts/` to use its `foundry.toml`. On Windows PowerShell, invoke the executable with `& (Join-Path $HOME '.foundry/bin/forge.exe')`. The Anvil integration is `node --test anvil-tests/submission-close.mjs` with `~/.foundry/bin` on PATH. It runs two tests: the SubmissionsClosed deadline check and a complete Ranked Season lifecycle (create, open registration, three Participants, submit, review, close at the exact deadline, freeze, seed, Qualification, Final, results commitment, challenge window, finalization) plus a separate pre-freeze cancellation. Negative steps use exact custom-error selectors for early close by the admin and a non-admin, double close and wrong states. It fails rather than skips when anvil, cast or forge is missing and always stops Anvil. Last run: **PRODUCTION_TEST_VERIFIED**, 2 of 2 passed.

The build passes with solc 0.8.26 and the Cancun EVM target. `forge test --list` discovers 84 test functions: 78 test, 2 fuzz and 4 invariant. `forge test` reports 83 results, all passed with 0 failed and 0 skipped, because the two invariant functions of `SubmissionInvariantTest` are reported as one result. No test was omitted.

The Solidity fixtures target Schemas and Ruleset v0.8 and Schema Revision 3. Negative cases check exact ABI-encoded custom errors. The invariant handler compares complete revert data and preserves failures across calls. Hash assertions use the documented domains and independently specified fixture values. The hash checks take only the allocated Season ID, registry address and chain ID from the test context.

## Foundry rule map

**Schemas** refers to [SCHEMAS_AND_INTERFACES.md](../docs/SCHEMAS_AND_INTERFACES.md). **Ruleset** refers to [RULESET.md](../docs/RULESET.md). **ADR 0001** refers to [future-blockhash randomness](../docs/adr/0001-future-blockhash-randomness.md). **Project** refers to [PROJECT_SPECIFICATION.md](../docs/PROJECT_SPECIFICATION.md).

| Test | Rule |
|---|---|
| `testRegisteredWalletCanSubmit` | Schemas §8, allowlisted wallet consumes Slot 0 as PENDING with sequence 1. |
| `testUnregisteredWalletCannotSubmit` | Schemas §8, only the registered wallet may submit. |
| `testAllowlistIsSeasonScoped` | Schemas §8, registration applies per Season. |
| `testParticipantCannotReplaceRegisteredWallet` | Schemas §8, one wallet per Participant per Season. |
| `testRegistrationAtDeadlineReverts` | Schemas §8, registration is strictly before its deadline. |
| `testRegistrationOneSecondBeforeDeadlineSucceeds` | Schemas §8, registration succeeds one second before the cutoff. |
| `testCannotRegisterReservedBaselineParticipantId` | Q4, participant ID zero is reserved for Baselines. |
| `testSubmissionJustBeforeDeadlineSucceeds` | Submission succeeds at deadline − 1. |
| `testSubmissionAtDeadlineRevertsWhileOpen` | Submission reverts with `SubmissionDeadlineReached` at the deadline while registration is open. |
| `testSubmissionOneSecondAfterDeadlineRevertsWhileOpen` | Submission reverts with `SubmissionDeadlineReached` at deadline + 1 while registration is open. |
| `testOutsiderCannotCloseBeforeDeadline` | An outsider close at deadline − 1 reverts with `SubmissionDeadlineNotReached(seasonId, timestamp, deadline)` and leaves registration open. |
| `testOutsiderCanCloseAtDeadline` | Permissionless close first succeeds at the deadline and emits `SubmissionsClosed`. |
| `testOutsiderCanCloseOneSecondAfterDeadline` | Permissionless close succeeds at deadline + 1 if registration is still open and emits `SubmissionsClosed`. |
| `testAdminCannotCloseBeforeDeadlineButCanCancel` | Admin close at deadline − 1 reverts with the same exact error and leaves registration open. The admin can then cancel with `ORGANIZER_ABORT_PRE_FREEZE`. |
| `testAdminCanCloseAtDeadline` | Admin close at the deadline emits `SubmissionsClosed`. |
| `testRejectedSubmissionStillConsumesSlot` | Schemas §8, a rejected Slot stays consumed. |
| `testFourthDistinctSubmissionReverts` | Schemas §§1, 8, ordered Slots 0–2 with the fourth rejected. Another Participant can use the rejected digest and takes the next sequence number. |
| `testDuplicateArtifactAcrossParticipantsReverts` | Schemas §8, duplicate Artifact digest is rejected across the Season. |
| `testSubmissionSequenceIsSeasonWide` | Schemas §§1, 8 and Project §7, sequence increments across Participants. |
| `testCannotReviewUnconsumedSlot` | Schemas §8, review requires an existing pending Submission. |
| `testFuzzReviewDecisionAndEvidenceAreImmutable` | Schemas §8, both review outcomes are terminal, even when a second review repeats the decision with different evidence. |
| `testTargetDistanceBelowMinimumReverts` | Schemas §8 and ADR 0001, D must be at least 20 blocks. |
| `testRankedConfigRequiresMinimumOfThree` | Schemas §8 and Ruleset, Ranked minimum is at least three. |
| `testRankedMinimumCountsDistinctApprovedParticipants` | Schemas §8 and Ruleset, repeated approved Slots count once per Participant and Pending is ineligible. |
| `testRankedFreezeHonorsConfiguredMinimumAboveThree` | Schemas §8, freeze enforces the configured minimum. |
| `testFrozenRosterCommitsApprovedEntriesInParticipantAndSlotOrder` | Schemas §§1–2, 8, hash sorted approved entries and exclude Pending and Rejected entries. |
| `testPendingSubmissionCannotBeApprovedAfterFreeze` | Schemas §8 and Ruleset disqualification rule, freeze closes review. |
| `testExhibitionCanFreezeWithOneApprovedParticipant` | Schemas §8 and Ruleset, Exhibition can freeze at its one-Participant minimum. |
| `testFreezeAnnouncesFutureTargetBlock` | Schemas §8 and ADR 0001, target is freeze height plus D. |
| `testSeasonCommitmentBindsFrozenInputs` | Schemas §§1–2 and ADR 0001, commitment binds all encoded fields including mode and target. |
| `testCannotFinalizeSeedDuringTargetBlock` | Schemas §8 and ADR 0001, target must be in the past. |
| `testCannotFinalizeSeedWithZeroBlockHash` | Schemas §8 and ADR 0001, reject zero hash. |
| `testPermissionlessSeedFinalizationAtFirstReadableBlock` | Schemas §8 and ADR 0001, an unrelated caller can seed at target plus one. |
| `testFuzzSeedUsesTargetBlockHashAcrossWindow` | Schemas §§2, 8 and ADR 0001, encode the actual target hash at any valid offset and persist the seed record. |
| `testSeedCanBeFinalizedAtLastReadableBlock` | Schemas §8 and ADR 0001, target plus 256 remains valid. |
| `testSeedCannotBeFinalizedAfterWindow` | Schemas §8 and ADR 0001, target plus 257 fails. |
| `testQualificationCommitmentStoresPublisherPayload` | Schemas §8 and Q5, store the four digests, URI, commitment block height and Unix timestamp. |
| `testQualificationCommitmentCannotBeOverwritten` | Schemas §8, Qualification commit is a one-way transition. |
| `testFinalCannotStartBeforeConfirmationDepth` | Schemas §8, require publisher commit height plus confirmDepth. |
| `testFinalCanStartAtConfirmationDepth` | Schemas §8, the confirmation threshold is inclusive. |
| `testResultsCommitmentStoresPublisherPayload` | Schemas §8 and Q5, anchor the result digest, evidence digest, URI, block height and Unix timestamp. |
| `testResultsCommitmentCannotBeOverwritten` | Schemas §8, one immutable result commitment. |
| `testCannotFinalizeResultsBeforeChallengeWindowElapses` | Schemas §8, challenge window delays finalization. |
| `testOutsiderCanFinalizeResultsAtChallengeDeadline` | Schemas §8, anyone can finalize once the window elapses. |
| `testAdminCanAbortBeforeFreeze` | Schemas §8, admin pre-freeze abort records reason, evidence, caller, state and block. |
| `testAdminCanCancelRankedSeasonBelowMinimum` | Schemas §8 and Ruleset, below-minimum Ranked Season can be cancelled before freeze. |
| `testCancelledSeasonCannotReopen` | Schemas §8, CANCELLED is terminal. |
| `testCannotCancelForMissedSeedWhileHashStillReadable` | Schemas §8 and ADR 0001, expiry cancellation is unavailable at the final valid block. |
| `testOutsiderCanCancelAtFirstBlockOutsideSeedWindow` | Schemas §8 and ADR 0001, anyone may record a missed window. |
| `testAdminCannotAbortWithoutCauseAfterFreeze` | Schemas §8, ordinary organizer abort is pre-freeze only. |
| `testFrozenSeasonCancellationRequiresEvidence` | Schemas §8, admin cancellation after freeze requires evidence. |
| `testAdminCanCancelFrozenSeasonForArtifactDefect` | Schemas §8 and Ruleset disqualification rule, evidenced unavailable Artifact permits cancellation. |
| `testOutsiderCannotCancelBeforeQualificationDeadline` | Schemas §8, stage timeout requires an expired deadline. |
| `testOutsiderCannotCancelExactlyAtQualificationDeadline` | Schemas §8, equality is still within the Qualification deadline even after advancing block height. |
| `testOutsiderCanCancelAfterQualificationDeadline` | Schemas §8, permissionless timeout during Qualification. |
| `testOutsiderCannotCancelExactlyAtFinalDeadline` | Schemas §8, equality is still within the Final deadline even after advancing block height. |
| `testOutsiderCanCancelAfterFinalDeadline` | Schemas §8, permissionless timeout during the Final. |
| `testOrdinaryCancellationCannotReplaceCommittedResults` | Schemas §8, the sole cancellation route after a result commit is timely invalidation. |
| `testGenericCancelCannotInvalidateCommittedResults` | Schemas §8, the committed-results cancellation guard also blocks `RESULT_INVALIDATED` through `cancel`. |
| `testInvalidityRequiresEvidence` | Schemas §8, invalidation requires an evidence digest. |
| `testInvalidityDuringChallengeWindowCancelsSeason` | Schemas §8, invalidation records the RESULT_INVALIDATED reason one second before the challenge deadline. |
| `testChallengeInvalidationPreservesResultsCommitment` | Schemas §8, the original result stays committed after invalidation. |
| `testCannotInvalidateAtChallengeDeadlineBeforeFinalization` | Schemas §8 cancellation policy, cancellation by invalidation is limited to the challenge window. |
| `testPostFinalizationInvalidityIsEventOnly` | Schemas §8 and Verification Model §2, emit result and evidence identifiers while retaining the stored Season and commitments. |
| `testExhibitionModeSurvivesFinalization` | Project §7 and Schemas §§2, 8, mode remains fixed from creation to finalization. |
| `testPublisherCannotCreateSeason` | Schemas §8, admin-only creation. |
| `testPublisherCannotOpenRegistration` | Schemas §8, admin-only opening. |
| `testOutsiderCannotRegisterParticipant` | Schemas §8, admin-only allowlisting. |
| `testPublisherCannotReviewSubmission` | Schemas §8, admin-only review. |
| `testPublisherCannotFreezeSeason` | Schemas §8, admin-only freeze. |
| `testPublisherCannotStartQualification` | Schemas §8, admin-only Qualification start. |
| `testAdminCannotSkipSeedToStartQualification` | Schemas §8, Qualification starts only from SEEDED. |
| `testAdminCannotCommitQualification` | Schemas §8, publisher-only Qualification commitment. |
| `testAdminCannotStartFinal` | Schemas §8, publisher-only Final start. |
| `testAdminCannotCommitResults` | Schemas §8, publisher-only result commitment. |
| `testOutsiderCannotAbortBeforeFreeze` | Schemas §8, organizer abort requires admin. |
| `testPublisherCannotCancelFrozenSeasonForArtifactDefect` | Schemas §8, evidenced administrative cancellation requires admin. |
| `testPublisherCannotInvalidateResults` | Schemas §8, invalidation requires admin. |
| `invariantOnlyThreeSlotsAreConsumedInOrder` | Schemas §§1, 8, arbitrary interleaving of submissions and repeat reviews preserves all consumed Slots, including the rejected Slot. |
| `invariantTerminalReviewSurvivesLaterActions` | Schemas §8, arbitrary repeat reviews and later submissions preserve the first decision and evidence. |

## Anvil integration script outline

Use local Anvil accounts for admin, publisher, three Participants and an unrelated keeper. Deploy with the test constructor convention. Use an RPC client to send transactions and decode receipts from the interface ABI. Use fixture digests in place of off-chain results.

1. **Registration** (Schemas §8, Project §11). Create a Ranked Season with minimum three. Extract its ID from `SeasonCreated`. Open registration and register three distinct wallets. After the first accepted Artifact, attempt to submit its digest from a second registered wallet and attempt a fresh digest from the keeper. Check `DuplicateArtifact` and `UnregisteredWallet` independently, then fill all nine Slots with distinct Artifacts. Check receipt topics, Slot positions and all nine sequence numbers. Attempt a fourth distinct Submission and check `NoFreeSlots`. Review the nine Submissions and check `ReviewAlreadyDecided` on a retry. At deadline − 1, check submission success in a separate open Season with registered wallets and free Slots. Check that keeper and admin close attempts both revert with the exact `SubmissionDeadlineNotReached(seasonId, timestamp, deadline)` payload. In another open Season, check that an admin can cancel at deadline − 1 with `ORGANIZER_ABORT_PRE_FREEZE`. At the deadline, check `SubmissionDeadlineReached` while registration is open, then close the Ranked Season with the keeper. At deadline + 1, check `SubmissionDeadlineReached` in the still-open Season, then close it with the keeper. Decode both close logs and compare the projected evidence against the Revision 3 schema. The owner ruling governs the timestamp relation in [the conflicts record](CONFLICTS.md).
2. **Freeze and seed** (Schemas §§1–2, 8, ADR 0001). Freeze with admin and decode `SeasonFrozen`. Recompute the ordered roster and Season commitments using the off-chain ABI encoder, the freeze receipt height and D. Mine with `anvil_mine` up to the target and query its real hash using `eth_getBlockByNumber`. Simulate seed finalization against the target block and check `SeedTargetNotPassed`. Send `finalizeSeed` from the keeper in the next block. Recompute the seed from the independently fetched block hash and compare the event and stored seed.
3. **Stages** (Schemas §8). Start Qualification as admin. Commit its four digests and URI as publisher. Attempt a Final start one block below the threshold and check `InsufficientConfirmations`. Use the actual commit receipt height plus confirmDepth as the minimum inclusion height for the next successful `startFinal` transaction. Publish the results as publisher and check `InvalidState` on a retry with different digests. Compare published digests in receipts and stored commitments.
4. **Invalidity branches** (Schemas §8, [VERIFICATION_MODEL.md](../docs/VERIFICATION_MODEL.md)). Snapshot at RESULTS_COMMITTED. Record invalidity inside the challenge window. Check CANCELLED and the retained result commitment. Restore the snapshot, advance the next block timestamp to the challenge deadline and finalize as keeper. Record invalidity again. Check the event and compare serialized Season and result views with their pre-invalidation values.
5. **Expiry and Exhibition** (Schemas §8, ADR 0001, Ruleset Ranked minimum, Project §7). Freeze a separate Exhibition Season with one approved Participant. Keep its seed unfinalized until the next transaction will be included at target plus 257. Check `SeedWindowExpired` on seed finalization and confirm the keeper can cancel with `SEED_WINDOW_MISSED`. Check the cancellation receipt includes caller, reason, prior state and block, and that the mode stays EXHIBITION.

## SPEC-GAP assumptions

- Deployment takes `(address admin, address publisher)`. Creation returns a `uint64` ID. Other writes are void.
- Section 8 leaves custom error selectors, getter signatures, event signatures and indexing, enum ordinals and exact call payloads open. The interface records the chosen ABI.
- The owner ruling specifies `SubmissionsClosed` with indexed `seasonId` and `caller`, followed by `previousState` and `resultingState` in the event data.
- `cancel*` is a single reason-coded entry point. A Ranked freeze below its configured minimum reverts. The organizer explicitly cancels a Ranked shortfall below three. A result can cancel through `recordInvalidity` only while the challenge window is open.

## Clock and entrant conventions

Unix timestamps and elapsed seconds follow Schema Revision 3. Stage durations run from their respective start transitions and the challenge duration runs from the results commitment. Registration and submission reject at equality. Submission closure requires `block.timestamp >= submissionDeadline` for every caller, including the admin. Stage timeouts require a strictly later timestamp than the deadline. Result finalization allows equality. The seed target, D, seed window, confirmation threshold and block references use EVM heights or counts. Both commitment views expose the inclusion height and Unix timestamp.

The close tests use `vm.expectEmit` to check the registry emitter, indexed `seasonId` and `caller`, and both states. For `submissionClose` in [the chain-evidence schema](../schemas/chain-evidence.schema.json), map `caller` to `callerAddress` and serialize the two states as `REGISTRATION_OPEN` and `SUBMISSIONS_CLOSED`. Read `submissionDeadline` from Season config. Use the receipt transaction hash for both `transactionHash` fields and the matching receipt log's RPC `logIndex` for `receiptReference.logIndex`. Read `blockHeight`, `blockHash` and `blockTimestamp` from the inclusion block. The Anvil check covers those receipt and block fields.

The `FINAL_ROSTER` commitment includes the Season ID and the four-field entrant projection. Baselines use kind 1, participant ID 0 and Slot 0. Before hashing, the off-chain publisher validates the declared Baseline ID and Artifact digest pair against the frozen Baseline Set.

## Season chain-evidence Anvil test (`anvil-tests/season-chain-evidence.mjs`)

Run `node --test contracts/anvil-tests/season-chain-evidence.mjs` (about 35 s). Support files: `chain-harness.mjs` (Anvil, cast and canonical-codec calls), `season-chain-evidence-builder.mjs` (registry client) and `season-chain-projection.mjs` (evidence projection and fresh-chain comparison). Missing `anvil`, `cast`, `forge` or the canonical-codec binary (`AGENTCAPITAL_BIN_CODEC`, else `target/debug/canonical-codec`) fails the run.

The test deploys the real registry, creates an EXHIBITION Season with one Participant, registers it, submits two Artifacts, approves slot 0 and rejects slot 1. It checks that the early-close revert carries the exact payload for admin, keeper and the Participant at deadline − 1, then closes in the block whose timestamp equals the deadline. It freezes, mines to the target block, rejects `finalizeSeed` before the target passes, finalizes the seed from the really mined target hash, starts Qualification and commits Qualification as publisher. Evidence is built only from `eth_getLogs` decoding, `getSeason`, `getSubmission`, `getQualificationCommitment`, receipts and blocks, written to `$AGENTCAPITAL_CHAIN_EVIDENCE_OUT` or `--out`, and validated with the schema test's Ajv instance.

| Test | Contract |
| --- | --- |
| minimum-entrant and distance constraints | Creation reverts for minimum 0, for RANKED minimum 1 or 2, for distance 19 and for a non-admin. The one-entrant integration Season is therefore EXHIBITION. |
| registration and review | One entrant, sequence 1 and 2, Slot 0 approved and Slot 1 rejected, unregistered and duplicate submissions revert. |
| early close | `SubmissionDeadlineNotReached(seasonId, deadline − 1, deadline)` for admin, keeper and Participant. |
| close at the deadline | `SubmissionsClosed` decodes to keeper, `REGISTRATION_OPEN`, `SUBMISSIONS_CLOSED`, with block timestamp exactly the deadline. |
| seed | Target block is freeze height + 20, early seed reverts, the seed block lies after the target, the target hash equals `eth_getBlockByNumber` and is the parent of the next block. |
| schema | The emitted file validates against `chain-evidence.schema.json`. |
| one entrant | Roster holds one entry, two submissions are listed, state is `QUALIFICATION_COMMITTED`. |
| codec recomputation | Roster keccak, Season commitment and master seed equal the canonical-codec results from chain inputs and the independently fetched block hash. |
| verifier relations | Mirrors the arithmetic in `crates/verifier/src/lifecycle.rs` (close timestamp ≥ deadline, target = frozen + D, seed window, confirmation depth, Qualification window, registration and submission deadlines). |
| fresh cast reads and tampering | A fresh `cast` read of every fact yields no difference. Ten schema-valid tampered copies (close block hash, close timestamp, caller, log index, target hash, master seed, roster keccak, registry address, seed block, roster Artifact) are each reported. |
| not sent | State remains `QUALIFICATION_COMMITTED`, the result commitment and cancellation are empty. |

Transactions intentionally not sent: `startFinal`, `commitResults`, `finalize`, `recordInvalidity` and `cancel`. The integration schedule plays only the Qualification stage, so a Final start, a result commitment or a finalization would publish a result for a schedule that was never run. `recordInvalidity` and `cancel` need a committed result or a failure that did not occur. The Qualification digests are fixtures unless `AGENTCAPITAL_SEASON_INPUTS` supplies runner-produced values.

Known gaps: `startQualification` and `startFinal` emit no event, so their facts come from the transaction receipt and calldata selector. Real Qualification digests depend on the seed, so a runner-driven flow needs two phases (freeze and seed, then run Matches, then commit). The existing `full-lifecycle.mjs` and `submission-close.mjs` each keep their own harness copy.
