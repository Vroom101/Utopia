// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {ITournamentRegistry as Registry} from "../src/ITournamentRegistry.sol";
import {RegistryFixture} from "./RegistryFixture.sol";

contract RegistrationTest is RegistryFixture {
    function testRegisteredWalletCanSubmit() public {
        uint64 id = _registered();
        _submit(id, ALICE, ARTIFACT);
        _submission(id, 1, 0, 1, ARTIFACT, Registry.SubmissionStatus.PENDING, bytes32(0));
    }

    function testUnregisteredWalletCannotSubmit() public {
        uint64 id = _registered();
        vm.expectRevert(abi.encodeWithSelector(Registry.UnregisteredWallet.selector));
        _submit(id, OUTSIDER, ARTIFACT);
    }

    function testAllowlistIsSeasonScoped() public {
        _registered();
        uint64 other = _open(Registry.Mode.EXHIBITION, 1);
        vm.expectRevert(abi.encodeWithSelector(Registry.UnregisteredWallet.selector));
        _submit(other, ALICE, ARTIFACT);
    }

    function testParticipantCannotReplaceRegisteredWallet() public {
        uint64 id = _registered();
        vm.expectRevert(abi.encodeWithSelector(Registry.ParticipantAlreadyRegistered.selector));
        _register(id, 1, BOB);
    }

    function testRegistrationAtDeadlineReverts() public {
        uint64 id = _open(Registry.Mode.EXHIBITION, 1);
        vm.warp(registrationDeadline);
        vm.expectRevert(abi.encodeWithSelector(Registry.RegistrationDeadlineReached.selector));
        _register(id, 1, ALICE);
    }

    function testRegistrationOneSecondBeforeDeadlineSucceeds() public {
        uint64 id = _open(Registry.Mode.EXHIBITION, 1);
        vm.warp(registrationDeadline - 1);
        _register(id, 1, ALICE);
        _submit(id, ALICE, ARTIFACT);
        _submission(id, 1, 0, 1, ARTIFACT, Registry.SubmissionStatus.PENDING, bytes32(0));
    }

    function testCannotRegisterReservedBaselineParticipantId() public {
        uint64 id = _open(Registry.Mode.EXHIBITION, 1);
        vm.expectRevert(abi.encodeWithSelector(Registry.ReservedParticipantId.selector));
        _register(id, 0, ALICE);
    }

    function testSubmissionJustBeforeDeadlineSucceeds() public {
        uint64 id = _registered();
        vm.warp(submissionDeadline - 1);
        _submit(id, ALICE, ARTIFACT);
        _submission(id, 1, 0, 1, ARTIFACT, Registry.SubmissionStatus.PENDING, bytes32(0));
    }

    function testSubmissionAtDeadlineRevertsWhileOpen() public {
        uint64 id = _registered();
        vm.warp(submissionDeadline);
        vm.expectRevert(abi.encodeWithSelector(Registry.SubmissionDeadlineReached.selector));
        _submit(id, ALICE, ARTIFACT);
    }

    function testSubmissionOneSecondAfterDeadlineRevertsWhileOpen() public {
        uint64 id = _registered();
        vm.warp(submissionDeadline + 1);
        vm.expectRevert(abi.encodeWithSelector(Registry.SubmissionDeadlineReached.selector));
        _submit(id, ALICE, ARTIFACT);
    }

    function testOutsiderCannotCloseBeforeDeadline() public {
        uint64 id = _registered();
        _assertEarlyCloseReverts(id, OUTSIDER);
    }

    function testOutsiderCanCloseAtDeadline() public {
        uint64 id = _registered();
        vm.warp(submissionDeadline);
        _assertSubmissionClose(id, OUTSIDER);
    }

    function testOutsiderCanCloseOneSecondAfterDeadline() public {
        uint64 id = _registered();
        vm.warp(submissionDeadline + 1);
        _assertSubmissionClose(id, OUTSIDER);
    }

    function testAdminCannotCloseBeforeDeadlineButCanCancel() public {
        uint64 id = _registered();
        _assertEarlyCloseReverts(id, ADMIN);
        vm.prank(ADMIN);
        registry.cancel(id, Registry.CancellationReason.ORGANIZER_ABORT_PRE_FREEZE, bytes32(0));
        _state(id, Registry.State.CANCELLED);
    }

    function testAdminCanCloseAtDeadline() public {
        uint64 id = _registered();
        vm.warp(submissionDeadline);
        _assertSubmissionClose(id, ADMIN);
    }

    function _assertEarlyCloseReverts(uint64 id, address caller) internal {
        uint64 timestamp = submissionDeadline - 1;
        vm.warp(timestamp);
        vm.prank(caller);
        vm.expectRevert(
            abi.encodeWithSignature("SubmissionDeadlineNotReached(uint64,uint64,uint64)", id, timestamp, submissionDeadline)
        );
        registry.closeSubmissions(id);
        _state(id, Registry.State.REGISTRATION_OPEN);
    }

    function _assertSubmissionClose(uint64 id, address caller) internal {
        vm.expectEmit(true, true, false, true, address(registry));
        emit Registry.SubmissionsClosed(id, caller, Registry.State.REGISTRATION_OPEN, Registry.State.SUBMISSIONS_CLOSED);
        vm.prank(caller);
        registry.closeSubmissions(id);
        _state(id, Registry.State.SUBMISSIONS_CLOSED);
    }

    function testRejectedSubmissionStillConsumesSlot() public {
        uint64 id = _registered();
        _submit(id, ALICE, ARTIFACT);
        _review(id, 1, 0, false);
        bytes32 next = bytes32(uint256(101));
        _submit(id, ALICE, next);
        _submission(id, 1, 1, 2, next, Registry.SubmissionStatus.PENDING, bytes32(0));
    }

    function testFourthDistinctSubmissionReverts() public {
        uint64 id = _registered();
        _register(id, 2, BOB);
        for (uint8 slot; slot < 3; ++slot) {
            bytes32 digest = bytes32(uint256(101) + slot);
            _submit(id, ALICE, digest);
            _submission(id, 1, slot, uint64(slot) + 1, digest, Registry.SubmissionStatus.PENDING, bytes32(0));
        }
        vm.expectRevert(abi.encodeWithSelector(Registry.NoFreeSlots.selector));
        _submit(id, ALICE, bytes32(uint256(104)));
        _submit(id, BOB, bytes32(uint256(104)));
        _submission(id, 2, 0, 4, bytes32(uint256(104)), Registry.SubmissionStatus.PENDING, bytes32(0));
    }

    function testDuplicateArtifactAcrossParticipantsReverts() public {
        uint64 id = _registered();
        _register(id, 2, BOB);
        _submit(id, ALICE, ARTIFACT);
        vm.expectRevert(abi.encodeWithSelector(Registry.DuplicateArtifact.selector));
        _submit(id, BOB, ARTIFACT);
    }

    function testSubmissionSequenceIsSeasonWide() public {
        uint64 id = _registered();
        _register(id, 2, BOB);
        _submit(id, ALICE, ARTIFACT);
        bytes32 second = bytes32(uint256(101));
        _submit(id, BOB, second);
        _submission(id, 2, 0, 2, second, Registry.SubmissionStatus.PENDING, bytes32(0));
    }

    function testCannotReviewUnconsumedSlot() public {
        uint64 id = _registered();
        _submit(id, ALICE, ARTIFACT);
        vm.expectRevert(abi.encodeWithSelector(Registry.SubmissionNotFound.selector));
        _review(id, 1, 1, true);
    }

    function testFuzzReviewDecisionAndEvidenceAreImmutable(bool approved, bool secondDecision) public {
        uint64 id = _registered();
        _submit(id, ALICE, ARTIFACT);
        _review(id, 1, 0, approved);
        Registry.SubmissionStatus expected =
            approved ? Registry.SubmissionStatus.APPROVED : Registry.SubmissionStatus.REJECTED;
        _submission(id, 1, 0, 1, ARTIFACT, expected, REVIEW_EVIDENCE);

        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.ReviewAlreadyDecided.selector));
        registry.reviewSubmission(id, 1, 0, secondDecision, DEFECT_EVIDENCE);
        _submission(id, 1, 0, 1, ARTIFACT, expected, REVIEW_EVIDENCE);
    }
}
