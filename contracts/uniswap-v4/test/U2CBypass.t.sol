// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AttemptFixture} from "./AttemptFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {AttemptToken} from "../src/tokens/AttemptToken.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

/// @notice Owner requirements of Checkpoint 2: no direct-call bypass of the authority path, fixed routes that bind the
/// caller, atomic residual verification, and isolation of fenced backing.
contract U2CBypassTest is AttemptFixture {
    Attempt internal a;
    address internal constant NEW_SWAP = address(0xA0003);
    address internal constant NEW_SHOCK = address(0xA0004);

    function setUp() public {
        _deployInfra();
        a = _deployAdmitted();
    }

    function _fails(address target, bytes memory data) private returns (bool ok) {
        (ok,) = target.call(data);
    }

    /// Every state-changing entry point of hook, router, custodian and token, called directly by the controller, the
    /// deployer (the same account here), the owner, the current and the former operators and an outsider.
    function testNoDirectCallerReachesSettlementOrMovesTokens() public {
        // Rotate so that SWAP_OP and SHOCK_OP are FORMER operators.
        vm.prank(OWNER);
        authority.rotateOperators(a.binding.attemptId, NEW_SWAP, NEW_SHOCK);
        address[8] memory callers = [address(this), OWNER, SWAP_OP, SHOCK_OP, NEW_SWAP, NEW_SHOCK, OUTSIDER, a.seats[0]];
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        bytes32[] memory proof = _proof(a, 1, true, 5);
        DeploymentAuthority.ShockOp memory shock = _shockOp(a, 1, true, 5);
        AttemptToken.Route[] memory none = new AttemptToken.Route[](0);
        for (uint256 i; i < callers.length; ++i) {
            vm.startPrank(callers[i]);
            // custodian: settleSwap is authority-only, bind is spent
            assertFalse(
                _fails(address(a.custodian), abi.encodeCall(a.custodian.settleSwap, (op))), "custodian.settleSwap"
            );
            assertFalse(
                _fails(
                    address(a.custodian),
                    abi.encodeCall(a.custodian.bind, (a.router, a.hook, address(a.gc), address(a.raw), address(a.part)))
                ),
                "custodian.bind"
            );
            // custodian: the shock ordinal is authority-only (F-2)
            assertFalse(
                _fails(
                    address(a.custodian),
                    abi.encodeCall(a.custodian.consumeShockOrdinal, (1, type(uint64).max, shock.logicalKey))
                ),
                "custodian.consumeShockOrdinal"
            );
            // authority: every caller except the current shock operator is a non-operator or a former operator
            if (callers[i] != NEW_SHOCK) {
                assertFalse(
                    _fails(address(authority), abi.encodeCall(authority.executeShock, (shock))),
                    "authority.executeShock"
                );
            }
            // router: executeSwap is custodian-only; registry and hook binding are frozen or spent
            assertFalse(
                _fails(address(a.router), abi.encodeCall(a.router.executeSwap, (op.swap))), "router.executeSwap"
            );
            assertFalse(
                _fails(address(a.router), abi.encodeCall(a.router.registerSeat, (9, address(0x9999)))), "registerSeat"
            );
            assertFalse(_fails(address(a.router), abi.encodeCall(a.router.freezeSeatRegistry, ())), "freeze");
            assertFalse(_fails(address(a.router), abi.encodeCall(a.router.bindHook, (a.hook))), "bindHook");
            assertFalse(
                _fails(address(a.router), abi.encodeCall(a.router.unlockCallback, (""))), "router.unlockCallback"
            );
            // hook: shocks are authority-only, seeding is spent, callbacks are manager-only
            assertFalse(
                _fails(address(a.hook), abi.encodeCall(a.hook.applyRawShock, (a.rawKey, 1, true, 5, proof))),
                "hook.applyRawShock"
            );
            assertFalse(
                _fails(address(a.hook), abi.encodeCall(a.hook.seed, (a.rawKey, 4_000, 40_000_000))), "hook.seed"
            );
            assertFalse(_fails(address(a.hook), abi.encodeCall(a.hook.unlockCallback, (""))), "hook.unlockCallback");
            // tokens: no finalize, no approval, no transfer outside a route
            AttemptToken[3] memory tokens = [a.gc, a.raw, a.part];
            for (uint256 t; t < 3; ++t) {
                address tk = address(tokens[t]);
                assertFalse(
                    _fails(tk, abi.encodeCall(tokens[t].finalize, (none, new address[](0), new uint256[](0)))),
                    "finalize"
                );
                assertFalse(_fails(tk, abi.encodeCall(tokens[t].approve, (callers[i], 1))), "approve");
                assertFalse(_fails(tk, abi.encodeCall(tokens[t].transfer, (OUTSIDER, 0))), "transfer");
                assertFalse(
                    _fails(tk, abi.encodeCall(tokens[t].transferFrom, (address(a.custodian), callers[i], 0))),
                    "pull buffer"
                );
                assertFalse(
                    _fails(tk, abi.encodeCall(tokens[t].transferFrom, (a.seats[0], callers[i], 0))), "pull seat"
                );
            }
            vm.stopPrank();
        }
        // The only callers that work are the authority's current operators, through the authority.
        vm.prank(SWAP_OP);
        vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
        authority.executeSwap(a.binding.attemptId, _digest(a), op);
        vm.prank(NEW_SWAP);
        authority.executeSwap(a.binding.attemptId, _digest(a), op);
        assertTrue(a.hook.consumed(op.swap.logicalKey));
        assertEq(a.custodian.lastOrdinal(), 1, "no failed call consumed an ordinal");
        shock = _shockOp(a, 1, true, 5); // re-planned against the post-swap state: ordinal 2
        assertEq(shock.ordinal, 2);
        vm.prank(NEW_SHOCK);
        authority.executeShock(shock);
        assertTrue(a.hook.consumed(shock.logicalKey));
        _assertConservation(a);
    }

    function testFenceAndCompleteStopBothSwapsAndShocks() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, bytes32(0));
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        _swap(a, op);
        _shockReverts(a, 1, true, 5, DeploymentAuthority.NotAdmitted.selector);

        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        _admit(b);
        SettlementCustodian.CustodianOp memory opB = _op(b, true, true, 100_400, 0, 0, 4, 1);
        vm.prank(OWNER);
        authority.complete(b.binding.attemptId, bytes32(0));
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        _swap(b, opB);
        _shockReverts(b, 1, true, 5, DeploymentAuthority.NotAdmitted.selector);
        // No direct path either: the custodian and the hook refuse everyone but the authority.
        vm.prank(SWAP_OP);
        vm.expectRevert(SettlementCustodian.Unauthorized.selector);
        b.custodian.settleSwap(opB);
        vm.prank(SHOCK_OP);
        vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
        b.hook.applyRawShock(b.rawKey, 1, true, 5, _proof(b, 1, true, 5));
        vm.prank(SHOCK_OP);
        vm.expectRevert(SettlementCustodian.Unauthorized.selector);
        b.custodian.consumeShockOrdinal(1, type(uint64).max, bytes32(0));
        assertEq(b.custodian.lastOrdinal(), 0);
    }

    function testRouteTableCannotChangeAfterAdmission() public {
        bytes32[3] memory hashes = [a.gc.routesHash(), a.raw.routesHash(), a.part.routesHash()];
        AttemptToken[3] memory tokens = [a.gc, a.raw, a.part];
        string[5] memory setters = [
            "setRoute(address,address,address,bool)",
            "addRoute(address,address,address)",
            "setSystemAddress(address,bool)",
            "transferOwnership(address)",
            "setDeployer(address)"
        ];
        address[3] memory who = [address(this), OWNER, address(authority)];
        for (uint256 t; t < 3; ++t) {
            assertEq(tokens[t].deployer(), address(0));
            for (uint256 w; w < 3; ++w) {
                vm.startPrank(who[w]);
                for (uint256 s; s < setters.length; ++s) {
                    (bool ok,) =
                        address(tokens[t]).call(abi.encodeWithSignature(setters[s], OUTSIDER, OUTSIDER, OUTSIDER, true));
                    assertFalse(ok, "no setter exists");
                }
                vm.expectRevert(AttemptToken.AlreadyFinalized.selector);
                tokens[t].finalize(new AttemptToken.Route[](0), new address[](0), new uint256[](0));
                vm.stopPrank();
            }
        }
        // A full operation mix leaves the tables untouched.
        _swap(a, _op(a, true, true, 100_400, 0, 0, 4, 1));
        _shock(a, 1, true, 5);
        for (uint256 t; t < 3; ++t) {
            assertEq(tokens[t].routesHash(), hashes[t]);
            assertFalse(tokens[t].isRoute(OUTSIDER, OUTSIDER, OUTSIDER));
        }
    }

    /// Every canonical route authorizes exactly its caller: any other caller initiating the same (from, to) pair is denied.
    function testEveryRouteRejectsEveryWrongCaller() public {
        address mgr = address(manager);
        address vault = address(a.custodian);
        address[12] memory callers = [
            address(this),
            OWNER,
            SWAP_OP,
            SHOCK_OP,
            OUTSIDER,
            address(authority),
            address(a.router),
            address(a.hook),
            mgr,
            vault,
            a.seats[0],
            a.seats[1]
        ];
        AttemptToken[3] memory tokens = [a.gc, a.raw, a.part];
        uint256 positives;
        for (uint256 t; t < 3; ++t) {
            bool isRaw = t == 1;
            for (uint256 s; s < a.seats.length; ++s) {
                address seat = a.seats[s];
                positives += _pair(tokens[t], callers, seat, mgr, address(a.router)); // input leg
                positives += _pair(tokens[t], callers, mgr, seat, mgr); // output leg
                positives += _pair(tokens[t], callers, vault, seat, vault); // funding
                positives += _pair(tokens[t], callers, seat, vault, vault); // pull-back
            }
            positives += _pair(tokens[t], callers, address(this), mgr, address(a.hook)); // seed
            positives += _pair(tokens[t], callers, vault, mgr, isRaw ? address(a.hook) : address(0)); // inject
            positives += _pair(tokens[t], callers, mgr, vault, isRaw ? mgr : address(0)); // drain
        }
        // 3 tokens x 6 Seats x 4 legs + 3 seeds + 2 RAW shock routes: every canonical route was exercised positively.
        assertEq(positives, 3 * 6 * 4 + 3 + 2);
    }

    /// @return positive 1 if the authorized caller succeeded (zero-value move on a route), else 0.
    function _pair(AttemptToken token, address[12] memory callers, address from, address to, address authorized)
        private
        returns (uint256 positive)
    {
        for (uint256 i; i < callers.length; ++i) {
            vm.prank(callers[i]);
            (bool ok, bytes memory data) = address(token).call(abi.encodeCall(token.transferFrom, (from, to, 0)));
            if (callers[i] == authorized) {
                assertTrue(ok, "authorized caller");
                positive = 1;
            } else {
                assertFalse(ok, "wrong caller");
                assertEq(bytes4(data), AttemptToken.RouteDenied.selector, "RouteDenied");
            }
        }
    }

    function testResidualZeroInEveryCurrencyAndMismatchRevertsWhole() public {
        uint256 gcBuf = a.gc.balanceOf(address(a.custodian));
        uint256 rawBuf = a.raw.balanceOf(address(a.custodian));
        uint256 partBuf = a.part.balanceOf(address(a.custodian));
        // Induced mismatches on a buy and on a sell: the whole transaction reverts, nothing is left on any Seat.
        for (uint32 k; k < 2; ++k) {
            SettlementCustodian.CustodianOp memory op =
                _op(a, true, k == 0, k == 0 ? 100_400 : 3, 0, uint8(k), 4, k + 1);
            op.expectedAmountOut += 1;
            vm.expectRevert(SettlementCustodian.AmountMismatch.selector);
            _swap(a, op);
            for (uint256 i; i < a.seats.length; ++i) {
                assertEq(a.gc.balanceOf(a.seats[i]), 0);
                assertEq(a.raw.balanceOf(a.seats[i]), 0);
                assertEq(a.part.balanceOf(a.seats[i]), 0);
            }
            assertFalse(a.hook.consumed(op.swap.logicalKey));
        }
        assertEq(a.gc.balanceOf(address(a.custodian)), gcBuf);
        assertEq(a.raw.balanceOf(address(a.custodian)), rawBuf);
        assertEq(a.part.balanceOf(address(a.custodian)), partBuf);
        assertEq(a.custodian.lastOrdinal(), 0);
        // Successful ops leave zero on every Seat in all three currencies, for several Seats.
        for (uint8 seat; seat < 3; ++seat) {
            _swap(a, _op(a, true, true, 100_000, 0, seat, 5, seat));
            _swap(a, _op(a, false, false, 2, 0, seat, 6, seat));
            _assertConservation(a);
        }
    }

    function testFencedBackingCannotFundReplacementAttempt() public {
        uint256 gcBuf = a.gc.balanceOf(address(a.custodian));
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, bytes32(0));
        Params memory p = _params();
        p.attempt = 1;
        Attempt memory next = _build(p);
        _admit(next);
        // The replacement cannot name the fenced tokens, vault, hook or router (single-use and wiring checks).
        assertTrue(authority.tokenUsed(address(a.gc)) && authority.vaultUsed(address(a.custodian)));
        // The fenced buffer cannot be moved to the replacement by anyone, including the old custodian and the new one.
        vm.prank(address(a.custodian));
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transfer(address(next.custodian), 1);
        vm.prank(address(next.custodian));
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transferFrom(address(a.custodian), address(next.custodian), 1);
        vm.prank(address(authority));
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transferFrom(address(a.custodian), address(next.custodian), 1);
        assertEq(a.gc.balanceOf(address(a.custodian)), gcBuf, "stranded, never spendable");
        // A binding for another attempt that reuses the fenced backing is refused.
        Params memory p2 = _params();
        p2.matchIndex = 1;
        Attempt memory reuse = _build(p2);
        reuse.binding.gc = address(a.gc);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(reuse.binding, reuse.ref);
        reuse = _build(p2);
        reuse.binding.vault = address(a.custodian);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(reuse.binding, reuse.ref);
    }
}
