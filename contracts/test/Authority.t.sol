// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {ITournamentRegistry as Registry} from "../src/ITournamentRegistry.sol";
import {RegistryFixture} from "./RegistryFixture.sol";

contract AuthorityTest is RegistryFixture {
    function testPublisherCannotCreateSeason() public {
        Registry.SeasonConfig memory config = _config(Registry.Mode.EXHIBITION, 1);
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.createSeason(config);
    }

    function testPublisherCannotOpenRegistration() public {
        uint64 id = _create(Registry.Mode.EXHIBITION, 1);
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.openRegistration(id);
    }

    function testOutsiderCannotRegisterParticipant() public {
        uint64 id = _open(Registry.Mode.EXHIBITION, 1);
        vm.prank(OUTSIDER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.registerParticipant(id, 1, ALICE);
    }

    function testPublisherCannotReviewSubmission() public {
        uint64 id = _registered();
        _submit(id, ALICE, ARTIFACT);
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.reviewSubmission(id, 1, 0, true, REVIEW_EVIDENCE);
    }

    function testPublisherCannotFreezeSeason() public {
        uint64 id = _closed();
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.freeze(id);
    }

    function testPublisherCannotStartQualification() public {
        uint64 id = _seeded();
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.startQualification(id);
    }

    function testAdminCannotSkipSeedToStartQualification() public {
        (uint64 id,) = _frozen();
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.InvalidState.selector));
        registry.startQualification(id);
    }

    function testAdminCannotCommitQualification() public {
        uint64 id = _qualification();
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.PublisherRequired.selector));
        registry.commitQualification(
            id, QUALIFICATION_RESULT, FINAL_ROSTER, FINAL_MATRIX, QUALIFICATION_EVIDENCE, QUALIFICATION_URI
        );
    }

    function testAdminCannotStartFinal() public {
        uint64 id = _qualification();
        _commitQualification(id);
        vm.roll(vm.getBlockNumber() + CONFIRM_DEPTH);
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.PublisherRequired.selector));
        registry.startFinal(id);
    }

    function testAdminCannotCommitResults() public {
        uint64 id = _finalStage();
        vm.prank(ADMIN);
        vm.expectRevert(abi.encodeWithSelector(Registry.PublisherRequired.selector));
        registry.commitResults(id, RESULT, RESULT_EVIDENCE, RESULT_URI);
    }

    function testOutsiderCannotAbortBeforeFreeze() public {
        uint64 id = _registered();
        vm.prank(OUTSIDER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.cancel(id, Registry.CancellationReason.ORGANIZER_ABORT_PRE_FREEZE, bytes32(0));
    }

    function testPublisherCannotCancelFrozenSeasonForArtifactDefect() public {
        (uint64 id,) = _frozen();
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.cancel(id, Registry.CancellationReason.ARTIFACT_UNAVAILABLE, DEFECT_EVIDENCE);
    }

    function testPublisherCannotInvalidateResults() public {
        uint64 id = _results();
        vm.prank(PUBLISHER);
        vm.expectRevert(abi.encodeWithSelector(Registry.AdminRequired.selector));
        registry.recordInvalidity(id, DEFECT_EVIDENCE);
    }
}
