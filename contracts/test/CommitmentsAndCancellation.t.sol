// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {ITournamentRegistry as Registry} from "../src/ITournamentRegistry.sol";
import {RegistryFixture, Vm} from "./RegistryFixture.sol";

contract CommitmentTest is RegistryFixture {
    function testQualificationCommitmentStoresPublisherPayload() public {
        uint64 id = _qualification();
        uint256 height = vm.getBlockNumber();
        uint256 timestamp = vm.getBlockTimestamp();
        _commitQualification(id);
        Registry.QualificationCommitment memory commitment = registry.getQualificationCommitment(id);
        require(commitment.qualificationResultSha256 == QUALIFICATION_RESULT, "wrong Qualification result");
        require(commitment.finalRosterKeccak256 == FINAL_ROSTER, "wrong Final roster");
        require(commitment.finalMatrixSha256 == FINAL_MATRIX, "wrong Final matrix");
        require(commitment.evidenceManifestSha256 == QUALIFICATION_EVIDENCE, "wrong Qualification evidence");
        require(keccak256(bytes(commitment.uri)) == keccak256(bytes(QUALIFICATION_URI)), "wrong Qualification URI");
        require(commitment.blockNumber == height, "wrong Qualification commit block");
        require(commitment.committedAt == timestamp, "wrong Qualification commit timestamp");
    }

    function testQualificationCommitmentCannotBeOverwritten() public {
        uint64 id = _qualification();
        _commitQualification(id);
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.InvalidState.selector));
        registry.commitQualification(id, DEFECT_EVIDENCE, RESULT, RESULT, RESULT_EVIDENCE, RESULT_URI);
    }

    function testFinalCannotStartBeforeConfirmationDepth() public {
        uint64 id = _qualification();
        _commitQualification(id);
        vm.warp(vm.getBlockTimestamp() + CONFIRM_DEPTH);
        vm.roll(vm.getBlockNumber() + CONFIRM_DEPTH - 1);
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.InsufficientConfirmations.selector));
        registry.startFinal(id);
    }

    function testFinalCanStartAtConfirmationDepth() public {
        uint64 id = _qualification();
        _commitQualification(id);
        vm.roll(vm.getBlockNumber() + CONFIRM_DEPTH);
        vm.prank(PUBLISHER);
        registry.startFinal(id);
        _state(id, Registry.State.FINAL);
    }

    function testResultsCommitmentStoresPublisherPayload() public {
        uint64 id = _finalStage();
        uint256 height = vm.getBlockNumber();
        uint256 timestamp = vm.getBlockTimestamp();
        _commitResults(id);
        _result(id);
        Registry.ResultCommitment memory commitment = registry.getResultCommitment(id);
        require(commitment.blockNumber == height, "wrong results commit block");
        require(commitment.committedAt == timestamp, "wrong results commit timestamp");
    }

    function testResultsCommitmentCannotBeOverwritten() public {
        uint64 id = _results();
        _result(id);
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.InvalidState.selector));
        registry.commitResults(id, DEFECT_EVIDENCE, QUALIFICATION_EVIDENCE, QUALIFICATION_URI);
    }

    function testCannotFinalizeResultsBeforeChallengeWindowElapses() public {
        uint64 id = _results();
        vm.roll(vm.getBlockNumber() + CHALLENGE_WINDOW);
        vm.warp(vm.getBlockTimestamp() + CHALLENGE_WINDOW - 1);
        vm.prank(OUTSIDER);
        vm.expectRevert(abi.encodeWithSelector(Registry.ChallengeWindowOpen.selector));
        registry.finalize(id);
    }

    function testOutsiderCanFinalizeResultsAtChallengeDeadline() public {
        uint64 id = _results();
        vm.warp(vm.getBlockTimestamp() + CHALLENGE_WINDOW);
        vm.prank(OUTSIDER);
        registry.finalize(id);
        _state(id, Registry.State.FINALIZED);
    }
}

