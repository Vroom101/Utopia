// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {ITournamentRegistry as Registry} from "../src/ITournamentRegistry.sol";
import {RegistryFixture} from "./RegistryFixture.sol";

contract FreezeTest is RegistryFixture {
    function testTargetDistanceBelowMinimumReverts() public {
        Registry.SeasonConfig memory config = _config(Registry.Mode.EXHIBITION, 1);
        config.targetDistanceBlocks = DISTANCE - 1;
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.TargetDistanceBelowMinimum.selector));
        registry.createSeason(config);
    }

    function testRankedConfigRequiresMinimumOfThree() public {
        Registry.SeasonConfig memory config = _config(Registry.Mode.RANKED, 2);
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.InvalidMinimumParticipants.selector));
        registry.createSeason(config);
    }

    function testRankedMinimumCountsDistinctApprovedParticipants() public {
        uint64 id = _open(Registry.Mode.RANKED, 3);
        _register(id, 1, ALICE);
        _register(id, 2, BOB);
        _register(id, 3, CAROL);
        _submit(id, ALICE, ARTIFACT);
        _submit(id, ALICE, bytes32(uint256(101)));
        _submit(id, BOB, bytes32(uint256(102)));
        _submit(id, CAROL, bytes32(uint256(103)));
        _review(id, 1, 0, true);
        _review(id, 1, 1, true);
        _review(id, 2, 0, true);
        _close(id);

        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.InsufficientApprovedParticipants.selector));
        registry.freeze(id);
    }

    function testRankedFreezeHonorsConfiguredMinimumAboveThree() public {
        uint64 id = _open(Registry.Mode.RANKED, 4);
        _register(id, 1, ALICE);
        _register(id, 2, BOB);
        _register(id, 3, CAROL);
        _submit(id, ALICE, ARTIFACT);
        _submit(id, BOB, bytes32(uint256(101)));
        _submit(id, CAROL, bytes32(uint256(102)));
        _review(id, 1, 0, true);
        _review(id, 2, 0, true);
        _review(id, 3, 0, true);
        _close(id);

        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.InsufficientApprovedParticipants.selector));
        registry.freeze(id);
    }

    function testFrozenRosterCommitsApprovedEntriesInParticipantAndSlotOrder() public {
        uint64 id = _open(Registry.Mode.RANKED, 3);
        bytes32 bobFirst = bytes32(uint256(101));
        bytes32 aliceSecond = bytes32(uint256(102));
        bytes32 carolFirst = bytes32(uint256(103));
        _register(id, 2, BOB);
        _register(id, 3, CAROL);
        _register(id, 1, ALICE);
        _submit(id, BOB, bobFirst);
        _submit(id, ALICE, ARTIFACT);
        _submit(id, ALICE, aliceSecond);
        _submit(id, CAROL, carolFirst);
        _submit(id, CAROL, bytes32(uint256(104))); // Pending.
        _submit(id, CAROL, bytes32(uint256(105))); // Rejected.
        _review(id, 3, 2, false);
        _review(id, 3, 0, true);
        _review(id, 1, 1, true);
        _review(id, 1, 0, true);
        _review(id, 2, 0, true);
        _close(id);
        _freeze(id);

        Registry.RosterEntry[] memory expected = new Registry.RosterEntry[](4);
        expected[0] = Registry.RosterEntry(1, 0, 2, ARTIFACT, SOURCE);
        expected[1] = Registry.RosterEntry(1, 1, 3, aliceSecond, SOURCE);
        expected[2] = Registry.RosterEntry(2, 0, 1, bobFirst, SOURCE);
        expected[3] = Registry.RosterEntry(3, 0, 4, carolFirst, SOURCE);
        bytes32 roster = keccak256(abi.encode(keccak256("AGENTCAPITAL_ROSTER_V1"), id, expected));
        require(registry.getSeason(id).rosterKeccak == roster, "wrong frozen roster");
    }

    function testPendingSubmissionCannotBeApprovedAfterFreeze() public {
        uint64 id = _registered();
        _submit(id, ALICE, ARTIFACT);
        _submit(id, ALICE, bytes32(uint256(101)));
        _review(id, 1, 0, true);
        _close(id);
        _freeze(id);

        vm.expectRevert(abi.encodeWithSelector(Registry.InvalidState.selector));
        _review(id, 1, 1, true);
    }

    function testExhibitionCanFreezeWithOneApprovedParticipant() public {
        _frozen();
    }
}

