// SPDX-License-Identifier: MIT
pragma solidity ^0.8.26;

import {ITournamentRegistry as Registry} from "../src/ITournamentRegistry.sol";
import {RegistryFixture} from "./RegistryFixture.sol";

contract RegistryFuzzTest is RegistryFixture {
    function testFuzzSubmissionAndCloseShareDeadline(uint32 window, uint8 boundary, address caller, bool asAdmin)
        public
    {
        submissionDeadline += window;
        uint64 id = _registered();
        uint8 offset = boundary % 3;
        uint64 timestamp = submissionDeadline - 1 + offset;
        address closer = asAdmin ? ADMIN : caller;
        vm.warp(timestamp);

        if (offset == 0) {
            _submit(id, ALICE, ARTIFACT);
            _submission(id, 1, 0, 1, ARTIFACT, Registry.SubmissionStatus.PENDING, bytes32(0));
            vm.prank(closer);
            vm.expectRevert(
                abi.encodeWithSelector(
                    Registry.SubmissionDeadlineNotReached.selector, id, timestamp, submissionDeadline
                )
            );
            registry.closeSubmissions(id);
            _state(id, Registry.State.REGISTRATION_OPEN);
        } else {
            vm.expectRevert(abi.encodeWithSelector(Registry.SubmissionDeadlineReached.selector));
            _submit(id, ALICE, ARTIFACT);
            vm.prank(closer);
            registry.closeSubmissions(id);
            _state(id, Registry.State.SUBMISSIONS_CLOSED);
            require(registry.getSubmission(id, 1, 0).submissionSeq == 0, "late submission consumed a Slot");
        }
    }

    function testFuzzDuplicateAndFullSlotRejectionsLeaveSequenceUnchanged(bytes32 first, bool firstApproved) public {
        uint64 id = _registered();
        _register(id, 2, BOB);
        _submit(id, ALICE, first);
        _review(id, 1, 0, firstApproved);
        vm.expectRevert(abi.encodeWithSelector(Registry.DuplicateArtifact.selector));
        _submit(id, BOB, first);

        bytes32 second = first ^ bytes32(uint256(1));
        bytes32 third = first ^ bytes32(uint256(2));
        bytes32 fourth = first ^ bytes32(uint256(3));
        _submit(id, ALICE, second);
        _submit(id, ALICE, third);
        vm.expectRevert(abi.encodeWithSelector(Registry.NoFreeSlots.selector));
        _submit(id, ALICE, fourth);
        _submit(id, BOB, fourth);

        _submission(id, 1, 1, 2, second, Registry.SubmissionStatus.PENDING, bytes32(0));
        _submission(id, 1, 2, 3, third, Registry.SubmissionStatus.PENDING, bytes32(0));
        _submission(id, 2, 0, 4, fourth, Registry.SubmissionStatus.PENDING, bytes32(0));
        require(registry.getSubmission(id, 2, 1).submissionSeq == 0, "duplicate consumed a Slot");
    }
}
