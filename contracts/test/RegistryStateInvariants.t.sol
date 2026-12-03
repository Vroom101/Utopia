// SPDX-License-Identifier: MIT
pragma solidity ^0.8.26;

import {ITournamentRegistry as Registry} from "../src/ITournamentRegistry.sol";
import {RegistryFixture, Vm} from "./RegistryFixture.sol";

contract LifecycleHandler {
    Vm private constant vm = Vm(address(uint160(uint256(keccak256("hevm cheat code")))));
    bytes32 private constant EVIDENCE = bytes32(uint256(17));

    Registry private immutable registry;
    uint64 private immutable seasonId;
    address private immutable admin;
    address private immutable publisher;
    address private immutable keeper;
    uint64 private immutable submissionDeadline;

    Registry.State public expectedState;

    constructor(Registry registry_, uint64 id, address admin_, address publisher_, address keeper_, uint64 deadline) {
        registry = registry_;
        seasonId = id;
        admin = admin_;
        publisher = publisher_;
        keeper = keeper_;
        submissionDeadline = deadline;
    }

    function advance() external {
        Registry.State state = expectedState;
        if (state >= Registry.State.FINALIZED) return;
        if (state == Registry.State.REGISTRATION_OPEN) {
            vm.prank(admin);
            registry.registerParticipant(seasonId, 1, keeper);
            vm.prank(keeper);
            registry.submit(seasonId, EVIDENCE, EVIDENCE);
            vm.prank(admin);
            registry.reviewSubmission(seasonId, 1, 0, true, EVIDENCE);
            vm.warp(submissionDeadline);
        } else if (state == Registry.State.FROZEN) {
            uint256 target = registry.getSeason(seasonId).targetBlock;
            vm.roll(target + 1);
            vm.setBlockhash(target, EVIDENCE);
        } else if (state == Registry.State.QUALIFICATION_COMMITTED) {
            vm.roll(vm.getBlockNumber() + 2);
        } else if (state == Registry.State.RESULTS_COMMITTED) {
            vm.warp(vm.getBlockTimestamp() + 30);
        }

        (address caller, bytes memory data) = _transition(state);
        vm.prank(caller);
        (bool success,) = address(registry).call(data);
        require(success, "valid lifecycle transition rejected");
        expectedState = Registry.State(uint8(state) + 1);
    }

    function probeWrongState(uint8 choice) external {
        Registry.State requiredState = Registry.State(choice % uint8(Registry.State.FINALIZED));
        if (requiredState == expectedState) return;
        (address caller, bytes memory data) = _transition(requiredState);
        vm.prank(caller);
        (bool success, bytes memory revertData) = address(registry).call(data);
        require(!success && bytes4(revertData) == Registry.InvalidState.selector, "wrong-state transition");
    }

    function tryCancel(uint8 choice) external {
        // Keep most runs moving through the full lifecycle while sampling terminal cancellation.
        if (choice % 8 != 0) return;
        Registry.State previous = expectedState;
        if (previous >= Registry.State.FINALIZED) return;

        if (previous == Registry.State.RESULTS_COMMITTED) {
            vm.prank(admin);
            registry.recordInvalidity(seasonId, EVIDENCE);
        } else {
            Registry.CancellationReason reason = previous < Registry.State.FROZEN
                ? Registry.CancellationReason.ORGANIZER_ABORT_PRE_FREEZE
                : Registry.CancellationReason.RULESET_DEFECT;
            vm.prank(admin);
            registry.cancel(seasonId, reason, EVIDENCE);
        }
        expectedState = Registry.State.CANCELLED;
        require(registry.getCancellation(seasonId).previousState == previous, "wrong cancellation predecessor");
    }

    function _transition(Registry.State from) private view returns (address, bytes memory) {
        if (from == Registry.State.CREATED) return (admin, abi.encodeCall(Registry.openRegistration, (seasonId)));
        if (from == Registry.State.REGISTRATION_OPEN) {
            return (keeper, abi.encodeCall(Registry.closeSubmissions, (seasonId)));
        }
        if (from == Registry.State.SUBMISSIONS_CLOSED) return (admin, abi.encodeCall(Registry.freeze, (seasonId)));
        if (from == Registry.State.FROZEN) return (keeper, abi.encodeCall(Registry.finalizeSeed, (seasonId)));
        if (from == Registry.State.SEEDED) return (admin, abi.encodeCall(Registry.startQualification, (seasonId)));
        if (from == Registry.State.QUALIFICATION) {
            return (
                publisher,
                abi.encodeCall(
                    Registry.commitQualification, (seasonId, EVIDENCE, EVIDENCE, EVIDENCE, EVIDENCE, "qualification")
                )
            );
        }
        if (from == Registry.State.QUALIFICATION_COMMITTED) {
            return (publisher, abi.encodeCall(Registry.startFinal, (seasonId)));
        }
        if (from == Registry.State.FINAL) {
            return (publisher, abi.encodeCall(Registry.commitResults, (seasonId, EVIDENCE, EVIDENCE, "results")));
        }
        return (keeper, abi.encodeCall(Registry.finalize, (seasonId)));
    }
}

