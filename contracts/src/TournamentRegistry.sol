// SPDX-License-Identifier: MIT
pragma solidity ^0.8.26;

import {ITournamentRegistry} from "./ITournamentRegistry.sol";

contract TournamentRegistry is ITournamentRegistry {
    uint8 private constant SLOT_COUNT = 3;
    uint256 private constant SEED_WINDOW = 256;
    bytes32 private constant ROSTER_DOMAIN = keccak256("AGENTCAPITAL_ROSTER_V1");
    bytes32 private constant SEASON_DOMAIN = keccak256("AGENTCAPITAL_SEASON_V1");
    bytes32 private constant MASTER_SEED_DOMAIN = keccak256("AGENTCAPITAL_MASTER_SEED_V1");

    struct Participant {
        uint8 slotsUsed;
        bool hasApproval;
        Submission[SLOT_COUNT] submissions;
    }

    struct Season {
        SeasonSnapshot snapshot;
        uint64 submissionCount;
        uint32 approvedParticipantCount;
        mapping(address => uint32) participantIds;
        mapping(uint32 => bool) registeredIds;
        mapping(uint32 => Participant) participants;
        mapping(bytes32 => bool) submittedArtifacts;
        uint64[] approvedSlots;
        uint256 stageDeadline;
        QualificationCommitment qualification;
        ResultCommitment result;
        Cancellation cancellation;
    }

    address private immutable admin;
    address private immutable publisher;
    uint64 private seasonCount;
    mapping(uint64 => Season) private seasons;

    constructor(address admin_, address publisher_) {
        admin = admin_;
        publisher = publisher_;
    }

    modifier onlyAdmin() {
        if (msg.sender != admin) revert AdminRequired();
        _;
    }

    modifier onlyPublisher() {
        if (msg.sender != publisher) revert PublisherRequired();
        _;
    }

    function createSeason(SeasonConfig calldata config) external onlyAdmin returns (uint64 seasonId) {
        if (config.minParticipants < (config.mode == Mode.RANKED ? 3 : 1)) revert InvalidMinimumParticipants();
        if (config.targetDistanceBlocks < 20) revert TargetDistanceBelowMinimum();

        seasonId = ++seasonCount;
        seasons[seasonId].snapshot.config = config;
        emit SeasonCreated(seasonId, config.mode);
    }

    function openRegistration(uint64 seasonId) external onlyAdmin {
        SeasonSnapshot storage season = _season(seasonId).snapshot;
        if (season.state != State.CREATED) revert InvalidState();
        season.state = State.REGISTRATION_OPEN;
    }

    function getSeason(uint64 seasonId) external view returns (SeasonSnapshot memory) {
        return _season(seasonId).snapshot;
    }

    function _season(uint64 seasonId) private view returns (Season storage) {
        if (seasonId == 0 || seasonId > seasonCount) revert InvalidState();
        return seasons[seasonId];
    }

    function registerParticipant(uint64 seasonId, uint32 participantId, address wallet) external onlyAdmin {
        Season storage season = _season(seasonId);
        if (season.snapshot.state != State.REGISTRATION_OPEN) revert InvalidState();
        if (block.timestamp >= season.snapshot.config.registrationDeadline) revert RegistrationDeadlineReached();
        if (participantId == 0) revert ReservedParticipantId();
        if (season.registeredIds[participantId] || season.participantIds[wallet] != 0) {
            revert ParticipantAlreadyRegistered();
        }

        season.registeredIds[participantId] = true;
        season.participantIds[wallet] = participantId;
        emit ParticipantRegistered(seasonId, participantId, wallet);
    }

    function closeSubmissions(uint64 seasonId) external {
        SeasonSnapshot storage season = _season(seasonId).snapshot;
        if (season.state != State.REGISTRATION_OPEN) revert InvalidState();
        uint64 deadline = season.config.submissionDeadline;
        if (block.timestamp < deadline) {
            revert SubmissionDeadlineNotReached(seasonId, uint64(block.timestamp), deadline);
        }
        season.state = State.SUBMISSIONS_CLOSED;
        emit SubmissionsClosed(seasonId, msg.sender, State.REGISTRATION_OPEN, State.SUBMISSIONS_CLOSED);
    }

    function submit(uint64 seasonId, bytes32 artifactSha256, bytes32 sourceManifestSha256) external {
        Season storage season = _season(seasonId);
        if (season.snapshot.state != State.REGISTRATION_OPEN) revert InvalidState();
        if (block.timestamp >= season.snapshot.config.submissionDeadline) revert SubmissionDeadlineReached();
        uint32 participantId = season.participantIds[msg.sender];
        if (participantId == 0) revert UnregisteredWallet();

        Participant storage participant = season.participants[participantId];
        uint8 slot = participant.slotsUsed;
        if (slot == SLOT_COUNT) revert NoFreeSlots();
        if (season.submittedArtifacts[artifactSha256]) revert DuplicateArtifact();

        season.submittedArtifacts[artifactSha256] = true;
        participant.slotsUsed = slot + 1;
        uint64 seq = ++season.submissionCount;
        participant.submissions[slot] =
            Submission(seq, artifactSha256, sourceManifestSha256, SubmissionStatus.PENDING, bytes32(0));
        emit SubmissionAccepted(
            seasonId, participantId, slot, seq, artifactSha256, sourceManifestSha256, uint64(block.number)
        );
    }

    function reviewSubmission(uint64 seasonId, uint32 participantId, uint8 slot, bool approved, bytes32 evidenceSha256)
        external
        onlyAdmin
    {
        Season storage season = _season(seasonId);
        State state = season.snapshot.state;
        if (state != State.REGISTRATION_OPEN && state != State.SUBMISSIONS_CLOSED) revert InvalidState();

        Participant storage participant = season.participants[participantId];
        if (slot >= participant.slotsUsed) revert SubmissionNotFound();
        Submission storage submission = participant.submissions[slot];
        if (submission.status != SubmissionStatus.PENDING) revert ReviewAlreadyDecided();

        SubmissionStatus status = approved ? SubmissionStatus.APPROVED : SubmissionStatus.REJECTED;
        submission.status = status;
        submission.reviewEvidenceSha256 = evidenceSha256;
        if (approved) {
            season.approvedSlots.push(uint64(participantId) * SLOT_COUNT + slot);
            if (!participant.hasApproval) {
                participant.hasApproval = true;
                ++season.approvedParticipantCount;
            }
        }
        emit SubmissionReviewed(seasonId, participantId, slot, status, evidenceSha256);
    }

    function freeze(uint64 seasonId) external onlyAdmin {
        Season storage season = _season(seasonId);
        SeasonSnapshot storage snapshot = season.snapshot;
        if (snapshot.state != State.SUBMISSIONS_CLOSED) revert InvalidState();
        if (season.approvedParticipantCount < snapshot.config.minParticipants) {
            revert InsufficientApprovedParticipants();
        }

        bytes32 roster = _rosterHash(seasonId, season);
        uint64 target = uint64(block.number) + snapshot.config.targetDistanceBlocks;
        bytes32 commitment = _seasonCommitment(seasonId, snapshot.config, roster, target);
        snapshot.rosterKeccak = roster;
        snapshot.targetBlock = target;
        snapshot.seasonCommitmentKeccak256 = commitment;
        snapshot.state = State.FROZEN;
        emit SeasonFrozen(seasonId, roster, target, commitment);
    }

    function _rosterHash(uint64 seasonId, Season storage season) private view returns (bytes32) {
        // Each key orders its approved Submission by Participant ID, then Slot.
        uint64[] memory keys = season.approvedSlots;
        for (uint256 start = keys.length / 2; start > 0; --start) {
            _siftDown(keys, start - 1, keys.length);
        }
        for (uint256 end = keys.length; end > 1; --end) {
            (keys[0], keys[end - 1]) = (keys[end - 1], keys[0]);
            _siftDown(keys, 0, end - 1);
        }

        RosterEntry[] memory entries = new RosterEntry[](keys.length);
        for (uint256 index; index < keys.length; ++index) {
            uint32 participantId = uint32(keys[index] / SLOT_COUNT);
            uint8 slot = uint8(keys[index] % SLOT_COUNT);
            Submission storage submission = season.participants[participantId].submissions[slot];
            entries[index] = RosterEntry(
                participantId,
                slot,
                submission.submissionSeq,
                submission.artifactSha256,
                submission.sourceManifestSha256
            );
        }
        return keccak256(abi.encode(ROSTER_DOMAIN, seasonId, entries));
    }

    function _siftDown(uint64[] memory keys, uint256 parent, uint256 length) private pure {
        while (parent < length / 2) {
            uint256 child = parent * 2 + 1;
            if (child + 1 < length && keys[child] < keys[child + 1]) ++child;
            if (keys[parent] >= keys[child]) return;
            (keys[parent], keys[child]) = (keys[child], keys[parent]);
            parent = child;
        }
    }

    function _seasonCommitment(uint64 seasonId, SeasonConfig storage config, bytes32 roster, uint64 target)
        private
        view
        returns (bytes32)
    {
        return keccak256(
            abi.encode(
                SEASON_DOMAIN,
                block.chainid,
                address(this),
                seasonId,
                config.mode,
                config.rulesetSha256,
                config.calibrationReportSha256,
                roster,
                config.schedulePolicySha256,
                config.baselineSetSha256,
                target
            )
        );
    }

    function finalizeSeed(uint64 seasonId) external {
        SeasonSnapshot storage season = _season(seasonId).snapshot;
        if (season.state != State.FROZEN) revert InvalidState();
        uint256 target = season.targetBlock;
        if (block.number <= target) revert SeedTargetNotPassed();
        if (block.number > target + SEED_WINDOW) revert SeedWindowExpired();
        bytes32 targetHash = blockhash(target);
        if (targetHash == bytes32(0)) revert TargetBlockHashUnavailable();

        bytes32 seed = keccak256(abi.encode(MASTER_SEED_DOMAIN, season.seasonCommitmentKeccak256, targetHash));
        uint64 height = uint64(block.number);
        season.targetBlockHash = targetHash;
        season.masterSeed = seed;
        season.seedFinalizedBlock = height;
        season.state = State.SEEDED;
        emit SeedFinalized(seasonId, targetHash, seed, height);
    }

    function startQualification(uint64 seasonId) external onlyAdmin {
        Season storage season = _season(seasonId);
        if (season.snapshot.state != State.SEEDED) revert InvalidState();
        season.stageDeadline = block.timestamp + season.snapshot.config.qualificationDuration;
        season.snapshot.state = State.QUALIFICATION;
    }

    function commitQualification(
        uint64 seasonId,
        bytes32 qualificationResultSha256,
        bytes32 finalRosterKeccak256,
        bytes32 finalMatrixSha256,
        bytes32 evidenceManifestSha256,
        string calldata uri
    ) external onlyPublisher {
        Season storage season = _season(seasonId);
        if (season.snapshot.state != State.QUALIFICATION) revert InvalidState();
        season.qualification = QualificationCommitment(
            qualificationResultSha256,
            finalRosterKeccak256,
            finalMatrixSha256,
            evidenceManifestSha256,
            uri,
            uint64(block.number),
            uint64(block.timestamp)
        );
        season.snapshot.state = State.QUALIFICATION_COMMITTED;
        emit QualificationCommitted(
            seasonId, qualificationResultSha256, finalRosterKeccak256, finalMatrixSha256, evidenceManifestSha256, uri
        );
    }

    function startFinal(uint64 seasonId) external onlyPublisher {
        Season storage season = _season(seasonId);
        if (season.snapshot.state != State.QUALIFICATION_COMMITTED) revert InvalidState();
        if (block.number < uint256(season.qualification.blockNumber) + season.snapshot.config.confirmDepth) {
            revert InsufficientConfirmations();
        }
        season.stageDeadline = block.timestamp + season.snapshot.config.finalDuration;
        season.snapshot.state = State.FINAL;
    }

    function commitResults(
        uint64 seasonId,
        bytes32 resultManifestSha256,
        bytes32 evidenceManifestSha256,
        string calldata uri
    ) external onlyPublisher {
        Season storage season = _season(seasonId);
        if (season.snapshot.state != State.FINAL) revert InvalidState();
        season.result = ResultCommitment(
            resultManifestSha256, evidenceManifestSha256, uri, uint64(block.number), uint64(block.timestamp)
        );
        season.snapshot.state = State.RESULTS_COMMITTED;
        emit ResultsCommitted(seasonId, resultManifestSha256, evidenceManifestSha256, uri);
    }

    function finalize(uint64 seasonId) external {
        Season storage season = _season(seasonId);
        if (season.snapshot.state != State.RESULTS_COMMITTED) revert InvalidState();
        if (_challengeOpen(season)) revert ChallengeWindowOpen();
        season.snapshot.state = State.FINALIZED;
        emit SeasonFinalized(seasonId);
    }

    function _challengeOpen(Season storage season) private view returns (bool) {
        return block.timestamp < uint256(season.result.committedAt) + season.snapshot.config.challengeWindow;
    }

    function cancel(uint64 seasonId, CancellationReason reason, bytes32 evidenceSha256) external {
        Season storage season = _season(seasonId);
        State state = season.snapshot.state;
        if (state == State.RESULTS_COMMITTED || state == State.FINALIZED) revert CancellationAfterResultsCommit();
        if (state == State.CANCELLED) revert InvalidState();

        if (
            reason == CancellationReason.ORGANIZER_ABORT_PRE_FREEZE
                || reason == CancellationReason.MIN_PARTICIPANTS_NOT_MET
        ) {
            if (msg.sender != admin) revert AdminRequired();
            if (state >= State.FROZEN) revert InvalidCancellationReason();
            if (
                reason == CancellationReason.MIN_PARTICIPANTS_NOT_MET
                    && (season.snapshot.config.mode != Mode.RANKED || season.approvedParticipantCount >= 3)
            ) {
                revert InvalidCancellationReason();
            }
        } else if (reason == CancellationReason.SEED_WINDOW_MISSED) {
            if (state != State.FROZEN) revert InvalidCancellationReason();
            if (block.number <= uint256(season.snapshot.targetBlock) + SEED_WINDOW) revert SeedWindowStillOpen();
        } else if (reason == CancellationReason.STAGE_TIMEOUT) {
            if (state != State.QUALIFICATION && state != State.FINAL) revert InvalidCancellationReason();
            if (block.timestamp <= season.stageDeadline) revert StageDeadlineNotPassed();
        } else if (
            reason == CancellationReason.ARTIFACT_UNAVAILABLE || reason == CancellationReason.INFRA_RETRY_EXHAUSTED
                || reason == CancellationReason.RULESET_DEFECT
        ) {
            if (msg.sender != admin) revert AdminRequired();
            if (state < State.FROZEN) revert InvalidCancellationReason();
            if (evidenceSha256 == bytes32(0)) revert CancellationEvidenceRequired();
        } else {
            revert InvalidCancellationReason();
        }
        _cancel(seasonId, season, reason, evidenceSha256);
    }

    function _cancel(uint64 seasonId, Season storage season, CancellationReason reason, bytes32 evidenceSha256)
        private
    {
        State previousState = season.snapshot.state;
        uint64 height = uint64(block.number);
        season.cancellation = Cancellation(reason, evidenceSha256, msg.sender, previousState, height);
        season.snapshot.state = State.CANCELLED;
        emit SeasonCancelled(seasonId, reason, evidenceSha256, msg.sender, previousState, height);
    }

    function recordInvalidity(uint64 seasonId, bytes32 evidenceSha256) external onlyAdmin {
        Season storage season = _season(seasonId);
        State state = season.snapshot.state;
        if (state != State.RESULTS_COMMITTED && state != State.FINALIZED) revert InvalidState();
        if (evidenceSha256 == bytes32(0)) revert InvalidityEvidenceRequired();
        if (state == State.RESULTS_COMMITTED) {
            if (!_challengeOpen(season)) revert ChallengeWindowExpired();
            _cancel(seasonId, season, CancellationReason.RESULT_INVALIDATED, evidenceSha256);
        } else {
            emit InvalidityRecorded(seasonId, season.result.resultManifestSha256, evidenceSha256);
        }
    }

    function getSubmission(uint64 seasonId, uint32 participantId, uint8 slot)
        external
        view
        returns (Submission memory)
    {
        Season storage season = _season(seasonId);
        if (slot >= SLOT_COUNT) revert SubmissionNotFound();
        return season.participants[participantId].submissions[slot];
    }

    function getQualificationCommitment(uint64 seasonId) external view returns (QualificationCommitment memory) {
        return _season(seasonId).qualification;
    }

    function getResultCommitment(uint64 seasonId) external view returns (ResultCommitment memory) {
        return _season(seasonId).result;
    }

    function getCancellation(uint64 seasonId) external view returns (Cancellation memory) {
        return _season(seasonId).cancellation;
    }
}
