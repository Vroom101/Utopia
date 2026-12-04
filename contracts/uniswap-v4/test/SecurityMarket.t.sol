// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {MarketFixture} from "./MarketFixture.sol";
import {MerkleSchedule} from "./MerkleSchedule.sol";
import {MatchIdentity} from "./MatchIdentity.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {BaseHook} from "@openzeppelin/uniswap-hooks/src/base/BaseHook.sol";
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {BalanceDelta} from "@uniswap/v4-core/src/types/BalanceDelta.sol";
import {SwapParams, ModifyLiquidityParams} from "@uniswap/v4-core/src/types/PoolOperation.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {Pool} from "@uniswap/v4-core/src/libraries/Pool.sol";
import {ControlledGameToken} from "../src/tokens/ControlledGameToken.sol";

contract SecurityMarketTest is MarketFixture {
    enum Probe {
        Swap,
        ForgedSwap,
        NestedUnlock,
        Add,
        Remove,
        Donate,
        Take,
        MintUnsettled,
        BurnClaim
    }

    function setUp() public {
        _deployMarket(true, false);
        gc.mint(PAYER, 10_000_000);
        _initialize();
        hook.seed(rawKey, 4_000, 40_000_000);
        hook.seed(partKey, 1_500, 43_200_000);
    }

    function testAuthorizationUnauthorizedInitializeAndSeed() public {
        vm.expectRevert(_hookRevert(hook.beforeInitialize.selector, AgentCapitalMarketHook.Unauthorized.selector));
        vm.prank(OUTSIDER);
        manager.initialize(rawKey, INITIAL_PRICE);
        vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
        vm.prank(OUTSIDER);
        hook.seed(rawKey, 4_000, 40_000_000);
        vm.expectRevert(AgentCapitalMarketHook.AlreadySeeded.selector);
        hook.seed(rawKey, 4_000, 40_000_000);
        _assertCustody();
    }

    function testAuthorizationOnlyExecutorCanSubmitEvenAgainstController() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        vm.expectRevert(AgentCapitalSwapRouter.Unauthorized.selector);
        vm.prank(OUTSIDER);
        router.executeSwap(op);
        vm.expectRevert(AgentCapitalSwapRouter.Unauthorized.selector);
        router.executeSwap(op);
        assertFalse(hook.consumed(op.logicalKey));
        _assertCustody();
    }

    function testAuthorizationDirectPoolManagerAndSecondRouterSwaps() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        bytes memory data = _payload(Probe.Swap, rawKey, op, abi.encode(_identity(op, PAYER)));
        bytes memory expected = _hookRevert(hook.beforeSwap.selector, AgentCapitalMarketHook.Unauthorized.selector);
        vm.expectRevert(IPoolManager.ManagerLocked.selector);
        manager.swap(rawKey, SwapParams(op.zeroForOne, op.amountSpecified, 0), "");
        vm.expectRevert(expected);
        manager.unlock(data);
        SecuritySecondRouter attacker = new SecuritySecondRouter(manager);
        vm.expectRevert(expected);
        attacker.trySwap(rawKey, SwapParams(op.zeroForOne, op.amountSpecified, 0), abi.encode(_identity(op, PAYER)));
        assertFalse(hook.consumed(op.logicalKey));
        _assertCustody();
    }

    function testAuthorizationLiquidityAddRemoveAndDonate() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        vm.expectRevert(_hookRevert(hook.beforeAddLiquidity.selector, AgentCapitalMarketHook.Unauthorized.selector));
        manager.unlock(_payload(Probe.Add, rawKey, op, ""));
        vm.expectRevert(_hookRevert(hook.beforeRemoveLiquidity.selector, AgentCapitalMarketHook.Unauthorized.selector));
        manager.unlock(_payload(Probe.Remove, rawKey, op, ""));
        vm.expectRevert(Pool.NoLiquidityToReceiveFees.selector);
        manager.unlock(_payload(Probe.Donate, rawKey, op, ""));
        _assertCustody();
    }

    function testAuthorizationUnauthorizedShockCaller() public {
        bytes32 key = _logicalShockKey(rawKey, 1);
        address[4] memory callers = [OUTSIDER, address(router), EXECUTOR, hook.controller()];
        for (uint256 i; i < callers.length; ++i) {
            vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
            vm.prank(callers[i]);
            hook.applyRawShock(rawKey, 1, false, 5, _proof(1, false, 5));
        }
        assertFalse(hook.consumed(key));
        _assertCustody();
    }

    function testReplaySwapSameIdAndAfterShock() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        _execute(op);
        _assertSwapReplay(op);
        _shock(1, false, 5);
        _assertSwapReplay(op);
        assertTrue(hook.consumed(op.logicalKey));
        _assertCustody();
    }

    function testReplayIdenticalShockReverts() public {
        _shock(1, false, 5);
        vm.expectRevert(AgentCapitalMarketHook.DuplicateShock.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, 1, false, 5, _proof(1, false, 5));
        _assertCustody();
    }

    function testReplayModifiedShockPayloadWithValidProofReverts() public {
        _shock(1, false, 5);
        (uint256 qty,) = hook.reserves(rawKey.toId());
        // Every other scheduled tuple for the same turn and pool has a valid proof but the same logical key.
        bool[2] memory directions = [false, true];
        uint256[2] memory magnitudes = [uint256(5), 10];
        for (uint256 d; d < 2; ++d) {
            for (uint256 m; m < 2; ++m) {
                assertGt(_proof(1, directions[d], magnitudes[m]).length, 0);
                vm.expectRevert(AgentCapitalMarketHook.DuplicateShock.selector);
                vm.prank(SHOCK_CONTROLLER);
                hook.applyRawShock(rawKey, 1, directions[d], magnitudes[m], _proof(1, directions[d], magnitudes[m]));
            }
        }
        (uint256 after_,) = hook.reserves(rawKey.toId());
        assertEq(after_, qty);
        _assertCustody();
    }

    function testReplayDistinctTurnSeatAndIntentEachAcceptedExactlyOnce() public {
        _fundSeatOne();
        AgentCapitalSwapRouter.OperationSwap[4] memory ops =
            [_buy(0, 1, 0), _buy(0, 2, 0), _buy(1, 1, 0), _buy(0, 1, 1)];
        for (uint256 i; i < ops.length; ++i) {
            for (uint256 j; j < i; ++j) assertNotEq(ops[i].logicalKey, ops[j].logicalKey);
            _execute(ops[i]);
            _assertSwapReplay(ops[i]);
        }
        _assertCustody();
    }

    function testReplayModifiedPayloadSameSlotCannotExecuteTwice() public {
        AgentCapitalSwapRouter.OperationSwap memory first = _buy(0, 1, 0);
        _execute(first);
        (uint256 qty, uint256 cash) = hook.reserves(rawKey.toId());
        AgentCapitalSwapRouter.OperationSwap[5] memory edits = [
            _operationAt(rawKey, _order(rawKey, true, false, 110_000, 0), 0, 1, 0),
            _operationAt(rawKey, _order(rawKey, true, false, 100_400, 1), 0, 1, 0),
            _operationAt(rawKey, _order(rawKey, false, false, 1, 0), 0, 1, 0),
            _operationAt(rawKey, _order(rawKey, true, true, 1, 0), 0, 1, 0),
            _operationAt(partKey, _order(partKey, true, false, 100_400, 0), 0, 1, 0)
        ];
        for (uint256 i; i < edits.length; ++i) {
            assertEq(edits[i].logicalKey, first.logicalKey, "same slot");
            assertNotEq(edits[i].payloadCommitment, first.payloadCommitment, "different payload");
            _assertSwapReplay(edits[i]);
        }
        // A different seat or turn is a different slot and is not blocked by the consumed one.
        assertTrue(hook.consumed(first.logicalKey));
        (uint256 qtyAfter, uint256 cashAfter) = hook.reserves(rawKey.toId());
        assertEq(qtyAfter, qty);
        assertEq(cashAfter, cash);
        _assertCustody();
    }

    function testIdentityForgedKeyPayloadTurnSeatMinOutAndAccount() public {
        _fundSeatOne();
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        OperationIdentity.SwapIdentity memory good = _identity(op, PAYER);
        OperationIdentity.SwapIdentity memory bad = _identity(op, PAYER);
        bad.logicalKey = bytes32(uint256(1));
        _rejectHookData(rawKey, op, abi.encode(bad));
        bad = _identity(op, PAYER);
        bad.payloadCommitment = bytes32(uint256(1));
        _rejectHookData(rawKey, op, abi.encode(bad));
        bad = _identity(op, PAYER);
        bad.turn += 1;
        _rejectHookData(rawKey, op, abi.encode(bad));
        bad = _identity(op, router.seatAccount(1));
        bad.seat = 1;
        _rejectHookData(rawKey, op, abi.encode(bad));
        bad = _identity(op, PAYER);
        ++bad.minOut;
        _rejectHookData(rawKey, op, abi.encode(bad));
        bad = _identity(op, PAYER);
        ++bad.intentIndex;
        _rejectHookData(rawKey, op, abi.encode(bad));
        // A self-consistent payload for a non-registry account is still refused.
        bad = _identity(op, OUTSIDER);
        bad.payloadCommitment = _payloadCommitment(op, OUTSIDER);
        _rejectHookData(rawKey, op, abi.encode(bad));
        assertFalse(hook.consumed(good.logicalKey));
        _assertCustody();
    }

    function testIdentityForgedKeyForOtherDomainScenarioHookOrChainRejected() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        OperationIdentity.SwapIdentity memory bad = _identity(op, PAYER);
        PoolKey memory key = rawKey;
        bytes32[4] memory keys = [
            OperationIdentity.logicalSwapKey(block.chainid, address(hook), bytes32(uint256(1)), SCENARIO, 1, 0, 0),
            OperationIdentity.logicalSwapKey(block.chainid, address(hook), DOMAIN, bytes32(uint256(1)), 1, 0, 0),
            OperationIdentity.logicalSwapKey(block.chainid, address(router), DOMAIN, SCENARIO, 1, 0, 0),
            OperationIdentity.logicalSwapKey(block.chainid + 1, address(hook), DOMAIN, SCENARIO, 1, 0, 0)
        ];
        for (uint256 i; i < keys.length; ++i) {
            bad.logicalKey = keys[i];
            bad.payloadCommitment = OperationIdentity.swapPayload(
                keys[i], key.toId(), op.zeroForOne, op.amountSpecified, op.minOut, PAYER, PAYER
            );
            _rejectHookData(key, op, abi.encode(bad));
        }
        _assertCustody();
    }

    function testIdentityTruncatedAndExtraHookDataRejected() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        _rejectHookData(rawKey, op, abi.encode(op.logicalKey));
        _rejectHookData(rawKey, op, bytes.concat(abi.encode(_identity(op, PAYER)), hex"00"));
        _assertCustody();
    }

    function testIsolationRawIdCannotCrossToPart() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        _rejectHookData(partKey, op, abi.encode(_identity(op, PAYER)));
        op.key = partKey;
        vm.expectRevert(_hookRevert(hook.beforeSwap.selector, AgentCapitalMarketHook.InvalidOperationIdentity.selector));
        vm.prank(EXECUTOR);
        router.executeSwap(op);
        (uint256 qty, uint256 cash) = hook.reserves(partKey.toId());
        assertEq(qty, 1_500);
        assertEq(cash, 43_200_000);
        _assertCustody();
    }

    function testIsolationTwoMatchesOnOnePoolManager() public {
        bytes32 otherDomain = keccak256("independent-match");
        (AgentCapitalSwapRouter otherRouter, AgentCapitalMarketHook otherHook, PoolKey memory otherKey) =
            _otherMarket(otherDomain, SCENARIO, MerkleSchedule.root(_leaves(otherDomain, SCENARIO)));

        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 7, 3);
        _execute(op);
        bytes32 original = op.logicalKey;
        op.key = otherKey;
        assertFalse(otherHook.consumed(original));
        // The first match's authorization cannot be replayed against the second match.
        vm.expectRevert(_hookRevertFor(otherHook, AgentCapitalMarketHook.InvalidOperationIdentity.selector));
        vm.prank(EXECUTOR);
        otherRouter.executeSwap(op);
        (uint256 qty, uint256 cash) = otherHook.reserves(otherKey.toId());
        assertEq(qty, 4_000);
        assertEq(cash, 40_000_000);
        op.logicalKey = _logicalKey(op, address(otherHook), otherDomain, SCENARIO);
        op.payloadCommitment = _payloadCommitment(op, PAYER);
        vm.prank(EXECUTOR);
        otherRouter.executeSwap(op);
        assertTrue(otherHook.consumed(op.logicalKey));
        assertFalse(hook.consumed(op.logicalKey));
        (qty, cash) = hook.reserves(rawKey.toId());
        assertEq(qty, 3_991);
        assertEq(cash, 40_100_400);
        assertEq(manager.balanceOf(address(hook), _currency(raw).toId()), qty);
        assertEq(manager.balanceOf(address(otherHook), _currency(raw).toId()), qty);
        assertEq(raw.balanceOf(address(manager)), qty * 2);
        assertEq(manager.balanceOf(address(hook), _currency(gc).toId()), cash + 43_200_000);
        assertEq(manager.balanceOf(address(otherHook), _currency(gc).toId()), cash);
        assertEq(gc.balanceOf(address(manager)), cash * 2 + 43_200_000);
    }

    function testIsolationSameMatchSecondHookInstanceRejectsFirstHooksAuthorization() public {
        // Identical domain, scenario and schedule: only the hook address differs.
        (AgentCapitalSwapRouter otherRouter, AgentCapitalMarketHook otherHook, PoolKey memory otherKey) =
            _otherMarket(DOMAIN, SCENARIO, hook.shockScheduleRoot());
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        op.key = otherKey;
        vm.expectRevert(_hookRevertFor(otherHook, AgentCapitalMarketHook.InvalidOperationIdentity.selector));
        vm.prank(EXECUTOR);
        otherRouter.executeSwap(op);
        assertFalse(otherHook.consumed(op.logicalKey));
        assertFalse(hook.consumed(op.logicalKey));
    }

    function testIsolationSameDomainDifferentScenarioRejectsAuthorization() public {
        bytes32 otherScenario = keccak256("other-scenario");
        (AgentCapitalSwapRouter otherRouter, AgentCapitalMarketHook otherHook, PoolKey memory otherKey) =
            _otherMarket(DOMAIN, otherScenario, MerkleSchedule.root(_leaves(DOMAIN, otherScenario)));
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        op.key = otherKey;
        vm.expectRevert(_hookRevertFor(otherHook, AgentCapitalMarketHook.InvalidOperationIdentity.selector));
        vm.prank(EXECUTOR);
        otherRouter.executeSwap(op);
        assertEq(otherHook.scenarioId(), otherScenario);
        assertFalse(otherHook.consumed(op.logicalKey));
    }

    function testReplayRecoveryRederivesSameDomainAndNewAttemptGetsFreshDomain() public {
        bytes32 scenario = MatchIdentity.scenarioId(keccak256("scenario seed commitment"));
        bytes32 ruleset = keccak256("ruleset digest");
        bytes32 logical = MatchIdentity.logicalMatchId(keccak256("season"), 1, 0);
        bytes32 domain0 =
            MatchIdentity.matchDomain(block.chainid, MatchIdentity.attemptId(logical, 0), scenario, ruleset);
        (AgentCapitalSwapRouter router0, AgentCapitalMarketHook hook0, PoolKey memory key0) =
            _otherMarket(domain0, scenario, MerkleSchedule.root(_leaves(domain0, scenario)));
        AgentCapitalSwapRouter.OperationSwap memory op = _opFor(hook0, key0, domain0, scenario);
        vm.prank(EXECUTOR);
        router0.executeSwap(op);
        assertTrue(hook0.consumed(op.logicalKey));

        // Simulated restart: rebuild every identity from the manifest fields alone.
        bytes32 rederived = MatchIdentity.matchDomain(
            block.chainid,
            MatchIdentity.attemptId(MatchIdentity.logicalMatchId(keccak256("season"), 1, 0), 0),
            MatchIdentity.scenarioId(keccak256("scenario seed commitment")),
            keccak256("ruleset digest")
        );
        assertEq(rederived, domain0);
        assertEq(hook0.matchDomain(), rederived);
        AgentCapitalSwapRouter.OperationSwap memory rebuilt = _opFor(hook0, key0, rederived, scenario);
        assertEq(rebuilt.logicalKey, op.logicalKey);
        vm.expectRevert(_hookRevertFor(hook0, AgentCapitalMarketHook.OperationAlreadyConsumed.selector));
        vm.prank(EXECUTOR);
        router0.executeSwap(rebuilt);

        // A separately authorized new attempt has a distinct domain and a new hook with fresh consumed keys.
        bytes32 domain1 =
            MatchIdentity.matchDomain(block.chainid, MatchIdentity.attemptId(logical, 1), scenario, ruleset);
        assertNotEq(domain1, domain0);
        (AgentCapitalSwapRouter router1, AgentCapitalMarketHook hook1, PoolKey memory key1) =
            _otherMarket(domain1, scenario, MerkleSchedule.root(_leaves(domain1, scenario)));
        AgentCapitalSwapRouter.OperationSwap memory fresh = _opFor(hook1, key1, domain1, scenario);
        assertNotEq(fresh.logicalKey, op.logicalKey);
        assertFalse(hook1.consumed(fresh.logicalKey));
        vm.expectRevert(_hookRevertFor(hook1, AgentCapitalMarketHook.InvalidOperationIdentity.selector));
        vm.prank(EXECUTOR);
        router1.executeSwap(_withKey(op, key1));
        vm.prank(EXECUTOR);
        router1.executeSwap(fresh);
        assertTrue(hook1.consumed(fresh.logicalKey));
        // The first attempt still rejects its consumed slot.
        vm.expectRevert(_hookRevertFor(hook0, AgentCapitalMarketHook.OperationAlreadyConsumed.selector));
        vm.prank(EXECUTOR);
        router0.executeSwap(rebuilt);
    }

    function _opFor(AgentCapitalMarketHook market, PoolKey memory key, bytes32 domain, bytes32 scenario)
        private
        view
        returns (AgentCapitalSwapRouter.OperationSwap memory op)
    {
        Order memory order = _order(key, true, false, 100_400, 0);
        op = AgentCapitalSwapRouter.OperationSwap(key, 4, 0, 2, 0, 0, order.zeroForOne, order.amountSpecified, 0);
        op.logicalKey = _logicalKey(op, address(market), domain, scenario);
        op.payloadCommitment = _payloadCommitment(op, PAYER);
    }

    function _withKey(AgentCapitalSwapRouter.OperationSwap memory op, PoolKey memory key)
        private
        pure
        returns (AgentCapitalSwapRouter.OperationSwap memory copy)
    {
        copy = op;
        copy.key = key;
    }

    function testIdentitySeatRecipientAndNoCrossSeatSpending() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(1, 1, 0);
        address emptySeat = router.seatAccount(1);
        gc.setSystemAddress(emptySeat, true);
        vm.prank(emptySeat);
        gc.approve(address(router), type(uint256).max);
        uint256 payerBefore = gc.balanceOf(PAYER);
        vm.expectRevert(
            abi.encodeWithSignature("ERC20InsufficientBalance(address,uint256,uint256)", emptySeat, 0, 100_400)
        );
        vm.prank(EXECUTOR);
        router.executeSwap(op);
        assertEq(gc.balanceOf(PAYER), payerBefore);
        assertFalse(hook.consumed(op.logicalKey));
        _fundSeatOne();
        _execute(op);
        assertEq(raw.balanceOf(emptySeat), 9);
        assertEq(raw.balanceOf(OUTSIDER), 0);
        assertEq(raw.balanceOf(PAYER), 0);
        assertEq(gc.balanceOf(PAYER), payerBefore);
        _assertCustody();
    }

    function testIdentityUnregisteredSeatAndFrozenRegistry() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(20, 1, 0);
        vm.expectRevert(AgentCapitalSwapRouter.UnregisteredSeat.selector);
        vm.prank(EXECUTOR);
        router.executeSwap(op);
        vm.expectRevert(AgentCapitalSwapRouter.RegistryFrozen.selector);
        router.registerSeat(20, OUTSIDER);
        _assertCustody();
    }

    function testSettlementNestedManagerUnlockAndUnsettledTakeMint() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        vm.expectRevert(IPoolManager.AlreadyUnlocked.selector);
        manager.unlock(_payload(Probe.NestedUnlock, rawKey, op, ""));
        vm.expectRevert(IPoolManager.CurrencyNotSettled.selector);
        manager.unlock(_payload(Probe.Take, rawKey, op, ""));
        vm.expectRevert(IPoolManager.CurrencyNotSettled.selector);
        manager.unlock(_payload(Probe.MintUnsettled, rawKey, op, ""));
        vm.expectRevert();
        manager.unlock(_payload(Probe.BurnClaim, rawKey, op, ""));
        assertEq(raw.balanceOf(PAYER), 0);
        _assertCustody();
    }

    function testSettlementFailureLeavesOperationUnusedAndRetryWorks() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        vm.prank(PAYER);
        gc.approve(address(router), 0);
        vm.expectRevert(
            abi.encodeWithSignature("ERC20InsufficientAllowance(address,uint256,uint256)", address(router), 0, 100_400)
        );
        vm.prank(EXECUTOR);
        router.executeSwap(op);
        assertFalse(hook.consumed(op.logicalKey));
        (uint256 qty, uint256 cash) = hook.reserves(rawKey.toId());
        assertEq(qty, 4_000);
        assertEq(cash, 40_000_000);
        assertEq(gc.balanceOf(PAYER), 10_000_000);
        assertEq(raw.balanceOf(PAYER), 0);
        _assertCustody();
        vm.prank(PAYER);
        gc.approve(address(router), type(uint256).max);
        _execute(op);
        assertTrue(hook.consumed(op.logicalKey));
        _assertCustody();
    }

    function testSettlementInt256AndInt128BoundariesAndZero() public {
        _assertBoundary(type(int256).min, false);
        _assertBoundary(int256(type(int128).max) + 1, true);
        _assertBoundary(0, false);
        _assertCustody();
    }

    function testCustodyUnlistedAccountCannotReceiveTokens() public {
        vm.prank(PAYER);
        vm.expectRevert(ControlledGameToken.RouteDenied.selector);
        gc.transfer(OUTSIDER, 1);
        _assertCustody();
    }

    function testCustodyEveryExternalMutatorRejectsDirectAttackerCalls() public {
        AgentCapitalSwapRouter.OperationSwap memory op = _buy(0, 1, 0);
        SwapParams memory swapParams = SwapParams(true, -100_400, 0);
        ModifyLiquidityParams memory liquidity = ModifyLiquidityParams(-1, 1, 1, 0);
        BalanceDelta delta = BalanceDelta.wrap(0);
        bytes[] memory calls = new bytes[](13);
        calls[0] = abi.encodeCall(hook.beforeInitialize, (OUTSIDER, rawKey, INITIAL_PRICE));
        calls[1] = abi.encodeCall(hook.afterInitialize, (OUTSIDER, rawKey, INITIAL_PRICE, 0));
        calls[2] = abi.encodeCall(hook.beforeAddLiquidity, (OUTSIDER, rawKey, liquidity, ""));
        calls[3] = abi.encodeCall(hook.beforeRemoveLiquidity, (OUTSIDER, rawKey, liquidity, ""));
        calls[4] = abi.encodeCall(hook.afterAddLiquidity, (OUTSIDER, rawKey, liquidity, delta, delta, ""));
        calls[5] = abi.encodeCall(hook.afterRemoveLiquidity, (OUTSIDER, rawKey, liquidity, delta, delta, ""));
        calls[6] =
            abi.encodeCall(hook.beforeSwap, (address(router), rawKey, swapParams, abi.encode(_identity(op, PAYER))));
        calls[7] = abi.encodeCall(hook.afterSwap, (OUTSIDER, rawKey, swapParams, delta, ""));
        calls[8] = abi.encodeCall(hook.beforeDonate, (OUTSIDER, rawKey, 1, 1, ""));
        calls[9] = abi.encodeCall(hook.afterDonate, (OUTSIDER, rawKey, 1, 1, ""));
        calls[10] = abi.encodeCall(hook.unlockCallback, (abi.encode(uint8(2), _currency(raw), uint256(1), uint256(0))));
        calls[11] = abi.encodeCall(hook.seed, (rawKey, 1, 1));
        calls[12] = abi.encodeCall(hook.applyRawShock, (rawKey, 1, false, 5, _proof(1, false, 5)));
        for (uint256 i; i < calls.length; ++i) {
            bytes4 selector = i <= 10 ? BaseHook.NotPoolManager.selector : AgentCapitalMarketHook.Unauthorized.selector;
            _expectDirectFailure(address(hook), calls[i], selector);
        }
        _expectDirectFailure(
            address(router), abi.encodeCall(router.bindHook, (hook)), AgentCapitalSwapRouter.Unauthorized.selector
        );
        _expectDirectFailure(
            address(router),
            abi.encodeCall(router.registerSeat, (uint8(10), OUTSIDER)),
            AgentCapitalSwapRouter.Unauthorized.selector
        );
        _expectDirectFailure(
            address(router), abi.encodeCall(router.freezeSeatRegistry, ()), AgentCapitalSwapRouter.Unauthorized.selector
        );
        _expectDirectFailure(
            address(router), abi.encodeCall(router.executeSwap, (op)), AgentCapitalSwapRouter.Unauthorized.selector
        );
        _expectDirectFailure(
            address(router), abi.encodeCall(router.unlockCallback, ("")), AgentCapitalSwapRouter.Unauthorized.selector
        );
        vm.expectRevert(AgentCapitalMarketHook.UnexpectedUnlockCallback.selector);
        vm.prank(address(manager));
        hook.unlockCallback(abi.encode(uint8(2), _currency(raw), uint256(1), uint256(0)));
        vm.expectRevert(AgentCapitalSwapRouter.UnexpectedUnlockCallback.selector);
        vm.prank(address(manager));
        router.unlockCallback("");
        _assertCustody();
    }

    function unlockCallback(bytes calldata data) external returns (bytes memory) {
        assertEq(msg.sender, address(manager));
        (Probe probe, PoolKey memory key, SwapParams memory params, bytes memory hookData) =
            abi.decode(data, (Probe, PoolKey, SwapParams, bytes));
        if (probe == Probe.Swap || probe == Probe.ForgedSwap) {
            if (probe == Probe.ForgedSwap) vm.prank(address(router));
            manager.swap(key, params, hookData);
        } else if (probe == Probe.NestedUnlock) {
            manager.unlock("");
        } else if (probe == Probe.Add || probe == Probe.Remove) {
            vm.prank(OUTSIDER);
            manager.modifyLiquidity(key, ModifyLiquidityParams(-1, 1, probe == Probe.Add ? int256(1) : -1, 0), "");
        } else if (probe == Probe.Donate) {
            manager.donate(key, 1, 1, "");
        } else if (probe == Probe.Take) {
            manager.take(_currency(raw), PAYER, 1);
        } else if (probe == Probe.MintUnsettled) {
            manager.mint(PAYER, _currency(raw).toId(), 1);
        } else {
            manager.burn(address(hook), _currency(raw).toId(), 1);
        }
        return "";
    }

    function _payload(
        Probe probe,
        PoolKey memory key,
        AgentCapitalSwapRouter.OperationSwap memory op,
        bytes memory data
    ) private pure returns (bytes memory) {
        return abi.encode(probe, key, SwapParams(op.zeroForOne, op.amountSpecified, 0), data);
    }

    function _rejectHookData(PoolKey memory key, AgentCapitalSwapRouter.OperationSwap memory op, bytes memory data)
        private
    {
        vm.expectRevert(_hookRevert(hook.beforeSwap.selector, AgentCapitalMarketHook.InvalidOperationIdentity.selector));
        manager.unlock(_payload(Probe.ForgedSwap, key, op, data));
    }

    function _assertBoundary(int256 specified, bool wraps) private {
        AgentCapitalSwapRouter.OperationSwap memory op =
            _operationAt(rawKey, Order(rawKey.currency0 == _currency(gc), specified, 0), 0, 3, 1);
        bytes memory expected = wraps
            ? _hookRevert(hook.beforeSwap.selector, AgentCapitalMarketHook.PARAMS.selector)
            : abi.encodeWithSelector(AgentCapitalMarketHook.PARAMS.selector);
        vm.expectRevert(expected);
        vm.prank(EXECUTOR);
        router.executeSwap(op);
        assertFalse(hook.consumed(op.logicalKey));
    }

    function _expectDirectFailure(address target, bytes memory data, bytes4 selector) private {
        vm.prank(OUTSIDER);
        (bool ok, bytes memory reason) = target.call(data);
        assertFalse(ok);
        assertEq(reason, abi.encodeWithSelector(selector));
    }

    function _buy(uint8 seat, uint32 turn, uint32 index)
        private
        view
        returns (AgentCapitalSwapRouter.OperationSwap memory)
    {
        return _operationAt(rawKey, _order(rawKey, true, false, 100_400, 0), seat, turn, index);
    }

    function _execute(AgentCapitalSwapRouter.OperationSwap memory op) private {
        vm.prank(EXECUTOR);
        router.executeSwap(op);
    }

    function _assertSwapReplay(AgentCapitalSwapRouter.OperationSwap memory op) private {
        vm.expectRevert(_hookRevert(hook.beforeSwap.selector, AgentCapitalMarketHook.OperationAlreadyConsumed.selector));
        vm.prank(EXECUTOR);
        router.executeSwap(op);
    }

    function _fundSeatOne() private {
        address account = router.seatAccount(1);
        gc.setSystemAddress(account, true);
        raw.setSystemAddress(account, true);
        gc.mint(account, 1_000_000);
        vm.prank(account);
        gc.approve(address(router), type(uint256).max);
    }
}

contract SecuritySecondRouter {
    IPoolManager private immutable _manager;

    constructor(IPoolManager manager) {
        _manager = manager;
    }

    function trySwap(PoolKey calldata key, SwapParams calldata params, bytes calldata hookData) external {
        _manager.unlock(abi.encode(key, params, hookData));
    }

    function unlockCallback(bytes calldata data) external returns (bytes memory) {
        require(msg.sender == address(_manager));
        (PoolKey memory key, SwapParams memory params, bytes memory hookData) =
            abi.decode(data, (PoolKey, SwapParams, bytes));
        _manager.swap(key, params, hookData);
        return "";
    }
}
