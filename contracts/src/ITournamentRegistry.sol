// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

/// @notice AgentCapital TournamentRegistry lifecycle ABI (Schemas §§1, 2, 8).
interface ITournamentRegistry {
    enum Mode { RANKED, EXHIBITION }

    enum State {
        CREATED,
        REGISTRATION_OPEN,
        SUBMISSIONS_CLOSED,
        FROZEN,
        SEEDED,
        QUALIFICATION,
        QUALIFICATION_COMMITTED,
        FINAL,
        RESULTS_COMMITTED,
        FINALIZED,
        CANCELLED
    }

    // SPEC-GAP: The spec names statuses and reasons without numeric codes.
    // Ordinals follow §8's status transitions and cancellation authority list.
    enum SubmissionStatus { PENDING, APPROVED, REJECTED }

    enum CancellationReason {
        ORGANIZER_ABORT_PRE_FREEZE,
        MIN_PARTICIPANTS_NOT_MET,
        SEED_WINDOW_MISSED,
        STAGE_TIMEOUT,
        ARTIFACT_UNAVAILABLE,
        INFRA_RETRY_EXHAUSTED,
        RULESET_DEFECT,
        RESULT_INVALIDATED
    }

    // SPEC-GAP: §8 does not define the diagnostic selectors. These selectors
    // identify the individual authorization, state, input, and timing guards.
    error AdminRequired();
    error PublisherRequired();
    error InvalidState();
    error InvalidMinimumParticipants();
    error InsufficientApprovedParticipants();
    error ReservedParticipantId();
    error ParticipantAlreadyRegistered();
    error RegistrationDeadlineReached();
    /// @notice A caller attempted to close submissions before the Season's submission deadline.
    error SubmissionDeadlineNotReached(uint64 seasonId, uint64 timestamp, uint64 deadline);
    error UnregisteredWallet();
    error SubmissionDeadlineReached();
    error NoFreeSlots();
    error DuplicateArtifact();
    error ReviewAlreadyDecided();
    error SeedTargetNotPassed();
    error SeedWindowExpired();
    error TargetBlockHashUnavailable();
    error InsufficientConfirmations();
    error StageDeadlineNotPassed();
    error ChallengeWindowOpen();
    error ChallengeWindowExpired();
    error SeedWindowStillOpen();
    error InvalidCancellationReason();
    error CancellationEvidenceRequired();
    error CancellationAfterResultsCommit();
    error InvalidityEvidenceRequired();
    error TargetDistanceBelowMinimum();
    error SubmissionNotFound();

    // Schema Revision 3 retains the widths and clock units from Revision 1.
    struct SeasonConfig {
        Mode mode;
        bytes32 rulesetSha256;
        bytes32 calibrationReportSha256;
        bytes32 schedulePolicySha256;
        bytes32 baselineSetSha256;
        uint64 registrationDeadline; // Unix seconds, exclusive for registration.
        uint64 submissionDeadline; // Unix seconds, exclusive for submission and inclusive for closure.
        uint32 minParticipants;
        uint64 targetDistanceBlocks; // EVM blocks after freeze.
        uint64 confirmDepth; // EVM blocks after the Qualification commitment.
        uint64 qualificationDuration; // Elapsed seconds from startQualification.
        uint64 finalDuration; // Elapsed seconds from startFinal.
        uint64 challengeWindow; // Elapsed seconds from the results commitment.
    }

    struct RosterEntry {
        uint32 participantId;
        uint8 slot;
        uint64 submissionSeq;
        bytes32 artifactSha256;
        bytes32 sourceManifestSha256;
    }

    /// @notice Four-field entrant projection for keccak256(abi.encode(FINAL_ROSTER_DOMAIN, seasonId, entrants)).
    /// @dev Validate each Baseline's (baselineId, artifactSha256) against the frozen
    /// Baseline Set before hashing the projection off-chain.
    struct FinalEntrant {
        uint8 kind; // 0 Participant, 1 Baseline.
        uint32 participantId; // Positive for Participants, 0 exclusively for Baselines.
        uint8 slot; // 0 through 2 for Participants, 0 for Baselines.
        bytes32 artifactSha256;
    }

    // SPEC-GAP: §8 does not specify read methods. These views expose the stored
    // lifecycle and evidence data. A zero submissionSeq denotes an unconsumed Slot.
    struct SeasonSnapshot {
        SeasonConfig config;
        State state;
        bytes32 rosterKeccak;
        uint64 targetBlock; // EVM block height.
        bytes32 seasonCommitmentKeccak256;
        bytes32 targetBlockHash;
        bytes32 masterSeed;
        uint64 seedFinalizedBlock; // EVM block height.
    }

    struct Submission {
        uint64 submissionSeq;
        bytes32 artifactSha256;
        bytes32 sourceManifestSha256;
        SubmissionStatus status;
        bytes32 reviewEvidenceSha256;
    }

    struct QualificationCommitment {
        bytes32 qualificationResultSha256;
        bytes32 finalRosterKeccak256;
        bytes32 finalMatrixSha256;
        bytes32 evidenceManifestSha256;
        string uri;
        uint64 blockNumber; // EVM block height.
        uint64 committedAt; // Unix seconds.
    }

    struct ResultCommitment {
        bytes32 resultManifestSha256;
        bytes32 evidenceManifestSha256;
        string uri;
        uint64 blockNumber; // EVM block height.
        uint64 committedAt; // Unix seconds.
    }

    struct Cancellation {
        CancellationReason reason;
        bytes32 evidenceSha256;
        address caller;
        State previousState;
        uint64 cancelBlock; // EVM block height.
    }

