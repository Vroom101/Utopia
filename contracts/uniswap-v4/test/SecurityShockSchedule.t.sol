// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {MarketFixture} from "./MarketFixture.sol";
import {MerkleSchedule} from "./MerkleSchedule.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {Vm} from "@uniswap/v4-core/lib/forge-std/src/Vm.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {HookMiner} from "@uniswap/v4-periphery/src/utils/HookMiner.sol";

/// @notice Scenario-bound shock schedule: immutable Merkle root, no caller-selected identifier.
contract SecurityShockScheduleTest is MarketFixture {
    uint32 private constant TURN = 3;

    function setUp() public {
        _deployMarket(true, false);
        _initialize();
        raw.mint(RAW_VAULT, 5_000);
        gc.mint(PAYER, 10_000_000);
        vm.prank(RAW_VAULT);
        raw.approve(address(hook), type(uint256).max);
        hook.seed(rawKey, 4_000, 40_000_000);
        hook.seed(partKey, 1_500, 43_200_000);
    }

    function testScenarioScheduledShockAppliesAndEmitsIndependentReceipt() public {
        bytes32 key =
            OperationIdentity.logicalShockKey(block.chainid, address(hook), DOMAIN, SCENARIO, TURN, rawKey.toId());
        vm.recordLogs();
        _shock(TURN, false, 5);
        Vm.Log[] memory logs = vm.getRecordedLogs();
        uint256 found;
        for (uint256 i; i < logs.length; ++i) {
            if (logs[i].emitter != address(hook) || logs[i].topics[0] != AgentCapitalMarketHook.ShockApplied.selector) {
                continue;
            }
            ++found;
            assertEq(logs[i].topics[2], key);
            assertEq(logs[i].topics[3], OperationIdentity.shockPayload(key, false, 5));
            assertEq(
                logs[i].data,
                abi.encode(TURN, false, uint256(5), uint256(200), uint256(200), uint256(4_000), uint256(3_800))
            );
        }
        assertEq(found, 1);
        assertTrue(hook.consumed(key));
        assertEq(hook.scenarioId(), SCENARIO);
        _assertCustody();
    }

    function testScenarioWrongRootInstanceRejectsProofForPrimaryRoot() public {
        (, AgentCapitalMarketHook other, PoolKey memory otherKey) =
            _otherMarket(DOMAIN, SCENARIO, keccak256("some other schedule root"));
        bytes32[] memory proof = _proof(TURN, false, 5);
        assertGt(proof.length, 0);
        vm.expectRevert(AgentCapitalMarketHook.InvalidShockProof.selector);
        vm.prank(SHOCK_CONTROLLER);
        other.applyRawShock(otherKey, TURN, false, 5, proof);
        assertFalse(other.consumed(_otherShockKey(other, otherKey, DOMAIN, SCENARIO, TURN)));
    }

    function testScenarioInvalidProofShapesRevertWithoutConsuming() public {
        bytes32 key = _logicalShockKey(rawKey, TURN);
        bytes32[] memory valid = _proof(TURN, false, 5);
        bytes32[] memory tampered = _proof(TURN, false, 5);
        tampered[0] ^= bytes32(uint256(1));
        bytes32[] memory truncated = new bytes32[](valid.length - 1);
        for (uint256 i; i < truncated.length; ++i) truncated[i] = valid[i];
        bytes32[] memory extended = new bytes32[](valid.length + 1);
        for (uint256 i; i < valid.length; ++i) extended[i] = valid[i];
        extended[valid.length] = keccak256("extra");
        bytes32[][4] memory bad = [new bytes32[](0), tampered, truncated, extended];
        for (uint256 i; i < bad.length; ++i) {
            vm.expectRevert(AgentCapitalMarketHook.InvalidShockProof.selector);
            vm.prank(SHOCK_CONTROLLER);
            hook.applyRawShock(rawKey, TURN, false, 5, bad[i]);
        }
        assertFalse(hook.consumed(key));
        _assertRawQty(4_000);
    }

    function testScenarioProofForAnotherLeafCannotBorrowParameters() public {
        bytes32 key = _logicalShockKey(rawKey, TURN);
        // Each tuple below is scheduled for the same turn or a neighbouring turn, but the proof belongs to (TURN, false, 5).
        bytes32[] memory proof = _proof(TURN, false, 5);
        _expectBadProof(TURN, true, 5, proof);
        _expectBadProof(TURN, false, 10, proof);
        _expectBadProof(TURN + 1, false, 5, proof);
        _expectBadProof(TURN - 1, false, 5, proof);
        assertFalse(hook.consumed(key));
        _assertRawQty(4_000);
        // The matching tuple still applies.
        _shock(TURN, false, 5);
        _assertRawQty(3_800);
    }

    function testScenarioWrongTurnMagnitudeAndDirectionAreEachRejected() public {
        _expectBadProof(2, false, 5, _proof(TURN, false, 5));
        _expectBadProof(TURN, false, 6, _proof(TURN, false, 5));
        _expectBadProof(TURN, true, 5, _proof(TURN, false, 5));
        _assertRawQty(4_000);
    }

    function testScenarioPartPoolAndUnknownPoolRejectedAsParams() public {
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(partKey, TURN, true, 5, _proof(TURN, true, 5));
        PoolKey memory unknown = rawKey;
        unknown.fee = 100;
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(unknown, TURN, true, 5, _proof(TURN, true, 5));
        (uint256 partQty,) = hook.reserves(partKey.toId());
        assertEq(partQty, 1_500);
        _assertCustody();
    }

    function testScenarioOtherMatchDomainInstanceRejectsProof() public {
        bytes32 otherDomain = keccak256("other-match-domain");
        (, AgentCapitalMarketHook other, PoolKey memory otherKey) =
            _otherMarket(otherDomain, SCENARIO, MerkleSchedule.root(_leaves(otherDomain, SCENARIO)));
        vm.expectRevert(AgentCapitalMarketHook.InvalidShockProof.selector);
        vm.prank(SHOCK_CONTROLLER);
        other.applyRawShock(otherKey, TURN, false, 5, _proof(TURN, false, 5));
        // Positive control: the instance accepts its own scheduled leaf.
        bytes32[] memory own =
            MerkleSchedule.proof(_leaves(otherDomain, SCENARIO), _indexOf(otherDomain, SCENARIO, TURN, false, 5));
        vm.prank(SHOCK_CONTROLLER);
        other.applyRawShock(otherKey, TURN, false, 5, own);
        assertTrue(other.consumed(_otherShockKey(other, otherKey, otherDomain, SCENARIO, TURN)));
        assertFalse(hook.consumed(_logicalShockKey(rawKey, TURN)));
    }

    function testScenarioWrongScenarioIdInstanceRejectsProof() public {
        bytes32 otherScenario = keccak256("other-scenario");
        (, AgentCapitalMarketHook other, PoolKey memory otherKey) =
            _otherMarket(DOMAIN, otherScenario, MerkleSchedule.root(_leaves(DOMAIN, otherScenario)));
        vm.expectRevert(AgentCapitalMarketHook.InvalidShockProof.selector);
        vm.prank(SHOCK_CONTROLLER);
        other.applyRawShock(otherKey, TURN, false, 5, _proof(TURN, false, 5));
        bytes32[] memory own =
            MerkleSchedule.proof(_leaves(DOMAIN, otherScenario), _indexOf(DOMAIN, otherScenario, TURN, false, 5));
        vm.prank(SHOCK_CONTROLLER);
        other.applyRawShock(otherKey, TURN, false, 5, own);
        assertEq(other.scenarioId(), otherScenario);
    }

    function testScenarioSecondInstanceWithSameScheduleKeepsSeparateConsumption() public {
        // The leaf names no hook address because the address is derived from the root. A second instance
        // with an identical schedule therefore accepts the same proof, but consumes its own keys only.
        (, AgentCapitalMarketHook other, PoolKey memory otherKey) =
            _otherMarket(DOMAIN, SCENARIO, hook.shockScheduleRoot());
        _shock(TURN, false, 5);
        assertTrue(hook.consumed(_logicalShockKey(rawKey, TURN)));
        assertFalse(other.consumed(_otherShockKey(other, otherKey, DOMAIN, SCENARIO, TURN)));
        vm.prank(SHOCK_CONTROLLER);
        other.applyRawShock(otherKey, TURN, false, 5, _proof(TURN, false, 5));
        assertTrue(other.consumed(_otherShockKey(other, otherKey, DOMAIN, SCENARIO, TURN)));
        assertNotEq(_logicalShockKey(rawKey, TURN), _otherShockKey(other, otherKey, DOMAIN, SCENARIO, TURN));
    }

    function testScenarioIdenticalShockReplayReverts() public {
        _shock(TURN, false, 5);
        vm.expectRevert(AgentCapitalMarketHook.DuplicateShock.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, TURN, false, 5, _proof(TURN, false, 5));
        _assertRawQty(3_800);
    }

    function testScenarioModifiedShockReplayWithValidProofRevertsBecauseLogicalKeyConsumed() public {
        _shock(TURN, false, 5);
        _expectConsumed(TURN, true, 5);
        _expectConsumed(TURN, false, 10);
        _expectConsumed(TURN, true, 10);
        _assertRawQty(3_800);
        // A different turn is a different logical shock and is independently admissible.
        _shock(TURN + 1, true, 5);
        _assertRawQty(3_990);
    }

    function testScenarioZeroRealizedShockConsumesLogicalKey() public {
        // Drain at the floor realizes nothing and still consumes the slot.
        _consumeToFloor();
        assertEq(hookQty(), 2_000);
        vm.recordLogs();
        _shock(8, false, 10);
        Vm.Log[] memory logs = vm.getRecordedLogs();
        assertEq(logs.length, 1);
        assertEq(logs[0].topics[0], AgentCapitalMarketHook.ShockApplied.selector);
        assertTrue(hook.consumed(_logicalShockKey(rawKey, 8)));
        _expectConsumed(8, false, 10);
        _expectConsumed(8, true, 10);
        _assertRawQty(2_000);
    }

    function testScenarioUnscheduledTurnAndUnscheduledMagnitudeRevert() public {
        _expectBadProof(99, false, 5, _proof(TURN, false, 5));
        _expectBadProof(99, false, 5, new bytes32[](0));
        // Magnitude 7 is inside the native range but absent from the schedule.
        _expectBadProof(TURN, false, 7, _proof(TURN, false, 5));
        _expectBadProof(TURN, false, 7, new bytes32[](0));
        assertFalse(hook.consumed(_logicalShockKey(rawKey, 99)));
        _assertRawQty(4_000);
    }

    function testScenarioMagnitudeOutsideNativeRangeRevertsBeforeProofCheck() public {
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, TURN, false, 4, new bytes32[](0));
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, TURN, false, 11, new bytes32[](0));
    }

    function testScenarioFailedSettlementLeavesKeyUnconsumedAndScheduledShockRetries() public {
        vm.prank(RAW_VAULT);
        raw.approve(address(hook), 0);
        bytes32 key = _logicalShockKey(rawKey, TURN);
        bytes32[] memory proof = _proof(TURN, true, 5);
        vm.expectRevert(
            abi.encodeWithSignature("ERC20InsufficientAllowance(address,uint256,uint256)", address(hook), 0, 200)
        );
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, TURN, true, 5, proof);
        assertFalse(hook.consumed(key));
        _assertRawQty(4_000);
        assertEq(raw.balanceOf(RAW_VAULT), 5_000);
        _assertCustody();
        vm.prank(RAW_VAULT);
        raw.approve(address(hook), type(uint256).max);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, TURN, true, 5, proof);
        assertTrue(hook.consumed(key));
        _assertRawQty(4_200);
    }

    function testScenarioInsufficientVaultBalanceLeavesKeyUnconsumed() public {
        vm.prank(RAW_VAULT);
        raw.transfer(address(this), 4_900);
        vm.expectRevert(
            abi.encodeWithSignature("ERC20InsufficientBalance(address,uint256,uint256)", RAW_VAULT, 100, 200)
        );
        _shock(TURN, true, 5);
        assertFalse(hook.consumed(_logicalShockKey(rawKey, TURN)));
        _assertRawQty(4_000);
    }

    function testScenarioRootAndScenarioCannotBeReplaced() public {
        bytes32 root = hook.shockScheduleRoot();
        bytes32 scenario = hook.scenarioId();
        bytes32 domain = hook.matchDomain();
        bytes32 replacement = keccak256("replacement");
        string[9] memory setters = [
            "setShockScheduleRoot(bytes32)",
            "updateShockScheduleRoot(bytes32)",
            "setScheduleRoot(bytes32)",
            "setRoot(bytes32)",
            "setScenarioId(bytes32)",
            "setMatchDomain(bytes32)",
            "rotateShockScheduleRoot(bytes32)",
            "initializeSchedule(bytes32)",
            "setShockController(address)"
        ];
        address[4] memory callers = [hook.controller(), SHOCK_CONTROLLER, EXECUTOR, OUTSIDER];
        for (uint256 i; i < setters.length; ++i) {
            for (uint256 j; j < callers.length; ++j) {
                vm.prank(callers[j]);
                (bool ok,) = address(hook).call(abi.encodeWithSignature(setters[i], replacement));
                assertFalse(ok, setters[i]);
            }
        }
        assertEq(hook.shockScheduleRoot(), root);
        assertEq(hook.scenarioId(), scenario);
        assertEq(hook.matchDomain(), domain);
    }

    function testScenarioConstructorRejectsZeroRootAndZeroScenario() public {
        bytes32 salt;
        address predicted;
        bytes memory args = _constructorArgs(SCENARIO, bytes32(0));
        (predicted, salt) = HookMiner.find(address(this), HOOK_FLAGS, type(AgentCapitalMarketHook).creationCode, args);
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        new AgentCapitalMarketHook{salt: salt}(
            manager,
            address(router),
            _currency(gc),
            _currency(raw),
            _currency(part),
            SHOCK_CONTROLLER,
            RAW_VAULT,
            DOMAIN,
            SCENARIO,
            bytes32(0)
        );
        bytes32 root = hook.shockScheduleRoot();
        args = _constructorArgs(bytes32(0), root);
        (predicted, salt) = HookMiner.find(address(this), HOOK_FLAGS, type(AgentCapitalMarketHook).creationCode, args);
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        new AgentCapitalMarketHook{salt: salt}(
            manager,
            address(router),
            _currency(gc),
            _currency(raw),
            _currency(part),
            SHOCK_CONTROLLER,
            RAW_VAULT,
            DOMAIN,
            bytes32(0),
            root
        );
        assertTrue(predicted != address(0));
    }

    /// @dev Characterization: the contract does not enumerate the schedule, so it neither orders shocks nor
    /// blocks a Turn's swaps while a scheduled shock is pending. The verifier and the Rust journal own that.
    function testScenarioContractDoesNotEnforceShockOrderingOrCompleteness() public {
        _shock(5, false, 5);
        _shock(2, false, 5);
        AgentCapitalSwapRouter.OperationSwap memory early =
            _operationAt(rawKey, _order(rawKey, true, false, 100_400, 0), 0, 1, 0);
        vm.prank(EXECUTOR);
        router.executeSwap(early);
        assertTrue(hook.consumed(early.logicalKey));
        assertFalse(hook.consumed(_logicalShockKey(rawKey, 1)));
    }

    function _consumeToFloor() private {
        // Seven 10 percent drains from 4_000 reach the 2_000 floor exactly at turn 7.
        for (uint32 turn = 1; turn <= 7; ++turn) _shock(turn, false, 10);
    }

    function hookQty() private view returns (uint256 qty) {
        (qty,) = hook.reserves(rawKey.toId());
    }

    function _expectBadProof(uint32 turn, bool inject, uint256 magnitude, bytes32[] memory proof) private {
        vm.expectRevert(AgentCapitalMarketHook.InvalidShockProof.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, turn, inject, magnitude, proof);
    }

    function _expectConsumed(uint32 turn, bool inject, uint256 magnitude) private {
        assertGt(_proof(turn, inject, magnitude).length, 0, "valid proof for the modified leaf");
        vm.expectRevert(AgentCapitalMarketHook.DuplicateShock.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, turn, inject, magnitude, _proof(turn, inject, magnitude));
    }

    function _assertRawQty(uint256 expected) private view {
        (uint256 qty,) = hook.reserves(rawKey.toId());
        assertEq(qty, expected);
        _assertCustody();
    }

    function _otherShockKey(
        AgentCapitalMarketHook market,
        PoolKey memory key,
        bytes32 domain,
        bytes32 scenario,
        uint32 turn
    ) private view returns (bytes32) {
        return OperationIdentity.logicalShockKey(block.chainid, address(market), domain, scenario, turn, key.toId());
    }

    function _indexOf(bytes32 domain, bytes32 scenario, uint32 turn, bool inject, uint256 magnitude)
        private
        view
        returns (uint256)
    {
        bytes32 leaf = _leaf(domain, scenario, turn, inject, magnitude);
        bytes32[] memory leaves = _leaves(domain, scenario);
        for (uint256 i; i < leaves.length; ++i) {
            if (leaves[i] == leaf) return i;
        }
        revert("leaf not scheduled");
    }

    function _constructorArgs(bytes32 scenario, bytes32 root) private view returns (bytes memory) {
        return abi.encode(
            manager,
            router,
            _currency(gc),
            _currency(raw),
            _currency(part),
            SHOCK_CONTROLLER,
            RAW_VAULT,
            DOMAIN,
            scenario,
            root
        );
    }
}
