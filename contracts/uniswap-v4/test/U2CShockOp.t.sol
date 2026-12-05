// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AttemptFixture} from "./AttemptFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {AttemptToken} from "../src/tokens/AttemptToken.sol";
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

/// @notice Review finding F-2 closed: `DeploymentAuthority.executeShock(ShockOp)` binds a shock to the admitted binding
/// digest, the attempt, the recomputed logical key, the RAW pool, the expected pre-state (qty and mGC), the planned
/// post-state, the next ordinal of the attempt's ONE swap-and-shock sequence and an inclusive block deadline, and runs
/// validation, ordinal consumption, the hook's shock and the post-state check in one transaction. The `testGREEN_RED*`
/// tests are the GREEN conversions of `docs/integrations/uniswap/evidence/U2_F2_red_characterization.t.sol.txt`.
contract U2CShockOpTest is AttemptFixture {
    Attempt internal a;

    event ShockSettled(
        bytes32 indexed attemptId,
        uint64 indexed ordinal,
        bytes32 indexed logicalKey,
        uint32 turn,
        bool inject,
        uint256 magnitudePercent,
        uint256 prevQty,
        uint256 prevMgc,
        uint256 nextQty
    );
    event ShockOrdinalConsumed(uint64 indexed ordinal, bytes32 indexed logicalKey);

    struct Snap {
        uint256[3] vault;
        uint256[3] manager;
        uint256[3] claims;
        uint256 rq;
        uint256 rm;
        uint256 pq;
        uint256 pm;
        uint64 ordinal;
    }

    function setUp() public {
        _deployInfra();
        a = _deployAdmitted();
    }

    function _snap(Attempt memory x) internal view returns (Snap memory s) {
        AttemptToken[3] memory tokens = [x.gc, x.raw, x.part];
        for (uint256 t; t < 3; ++t) {
            s.vault[t] = tokens[t].balanceOf(address(x.custodian));
            s.manager[t] = tokens[t].balanceOf(address(manager));
            s.claims[t] = manager.balanceOf(address(x.hook), uint256(uint160(address(tokens[t]))));
        }
        (s.rq, s.rm) = x.hook.reserves(x.rawKey.toId());
        (s.pq, s.pm) = x.hook.reserves(x.partKey.toId());
        s.ordinal = x.custodian.lastOrdinal();
    }

    function _assertSame(Snap memory x, Snap memory y, string memory label) internal pure {
        assertEq(keccak256(abi.encode(x)), keccak256(abi.encode(y)), label);
    }

    function _expect(DeploymentAuthority.ShockOp memory op, bytes4 reason) internal {
        vm.prank(SHOCK_OP);
        vm.expectRevert(reason);
        authority.executeShock(op);
    }

    /// The failed op leaves every balance, book, ordinal and the logical key unchanged.
    function _expectAtomic(DeploymentAuthority.ShockOp memory op, bytes memory reason) internal {
        Snap memory s0 = _snap(a);
        bool consumed = a.hook.consumed(op.logicalKey);
        vm.prank(SHOCK_OP);
        (bool ok, bytes memory err) = address(authority).call(abi.encodeCall(authority.executeShock, (op)));
        assertFalse(ok, "must revert");
        assertEq(err, reason, "revert reason");
        _assertSame(s0, _snap(a), "rolled back");
        assertEq(a.hook.consumed(op.logicalKey), consumed, "logical key unchanged");
    }

    function _rawQty(Attempt memory x) internal view returns (uint256 q) {
        (q,) = x.hook.reserves(x.rawKey.toId());
    }

    // ------------------------------------------------------------------------------------------ correct execution

    function test_correctExpectedStateSettlesAndEmitsReceipts() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        assertEq(op.expectedPrevQty, 4_000);
        assertEq(op.expectedPrevMgc, 40_000_000);
        assertEq(op.expectedNextQty, 4_200);
        assertEq(op.ordinal, 1);
        vm.expectEmit(true, true, false, true, address(a.custodian));
        emit ShockOrdinalConsumed(1, op.logicalKey);
        vm.expectEmit(true, true, true, true, address(authority));
        emit ShockSettled(a.binding.attemptId, 1, op.logicalKey, 1, true, 5, 4_000, 40_000_000, 4_200);
        _execShock(op);
        assertEq(_rawQty(a), 4_200);
        assertEq(a.custodian.lastOrdinal(), 1);
        assertTrue(a.hook.consumed(op.logicalKey));
        _assertConservation(a);
    }

    // ------------------------------------------------------------------------------------------ stale state (RED 1)

    /// RED 1 converted: the planned pre-state is stale because a swap happened since planning.
    function testGREEN_RED1_shockAfterInterveningSwapAgainstStalePlanReverts() public {
        DeploymentAuthority.ShockOp memory planned = _shockOp(a, 1, true, 5); // planned at ordinal 1, 4,000 RAW
        planned.ordinal = 2; // the plan put a swap first
        _swap(a, _op(a, true, true, 800_000, 0, 0, 1, 1));
        _expectAtomic(planned, abi.encodeWithSelector(DeploymentAuthority.StaleState.selector));
        // A stale mGC alone is equally refused.
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        op.expectedPrevMgc += 1;
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.StaleState.selector));
        op = _shockOp(a, 1, true, 5);
        op.expectedPrevQty -= 1;
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.StaleState.selector));
        // Re-planned against the real state it settles.
        _execShock(_shockOp(a, 1, true, 5));
        assertEq(a.custodian.lastOrdinal(), 2);
    }

    // ------------------------------------------------------------------------------------------ deadline (RED 3)

    /// RED 3 converted: a shock planned for an early block is refused after its deadline; the deadline block itself is
    /// valid (inclusive, same semantics as swaps).
    function testGREEN_RED3_expiredDeadlineReverts() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        vm.roll(uint256(op.deadlineBlock) + 1);
        _expectAtomic(op, abi.encodeWithSelector(SettlementCustodian.Expired.selector));
        vm.roll(op.deadlineBlock);
        _execShock(op);
        assertEq(_rawQty(a), 4_200);
    }

    // ------------------------------------------------------------------------------------------ ordinals (RED 2)

    function test_wrongOrdinalTooLowTooHighOrReused() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        uint64[3] memory bad = [uint64(0), 2, type(uint64).max];
        for (uint256 i; i < bad.length; ++i) {
            op.ordinal = bad[i];
            _expectAtomic(op, abi.encodeWithSelector(SettlementCustodian.BadOrdinal.selector));
        }
        op.ordinal = 1;
        _execShock(op);
        // Reused: the identical op again (its planned pre-state is now stale as well), and the same ordinal re-planned
        // against the live state.
        _expect(op, DeploymentAuthority.StaleState.selector);
        DeploymentAuthority.ShockOp memory reused = _shockOp(a, 3, true, 5);
        reused.ordinal = 1;
        _expectAtomic(reused, abi.encodeWithSelector(SettlementCustodian.BadOrdinal.selector));
        // Too low after progress.
        DeploymentAuthority.ShockOp memory next = _shockOp(a, 2, false, 10);
        next.ordinal = 1;
        _expectAtomic(next, abi.encodeWithSelector(SettlementCustodian.BadOrdinal.selector));
        next.ordinal = 2;
        _execShock(next);
    }

    /// RED 2 converted: the plan is ordinal 1 = shock of Turn 1, ordinal 2 = swap. The swap cannot go first under the
    /// planned ordinal 2, and once a swap has taken ordinal 1 the planned shock (ordinal 1) is refused. Swaps and shocks
    /// share one sequence.
    function testGREEN_RED2_shockOutOfOrderRelativeToSwapsReverts() public {
        DeploymentAuthority.ShockOp memory shock = _shockOp(a, 1, true, 5);
        SettlementCustodian.CustodianOp memory swap = _op(a, true, true, 100_400, 0, 0, 1, 1);
        swap.ordinal = 2;
        vm.expectRevert(SettlementCustodian.BadOrdinal.selector);
        _swap(a, swap); // the swap cannot overtake the shock
        swap.ordinal = 1; // a different (unplanned) order: the swap takes ordinal 1
        _swap(a, swap);
        // The planned shock is refused: its pre-state no longer holds, and re-planned against the live state it still
        // cannot take the ordinal the swap consumed.
        _expectAtomic(shock, abi.encodeWithSelector(DeploymentAuthority.StaleState.selector));
        DeploymentAuthority.ShockOp memory replanned = _shockOp(a, 1, true, 5);
        replanned.ordinal = 1;
        _expectAtomic(replanned, abi.encodeWithSelector(SettlementCustodian.BadOrdinal.selector));
        assertEq(a.custodian.lastOrdinal(), 1);
    }

    /// RED 4 converted: two scheduled shocks planned as Turn 1 (ordinal 1) then Turn 2 (ordinal 2): the Turn 2 op
    /// cannot run first (its ordinal and its planned pre-state are both wrong).
    function testGREEN_RED4_laterTurnShockBeforeEarlierTurnReverts() public {
        DeploymentAuthority.ShockOp memory first = _shockOp(a, 1, true, 5);
        DeploymentAuthority.ShockOp memory second = _shockOp(a, 2, false, 10);
        second.ordinal = 2;
        second.expectedPrevQty = 4_200;
        second.expectedNextQty = 3_780;
        _expectAtomic(second, abi.encodeWithSelector(DeploymentAuthority.StaleState.selector));
        second.expectedPrevQty = 4_000; // even a pre-state that matches cannot skip the ordinal
        second.expectedNextQty = 3_600;
        _expectAtomic(second, abi.encodeWithSelector(SettlementCustodian.BadOrdinal.selector));
        _execShock(first);
        second.expectedPrevQty = 4_200;
        second.expectedNextQty = 3_780;
        _execShock(second);
        assertEq(_rawQty(a), 3_780);
    }

    // ------------------------------------------------------------------------------------------ duplicates

    function test_duplicateShockOperationReverts() public {
        _shock(a, 1, true, 5);
        // The same slot with the next ordinal, either direction: the hook refuses (consumed key) and rolls back.
        DeploymentAuthority.ShockOp memory again = _shockOp(a, 1, true, 5);
        _expectAtomic(again, abi.encodeWithSelector(AgentCapitalMarketHook.DuplicateShock.selector));
        again = _shockOp(a, 1, false, 10);
        _expectAtomic(again, abi.encodeWithSelector(AgentCapitalMarketHook.DuplicateShock.selector));
        assertEq(a.custodian.lastOrdinal(), 1);
    }

    // ------------------------------------------------------------------------------------------ zero realized (RED 5)

    function test_validZeroRealizedShockConsumesOrdinalAndKey() public {
        Params memory p = _params();
        p.matchIndex = 1;
        p.rawQty = 2_000;
        p.rawMgc = 20_000_000;
        Attempt memory f = _build(p);
        _admit(f);
        uint256 vaultRaw = f.raw.balanceOf(address(f.custodian));
        DeploymentAuthority.ShockOp memory op = _shockOp(f, 1, false, 10);
        assertEq(op.expectedNextQty, 2_000, "planned zero realized");
        _execShock(op);
        assertEq(_rawQty(f), 2_000);
        assertEq(f.raw.balanceOf(address(f.custodian)), vaultRaw, "no token moved");
        assertEq(f.custodian.lastOrdinal(), 1, "ordinal consumed");
        assertTrue(f.hook.consumed(op.logicalKey), "logical key consumed");
        // The next op of the sequence uses the next ordinal: a swap, then another shock.
        _swap(f, _op(f, true, true, 100_400, 0, 0, 1, 1));
        assertEq(f.custodian.lastOrdinal(), 2);
        _shock(f, 2, true, 5);
        assertEq(f.custodian.lastOrdinal(), 3);
        _assertConservation(f);
    }

    /// RED 5 converted: a realized amount different from the plan (zero where the plan expected 400, or non-zero where
    /// the plan expected zero) fails the post-state check and rolls back.
    function testGREEN_RED5_realizedDifferentFromPlanReverts() public {
        for (uint32 turn = 1; turn <= 7; ++turn) {
            _shock(a, turn, false, 10);
        }
        assertEq(_rawQty(a), 2_000);
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 8, false, 10);
        op.expectedNextQty = 1_600; // the plan expected 400 drained; the floor realizes 0
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.ShockMismatch.selector));
        op = _shockOp(a, 8, true, 5);
        op.expectedNextQty = op.expectedPrevQty; // the plan expected zero; 100 is injected
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.ShockMismatch.selector));
        op.expectedNextQty += 1; // off by one
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.ShockMismatch.selector));
        _shock(a, 8, true, 5);
        assertEq(_rawQty(a), 2_100);
    }

    // ------------------------------------------------------------------------------------------ membership proof

    function test_membershipProofCorrectAndInvalid() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 3, false, 5);
        assertGt(op.proof.length, 0);
        bytes32[] memory good = op.proof;
        op.proof = _proof(a, 3, true, 5); // a proof of another leaf
        _expectAtomic(op, abi.encodeWithSelector(AgentCapitalMarketHook.InvalidShockProof.selector));
        op.proof = new bytes32[](0);
        _expectAtomic(op, abi.encodeWithSelector(AgentCapitalMarketHook.InvalidShockProof.selector));
        op.proof = good;
        op.proof[0] = bytes32(uint256(good[0]) ^ 1);
        _expectAtomic(op, abi.encodeWithSelector(AgentCapitalMarketHook.InvalidShockProof.selector));
        op = _shockOp(a, 3, false, 5);
        _execShock(op);
        assertTrue(a.hook.consumed(op.logicalKey));
    }

    // ------------------------------------------------------------------------------------------ fence

    function test_fencedOrCompletedAttemptRejectsShocks() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, bytes32(0));
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.NotAdmitted.selector));
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        _admit(b);
        DeploymentAuthority.ShockOp memory opB = _shockOp(b, 1, true, 5);
        vm.prank(OWNER);
        authority.complete(b.binding.attemptId, bytes32(0));
        _expect(opB, DeploymentAuthority.NotAdmitted.selector);
        assertEq(b.custodian.lastOrdinal(), 0);
        assertFalse(b.hook.consumed(opB.logicalKey));
    }

    // ------------------------------------------------------------------------------------------ atomicity

    function test_failedSettlementIsAtomic() public {
        _swap(a, _op(a, true, true, 100_400, 0, 0, 1, 1));
        // post-state mismatch (after the hook has already moved RAW and consumed the key inside the transaction)
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 10);
        op.expectedNextQty -= 1;
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.ShockMismatch.selector));
        // bad proof (after the ordinal was taken inside the transaction)
        op = _shockOp(a, 1, true, 10);
        op.proof = _proof(a, 1, false, 10);
        _expectAtomic(op, abi.encodeWithSelector(AgentCapitalMarketHook.InvalidShockProof.selector));
        // bad logical key, wrong binding, unscheduled magnitude
        op = _shockOp(a, 1, true, 10);
        op.logicalKey = bytes32(uint256(op.logicalKey) ^ 1);
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.BadShockKey.selector));
        op = _shockOp(a, 1, true, 11);
        _expectAtomic(op, abi.encodeWithSelector(AgentCapitalMarketHook.PARAMS.selector));
        _assertConservation(a);
        _shock(a, 1, true, 10);
        assertEq(a.custodian.lastOrdinal(), 2);
    }

    function test_logicalKeyMustBeTheRecomputedKey() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        op.logicalKey = OperationIdentity.logicalShockKey(
            block.chainid, address(a.hook), a.binding.matchDomain, a.binding.scenarioId, 2, a.rawKey.toId()
        ); // the key of another Turn
        _expect(op, DeploymentAuthority.BadShockKey.selector);
        op.logicalKey = OperationIdentity.logicalShockKey(
            block.chainid, address(a.hook), a.binding.matchDomain, a.binding.scenarioId, 1, a.partKey.toId()
        ); // the key of the PART pool
        _expect(op, DeploymentAuthority.BadShockKey.selector);
    }

    // ------------------------------------------------------------------------------------------ shocks and swaps

    function test_shockFollowedBySwapUsesNextOrdinalAndPostShockState() public {
        SettlementCustodian.CustodianOp memory stale = _op(a, true, true, 100_400, 0, 0, 1, 1); // planned pre-shock
        _shock(a, 1, true, 5);
        vm.expectRevert(SettlementCustodian.BadOrdinal.selector);
        _swap(a, stale); // the shock took ordinal 1
        stale.ordinal = 2;
        vm.expectRevert(SettlementCustodian.StaleState.selector);
        _swap(a, stale); // the RAW pool moved
        SettlementCustodian.CustodianOp memory fresh = _op(a, true, true, 100_400, 0, 0, 1, 1);
        assertEq(fresh.ordinal, 2);
        assertEq(fresh.expectedPrevQty, 4_200);
        _swap(a, fresh);
        assertEq(a.custodian.lastOrdinal(), 2);
        _assertConservation(a);
    }

    function test_consecutiveShocksAndInterleavedSwaps() public {
        _shock(a, 1, true, 10); // ordinal 1
        _shock(a, 2, true, 10); // ordinal 2
        _swap(a, _op(a, false, true, 250_000, 0, 1, 2, 1)); // ordinal 3, PART
        _shock(a, 3, false, 5); // ordinal 4
        _swap(a, _op(a, true, false, 20, 0, 2, 3, 1)); // ordinal 5, RAW
        _shock(a, 4, false, 10); // ordinal 6
        assertEq(a.custodian.lastOrdinal(), 6);
        _assertConservation(a);
    }

    /// RAW backing after shocks: manager balance and hook claims equal the RAW book, the buffer is the complement;
    /// GC and PART (books, claims, manager and buffer) are unchanged by every shock.
    function test_rawBackingCorrectAndGcPartUnchangedAcrossShocks() public {
        bool[6] memory inject = [true, true, false, true, false, false];
        for (uint32 i; i < 6; ++i) {
            Snap memory s0 = _snap(a);
            _shock(a, i + 1, inject[i], i % 2 == 0 ? 10 : 5);
            Snap memory s1 = _snap(a);
            for (uint256 t; t < 3; t += 2) {
                assertEq(s1.vault[t], s0.vault[t], "GC/PART buffer unchanged");
                assertEq(s1.manager[t], s0.manager[t], "GC/PART manager unchanged");
                assertEq(s1.claims[t], s0.claims[t], "GC/PART claims unchanged");
            }
            assertEq(s1.rm, s0.rm, "RAW mGC unchanged");
            assertEq(s1.pq, s0.pq, "PART qty unchanged");
            assertEq(s1.pm, s0.pm, "PART mGC unchanged");
            assertEq(s1.claims[1], s1.rq, "RAW claims equal the RAW book");
            assertEq(s1.manager[1], s1.rq, "RAW manager balance equals the RAW book");
            assertEq(s1.vault[1] + s1.rq, 16_000, "RAW buffer conservation");
            assertEq(s1.vault[1] + s1.manager[1], s0.vault[1] + s0.manager[1], "RAW conserved");
            _assertConservation(a);
        }
    }

    // ------------------------------------------------------------------------------------------ wrong pool / identity

    function test_wrongPoolKeyRejected() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        op.key = a.partKey;
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.WrongPool.selector));
        op.key = a.rawKey;
        op.key.tickSpacing = 60; // same hook, not the admitted pool
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.WrongPool.selector));
        op.key = PoolKey(a.rawKey.currency0, a.rawKey.currency1, 0, 1, IHooks(address(0xBEEF)));
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.WrongHook.selector));
        // Another admitted attempt's RAW key (a foreign hook).
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        _admit(b);
        op.key = b.rawKey;
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.WrongHook.selector));
    }

    function test_wrongBindingDigestRejected() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        op.bindingDigest = bytes32(uint256(op.bindingDigest) ^ 1);
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.BindingMismatch.selector));
        op.bindingDigest = bytes32(0);
        _expectAtomic(op, abi.encodeWithSelector(DeploymentAuthority.BindingMismatch.selector));
        SettlementCustodian.CustodianOp memory swap = _op(a, true, true, 100_400, 0, 0, 1, 1);
        vm.prank(SWAP_OP);
        vm.expectRevert(DeploymentAuthority.BindingMismatch.selector);
        authority.executeSwap(a.binding.attemptId, bytes32(uint256(_digest(a)) ^ 1), swap);
        assertEq(a.custodian.lastOrdinal(), 0);
    }

    function test_nonOperatorRejected() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        address[5] memory callers = [OUTSIDER, SWAP_OP, OWNER, address(this), a.seats[0]];
        for (uint256 i; i < callers.length; ++i) {
            vm.prank(callers[i]);
            vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
            authority.executeShock(op);
            vm.prank(callers[i]);
            vm.expectRevert(SettlementCustodian.Unauthorized.selector);
            a.custodian.consumeShockOrdinal(1, type(uint64).max, op.logicalKey);
            vm.prank(callers[i]);
            vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
            a.hook.applyRawShock(op.key, op.turn, op.inject, op.magnitudePercent, op.proof);
        }
        assertEq(a.custodian.lastOrdinal(), 0);
        _execShock(op);
    }
}
