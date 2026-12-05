// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Test} from "@uniswap/v4-core/lib/forge-std/src/Test.sol";
import {MarketFixture} from "./MarketFixture.sol";
import {AttemptFixture} from "./AttemptFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {ExecutionBindingV1} from "../src/lib/ExecutionBindingV1.sol";
import {ExecutionBindingV2} from "../src/lib/ExecutionBindingV2.sol";
import {MatchIdentityV1} from "../src/lib/MatchIdentityV1.sol";
import {AttemptToken} from "../src/tokens/AttemptToken.sol";
import {MerkleSchedule} from "./MerkleSchedule.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {IUnlockCallback} from "@uniswap/v4-core/src/interfaces/callback/IUnlockCallback.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {SwapParams} from "@uniswap/v4-core/src/types/PoolOperation.sol";

/// @notice STEP 1 RED, kept as evidence and as a LEGACY-ONLY characterization.
/// The reviewer's same-domain redeployment attack against the legacy fixture (`ControlledGameToken`, one unrestricted
/// executor). Before U2 this test asserted the SAFE outcome and FAILED with
///   `[FAIL: RED: replacement deployment settled an already-settled slot]
///    test_RED_replacementDeploymentMustNotSettleSettledSlot() (gas: 170611424)`
/// (reproduced in this repo at the start of Checkpoint 2). U2 does not change the legacy token or the audited hook
/// and router, so the legacy fixture is still vulnerable. The assertions below now state that honestly. The attempt
/// fixture prevents the same attack (U2CAttemptReplayTest).
contract U2CLegacyAttackCharacterizationTest is MarketFixture {
    function setUp() public {
        _deployMarket(true, false);
        gc.mint(PAYER, 10_000_000);
        _initialize();
        hook.seed(rawKey, 4_000, 40_000_000);
        hook.seed(partKey, 1_500, 43_200_000);
    }

    /// LEGACY ONLY: asserts that the attack SUCCEEDS on the legacy fixture. Never a property of integrated mode.
    function testLegacyOnly_replacementDeploymentStillSettlesSettledSlot() public {
        AgentCapitalSwapRouter.OperationSwap memory op1 =
            _operationAt(rawKey, _order(rawKey, true, false, 100_400, 0), 0, 4, 2);
        vm.prank(EXECUTOR);
        router.executeSwap(op1);
        uint256 gcAfterFirst = gc.balanceOf(PAYER);

        (AgentCapitalSwapRouter r2, AgentCapitalMarketHook h2, PoolKey memory k2) =
            _otherMarket(DOMAIN, SCENARIO, hook.shockScheduleRoot());
        AgentCapitalSwapRouter.OperationSwap memory op2 =
            AgentCapitalSwapRouter.OperationSwap(k2, 4, 0, 2, 0, 0, op1.zeroForOne, op1.amountSpecified, op1.minOut);
        op2.logicalKey = _logicalKey(op2, address(h2), DOMAIN, SCENARIO);
        op2.payloadCommitment = _payloadCommitment(op2, r2.seatAccount(0));
        vm.prank(EXECUTOR);
        (bool ok,) = address(r2).call(abi.encodeCall(r2.executeSwap, (op2)));
        assertTrue(ok, "LEGACY ONLY: the replacement deployment settles the settled slot");
        assertEq(gcAfterFirst - gc.balanceOf(PAYER), 100_400, "LEGACY ONLY: the Seat is debited a second time");
    }
}

/// @dev Tiny router that talks to the PoolManager but is not the hook's router.
contract RogueRouter is IUnlockCallback {
    IPoolManager internal immutable _manager;

    constructor(IPoolManager manager_) {
        _manager = manager_;
    }

    function trySwap(PoolKey memory key, SwapParams memory params, bytes memory hookData) external {
        _manager.unlock(abi.encode(key, params, hookData));
    }

    function unlockCallback(bytes calldata data) external returns (bytes memory) {
        (PoolKey memory key, SwapParams memory params, bytes memory hookData) =
            abi.decode(data, (PoolKey, SwapParams, bytes));
        _manager.swap(key, params, hookData);
        return "";
    }
}

/// @dev Custodian look-alike that re-enters the authority from inside `settleSwap`.
contract ReentrantCustodian {
    address public immutable authorizer;
    address public router;
    address public hook;
    address public gc;
    address public raw;
    address public part;
    bool public bound;
    uint64 public lastOrdinal;
    bytes32 public armedAttempt;
    bytes32 public armedDigest;
    bool public reentryBlocked;
    bytes public reentryError;

    constructor(address authorizer_) {
        authorizer = authorizer_;
    }

    function arm(bytes32 attemptId, bytes32 digest) external {
        armedAttempt = attemptId;
        armedDigest = digest;
    }

    function bind(address router_, address hook_, address gc_, address raw_, address part_) external {
        (router, hook, gc, raw, part, bound) = (router_, hook_, gc_, raw_, part_, true);
    }

    function settleSwap(SettlementCustodian.CustodianOp calldata op) external returns (uint256, uint256) {
        (bool ok, bytes memory err) =
            authorizer.call(abi.encodeCall(DeploymentAuthority.executeSwap, (armedAttempt, armedDigest, op)));
        reentryBlocked = !ok;
        reentryError = err;
        return (0, 0);
    }
}