contract CancellationTest is RegistryFixture {
    function testAdminCanAbortBeforeFreeze() public {
        uint64 id = _registered();
        _cancel(id, ADMIN, Registry.CancellationReason.ORGANIZER_ABORT_PRE_FREEZE, bytes32(0));
        _cancellation(id, ADMIN, Registry.CancellationReason.ORGANIZER_ABORT_PRE_FREEZE,
            Registry.State.REGISTRATION_OPEN, bytes32(0));
    }

    function testAdminCanCancelRankedSeasonBelowMinimum() public {
        uint64 id = _open(Registry.Mode.RANKED, 3);
        _close(id);
        _cancel(id, ADMIN, Registry.CancellationReason.MIN_PARTICIPANTS_NOT_MET, bytes32(0));
        _cancellation(id, ADMIN, Registry.CancellationReason.MIN_PARTICIPANTS_NOT_MET,
            Registry.State.SUBMISSIONS_CLOSED, bytes32(0));
    }

    function testCancelledSeasonCannotReopen() public {
        uint64 id = _registered();
        _cancel(id, ADMIN, Registry.CancellationReason.ORGANIZER_ABORT_PRE_FREEZE, bytes32(0));
        _state(id, Registry.State.CANCELLED);
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.InvalidState.selector));
        registry.openRegistration(id);
    }

    function testCannotCancelForMissedSeedWhileHashStillReadable() public {
        (uint64 id, uint64 target) = _frozen();
        vm.roll(target + SEED_WINDOW);
        vm.setBlockhash(target, TARGET_HASH);
        vm.expectRevert(abi.encodeWithSelector(Registry.SeedWindowStillOpen.selector));
        _cancel(id, OUTSIDER, Registry.CancellationReason.SEED_WINDOW_MISSED, bytes32(0));
    }

    function testOutsiderCanCancelAtFirstBlockOutsideSeedWindow() public {
        (uint64 id, uint64 target) = _frozen();
        vm.roll(target + SEED_WINDOW + 1);
        _cancel(id, OUTSIDER, Registry.CancellationReason.SEED_WINDOW_MISSED, bytes32(0));
        _cancellation(id, OUTSIDER, Registry.CancellationReason.SEED_WINDOW_MISSED, Registry.State.FROZEN, bytes32(0));
    }

    function testAdminCannotAbortWithoutCauseAfterFreeze() public {
        (uint64 id,) = _frozen();
        vm.expectRevert(abi.encodeWithSelector(Registry.InvalidCancellationReason.selector));
        _cancel(id, ADMIN, Registry.CancellationReason.ORGANIZER_ABORT_PRE_FREEZE, bytes32(0));
    }

    function testFrozenSeasonCancellationRequiresEvidence() public {
        (uint64 id,) = _frozen();
        vm.expectRevert(abi.encodeWithSelector(Registry.CancellationEvidenceRequired.selector));
        _cancel(id, ADMIN, Registry.CancellationReason.ARTIFACT_UNAVAILABLE, bytes32(0));
    }

    function testAdminCanCancelFrozenSeasonForArtifactDefect() public {
        (uint64 id,) = _frozen();
        _cancel(id, ADMIN, Registry.CancellationReason.ARTIFACT_UNAVAILABLE, DEFECT_EVIDENCE);
        _cancellation(id, ADMIN, Registry.CancellationReason.ARTIFACT_UNAVAILABLE, Registry.State.FROZEN, DEFECT_EVIDENCE);
    }

    function testOutsiderCannotCancelBeforeQualificationDeadline() public {
        uint64 id = _qualification();
        vm.warp(vm.getBlockTimestamp() + QUALIFICATION_DURATION - 1);
        vm.expectRevert(abi.encodeWithSelector(Registry.StageDeadlineNotPassed.selector));
        _cancel(id, OUTSIDER, Registry.CancellationReason.STAGE_TIMEOUT, bytes32(0));
    }

    function testOutsiderCannotCancelExactlyAtQualificationDeadline() public {
        uint64 id = _qualification();
        vm.warp(vm.getBlockTimestamp() + QUALIFICATION_DURATION);
        vm.roll(vm.getBlockNumber() + QUALIFICATION_DURATION + 1);
        vm.expectRevert(abi.encodeWithSelector(Registry.StageDeadlineNotPassed.selector));
        _cancel(id, OUTSIDER, Registry.CancellationReason.STAGE_TIMEOUT, bytes32(0));
    }

    function testOutsiderCanCancelAfterQualificationDeadline() public {
        uint64 id = _qualification();
        vm.warp(vm.getBlockTimestamp() + QUALIFICATION_DURATION + 1);
        _cancel(id, OUTSIDER, Registry.CancellationReason.STAGE_TIMEOUT, bytes32(0));
        _cancellation(id, OUTSIDER, Registry.CancellationReason.STAGE_TIMEOUT, Registry.State.QUALIFICATION, bytes32(0));
    }

    function testOutsiderCanCancelAfterFinalDeadline() public {
        uint64 id = _finalStage();
        vm.warp(vm.getBlockTimestamp() + FINAL_DURATION + 1);
        _cancel(id, OUTSIDER, Registry.CancellationReason.STAGE_TIMEOUT, bytes32(0));
        _cancellation(id, OUTSIDER, Registry.CancellationReason.STAGE_TIMEOUT, Registry.State.FINAL, bytes32(0));
    }

    function testOutsiderCannotCancelExactlyAtFinalDeadline() public {
        uint64 id = _finalStage();
        vm.warp(vm.getBlockTimestamp() + FINAL_DURATION);
        vm.roll(vm.getBlockNumber() + FINAL_DURATION + 1);
        vm.expectRevert(abi.encodeWithSelector(Registry.StageDeadlineNotPassed.selector));
        _cancel(id, OUTSIDER, Registry.CancellationReason.STAGE_TIMEOUT, bytes32(0));
    }

    function testOrdinaryCancellationCannotReplaceCommittedResults() public {
        uint64 id = _results();
        vm.expectRevert(abi.encodeWithSelector(Registry.CancellationAfterResultsCommit.selector));
        _cancel(id, ADMIN, Registry.CancellationReason.RULESET_DEFECT, DEFECT_EVIDENCE);
    }

    function testGenericCancelCannotInvalidateCommittedResults() public {
        uint64 id = _results();
        vm.expectRevert(abi.encodeWithSelector(Registry.CancellationAfterResultsCommit.selector));
        _cancel(id, ADMIN, Registry.CancellationReason.RESULT_INVALIDATED, DEFECT_EVIDENCE);
    }

    function _cancel(uint64 id, address actor, Registry.CancellationReason reason, bytes32 evidence) internal {
        vm.prank(actor);
        registry.cancel(id, reason, evidence);
    }

    function _cancellation(
        uint64 id, address caller, Registry.CancellationReason reason, Registry.State previousState, bytes32 evidence
    ) internal view {
        _state(id, Registry.State.CANCELLED);
        Registry.Cancellation memory cancellation = registry.getCancellation(id);
        require(cancellation.caller == caller && cancellation.reason == reason, "wrong cancellation authority or reason");
        require(cancellation.previousState == previousState, "wrong cancellation source state");
        require(cancellation.evidenceSha256 == evidence, "wrong cancellation evidence");
        require(cancellation.cancelBlock == vm.getBlockNumber(), "wrong cancellation block");
    }
}