contract SeedTest is RegistryFixture {
    function _expectedCommitment(uint64 id, uint64 target) internal view returns (bytes32) {
        Registry.RosterEntry[] memory entries = new Registry.RosterEntry[](1);
        entries[0] = Registry.RosterEntry(1, 0, 1, ARTIFACT, SOURCE);
        bytes32 roster = keccak256(abi.encode(keccak256("AGENTCAPITAL_ROSTER_V1"), id, entries));
        return keccak256(abi.encode(
            keccak256("AGENTCAPITAL_SEASON_V1"),
            block.chainid,
            address(registry),
            id,
            uint8(1), // Exhibition, per Schemas §1.
            RULESET,
            CALIBRATION,
            roster,
            SCHEDULE_POLICY,
            BASELINES,
            target
        ));
    }

    function testFreezeAnnouncesFutureTargetBlock() public {
        (uint64 id, uint64 target) = _frozen();
        require(registry.getSeason(id).targetBlock == target, "wrong future target block");
    }

    function testSeasonCommitmentBindsFrozenInputs() public {
        (uint64 id, uint64 target) = _frozen();
        require(
            registry.getSeason(id).seasonCommitmentKeccak256 == _expectedCommitment(id, target),
            "wrong Season commitment"
        );
    }

    function testCannotFinalizeSeedDuringTargetBlock() public {
        (uint64 id, uint64 target) = _frozen();
        vm.roll(target);
        vm.prank(OUTSIDER);
        vm.expectRevert(abi.encodeWithSelector(Registry.SeedTargetNotPassed.selector));
        registry.finalizeSeed(id);
    }

    function testCannotFinalizeSeedWithZeroBlockHash() public {
        (uint64 id, uint64 target) = _frozen();
        vm.roll(uint256(target) + 1);
        vm.setBlockhash(target, bytes32(0));
        vm.prank(OUTSIDER);
        vm.expectRevert(abi.encodeWithSelector(Registry.TargetBlockHashUnavailable.selector));
        registry.finalizeSeed(id);
    }

    function testPermissionlessSeedFinalizationAtFirstReadableBlock() public {
        (uint64 id, uint64 target) = _frozen();
        _assertSeedAtHeight(id, target, target + 1);
    }

    function testFuzzSeedUsesTargetBlockHashAcrossWindow(uint8 offsetMinusOne) public {
        (uint64 id, uint64 target) = _frozen();
        uint64 height = target + uint64(offsetMinusOne) + 1;
        _assertSeedAtHeight(id, target, height);
    }

    function testSeedCanBeFinalizedAtLastReadableBlock() public {
        (uint64 id, uint64 target) = _frozen();
        _assertSeedAtHeight(id, target, target + SEED_WINDOW);
    }

    function _assertSeedAtHeight(uint64 id, uint64 target, uint64 height) internal {
        vm.roll(height);
        vm.setBlockhash(target, TARGET_HASH);
        if (height > target + 1) {
            vm.setBlockhash(height - 1, bytes32(uint256(999)));
        }
        vm.prank(OUTSIDER);
        registry.finalizeSeed(id);
        _state(id, Registry.State.SEEDED);

        bytes32 expected = keccak256(
            abi.encode(keccak256("AGENTCAPITAL_MASTER_SEED_V1"), _expectedCommitment(id, target), TARGET_HASH)
        );
        Registry.SeasonSnapshot memory season = registry.getSeason(id);
        require(season.masterSeed == expected, "wrong master seed");
        require(season.targetBlockHash == TARGET_HASH, "wrong stored block hash");
        require(season.seedFinalizedBlock == height, "wrong seed finalization block");
    }

    function testSeedCannotBeFinalizedAfterWindow() public {
        (uint64 id, uint64 target) = _frozen();
        vm.roll(target + SEED_WINDOW + 1);
        vm.prank(OUTSIDER);
        vm.expectRevert(abi.encodeWithSelector(Registry.SeedWindowExpired.selector));
        registry.finalizeSeed(id);
    }
}
