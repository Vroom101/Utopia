// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {ITournamentRegistry as Registry} from "../src/ITournamentRegistry.sol";
import {RegistryFixture, Vm} from "./RegistryFixture.sol";

contract SubmissionHandler {
    Vm private constant vm = Vm(address(uint160(uint256(keccak256("hevm cheat code")))));
    Registry private immutable registry;
    uint64 private immutable seasonId;
    address private immutable admin;
    address private immutable participant;
    bytes32 private immutable source;

    uint256 private nextDigest = 1000;
    bytes32[] public accepted;
    bool public rejectedAvailableSlot;
    bool public wrongSlotLimitError;
    bool public reviewRuleBroken;

    constructor(
        Registry registry_,
        uint64 seasonId_,
        address admin_,
        address participant_,
        bytes32 source_,
        bytes32 firstArtifact
    ) {
        registry = registry_;
        seasonId = seasonId_;
        admin = admin_;
        participant = participant_;
        source = source_;
        accepted.push(firstArtifact);
    }

    function submitDistinctArtifact() external {
        bytes32 digest = bytes32(nextDigest++);
        bool hasRoom = accepted.length < 3;
        vm.prank(participant);
        (bool success, bytes memory revertData) =
            address(registry).call(abi.encodeCall(Registry.submit, (seasonId, digest, source)));
        if (success) accepted.push(digest);
        if (!success && hasRoom) rejectedAvailableSlot = true;
        if (!success && !hasRoom) {
            bytes memory expected = abi.encodeWithSelector(Registry.NoFreeSlots.selector);
            if (keccak256(revertData) != keccak256(expected)) wrongSlotLimitError = true;
        }
    }

    function attemptToRewriteReview(bool approved) external {
        vm.prank(admin);
        (bool success, bytes memory revertData) = address(registry).call(
            abi.encodeCall(Registry.reviewSubmission, (seasonId, uint32(1), uint8(0), approved, bytes32(uint256(777))))
        );
        bytes memory expected = abi.encodeWithSelector(Registry.ReviewAlreadyDecided.selector);
        if (success || keccak256(revertData) != keccak256(expected)) reviewRuleBroken = true;
    }

    function acceptedCount() external view returns (uint256) {
        return accepted.length;
    }
}

contract SubmissionInvariantTest is RegistryFixture {
    struct FuzzSelector {
        address addr;
        bytes4[] selectors;
    }

    SubmissionHandler private handler;
    uint64 private seasonId;

    function setUp() public override {
        super.setUp();
        seasonId = _registered();
        _submit(seasonId, ALICE, ARTIFACT);
        _review(seasonId, 1, 0, false);
        handler = new SubmissionHandler(registry, seasonId, ADMIN, ALICE, SOURCE, ARTIFACT);
    }

    // Foundry discovers this target getter by ABI, so the suite needs no forge-std dependency.
    function targetSelectors() external view returns (FuzzSelector[] memory targets) {
        targets = new FuzzSelector[](1);
        bytes4[] memory selectors = new bytes4[](2);
        selectors[0] = SubmissionHandler.submitDistinctArtifact.selector;
        selectors[1] = SubmissionHandler.attemptToRewriteReview.selector;
        targets[0] = FuzzSelector(address(handler), selectors);
    }

    function targetContracts() external view returns (address[] memory targets) {
        targets = new address[](1);
        targets[0] = address(handler);
    }

    function invariantOnlyThreeSlotsAreConsumedInOrder() public view {
        uint256 count = handler.acceptedCount();
        require(count <= 3, "more than three submissions accepted");
        require(!handler.rejectedAvailableSlot(), "available slot rejected");
        require(!handler.wrongSlotLimitError(), "full slot rejection must be NoFreeSlots");
        for (uint8 slot; slot < count; ++slot) {
            Registry.Submission memory submission = registry.getSubmission(seasonId, 1, slot);
            require(submission.submissionSeq == uint64(slot) + 1, "sequence changed");
            require(submission.artifactSha256 == handler.accepted(slot), "slot changed");
        }
    }

    function invariantTerminalReviewSurvivesLaterActions() public view {
        require(!handler.reviewRuleBroken(), "terminal review must reject with ReviewAlreadyDecided");
        _submission(seasonId, 1, 0, 1, ARTIFACT, Registry.SubmissionStatus.REJECTED, REVIEW_EVIDENCE);
    }
}
