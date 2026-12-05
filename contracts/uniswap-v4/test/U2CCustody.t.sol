// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AttemptFixture} from "./AttemptFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {ExecutionBindingV2} from "../src/lib/ExecutionBindingV2.sol";
import {AttemptToken} from "../src/tokens/AttemptToken.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

/// @notice U2-B section 12 on-chain tests T1 to T3, T5 to T7, T9 to T13 against the admitted attempt fixture.
/// Every operation goes through `DeploymentAuthority.executeSwap` and `SettlementCustodian.settleSwap`.
contract U2CCustodyTest is AttemptFixture {
    Attempt internal a;

    event Settled(
        bytes32 indexed logicalKey,
        bytes32 indexed payloadCommitment,
        uint64 indexed ordinal,
        uint8 seat,
        address tokenIn,
        uint256 amountIn,
        address tokenOut,
        uint256 amountOut
    );

    function setUp() public {
        _deployInfra();
        a = _deployAdmitted();
    }

    // -------------------------------------------------------------------------------------------- T1

    function testT1_genesisSupplyBooksBuffersAndRoutes() public view {
        assertEq(a.gc.totalSupply(), 229_000_000);
        assertEq(a.raw.totalSupply(), 16_000);
        assertEq(a.part.totalSupply(), 6_000);
        (uint256 rq, uint256 rm) = a.hook.reserves(a.rawKey.toId());
        (uint256 pq, uint256 pm) = a.hook.reserves(a.partKey.toId());
        assertEq(rq, 4_000);
        assertEq(rm, 40_000_000);
        assertEq(pq, 1_500);
        assertEq(pm, 43_200_000);
        // Buffers of U2-B M0: 229,000,000 - 83,200,000 = 145,800,000; RAW 12,000; PART 4,500.
        assertEq(a.gc.balanceOf(address(a.custodian)), 145_800_000);
        assertEq(a.raw.balanceOf(address(a.custodian)), 12_000);
        assertEq(a.part.balanceOf(address(a.custodian)), 4_500);
        _assertConservation(a);
        // The route table is exactly the canonical set: every canonical route is open, near neighbours are not.
        AttemptToken[3] memory tokens = [a.gc, a.raw, a.part];
        for (uint256 t; t < 3; ++t) {
            AttemptToken.Route[] memory table = ExecutionBindingV2.routes(
                t == 1,
                address(a.router),
                address(manager),
                address(a.hook),
                address(a.custodian),
                address(this),
                a.seats
            );
            for (uint256 i; i < table.length; ++i) {
                assertTrue(tokens[t].isRoute(table[i].caller, table[i].from, table[i].to), "canonical route");
            }
            assertFalse(tokens[t].isRoute(address(a.router), a.seats[0], a.seats[1]));
            assertFalse(tokens[t].isRoute(a.seats[0], a.seats[0], a.seats[1]));
            assertFalse(tokens[t].isRoute(address(a.router), address(a.custodian), address(manager)));
            assertFalse(tokens[t].isRoute(address(a.hook), address(a.custodian), address(this)));
            assertEq(tokens[t].routesHash(), ExecutionBindingV2.tokenRoutesHash(table));
        }
        // The RAW shock routes exist on RAW only.
        assertTrue(a.raw.isRoute(address(a.hook), address(a.custodian), address(manager)));
        assertTrue(a.raw.isRoute(address(manager), address(manager), address(a.custodian)));
        assertFalse(a.gc.isRoute(address(a.hook), address(a.custodian), address(manager)));
        assertFalse(a.part.isRoute(address(manager), address(manager), address(a.custodian)));
    }

    // -------------------------------------------------------------------------------------------- T2

    /// Adapted: there is no MarketController. An out-of-bounds or inexact seed cannot be admitted (see adv12), and an
    /// unadmitted attempt is unreachable. Here the authority copy of the bounds is pinned to the values of the hook.
    function testT2_seedBoundsAreCopiedExactly() public view {
        assertEq(authority.RAW_MIN_QTY(), 1_000);
        assertEq(authority.RAW_MAX_QTY(), 16_000);
        assertEq(authority.RAW_MIN_MGC(), 10_000_000);
        assertEq(authority.RAW_MAX_MGC(), 160_000_000);
        assertEq(authority.PART_MIN_QTY(), 375);
        assertEq(authority.PART_MAX_QTY(), 6_000);
        assertEq(authority.PART_MIN_MGC(), 10_800_000);
        assertEq(authority.PART_MAX_MGC(), 172_800_000);
        assertTrue(authority.reserveInBounds(true, 1_000, 10_000_000));
        assertFalse(authority.reserveInBounds(true, 999, 10_000_000));
        assertFalse(authority.reserveInBounds(false, 375, 10_799_999));
        assertTrue(authority.reserveInBounds(false, 6_000, 172_800_000));
    }

    // -------------------------------------------------------------------------------------------- T3

    function testT3_conservationAfterEveryOperationFamily() public {
        uint32 idx;
        // RAW buy, RAW sell, PART buy, PART sell, then the cap boundaries, E1 to E6 after each.
        _family(true, true, 100_400, ++idx);
        _family(true, false, 3, ++idx);
        _family(false, true, 250_000, ++idx);
        _family(false, false, 2, ++idx);
        _family(true, true, 800_000, ++idx); // large buy, output just under the 80-unit cap
        _family(true, false, 80, ++idx); // quantity cap
        _family(false, true, 1_000_000, ++idx); // large PART buy, output under the 40-unit cap
        _family(false, false, 40, ++idx); // PART quantity cap
    }

    function _family(bool rawPool, bool buy, uint128 amountIn, uint32 idx) private {
        PoolKey memory key = rawPool ? a.rawKey : a.partKey;
        (uint256 q, uint256 m) = a.hook.reserves(key.toId());
        uint256 bufferGc = a.gc.balanceOf(address(a.custodian));
        AttemptToken resource = rawPool ? a.raw : a.part;
        uint256 bufferRes = resource.balanceOf(address(a.custodian));
        SettlementCustodian.CustodianOp memory op = _op(a, rawPool, buy, amountIn, 0, 0, 1, idx);
        uint256 out = op.expectedAmountOut;
        assertGt(out, 0);

        vm.expectEmit(true, true, true, true, address(a.custodian));
        emit Settled(
            op.swap.logicalKey,
            op.swap.payloadCommitment,
            op.ordinal,
            0,
            address(buy ? a.gc : resource),
            amountIn,
            address(buy ? resource : a.gc),
            out
        );
        (uint256 gotIn, uint256 gotOut) = _swap(a, op);
        assertEq(gotIn, amountIn);
        assertEq(gotOut, out);
        (uint256 q1, uint256 m1) = a.hook.reserves(key.toId());
        if (buy) {
            assertEq(q1, q - out);
            assertEq(m1, m + amountIn);
            assertEq(a.gc.balanceOf(address(a.custodian)), bufferGc - amountIn);
            assertEq(resource.balanceOf(address(a.custodian)), bufferRes + out);
        } else {
            assertEq(q1, q + amountIn);
            assertEq(m1, m - out);
            assertEq(resource.balanceOf(address(a.custodian)), bufferRes - amountIn);
            assertEq(a.gc.balanceOf(address(a.custodian)), bufferGc + out);
        }
        assertEq(a.custodian.lastOrdinal(), op.ordinal);
        assertTrue(a.hook.consumed(op.swap.logicalKey));
        _assertConservation(a);
    }

    // -------------------------------------------------------------------------------------------- T5

    function testT5_preflightMismatchRevertsWithoutEffect() public {
        SettlementCustodian.CustodianOp memory good = _op(a, true, true, 100_400, 0, 0, 4, 2);
        uint256 bufferGc = a.gc.balanceOf(address(a.custodian));
        (uint256 q, uint256 m) = a.hook.reserves(a.rawKey.toId());

        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        op.expectedPrevQty = q + 1;
        vm.expectRevert(SettlementCustodian.StaleState.selector);
        _swap(a, op);
        op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        op.expectedPrevMgc = m - 1;
        vm.expectRevert(SettlementCustodian.StaleState.selector);
        _swap(a, op);
        op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        op.expectedAmountOut += 1;
        vm.expectRevert(SettlementCustodian.AmountMismatch.selector);
        _swap(a, op);
        op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        op.expectedAmountOut -= 1;
        vm.expectRevert(SettlementCustodian.AmountMismatch.selector);
        _swap(a, op);
        op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        op.expectedAmountIn = 100_399;
        vm.expectRevert(SettlementCustodian.AmountMismatch.selector);
        _swap(a, op);

        assertFalse(a.hook.consumed(good.swap.logicalKey));
        assertEq(a.gc.balanceOf(address(a.custodian)), bufferGc);
        assertEq(a.custodian.lastOrdinal(), 0);
        (uint256 q1, uint256 m1) = a.hook.reserves(a.rawKey.toId());
        assertEq(q1, q);
        assertEq(m1, m);
        _assertConservation(a);
        // The untouched plan still settles afterwards: a revert consumed nothing, not even the ordinal.
        _swap(a, good);
        assertEq(a.custodian.lastOrdinal(), 1);
    }

    // -------------------------------------------------------------------------------------------- T6

    function testT6_hookRevertOnPlanValidOpRollsEverythingBack() public {
        uint256 bufferGc = a.gc.balanceOf(address(a.custodian));
        // Altered minOut: SLIPPAGE inside the hook, wrapped by the PoolManager.
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, type(uint256).max, 0, 4, 2);
        vm.expectRevert(_hookRevert(a.hook, AgentCapitalMarketHook.SLIPPAGE.selector));
        _swap(a, op);
        // Input cap and a reserve bound failure.
        op = _op(a, true, true, 1_000_001, 0, 0, 4, 3);
        vm.expectRevert(_hookRevert(a.hook, AgentCapitalMarketHook.INPUT_CAP.selector));
        _swap(a, op);
        op = _op(a, true, true, 1, 0, 0, 4, 4);
        vm.expectRevert(_hookRevert(a.hook, AgentCapitalMarketHook.ZERO_OUTPUT.selector));
        _swap(a, op);
        // Nothing moved: no key consumed, no ordinal, no Seat balance, buffer intact.
        assertFalse(a.hook.consumed(op.swap.logicalKey));
        assertEq(a.custodian.lastOrdinal(), 0);
        assertEq(a.gc.balanceOf(address(a.custodian)), bufferGc);
        _assertConservation(a);
    }

    // -------------------------------------------------------------------------------------------- T7

    function testT7_shockInjectDrainZeroRealizedAndDuplicate() public {
        // Inject 5 percent at turn 1, drain 10 percent at turn 2.
        _shock(a, 1, true, 5);
        (uint256 q,) = a.hook.reserves(a.rawKey.toId());
        assertEq(q, 4_200);
        _assertConservation(a);
        _shock(a, 2, false, 10);
        (q,) = a.hook.reserves(a.rawKey.toId());
        assertEq(q, 3_780);
        _assertConservation(a);
        assertEq(a.raw.balanceOf(address(a.custodian)), 16_000 - 3_780);
        // The slot is consumed: a second shock for the same Turn and pool, even in the other direction, reverts.
        _shockReverts(a, 2, true, 5, AgentCapitalMarketHook.DuplicateShock.selector);
        _shockReverts(a, 1, true, 5, AgentCapitalMarketHook.DuplicateShock.selector);
        // An unscheduled shock has no valid proof.
        _shockReverts(a, 25, true, 5, AgentCapitalMarketHook.InvalidShockProof.selector);
        assertEq(a.custodian.lastOrdinal(), 2, "failed shocks consume no ordinal");
        // A swap after shocks still conserves.
        _swap(a, _op(a, true, true, 100_400, 0, 0, 3, 1));
        _assertConservation(a);
    }

    function testT7_drainClampsAtFloorThenZeroRealized() public {
        // 4,000 falls by 10 percent per Turn; the seventh drain is clamped to the 2,000 floor.
        for (uint32 turn = 1; turn <= 7; ++turn) {
            _shock(a, turn, false, 10);
            _assertConservation(a);
        }
        (uint256 q,) = a.hook.reserves(a.rawKey.toId());
        assertEq(q, 2_000, "clamped at the floor");
        // At the floor a drain realizes zero: the slot is still consumed and no token moves.
        uint256 vaultRaw = a.raw.balanceOf(address(a.custodian));
        _shock(a, 8, false, 10);
        (q,) = a.hook.reserves(a.rawKey.toId());
        assertEq(q, 2_000);
        assertEq(a.raw.balanceOf(address(a.custodian)), vaultRaw);
        bytes32 key = OperationIdentity.logicalShockKey(
            block.chainid, address(a.hook), a.binding.matchDomain, a.binding.scenarioId, 8, a.rawKey.toId()
        );
        assertTrue(a.hook.consumed(key));
        _shockReverts(a, 8, false, 5, AgentCapitalMarketHook.DuplicateShock.selector);
        _assertConservation(a);
    }

    function testT7_injectClampsAtCeilingWithExactBuffer() public {
        // Inject 10 percent per Turn until the 16,000 ceiling; the buffer of 12,000 RAW is exactly enough.
        uint32 turn;
        uint256 q = 4_000;
        while (q < 16_000) {
            _shock(a, ++turn, true, 10);
            (q,) = a.hook.reserves(a.rawKey.toId());
            _assertConservation(a);
        }
        assertEq(q, 16_000, "clamped at the ceiling");
        assertEq(a.raw.balanceOf(address(a.custodian)), 0, "buffer fully injected, never short");
        // A further inject realizes zero and still consumes the slot.
        _shock(a, ++turn, true, 5);
        (q,) = a.hook.reserves(a.rawKey.toId());
        assertEq(q, 16_000);
        _assertConservation(a);
    }

    // -------------------------------------------------------------------------------------------- T9

    function testT9_duplicateReorderedAndSkippedOrdinals() public {
        SettlementCustodian.CustodianOp memory first = _op(a, true, true, 100_400, 0, 0, 4, 1);
        SettlementCustodian.CustodianOp memory second = _op(a, true, true, 50_000, 0, 0, 4, 2);
        second.ordinal = 2;
        assertEq(second.expectedPrevQty, 4_000);
        // Reordered: the second plan op before the first.
        vm.expectRevert(SettlementCustodian.BadOrdinal.selector);
        _swap(a, second);
        // Skipped: ordinal 3 first.
        SettlementCustodian.CustodianOp memory skipped = _op(a, true, true, 100_400, 0, 0, 4, 1);
        skipped.ordinal = 3;
        vm.expectRevert(SettlementCustodian.BadOrdinal.selector);
        _swap(a, skipped);
        // Zero is never valid.
        skipped.ordinal = 0;
        vm.expectRevert(SettlementCustodian.BadOrdinal.selector);
        _swap(a, skipped);
        assertEq(a.custodian.lastOrdinal(), 0);
        assertFalse(a.hook.consumed(first.swap.logicalKey));

        _swap(a, first);
        // Duplicate submission of the identical authorization: same ordinal is stale.
        vm.expectRevert(SettlementCustodian.BadOrdinal.selector);
        _swap(a, first);
        // The same slot with the next ordinal is refused by the hook (consumed key), rolling back the funding.
        uint256 bufferGc = a.gc.balanceOf(address(a.custodian));
        SettlementCustodian.CustodianOp memory replay = _op(a, true, true, 100_400, 0, 0, 4, 1);
        vm.expectRevert(_hookRevert(a.hook, AgentCapitalMarketHook.OperationAlreadyConsumed.selector));
        _swap(a, replay);
        assertEq(a.gc.balanceOf(address(a.custodian)), bufferGc);
        assertEq(a.custodian.lastOrdinal(), 1);
        // The second plan op, re-derived from the state after the first, settles with the next ordinal.
        second = _op(a, true, true, 50_000, 0, 0, 4, 2);
        assertEq(second.ordinal, 2);
        _swap(a, second);
        assertEq(a.custodian.lastOrdinal(), 2);
        _assertConservation(a);
    }

    function testT9_deadlineBlock() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        vm.roll(op.deadlineBlock + 1);
        vm.expectRevert(SettlementCustodian.Expired.selector);
        _swap(a, op);
        vm.roll(op.deadlineBlock);
        _swap(a, op); // the deadline block itself is valid
    }

    // -------------------------------------------------------------------------------------------- T10

    function testT10_unknownOutcomeThenFenceLateAuthorizationReverts() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        // The authorization was broadcast but its result is unknown. Reconciliation: nothing consumed yet.
        assertFalse(a.hook.consumed(op.swap.logicalKey));
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, keccak256("quarantine journal"));
        // A late mined copy reverts and consumes nothing.
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        _swap(a, op);
        assertFalse(a.hook.consumed(op.swap.logicalKey), "reconcile reports NoSettlement");
        assertEq(a.custodian.lastOrdinal(), 0);
        (uint256 q, uint256 m) = a.hook.reserves(a.rawKey.toId());
        assertEq(q, 4_000);
        assertEq(m, 40_000_000);
        assertEq(authority.attempt(a.binding.attemptId).journalDigest, keccak256("quarantine journal"));
        _assertConservation(a);
    }

    // -------------------------------------------------------------------------------------------- T11

    function testT11_compromisedOperatorIsBounded() public {
        // Wrong pool (another hook), wrong seat, non-exact-input: refused.
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.swap.seat = 9;
        vm.expectRevert(SettlementCustodian.BadSeat.selector);
        _swap(a, op);
        // More than the buffer holds: refused before anything moves (RAW buffer is 12,000).
        op = _op(a, true, false, 12_001, 0, 0, 4, 2);
        vm.expectRevert(SettlementCustodian.InsufficientBuffer.selector);
        _swap(a, op);
        // The operator cannot move tokens directly.
        vm.startPrank(SWAP_OP);
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transfer(SWAP_OP, 1);
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transferFrom(address(a.custodian), SWAP_OP, 1);
        vm.stopPrank();
        // A self-consistent but unplanned op for a registered Seat IS accepted: this is the documented residual of a
        // compromised operator (bounded by fence and rotation, detected off-chain by the journal gate). It cannot
        // break conservation or touch another attempt.
        op = _op(a, true, true, 77_000, 0, 3, 5, 5);
        _swap(a, op);
        _assertConservation(a);
        // Rotation takes the capability away at once.
        vm.prank(OWNER);
        authority.rotateOperators(a.binding.attemptId, address(0xA0003), address(0xA0004));
        op = _op(a, true, true, 77_000, 0, 3, 5, 6);
        vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
        _swap(a, op);
    }

    // -------------------------------------------------------------------------------------------- T12

    function testT12_unauthorizedCallers() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        address[4] memory callers = [OUTSIDER, SWAP_OP, OWNER, address(this)];
        // The deployer of the custodian is the only account that may bind, and only once.
        vm.expectRevert(SettlementCustodian.AlreadyBound.selector);
        a.custodian.bind(a.router, a.hook, address(a.gc), address(a.raw), address(a.part));
        for (uint256 i; i < callers.length; ++i) {
            vm.startPrank(callers[i]);
            vm.expectRevert(SettlementCustodian.Unauthorized.selector);
            a.custodian.settleSwap(op); // only the authority
            if (callers[i] != address(this)) {
                vm.expectRevert(SettlementCustodian.Unauthorized.selector);
                a.custodian.bind(a.router, a.hook, address(a.gc), address(a.raw), address(a.part));
            }
            vm.expectRevert(AgentCapitalSwapRouter.Unauthorized.selector);
            a.router.executeSwap(op.swap); // only the custodian
            vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
            a.hook.applyRawShock(a.rawKey, 1, true, 5, _proof(a, 1, true, 5)); // only the authority
            vm.expectRevert(SettlementCustodian.Unauthorized.selector);
            a.custodian.consumeShockOrdinal(1, type(uint64).max, bytes32(0)); // only the authority
            vm.stopPrank();
        }
        // The authority and the shock operator cannot call the router; the operator cannot call the hook.
        vm.prank(address(authority));
        vm.expectRevert(AgentCapitalSwapRouter.Unauthorized.selector);
        a.router.executeSwap(op.swap);
        vm.prank(SHOCK_OP);
        vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
        a.hook.applyRawShock(a.rawKey, 1, true, 5, _proof(a, 1, true, 5));
        // Controller functions are frozen or spent.
        vm.expectRevert(AgentCapitalSwapRouter.RegistryFrozen.selector);
        a.router.registerSeat(9, address(0x9999));
        vm.expectRevert(AgentCapitalSwapRouter.RegistryFrozen.selector);
        a.router.freezeSeatRegistry();
        vm.expectRevert(AgentCapitalSwapRouter.Unauthorized.selector);
        a.router.bindHook(a.hook);
        vm.expectRevert(AgentCapitalMarketHook.AlreadySeeded.selector);
        a.hook.seed(a.rawKey, 4_000, 40_000_000);
        // Callbacks are internal only.
        vm.expectRevert();
        a.hook.unlockCallback("");
        vm.expectRevert(AgentCapitalSwapRouter.Unauthorized.selector);
        a.router.unlockCallback("");
        // Token transfers by any address are denied unless a canonical route.
        for (uint256 i; i < callers.length; ++i) {
            vm.prank(callers[i]);
            vm.expectRevert(AttemptToken.RouteDenied.selector);
            a.raw.transfer(OUTSIDER, 0);
        }
        assertFalse(a.hook.consumed(op.swap.logicalKey));
        _assertConservation(a);
    }

    // -------------------------------------------------------------------------------------------- T13

    function testT13_supplyAndRoutesFrozenAtBirth() public {
        AttemptToken[3] memory tokens = [a.gc, a.raw, a.part];
        for (uint256 t; t < 3; ++t) {
            assertTrue(tokens[t].finalized());
            assertEq(tokens[t].deployer(), address(0));
            vm.expectRevert(AttemptToken.AlreadyFinalized.selector);
            tokens[t].finalize(new AttemptToken.Route[](0), new address[](0), new uint256[](0));
            // No mint, burn or allow-list setter exists at all.
            (bool ok,) = address(tokens[t]).call(abi.encodeWithSignature("mint(address,uint256)", address(this), 1));
            assertFalse(ok, "no mint");
            (ok,) = address(tokens[t]).call(abi.encodeWithSignature("burn(uint256)", 1));
            assertFalse(ok, "no burn");
            (ok,) =
                address(tokens[t]).call(abi.encodeWithSignature("setSystemAddress(address,bool)", address(this), true));
            assertFalse(ok, "no allow-list setter");
            vm.expectRevert(AttemptToken.ApprovalsDisabled.selector);
            tokens[t].approve(address(this), 1);
        }
        // A replacement hook and router that try to pull on these tokens are denied (see the replay suite) and the
        // supply is unchanged after a full operation mix.
        _swap(a, _op(a, true, true, 100_400, 0, 0, 4, 1));
        _shock(a, 1, true, 5);
        assertEq(a.gc.totalSupply(), 229_000_000);
        assertEq(a.raw.totalSupply(), 16_000);
        assertEq(a.part.totalSupply(), 6_000);
        _assertConservation(a);
    }

    // -------------------------------------------------------------------------------------------- non-vector extras

    function testTokenTransferSemantics() public {
        // Zero-value moves on a route are allowed, an overdraft on a route reverts, events are emitted.
        vm.prank(address(a.custodian));
        a.gc.transfer(a.seats[0], 10);
        assertEq(a.gc.balanceOf(a.seats[0]), 10);
        vm.prank(address(a.custodian));
        a.gc.transferFrom(a.seats[0], address(a.custodian), 10);
        assertEq(a.gc.balanceOf(a.seats[0]), 0);
        vm.prank(address(a.custodian));
        vm.expectRevert(AttemptToken.InsufficientBalance.selector);
        a.gc.transferFrom(a.seats[0], address(a.custodian), 1);
        assertEq(a.gc.allowance(a.seats[0], address(a.custodian)), 0);
        assertEq(a.gc.decimals(), 3);
        assertEq(a.raw.decimals(), 0);
    }

    function testUnfinalizedTokenCannotMove() public {
        AttemptToken t = new AttemptToken("x", "X", 0);
        assertFalse(t.finalized());
        assertEq(t.deployer(), address(this));
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        t.transfer(OUTSIDER, 0);
        vm.prank(OUTSIDER);
        vm.expectRevert(AttemptToken.Unauthorized.selector);
        t.finalize(new AttemptToken.Route[](0), new address[](0), new uint256[](0));
        address[] memory holders = new address[](1);
        uint256[] memory amounts = new uint256[](2);
        vm.expectRevert(AttemptToken.LengthMismatch.selector);
        t.finalize(new AttemptToken.Route[](0), holders, amounts);
        amounts = new uint256[](1);
        vm.expectRevert(AttemptToken.ZeroAddress.selector);
        t.finalize(new AttemptToken.Route[](0), holders, amounts);
    }
}