/// @notice STEP 3 GREEN: the same attack on an admitted attempt fixture, plus the 20 adversarial tests of
/// U2-C section 9.3. Every test uses `AttemptToken` triples, the SettlementCustodian and the DeploymentAuthority.
contract U2CAttemptReplayTest is AttemptFixture {
    Attempt internal a;
    address internal constant ATTACKER_EXECUTOR = address(0xBAD1);
    address internal constant ATTACKER_SHOCK = address(0xBAD2);
    address internal constant ATTACKER_VAULT = address(0xBAD3);

    function setUp() public {
        _deployInfra();
        a = _deployAdmitted();
    }

    /// Replacement router and hook with the identical domain, scenario and shock root, attacker executor and vault.
    function _replacement() internal returns (AgentCapitalSwapRouter r2, AgentCapitalMarketHook h2, PoolKey memory k2) {
        r2 = new AgentCapitalSwapRouter(manager, ATTACKER_EXECUTOR);
        h2 = _etchHook(
            abi.encode(
                manager,
                r2,
                Currency.wrap(address(a.gc)),
                Currency.wrap(address(a.raw)),
                Currency.wrap(address(a.part)),
                ATTACKER_SHOCK,
                ATTACKER_VAULT,
                a.binding.matchDomain,
                a.binding.scenarioId,
                a.binding.shockScheduleRoot
            )
        );
        r2.bindHook(h2);
        for (uint256 i; i < a.seats.length; ++i) {
            r2.registerSeat(uint8(i), a.seats[i]);
        }
        r2.freezeSeatRegistry();
        k2 = a.rawKey;
        k2.hooks = IHooks(address(h2));
        manager.initialize(k2, INITIAL_PRICE);
    }

    // ----------------------------------------------------------------- GREEN counterparts of the RED attack

    function test_green_replacementCannotSettleSettledSlot() public {
        SettlementCustodian.CustodianOp memory op1 = _op(a, true, true, 100_400, 0, 0, 4, 2);
        (uint256 in1, uint256 out1) = _swap(a, op1);
        assertEq(in1, 100_400);
        assertGt(out1, 0);
        _assertConservation(a);
        uint256 gcBuffer = a.gc.balanceOf(address(a.custodian));

        (AgentCapitalSwapRouter r2, AgentCapitalMarketHook h2, PoolKey memory k2) = _replacement();
        AgentCapitalSwapRouter.OperationSwap memory op2 = AgentCapitalSwapRouter.OperationSwap(
            k2, 4, 0, 2, 0, 0, op1.swap.zeroForOne, op1.swap.amountSpecified, op1.swap.minOut
        );
        op2.logicalKey = OperationIdentity.logicalSwapKey(
            block.chainid, address(h2), a.binding.matchDomain, a.binding.scenarioId, 4, 0, 2
        );
        op2.payloadCommitment = OperationIdentity.swapPayload(
            op2.logicalKey, k2.toId(), op2.zeroForOne, op2.amountSpecified, 0, a.seats[0], a.seats[0]
        );
        vm.prank(ATTACKER_EXECUTOR);
        (bool ok,) = address(r2).call(abi.encodeCall(r2.executeSwap, (op2)));
        assertFalse(ok, "replacement deployment settled an already-settled slot");
        (uint256 q2, uint256 m2) = h2.reserves(k2.toId());
        assertEq(q2 + m2, 0, "replacement pool is empty");
        assertFalse(h2.consumed(op2.logicalKey));
        assertEq(a.gc.balanceOf(a.seats[0]), 0, "Seat holds nothing, so it cannot be debited");
        assertEq(a.gc.balanceOf(address(a.custodian)), gcBuffer, "buffer untouched");
        // The authority still refuses the same slot on the admitted hook.
        SettlementCustodian.CustodianOp memory again = _op(a, true, true, 100_400, 0, 0, 4, 2);
        vm.prank(SWAP_OP);
        (bool ok2,) =
            address(authority).call(abi.encodeCall(authority.executeSwap, (a.binding.attemptId, _digest(a), again)));
        assertFalse(ok2, "duplicate slot on the admitted hook");
        _assertConservation(a);
    }

    function test_green_replacementCannotBeSeeded() public {
        (, AgentCapitalMarketHook h2, PoolKey memory k2) = _replacement();
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        h2.seed(k2, 4_000, 40_000_000);
        (uint256 q2,) = h2.reserves(k2.toId());
        assertEq(q2, 0);
    }

    function test_green_replacementCannotUseVaultOrShock() public {
        (, AgentCapitalMarketHook h2, PoolKey memory k2) = _replacement();
        // The replacement hook is not the shock controller of anything admitted, and the real vault is unreachable.
        vm.prank(ATTACKER_SHOCK);
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        h2.applyRawShock(k2, 1, true, 5, _proof(a, 1, true, 5));
        assertEq(a.raw.balanceOf(address(a.custodian)), 12_000);
    }

    function test_green_sameDomainAdmitReverts() public {
        // The very same binding again: attempt number and domain are already used.
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(a.binding, a.ref);
        // A second deployment for the same logical Match and attempt reaches the same recomputed domain.
        Params memory p = _params();
        Attempt memory twin = _build(p);
        assertEq(twin.binding.matchDomain, a.binding.matchDomain);
        assertEq(twin.binding.attemptId, a.binding.attemptId);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(twin.binding, twin.ref);
        assertEq(authority.activeAttemptId(a.binding.logicalMatchId), a.binding.attemptId);
        assertTrue(authority.domainUsed(a.binding.matchDomain));
    }

    function test_green_firstSettlementUnchanged() public {
        (uint256 q, uint256 m) = a.hook.reserves(a.rawKey.toId());
        uint256 expectedOut = _quote(true, q, m, 100_400);
        (uint256 amountIn, uint256 amountOut) = _swap(a, _op(a, true, true, 100_400, 0, 0, 4, 2));
        assertEq(amountIn, 100_400);
        assertEq(amountOut, expectedOut);
        (uint256 q1, uint256 m1) = a.hook.reserves(a.rawKey.toId());
        assertEq(q1, q - expectedOut);
        assertEq(m1, m + 100_400);
        _assertConservation(a);
    }

    // ----------------------------------------------------------------- C section 9.3, tests 1 to 20

    function test_adv01_staleDeploymentAfterFenceOrComplete() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, keccak256("journal"));
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        _swap(a, op);
        _shockReverts(a, 1, true, 5, DeploymentAuthority.NotAdmitted.selector);
        assertFalse(a.hook.consumed(op.swap.logicalKey));
        // The custodian accepts only the authority, so the attempt is inert to everyone else.
        vm.expectRevert(SettlementCustodian.Unauthorized.selector);
        vm.prank(SWAP_OP);
        a.custodian.settleSwap(op);
        // Fence is irreversible and cannot be repeated or turned into completion.
        vm.startPrank(OWNER);
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        authority.fence(a.binding.attemptId, bytes32(0));
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        authority.complete(a.binding.attemptId, bytes32(0));
        vm.stopPrank();
        assertEq(uint8(authority.status(a.binding.attemptId)), uint8(DeploymentAuthority.Status.FENCED));

        // COMPLETED is equally inert.
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        _admit(b);
        vm.prank(OWNER);
        authority.complete(b.binding.attemptId, keccak256("done"));
        SettlementCustodian.CustodianOp memory opB = _op(b, true, true, 100_400, 0, 0, 4, 2);
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        _swap(b, opB);
        _shockReverts(b, 1, true, 5, DeploymentAuthority.NotAdmitted.selector);
    }

    function test_adv02_rotatedOperators() public {
        address newSwap = address(0xA0003);
        address newShock = address(0xA0004);
        vm.prank(OWNER);
        authority.rotateOperators(a.binding.attemptId, newSwap, newShock);
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
        _swap(a, op); // old operator
        _shockReverts(a, 1, true, 5, DeploymentAuthority.Unauthorized.selector);
        vm.prank(newSwap);
        authority.executeSwap(a.binding.attemptId, _digest(a), op);
        DeploymentAuthority.ShockOp memory shock = _shockOp(a, 1, true, 5);
        vm.prank(newShock);
        authority.executeShock(shock);
        assertEq(a.router.executor(), address(a.custodian), "executor never changes");
        assertEq(a.hook.shockController(), address(authority));
        // The separation rule is re-run: a Seat, the controller or a repeated key is refused.
        vm.startPrank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
        authority.rotateOperators(a.binding.attemptId, a.seats[0], newShock);
        vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
        authority.rotateOperators(a.binding.attemptId, address(this), newShock);
        vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
        authority.rotateOperators(a.binding.attemptId, newSwap, newSwap);
        vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
        authority.rotateOperators(a.binding.attemptId, newSwap, OWNER);
        vm.stopPrank();
    }

    function test_adv03_replacedHook() public {
        (, AgentCapitalMarketHook h2, PoolKey memory k2) = _replacement();
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        op.swap.key = k2;
        vm.expectRevert(DeploymentAuthority.WrongHook.selector);
        _swap(a, op);
        DeploymentAuthority.ShockOp memory shock = _shockOp(a, 1, true, 5);
        shock.key = k2;
        vm.prank(SHOCK_OP);
        vm.expectRevert(DeploymentAuthority.WrongHook.selector);
        authority.executeShock(shock);
        // A second bindHook on the real router, by its own controller, fails.
        vm.expectRevert(AgentCapitalSwapRouter.Unauthorized.selector);
        a.router.bindHook(h2);
        // The custodian rejects a foreign hook even if called as the authority.
        vm.prank(address(authority));
        vm.expectRevert(SettlementCustodian.BadPool.selector);
        a.custodian.settleSwap(op);
    }

    function test_adv04_replacedRouter() public {
        RogueRouter rogue = new RogueRouter(manager);
        OperationIdentity.SwapIdentity memory identity =
            OperationIdentity.SwapIdentity(bytes32(uint256(1)), bytes32(uint256(2)), 4, 0, 2, 0, a.seats[0]);
        vm.expectRevert(_hookRevert(a.hook, AgentCapitalMarketHook.Unauthorized.selector));
        rogue.trySwap(a.rawKey, SwapParams(true, -1_000, 0), abi.encode(identity));
        // The rogue router cannot pull a Seat or the buffer either.
        vm.prank(address(rogue));
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transferFrom(a.seats[0], address(manager), 1);
        vm.prank(address(rogue));
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transferFrom(address(a.custodian), address(rogue), 1);
        // And a router bound to another hook cannot bind the admitted hook.
        (AgentCapitalSwapRouter r2,,) = _replacement();
        vm.expectRevert(AgentCapitalSwapRouter.Unauthorized.selector);
        r2.bindHook(a.hook);
    }

    function test_adv05_allowanceReplay() public {
        vm.prank(a.seats[0]);
        vm.expectRevert(AttemptToken.ApprovalsDisabled.selector);
        a.gc.approve(address(a.router), type(uint256).max);
        vm.prank(address(a.custodian));
        vm.expectRevert(AttemptToken.ApprovalsDisabled.selector);
        a.raw.approve(address(a.hook), 1);
        assertEq(a.gc.allowance(a.seats[0], address(a.router)), 0);

        // Attempt n+1 gets its own tokens and its own route table; nothing of attempt n carries over.
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, bytes32(0));
        Params memory p = _params();
        p.attempt = 1;
        Attempt memory next = _build(p);
        _admit(next);
        assertTrue(next.gc.isRoute(address(next.router), next.seats[0], address(manager)));
        assertFalse(next.gc.isRoute(address(a.router), a.seats[0], address(manager)));
        assertFalse(a.gc.isRoute(address(next.router), next.seats[0], address(manager)));
        // Seats are the same keyless addresses; the old router still cannot pull from them on the new tokens.
        vm.prank(address(a.router));
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        next.gc.transferFrom(next.seats[0], address(manager), 1);
    }

    function test_adv06_tokenAndVaultReuseAcrossAttempts() public {
        // After admission every artifact is recorded as used.
        assertTrue(authority.tokenUsed(address(a.gc)));
        assertTrue(authority.tokenUsed(address(a.raw)));
        assertTrue(authority.tokenUsed(address(a.part)));
        assertTrue(authority.vaultUsed(address(a.custodian)));
        assertTrue(authority.hookUsed(address(a.hook)));
        assertTrue(authority.routerUsed(address(a.router)));
        // A next attempt that names the old tokens or the old vault cannot even be wired: the old router and hook are
        // the only parties the old route tables name, and the custodian is bound once.
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, bytes32(0));
        Params memory p = _params();
        p.attempt = 1;
        Attempt memory next = _build(p);
        ExecutionBindingV2.Binding memory b = _copy(next.binding);
        b.gc = address(a.gc);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(b, next.ref);
        b = _copy(next.binding);
        b.vault = address(a.custodian);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(b, next.ref);
        // The single-use sets are defense in depth behind those wiring checks; the legitimate next attempt admits.
        _admit(next);
        assertFalse(authority.tokenUsed(address(0)));
        vm.expectRevert(AttemptToken.AlreadyFinalized.selector);
        a.gc.finalize(new AttemptToken.Route[](0), new address[](0), new uint256[](0));
    }

    uint256 private chainBefore;

    function test_adv07_wrongChainId() public {
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        b.binding.chainId = block.chainid + 1;
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.WrongChain.selector);
        authority.admit(b.binding, b.ref);

        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 2);
        chainBefore = block.chainid;
        vm.chainId(chainBefore + 7);
        vm.expectRevert(DeploymentAuthority.WrongChain.selector);
        _swap(a, op);
        _shockReverts(a, 1, true, 5, DeploymentAuthority.WrongChain.selector);
        vm.chainId(chainBefore);
        _swap(a, op); // the correct chain works
    }

    function test_adv08_wrongDomain() public {
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        ExecutionBindingV2.Binding memory x = _copy(b.binding);
        x.matchDomain = bytes32(uint256(x.matchDomain) ^ 1);
        vm.startPrank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(x, b.ref);
        x = _copy(b.binding);
        x.scenarioId = bytes32(uint256(x.scenarioId) ^ 1);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(x, b.ref);
        x = _copy(b.binding);
        x.rulesetSha256 = bytes32(uint256(x.rulesetSha256) ^ 1);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(x, b.ref);
        x = _copy(b.binding);
        x.attemptId = bytes32(uint256(x.attemptId) ^ 1);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(x, b.ref);
        x = _copy(b.binding);
        x.logicalMatchId = bytes32(uint256(x.logicalMatchId) ^ 1);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(x, b.ref);
        // The hook's own domain (built for another attempt number) differs from the recomputed one.
        DeploymentAuthority.AuthRef memory ref =
            DeploymentAuthority.AuthRef(b.ref.authorization, b.ref.seasonId, b.ref.stage, 2);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(b.binding, ref);
        vm.stopPrank();
        // The honest binding is admitted.
        _admit(b);
    }

    function test_adv09_wrongScheduleRoot() public {
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        b.binding.shockScheduleRoot = bytes32(uint256(b.binding.shockScheduleRoot) ^ 1);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(b.binding, b.ref);

        // A proof built for another schedule root is not a proof for this hook.
        bytes32 otherScenario = MatchIdentityV1.scenarioId(keccak256("another scenario"));
        bytes32[] memory otherLeaves = _leaves(a.binding.matchDomain, otherScenario, address(a.raw), 20);
        DeploymentAuthority.ShockOp memory shock = _shockOp(a, 1, true, 5);
        shock.proof = MerkleSchedule.proof(otherLeaves, 0);
        vm.prank(SHOCK_OP);
        vm.expectRevert(AgentCapitalMarketHook.InvalidShockProof.selector);
        authority.executeShock(shock);
        // An unscheduled magnitude has no proof at all.
        shock = _shockOp(a, 1, true, 11);
        vm.prank(SHOCK_OP);
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        authority.executeShock(shock);
    }

    function test_adv10_unauthorizedController() public {
        Params memory p = _params();
        // (a) the controller is also a Seat account (L3).
        p.matchIndex = 1;
        p.seatOverride0 = address(this);
        Attempt memory x = _build(p);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
        authority.admit(x.binding, x.ref);
        // (b) the controller is also an operator.
        p = _params();
        p.matchIndex = 2;
        Attempt memory y = _build(p);
        y.binding.swapOperator = address(this);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
        authority.admit(y.binding, y.ref);
        y.binding.swapOperator = SWAP_OP;
        y.binding.shockOperator = address(this);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
        authority.admit(y.binding, y.ref);
        // (c) the hook was deployed through a CREATE2 proxy: the proxy is the controller and `address(this)` is not.
        address factory = address(0xFAC7);
        p = _params();
        p.matchIndex = 3;
        p.controller = factory;
        p.bindingController = address(this);
        Attempt memory z = _build(p);
        assertEq(z.hook.controller(), factory);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(z.binding, z.ref);
        vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
        z.hook.seed(z.rawKey, 4_000, 40_000_000);
        // (d) seed by a non-controller on the admitted hook.
        vm.prank(OUTSIDER);
        vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
        a.hook.seed(a.rawKey, 4_000, 40_000_000);
        vm.expectRevert(AgentCapitalMarketHook.AlreadySeeded.selector);
        a.hook.seed(a.rawKey, 4_000, 40_000_000);
        // (e) the authority itself as the controller is impossible: the hook refuses shockController == deployer.
        p = _params();
        p.matchIndex = 4;
        p.controller = address(authority);
        vm.expectRevert();
        this.buildExternal(p);
        vm.stopPrank();
    }

    /// @dev Lets a test observe a revert inside `_build`.
    function buildExternal(Params memory p) external {
        _build(p);
    }

    function test_adv11_unfinalizedExtraRouteOrWrongRouteSet() public {
        Fault[3] memory faults = [Fault.GC_NOT_FINALIZED, Fault.EXTRA_ROUTE_RAW, Fault.MISSING_PULL_ROUTE_GC];
        for (uint32 i; i < faults.length; ++i) {
            Params memory p = _params();
            p.matchIndex = 10 + i;
            p.fault = faults[i];
            Attempt memory x = _build(p);
            vm.prank(OWNER);
            vm.expectRevert(DeploymentAuthority.BadToken.selector);
            authority.admit(x.binding, x.ref);
        }
        // A finalized token can never be changed afterwards.
        vm.expectRevert(AttemptToken.AlreadyFinalized.selector);
        a.raw.finalize(new AttemptToken.Route[](0), new address[](0), new uint256[](0));
        assertEq(a.raw.deployer(), address(0));
    }

    function test_adv12_outOfBoundsOrInexactSeed() public {
        uint256[4] memory rawQty = [uint256(999), 4_000, 4_000, 4_000];
        uint256[4] memory rawMgc = [uint256(40_000_000), 160_000_001, 9_999_999, 40_000_000];
        uint256[4] memory partMgc = [uint256(43_200_000), 43_200_000, 43_200_000, 10_799_999];
        for (uint32 i; i < 4; ++i) {
            Params memory p = _params();
            p.matchIndex = 20 + i;
            p.rawQty = rawQty[i];
            p.rawMgc = rawMgc[i];
            p.partMgc = partMgc[i];
            Attempt memory x = _build(p);
            vm.prank(OWNER);
            vm.expectRevert(DeploymentAuthority.BadGenesis.selector);
            authority.admit(x.binding, x.ref);
            // The unchecked hook seed accepted it (review L1), but no authority path can reach that pool.
            SettlementCustodian.CustodianOp memory probe = _op(x, true, true, 1_000, 0, 0, 1, 1);
            vm.prank(SWAP_OP);
            vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
            authority.executeSwap(x.binding.attemptId, _digest(x), probe);
        }
        // Inexact funding: an extra genesis holder and a leftover controller balance.
        Params memory q = _params();
        q.matchIndex = 30;
        q.fault = Fault.EXTRA_HOLDER_GC;
        Attempt memory e = _build(q);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadGenesis.selector);
        authority.admit(e.binding, e.ref);
        q = _params();
        q.matchIndex = 31;
        q.fault = Fault.CONTROLLER_LEFTOVER_PART;
        e = _build(q);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadGenesis.selector);
        authority.admit(e.binding, e.ref);
    }

    /// F-1 (independent review): spec U2-C 4.3 row 7 requires `hook.reserves(id)` to equal the declared genesis pair of
    /// each pool. A deployment that moves 5,000,000 mGC from the PART pool to the RAW pool (same total, both pools in
    /// bounds) must not be admitted under a binding that declares the intended RAW (4,000 ; 40,000,000) and PART
    /// (1,500 ; 43,200,000) genesis.
    function test_F1_rejectsDifferentPerPoolGcGenesisSplit() public {
        Params memory intended = _params();
        intended.matchIndex = 50;
        Params memory p = _params();
        p.matchIndex = 50;
        p.rawMgc = 45_000_000;
        p.partMgc = 38_200_000;
        Attempt memory x = _build(p);
        (uint256 rq, uint256 rm) = x.hook.reserves(x.rawKey.toId());
        (uint256 pq, uint256 pm) = x.hook.reserves(x.partKey.toId());
        assertEq(rq, 4_000);
        assertEq(rm, 45_000_000);
        assertEq(pq, 1_500);
        assertEq(pm, 38_200_000);

        _declareGenesis(x.binding, intended);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadGenesis.selector);
        authority.admit(x.binding, x.ref);
        assertEq(uint8(authority.status(x.binding.attemptId)), uint8(DeploymentAuthority.Status.NONE));

        // The same deployment declared as what it is (its own split) is a consistent binding and is admitted.
        _declareGenesis(x.binding, p);
        _admit(x);
        assertEq(uint8(authority.status(x.binding.attemptId)), uint8(DeploymentAuthority.Status.ADMITTED));
    }

    /// F-1, second shape: the GC token genesis and the binding both declare the intended per-pool split, but the pools
    /// were seeded with a different split of the same total. Admission must compare the live reserves of each pool.
    function test_F1_rejectsSeedThatDiffersFromDeclaredTokenGenesis() public {
        Params memory p = _params();
        p.matchIndex = 51;
        p.seedShiftMgc = 5_000_000;
        Attempt memory x = _build(p);
        (, uint256 rm) = x.hook.reserves(x.rawKey.toId());
        (, uint256 pm) = x.hook.reserves(x.partKey.toId());
        assertEq(rm, 45_000_000);
        assertEq(pm, 38_200_000);
        assertEq(x.binding.rawGenesisMgc, 40_000_000);
        assertEq(x.binding.partGenesisMgc, 43_200_000);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadGenesis.selector);
        authority.admit(x.binding, x.ref);
    }

    function test_adv13_exactOutputOperationRefused() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 10, 0, 0, 4, 2);
        op.swap.amountSpecified = 10; // exact output
        vm.expectRevert(DeploymentAuthority.NotExactInput.selector);
        _swap(a, op);
        vm.prank(address(authority));
        vm.expectRevert(SettlementCustodian.NotExactInput.selector);
        a.custodian.settleSwap(op);
        op.swap.amountSpecified = 0;
        vm.expectRevert(DeploymentAuthority.NotExactInput.selector);
        _swap(a, op);
        assertFalse(a.hook.consumed(op.swap.logicalKey));
    }

    function test_adv14_seatToSeatTransferDenied() public {
        vm.startPrank(a.seats[0]);
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transfer(a.seats[1], 0);
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transfer(address(a.custodian), 0);
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transfer(address(this), 0);
        vm.stopPrank();
        // Nobody can move the buffer outside the canonical routes, including the custodian itself.
        vm.prank(address(a.custodian));
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transfer(OUTSIDER, 1);
        vm.prank(OUTSIDER);
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transferFrom(address(a.custodian), OUTSIDER, 1);
        vm.expectRevert(AttemptToken.RouteDenied.selector);
        a.gc.transfer(OUTSIDER, 0); // the controller holds nothing and has no route
    }

    function test_adv15_attemptLedger() public {
        // Second active attempt for the same Match.
        Params memory p = _params();
        p.attempt = 1;
        Attempt memory n1 = _build(p);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.PreviousAttemptNotFenced.selector);
        authority.admit(n1.binding, n1.ref);
        // Skipped number.
        p.attempt = 2;
        Attempt memory n2 = _build(p);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(n2.binding, n2.ref);
        // After the fence the dense next attempt admits, and the number cannot be reused.
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, bytes32(0));
        _admit(n1);
        assertEq(authority.admittedCount(a.binding.logicalMatchId), 2);
        assertEq(authority.activeAttemptId(a.binding.logicalMatchId), n1.binding.attemptId);
        Attempt memory reused = _build(_withAttempt(_params(), 1, 777));
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(reused.binding, reused.ref);
        // After COMPLETED nothing more is admitted for the Match.
        vm.prank(OWNER);
        authority.complete(n1.binding.attemptId, bytes32(0));
        Attempt memory after_ = _build(_withAttempt(_params(), 2, 888));
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.PreviousAttemptNotFenced.selector);
        authority.admit(after_.binding, after_.ref);
        assertEq(authority.activeAttemptId(a.binding.logicalMatchId), bytes32(0));
    }

    function _copy(ExecutionBindingV2.Binding memory b) private pure returns (ExecutionBindingV2.Binding memory c) {
        c = abi.decode(abi.encode(b), (ExecutionBindingV2.Binding));
    }

    function _withAttempt(Params memory p, uint32 attempt, uint256 seedTag) private pure returns (Params memory) {
        p.attempt = attempt;
        p.seed = bytes32(seedTag);
        return p;
    }

    function test_adv16_nonAuthorityCannotGovern() public {
        address[3] memory callers = [OUTSIDER, SWAP_OP, SHOCK_OP];
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        for (uint256 i; i < callers.length; ++i) {
            vm.startPrank(callers[i]);
            vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
            authority.admit(b.binding, b.ref);
            vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
            authority.fence(a.binding.attemptId, bytes32(0));
            vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
            authority.complete(a.binding.attemptId, bytes32(0));
            vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
            authority.rotateOperators(a.binding.attemptId, address(0xA0009), address(0xA000A));
            vm.stopPrank();
        }
        // The operators cannot call each other's entry point.
        SettlementCustodian.CustodianOp memory probe = _op(a, true, true, 100_400, 0, 0, 4, 2);
        DeploymentAuthority.ShockOp memory shock = _shockOp(a, 1, true, 5);
        vm.prank(SHOCK_OP);
        vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
        authority.executeSwap(a.binding.attemptId, _digest(a), probe);
        vm.prank(SWAP_OP);
        vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
        authority.executeShock(shock);
        assertEq(uint8(authority.status(a.binding.attemptId)), uint8(DeploymentAuthority.Status.ADMITTED));
    }

    function test_adv17_reentrancyThroughAuthority() public {
        ReentrantCustodian mock = new ReentrantCustodian(address(authority));
        Params memory p = _params();
        p.matchIndex = 1;
        p.customCustodian = address(mock);
        Attempt memory b = _build(p);
        _admit(b);
        mock.arm(b.binding.attemptId, _digest(b));
        SettlementCustodian.CustodianOp memory probe = _op(b, true, true, 100_400, 0, 0, 4, 2);
        vm.prank(SWAP_OP);
        authority.executeSwap(b.binding.attemptId, _digest(b), probe);
        assertTrue(mock.reentryBlocked(), "re-entry must be blocked");
        assertEq(bytes4(mock.reentryError()), bytes4(keccak256("ReentrancyGuardReentrantCall()")));
    }

    function test_adv19_boundsParityWithHook() public {
        for (uint256 pool; pool < 2; ++pool) {
            bool isRaw = pool == 0;
            (uint256 minQ, uint256 maxQ, uint256 minM, uint256 maxM) = isRaw
                ? (authority.RAW_MIN_QTY(), authority.RAW_MAX_QTY(), authority.RAW_MIN_MGC(), authority.RAW_MAX_MGC())
                : (
                    authority.PART_MIN_QTY(),
                    authority.PART_MAX_QTY(),
                    authority.PART_MIN_MGC(),
                    authority.PART_MAX_MGC()
                );
            uint256 q0 = isRaw ? 4_000 : 1_500;
            for (uint256 d; d < 2; ++d) {
                // 1: max mGC. A buy of 500,000 mGC lands on maxM (accept) or maxM + 1 (reject).
                _parityCase(isRaw, true, q0, maxM - 500_000 + d, 500_000);
                // 2: min mGC. A sell of 1 unit lands on minM (accept) or minM - 1 (reject).
                _parityCase(isRaw, false, q0, _solveSellMgc(q0, minM - d), 1);
                // 3: max qty. A sell of 1 unit from maxQ - 1 (accept) or maxQ (reject).
                _parityCase(isRaw, false, maxQ - 1 + d, 100_000_000, 1);
                // 4: min qty. A buy lands on minQ (accept) or minQ - 1 (reject).
                (uint256 sq, uint256 sm) = _solveBuyQty(isRaw, minQ - d);
                _parityCase(isRaw, true, sq, sm, 1_000_000);
            }
        }
    }

    function _solveSellMgc(uint256 q0, uint256 targetNext) private pure returns (uint256 m0) {
        for (m0 = targetNext; m0 - _quote(false, q0, m0, 1) < targetNext; ++m0) {}
        require(m0 - _quote(false, q0, m0, 1) == targetNext, "unreachable sell target");
    }

    function _solveBuyQty(bool isRaw, uint256 targetNext) private pure returns (uint256 q0, uint256 m0) {
        m0 = isRaw ? 50_000_000 : 60_000_000;
        for (q0 = targetNext; q0 - _quote(true, q0, m0, 1_000_000) < targetNext; ++q0) {}
        require(q0 - _quote(true, q0, m0, 1_000_000) == targetNext, "unreachable buy target");
    }

    /// @dev Seed an unadmitted hook at (q0, m0), push one swap through the real router as the custodian, and require
    /// the hook's accept or RESERVE_BOUND to equal the authority's copied bounds applied to the post-swap reserves.
    function _parityCase(bool isRaw, bool buy, uint256 q0, uint256 m0, uint128 amountIn) private {
        Params memory p = _params();
        p.matchIndex = uint32(1_000 + _caseCounter++);
        if (isRaw) {
            p.rawQty = q0;
            p.rawMgc = m0;
        } else {
            p.partQty = q0;
            p.partMgc = m0;
        }
        Attempt memory x = _build(p);
        uint256 out = _quote(buy, q0, m0, amountIn);
        (uint256 nq, uint256 nm) = buy ? (q0 - out, m0 + amountIn) : (q0 + amountIn, m0 - out);
        bool expectAccept = authority.reserveInBounds(isRaw, nq, nm);

        SettlementCustodian.CustodianOp memory op = _op(x, isRaw, buy, amountIn, 0, 0, 1, 1);
        AttemptToken input = buy ? x.gc : (isRaw ? x.raw : x.part);
        // Funded from the manager through the output-leg route: at q0 = maxQ the custodian buffer is empty (U2-B 7.2),
        // and this test only compares the bounds, not the custody balance.
        vm.prank(address(manager));
        input.transfer(x.seats[0], amountIn);
        vm.prank(address(x.custodian));
        if (expectAccept) {
            x.router.executeSwap(op.swap);
            (uint256 rq, uint256 rm) = x.hook.reserves((isRaw ? x.rawKey : x.partKey).toId());
            assertEq(rq, nq, "accepted reserves qty");
            assertEq(rm, nm, "accepted reserves mgc");
        } else {
            vm.expectRevert(_hookRevert(x.hook, AgentCapitalMarketHook.RESERVE_BOUND.selector));
            x.router.executeSwap(op.swap);
        }
        // Each case sits exactly on an edge: the copied bounds and the hook agree on both sides.
        assertTrue(expectAccept == (_edgeAccepts(isRaw, nq, nm)), "edge classification");
    }

    uint256 private _caseCounter;

    function _edgeAccepts(bool isRaw, uint256 q, uint256 m) private view returns (bool) {
        (uint256 minQ, uint256 maxQ, uint256 minM, uint256 maxM) = isRaw
            ? (authority.RAW_MIN_QTY(), authority.RAW_MAX_QTY(), authority.RAW_MIN_MGC(), authority.RAW_MAX_MGC())
            : (authority.PART_MIN_QTY(), authority.PART_MAX_QTY(), authority.PART_MIN_MGC(), authority.PART_MAX_MGC());
        return q >= minQ && q <= maxQ && m >= minM && m <= maxM;
    }

    function test_adv20_gasAdmitExecuteSwapAndShock() public {
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        vm.prank(OWNER);
        uint256 g = gasleft();
        authority.admit(b.binding, b.ref);
        uint256 admitGas = g - gasleft();

        SettlementCustodian.CustodianOp memory op = _op(b, true, true, 100_400, 0, 0, 4, 2);
        bytes32 digest = _digest(b);
        vm.prank(SWAP_OP);
        g = gasleft();
        authority.executeSwap(b.binding.attemptId, digest, op);
        uint256 swapGas = g - gasleft();

        DeploymentAuthority.ShockOp memory shock = _shockOp(b, 1, false, 10);
        vm.prank(SHOCK_OP);
        g = gasleft();
        authority.executeShock(shock);
        uint256 shockGas = g - gasleft();

        // Direct audited router call as the executor (no authority, no custodian), for the overhead figure.
        Params memory p2 = _params();
        p2.matchIndex = 2;
        Attempt memory c = _build(p2);
        SettlementCustodian.CustodianOp memory op2 = _op(c, true, true, 100_400, 0, 0, 4, 2);
        vm.prank(address(c.custodian));
        c.gc.transfer(c.seats[0], 100_400);
        vm.prank(address(c.custodian));
        g = gasleft();
        c.router.executeSwap(op2.swap);
        uint256 routerGas = g - gasleft();

        emit log_named_uint("admit gas (6 Seats, 3 tokens)", admitGas);
        emit log_named_uint("executeSwap through authority and custodian", swapGas);
        emit log_named_uint("executeShock through authority and custodian (5-level proof)", shockGas);
        emit log_named_uint("router.executeSwap direct (cold, funded seat)", routerGas);
        emit log_named_uint("overhead of authority plus custodian", swapGas - routerGas);
        assertLt(admitGas, 8_000_000);
        assertLt(swapGas, 1_000_000);
        assertLt(shockGas, 500_000);
        _assertConservation(b);
    }
}