contract InvalidityTest is RegistryFixture {
    function testInvalidityRequiresEvidence() public {
        uint64 id = _results();
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.InvalidityEvidenceRequired.selector));
        registry.recordInvalidity(id, bytes32(0));
    }

    function testInvalidityDuringChallengeWindowCancelsSeason() public {
        uint64 id = _results();
        vm.warp(vm.getBlockTimestamp() + CHALLENGE_WINDOW - 1);
        vm.prank(ADMIN);
        registry.recordInvalidity(id, DEFECT_EVIDENCE);
        _state(id, Registry.State.CANCELLED);
        Registry.Cancellation memory cancellation = registry.getCancellation(id);
        require(cancellation.reason == Registry.CancellationReason.RESULT_INVALIDATED, "wrong invalidation reason");
        require(cancellation.evidenceSha256 == DEFECT_EVIDENCE, "wrong invalidation evidence");
    }

    function testChallengeInvalidationPreservesResultsCommitment() public {
        uint64 id = _results();
        vm.prank(ADMIN);
        registry.recordInvalidity(id, DEFECT_EVIDENCE);
        _result(id);
    }

    function testCannotInvalidateAtChallengeDeadlineBeforeFinalization() public {
        uint64 id = _results();
        vm.warp(vm.getBlockTimestamp() + CHALLENGE_WINDOW);
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.ChallengeWindowExpired.selector));
        registry.recordInvalidity(id, DEFECT_EVIDENCE);
    }

    function testPostFinalizationInvalidityIsEventOnly() public {
        uint64 id = _results();
        vm.warp(vm.getBlockTimestamp() + CHALLENGE_WINDOW);
        vm.prank(OUTSIDER);
        registry.finalize(id);
        _state(id, Registry.State.FINALIZED);
        bytes32 previousSeason = keccak256(abi.encode(registry.getSeason(id)));
        bytes32 previousResult = keccak256(abi.encode(registry.getResultCommitment(id)));
        bytes32 previousCancellation = keccak256(abi.encode(registry.getCancellation(id)));

        vm.recordLogs();
        vm.prank(ADMIN);
        registry.recordInvalidity(id, DEFECT_EVIDENCE);
        Vm.Log[] memory logs = vm.getRecordedLogs();

        require(logs.length == 1, "expected one invalidity log");
        require(logs[0].emitter == address(registry), "wrong invalidity emitter");
        require(logs[0].topics.length == 2, "wrong invalidity topics");
        require(logs[0].topics[0] == keccak256("InvalidityRecorded(uint64,bytes32,bytes32)"), "wrong event");
        require(logs[0].topics[1] == bytes32(uint256(id)), "wrong invalidated Season");
        require(keccak256(logs[0].data) == keccak256(abi.encode(RESULT, DEFECT_EVIDENCE)), "wrong invalidity data");
        require(keccak256(abi.encode(registry.getSeason(id))) == previousSeason, "Season mutated");
        require(keccak256(abi.encode(registry.getResultCommitment(id))) == previousResult, "result mutated");
        require(keccak256(abi.encode(registry.getCancellation(id))) == previousCancellation, "cancellation mutated");
    }

    function testExhibitionModeSurvivesFinalization() public {
        uint64 id = _results();
        vm.warp(vm.getBlockTimestamp() + CHALLENGE_WINDOW);
        vm.prank(OUTSIDER);
        registry.finalize(id);
        _state(id, Registry.State.FINALIZED);
        require(registry.getSeason(id).config.mode == Registry.Mode.EXHIBITION, "Exhibition mode changed");
    }
}