    // SPEC-GAP: §8 names events but leaves full signatures and indexing open.
    event SeasonCreated(uint64 indexed seasonId, Mode mode);
    event ParticipantRegistered(uint64 indexed seasonId, uint32 indexed participantId, address indexed wallet);
    event SubmissionAccepted(
        uint64 indexed seasonId,
        uint32 indexed participantId,
        uint8 slot,
        uint64 submissionSeq,
        bytes32 artifactSha256,
        bytes32 sourceManifestSha256,
        uint64 submissionBlock
    );
    event SubmissionReviewed(
        uint64 indexed seasonId,
        uint32 indexed participantId,
        uint8 slot,
        SubmissionStatus status,
        bytes32 evidenceSha256
    );
    // SPEC-GAP: Revision 3 specifies the evidence fields and leaves the event name and indexing open.
    /// @notice Emitted when a Season moves from REGISTRATION_OPEN to SUBMISSIONS_CLOSED.
    /// @dev Chain evidence maps `caller` to `callerAddress` and serializes both states by name.
    /// Read `submissionDeadline` from Season config, both transaction hash fields from the receipt,
    /// and `receiptReference.logIndex` from the matching receipt log's RPC `logIndex`.
    /// Use the inclusion block for `blockHeight`, `blockHash`, and `blockTimestamp`.
    event SubmissionsClosed(uint64 indexed seasonId, address indexed caller, State previousState, State resultingState);
    event SeasonFrozen(
        uint64 indexed seasonId, bytes32 rosterKeccak, uint64 targetBlock, bytes32 seasonCommitmentKeccak256
    );
    event SeedFinalized(uint64 indexed seasonId, bytes32 targetBlockHash, bytes32 masterSeed, uint64 seedFinalizedBlock);
    event QualificationCommitted(
        uint64 indexed seasonId,
        bytes32 qualificationResultSha256,
        bytes32 finalRosterKeccak256,
        bytes32 finalMatrixSha256,
        bytes32 evidenceManifestSha256,
        string uri
    );
    event ResultsCommitted(
        uint64 indexed seasonId, bytes32 resultManifestSha256, bytes32 evidenceManifestSha256, string uri
    );
    event SeasonFinalized(uint64 indexed seasonId);
    event SeasonCancelled(
        uint64 indexed seasonId,
        CancellationReason reason,
        bytes32 evidenceSha256,
        address caller,
        State previousState,
        uint64 cancelBlock
    );
    event InvalidityRecorded(uint64 indexed seasonId, bytes32 resultManifestSha256, bytes32 evidenceSha256);

    // SPEC-GAP: §8 omits return types. Creation returns the allocated ID and
    // other writes are void. Stage commit arguments follow the payload fields.
    function createSeason(SeasonConfig calldata config) external returns (uint64 seasonId);
    function registerParticipant(uint64 seasonId, uint32 participantId, address wallet) external;
    function openRegistration(uint64 seasonId) external;
    /// @notice Anyone can close submissions while registration is open and block.timestamp >= submissionDeadline.
    /// @dev While registration is open, an early call by any caller reverts with SubmissionDeadlineNotReached.
    /// Its arguments are the Season ID, current block timestamp, and configured deadline, in that order.
    /// A successful close emits SubmissionsClosed. The admin may abort before freeze through cancel.
    function closeSubmissions(uint64 seasonId) external;
    /// @notice Submit an Artifact before submissionDeadline while registration is open.
    /// @dev At or after submissionDeadline, a submission while registration is open reverts with SubmissionDeadlineReached.
    function submit(uint64 seasonId, bytes32 artifactSha256, bytes32 sourceManifestSha256) external;
    function reviewSubmission(uint64 seasonId, uint32 participantId, uint8 slot, bool approved, bytes32 evidenceSha256)
        external;
    function freeze(uint64 seasonId) external;
    /// @notice Anyone can finalize a nonzero target BLOCKHASH at heights targetBlock + 1 through targetBlock + 256.
    function finalizeSeed(uint64 seasonId) external;
    function startQualification(uint64 seasonId) external;
    function commitQualification(
        uint64 seasonId,
        bytes32 qualificationResultSha256,
        bytes32 finalRosterKeccak256,
        bytes32 finalMatrixSha256,
        bytes32 evidenceManifestSha256,
        string calldata uri
    ) external;
    /// @notice Opens the Final at or above the Qualification commitment block plus confirmDepth.
    function startFinal(uint64 seasonId) external;
    function commitResults(
        uint64 seasonId,
        bytes32 resultManifestSha256,
        bytes32 evidenceManifestSha256,
        string calldata uri
    ) external;
    /// @notice Anyone can finalize at or after committedAt + challengeWindow, measured in Unix seconds.
    function finalize(uint64 seasonId) external;

    // SPEC-GAP: §8 uses cancel*. Expose one reason-coded call. A minimum
    // shortfall blocks freeze; the admin explicitly cancels. Result invalidity
    // has its own entry point, with pre-final invalidation inside the window only.
    /// @dev STAGE_TIMEOUT requires Unix time strictly greater than stage start + stage duration.
    /// SEED_WINDOW_MISSED requires a block height strictly greater than targetBlock + 256.
    function cancel(uint64 seasonId, CancellationReason reason, bytes32 evidenceSha256) external;
    /// @notice Before finalization, invalidity may cancel only before the challenge deadline in Unix seconds.
    function recordInvalidity(uint64 seasonId, bytes32 evidenceSha256) external;

    function getSeason(uint64 seasonId) external view returns (SeasonSnapshot memory);
    function getSubmission(uint64 seasonId, uint32 participantId, uint8 slot)
        external view returns (Submission memory);
    function getQualificationCommitment(uint64 seasonId) external view returns (QualificationCommitment memory);
    function getResultCommitment(uint64 seasonId) external view returns (ResultCommitment memory);
    function getCancellation(uint64 seasonId) external view returns (Cancellation memory);
}