/// @notice HISTORICAL V1 library test (V1 is superseded and not used for admission): the Solidity V1 digest and
/// derivations equal the independent Rust vectors (`identity-rs/examples/gen_binding_vectors.rs` writes
/// `test/vectors/binding_vectors.json`, which is SUPERSEDED / NON-AUTHORITATIVE: it encodes the intermediate F-1 meaning
/// of `genesisHash` under the unchanged V1 type string). The authoritative vectors are `binding_v2_vectors.json`.
contract U2CBindingVectorTest is Test {
    string private constant FILE = "test/vectors/binding_vectors.json";

    function _p(string memory k, uint256 i, string memory f) private pure returns (string memory) {
        return string.concat(".", k, "[", vm.toString(i), "].", f);
    }

    function testBindingTypehashMatchesVector() public view {
        string memory json = vm.readFile(FILE);
        assertEq(
            vm.parseJsonString(json, ".typehash.string"),
            "AgentCapitalExecutionBindingV1(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,bytes32 genesisHash)"
        );
        assertEq(ExecutionBindingV1.BINDING_TYPEHASH_V1, vm.parseJsonBytes32(json, ".typehash.hash"));
    }

    function testBindingDigestVectors() public view {
        string memory json = vm.readFile(FILE);
        uint256 n;
        while (vm.keyExists(json, _p("binding", n, "expected"))) {
            string memory k = "binding";
            ExecutionBindingV1.Binding memory b;
            b.logicalMatchId = vm.parseJsonBytes32(json, _p(k, n, "logicalMatchId"));
            b.attempt = uint32(vm.parseJsonUint(json, _p(k, n, "attempt")));
            b.attemptId = vm.parseJsonBytes32(json, _p(k, n, "attemptId"));
            b.scenarioId = vm.parseJsonBytes32(json, _p(k, n, "scenarioId"));
            b.rulesetSha256 = vm.parseJsonBytes32(json, _p(k, n, "rulesetSha256"));
            b.chainId = vm.parseJsonUint(json, _p(k, n, "chainId"));
            b.matchDomain = vm.parseJsonBytes32(json, _p(k, n, "matchDomain"));
            b.poolManager = vm.parseJsonAddress(json, _p(k, n, "poolManager"));
            b.hook = vm.parseJsonAddress(json, _p(k, n, "hook"));
            b.router = vm.parseJsonAddress(json, _p(k, n, "router"));
            b.gc = vm.parseJsonAddress(json, _p(k, n, "gc"));
            b.raw = vm.parseJsonAddress(json, _p(k, n, "raw"));
            b.part = vm.parseJsonAddress(json, _p(k, n, "part"));
            b.vault = vm.parseJsonAddress(json, _p(k, n, "vault"));
            b.controller = vm.parseJsonAddress(json, _p(k, n, "controller"));
            b.authority = vm.parseJsonAddress(json, _p(k, n, "authority"));
            b.swapOperator = vm.parseJsonAddress(json, _p(k, n, "swapOperator"));
            b.shockOperator = vm.parseJsonAddress(json, _p(k, n, "shockOperator"));
            b.shockScheduleRoot = vm.parseJsonBytes32(json, _p(k, n, "shockScheduleRoot"));
            b.seatsHash = vm.parseJsonBytes32(json, _p(k, n, "seatsHash"));
            b.routesHash = vm.parseJsonBytes32(json, _p(k, n, "routesHash"));
            b.genesisHash = vm.parseJsonBytes32(json, _p(k, n, "genesisHash"));
            assertEq(ExecutionBindingV1.digest(b), vm.parseJsonBytes32(json, _p(k, n, "expected")), vm.toString(n));
            ++n;
        }
        assertGe(n, 3);
    }

    function testSeatsRoutesGenesisAndCombineVectors() public view {
        string memory json = vm.readFile(FILE);
        uint256 n;
        while (vm.keyExists(json, _p("seatsHash", n, "expected"))) {
            address[] memory seats = vm.parseJsonAddressArray(json, _p("seatsHash", n, "seats"));
            assertEq(ExecutionBindingV1.seatsHash(seats), vm.parseJsonBytes32(json, _p("seatsHash", n, "expected")));
            ++n;
        }
        assertGe(n, 4);
        n = 0;
        while (vm.keyExists(json, _p("routes", n, "expected"))) {
            AttemptToken.Route[] memory table = ExecutionBindingV1.routes(
                vm.parseJsonBool(json, _p("routes", n, "isRaw")),
                vm.parseJsonAddress(json, _p("routes", n, "router")),
                vm.parseJsonAddress(json, _p("routes", n, "manager")),
                vm.parseJsonAddress(json, _p("routes", n, "hook")),
                vm.parseJsonAddress(json, _p("routes", n, "vault")),
                vm.parseJsonAddress(json, _p("routes", n, "controller")),
                vm.parseJsonAddressArray(json, _p("routes", n, "seats"))
            );
            for (uint256 j; j < table.length; ++j) {
                address[] memory row =
                    vm.parseJsonAddressArray(json, string.concat(_p("routes", n, "table"), "[", vm.toString(j), "]"));
                assertEq(table[j].caller, row[0]);
                assertEq(table[j].from, row[1]);
                assertEq(table[j].to, row[2]);
            }
            assertEq(ExecutionBindingV1.tokenRoutesHash(table), vm.parseJsonBytes32(json, _p("routes", n, "expected")));
            ++n;
        }
        assertGe(n, 4);
        n = 0;
        while (vm.keyExists(json, _p("genesis", n, "expected"))) {
            bytes32 actual = ExecutionBindingV1.tokenGenesisHash(
                vm.parseJsonAddress(json, _p("genesis", n, "controller")),
                vm.parseJsonAddress(json, _p("genesis", n, "vault")),
                vm.parseJsonUint(json, _p("genesis", n, "seed")),
                vm.parseJsonUint(json, _p("genesis", n, "supply"))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p("genesis", n, "expected")));
            ++n;
        }
        assertGe(n, 4);
        n = 0;
        while (vm.keyExists(json, _p("gcGenesis", n, "expected"))) {
            bytes32 actual = ExecutionBindingV1.gcGenesisHash(
                vm.parseJsonAddress(json, _p("gcGenesis", n, "controller")),
                vm.parseJsonAddress(json, _p("gcGenesis", n, "vault")),
                vm.parseJsonUint(json, _p("gcGenesis", n, "rawSeed")),
                vm.parseJsonUint(json, _p("gcGenesis", n, "partSeed")),
                vm.parseJsonUint(json, _p("gcGenesis", n, "supply"))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p("gcGenesis", n, "expected")));
            ++n;
        }
        assertGe(n, 3);
        n = 0;
        while (vm.keyExists(json, _p("combine", n, "expected"))) {
            bytes32 actual = ExecutionBindingV1.combine(
                vm.parseJsonBytes32(json, _p("combine", n, "gc")),
                vm.parseJsonBytes32(json, _p("combine", n, "raw")),
                vm.parseJsonBytes32(json, _p("combine", n, "part"))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p("combine", n, "expected")));
            ++n;
        }
        assertGe(n, 3);
    }
}