contract LifecycleInvariantTest is RegistryFixture {
    LifecycleHandler private handler;
    uint64 private seasonId;

    function setUp() public override {
        super.setUp();
        seasonId = _create(Registry.Mode.EXHIBITION, 1);
        handler = new LifecycleHandler(registry, seasonId, ADMIN, PUBLISHER, OUTSIDER, submissionDeadline);
    }

    function targetContracts() external view returns (address[] memory targets) {
        targets = new address[](1);
        targets[0] = address(handler);
    }

    function invariantSeasonFollowsLifecycleAndTerminalStates() public view {
        _state(seasonId, handler.expectedState());
    }
}

contract SlotAccountingHandler {
    Vm private constant vm = Vm(address(uint160(uint256(keccak256("hevm cheat code")))));
    bytes32 private constant SOURCE = bytes32(uint256(12));

    struct Accepted {
        bytes32 artifact;
        uint64 sequence;
        bool rejected;
    }

    Registry private immutable registry;
    uint64 private immutable seasonId;
    address private immutable admin;
    address[2] private wallets;
    Accepted[][2] private accepted;
    mapping(bytes32 => bool) private usedArtifacts;
    uint64 private nextSequence = 1;

    constructor(Registry registry_, uint64 id, address admin_, address alice, address bob) {
        registry = registry_;
        seasonId = id;
        admin = admin_;
        wallets = [alice, bob];
    }

    function submit(bool asBob, uint8 candidate, bool reject) external {
        uint8 walletIndex = asBob ? 1 : 0;
        uint8 slot = uint8(accepted[walletIndex].length);
        bytes32 artifact = bytes32(uint256(candidate % 8));
        bool hasRoom = slot < 3;
        bool fresh = !usedArtifacts[artifact];
        vm.prank(wallets[walletIndex]);
        (bool success, bytes memory revertData) =
            address(registry).call(abi.encodeCall(Registry.submit, (seasonId, artifact, SOURCE)));
        require(success == (hasRoom && fresh), "Slot or duplicate eligibility mismatch");

        if (!success) {
            if (hasRoom) require(bytes4(revertData) == Registry.DuplicateArtifact.selector, "wrong duplicate error");
            if (fresh) require(bytes4(revertData) == Registry.NoFreeSlots.selector, "wrong slot limit error");
            return;
        }

        accepted[walletIndex].push(Accepted(artifact, nextSequence++, reject));
        usedArtifacts[artifact] = true;
        if (reject) {
            vm.prank(admin);
            registry.reviewSubmission(seasonId, uint32(walletIndex) + 1, slot, false, SOURCE);
        }
    }

    function assertAccounting() external view {
        for (uint32 walletIndex; walletIndex < wallets.length; ++walletIndex) {
            for (uint8 slot; slot < 3; ++slot) {
                Registry.Submission memory actual = registry.getSubmission(seasonId, walletIndex + 1, slot);
                if (slot >= accepted[walletIndex].length) {
                    require(actual.submissionSeq == 0, "unused Slot has a sequence");
                    continue;
                }
                Accepted storage expected = accepted[walletIndex][slot];
                require(actual.submissionSeq == expected.sequence, "wrong Season-wide sequence");
                require(actual.artifactSha256 == expected.artifact, "wrong Slot artifact");
                Registry.SubmissionStatus status =
                    expected.rejected ? Registry.SubmissionStatus.REJECTED : Registry.SubmissionStatus.PENDING;
                require(actual.status == status, "wrong Slot review status");
            }
        }
    }
}

contract SlotAccountingInvariantTest is RegistryFixture {
    SlotAccountingHandler private handler;

    function setUp() public override {
        super.setUp();
        uint64 id = _registered();
        _register(id, 2, BOB);
        handler = new SlotAccountingHandler(registry, id, ADMIN, ALICE, BOB);
    }

    function targetContracts() external view returns (address[] memory targets) {
        targets = new address[](1);
        targets[0] = address(handler);
    }

    function invariantSlotsMatchAcceptedSubmissionsAcrossParticipants() public view {
        handler.assertAccounting();
    }
}
