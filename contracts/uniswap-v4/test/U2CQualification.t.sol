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
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {IUnlockCallback} from "@uniswap/v4-core/src/interfaces/callback/IUnlockCallback.sol";
import {LPFeeLibrary} from "@uniswap/v4-core/src/libraries/LPFeeLibrary.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {ModifyLiquidityParams} from "@uniswap/v4-core/src/types/PoolOperation.sol";

/// @dev An arbitrary account that drives the PoolManager directly (flash accounting, permissionless pools, claims).
contract ManagerAdversary is IUnlockCallback {
    enum Mode {
        TAKE_TO_SEAT,
        SYNC_SETTLE_TAKE,
        CLEAR,
        FOREIGN_LIQUIDITY_TAKE,
        DONATE,
        MINT_CLAIMS_TO_SEAT
    }

    IPoolManager internal immutable _manager;
    Mode internal _mode;
    Currency internal _currency;
    address internal _seat;
    PoolKey internal _key;

    constructor(IPoolManager manager_) {
        _manager = manager_;
    }

    function run(Mode mode, Currency currency, address seat, PoolKey calldata key) external {
        (_mode, _currency, _seat, _key) = (mode, currency, seat, key);
        _manager.unlock("");
    }

    function unlockCallback(bytes calldata) external returns (bytes memory) {
        require(msg.sender == address(_manager));
        if (_mode == Mode.TAKE_TO_SEAT) {
            _manager.take(_currency, _seat, 1);
        } else if (_mode == Mode.SYNC_SETTLE_TAKE) {
            _manager.sync(_currency);
            _manager.settle();
            _manager.take(_currency, _seat, 1);
        } else if (_mode == Mode.CLEAR) {
            _manager.clear(_currency, 1);
        } else if (_mode == Mode.FOREIGN_LIQUIDITY_TAKE) {
            _manager.modifyLiquidity(_key, ModifyLiquidityParams(-600, 600, 1e9, bytes32(0)), "");
            _manager.take(_currency, _seat, 1);
        } else if (_mode == Mode.DONATE) {
            _manager.donate(_key, 1, 1, "");
        } else {
            _manager.mint(_seat, _currency.toId(), 1);
        }
        return "";
    }
}

/// @dev A swap operator that is a contract: several authority calls inside one transaction.
contract OperatorBatch {
    DeploymentAuthority internal immutable _authority;

    constructor(DeploymentAuthority authority_) {
        _authority = authority_;
    }

    function run(bytes32 attemptId, SettlementCustodian.CustodianOp[] calldata ops) external {
        bytes32 digest = _authority.attempt(attemptId).bindingDigest;
        for (uint256 i; i < ops.length; ++i) {
            _authority.executeSwap(attemptId, digest, ops[i]);
        }
    }
}

/// @notice Checkpoint 2 qualification: the gaps found when tracing every requirement to a test, plus the adversarial
/// cases the earlier suites did not cover. Every operation goes through the DeploymentAuthority and the
/// SettlementCustodian on an admitted AttemptToken fixture.
contract U2CQualificationTest is AttemptFixture {
    Attempt internal a;
    address internal constant NEW_SWAP = address(0xA0003);
    address internal constant NEW_SHOCK = address(0xA0004);

    /// Every balance and book an operation can touch, plus the operation state.
    struct Snap {
        uint256[3] vault;
        uint256[3] manager;
        uint256[3] claims;
        uint256 seats;
        uint256 rq;
        uint256 rm;
        uint256 pq;
        uint256 pm;
        uint64 ordinal;
        uint256 supply;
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
            for (uint256 i; i < x.seats.length; ++i) {
                s.seats += tokens[t].balanceOf(x.seats[i]);
            }
            s.supply += tokens[t].totalSupply();
        }
        (s.rq, s.rm) = x.hook.reserves(x.rawKey.toId());
        (s.pq, s.pm) = x.hook.reserves(x.partKey.toId());
        s.ordinal = x.custodian.lastOrdinal();
    }

    function _assertSame(Snap memory before, Snap memory afterwards, string memory label) internal pure {
        assertEq(keccak256(abi.encode(before)), keccak256(abi.encode(afterwards)), label);
    }

    // =========================================================================================== defects found

    /// DEFECT D1 (found in Checkpoint 2): the binding field `authority` was never compared with the admitting
    /// contract, so the authoritative write-once binding (and its digest) could name another authority.
    function test_D1_bindingAuthorityFieldMustBeThisAuthority() public {
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        address[3] memory wrong = [OUTSIDER, address(0), OWNER];
        for (uint256 i; i < wrong.length; ++i) {
            b.binding.authority = wrong[i];
            vm.prank(OWNER);
            vm.expectRevert(DeploymentAuthority.BadWiring.selector);
            authority.admit(b.binding, b.ref);
        }
        assertEq(uint8(authority.status(b.binding.attemptId)), uint8(DeploymentAuthority.Status.NONE));
        b.binding.authority = address(authority);
        _admit(b);
        assertEq(authority.attempt(b.binding.attemptId).bindingDigest, ExecutionBindingV2.digest(b.binding));
    }

    /// DEFECT D2 (found in Checkpoint 2): admission read the Seat registry only up to the first empty index, so a
    /// registration after a gap (here: the swap operator, the controller or a fresh account) was invisible to the
    /// Seat hash and to the L3 separation check while the audited hook and router still treat it as a Seat.
    function test_D2_registrationAfterAGapIsRejected() public {
        address[3] memory hidden = [SWAP_OP, address(this), address(0x7777)];
        uint8[3] memory index = [7, 255, 16];
        for (uint256 i; i < 3; ++i) {
            Params memory p = _params();
            p.matchIndex = uint32(40 + i);
            p.sparseSeatIndex = index[i];
            p.sparseSeatAccount = hidden[i];
            Attempt memory x = _build(p);
            assertEq(x.router.seatAccount(index[i]), hidden[i], "the router treats it as a Seat");
            assertEq(x.router.seatAccount(6), address(0), "gap");
            vm.prank(OWNER);
            vm.expectRevert(DeploymentAuthority.BadSeats.selector);
            authority.admit(x.binding, x.ref);
        }
    }

    // =========================================================================================== admission edges

    function test_seatCountBoundaries() public {
        Params memory p = _params();
        p.matchIndex = 50;
        p.seatCount = 16;
        Attempt memory x = _build(p);
        _admit(x);
        _swap(x, _op(x, true, true, 100_400, 0, 15, 1, 1));
        _assertConservation(x);
        p = _params();
        p.matchIndex = 51;
        p.seatCount = 17;
        x = _build(p);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadSeats.selector);
        authority.admit(x.binding, x.ref);
        p = _params();
        p.matchIndex = 52;
        p.seatCount = 0;
        x = _build(p);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadSeats.selector);
        authority.admit(x.binding, x.ref);
    }

    /// The custodian is part of the binding: unbound, bound to another router or hook, another authorizer, or bound
    /// by a third party to the wrong contracts are all refused. A third party cannot bind a custodian it did not deploy.
    function test_custodianWiringFaults() public {
        // (a) unbound
        Params memory p = _params();
        p.matchIndex = 60;
        p.skipBind = true;
        Attempt memory x = _build(p);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(x.binding, x.ref);
        // (b) bound to another attempt's router and hook
        x.custodian.bind(a.router, a.hook, address(x.gc), address(x.raw), address(x.part));
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(x.binding, x.ref);
        // (c) authorizer is another authority
        p = _params();
        p.matchIndex = 61;
        p.customCustodian = address(new SettlementCustodian(address(0xBEEF)));
        x = _build(p);
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(x.binding, x.ref);
        // (d) a custodian deployed by someone else: only its deployer binds it; a wrong binding is refused
        p = _params();
        p.matchIndex = 62;
        p.skipBind = true;
        vm.prank(OUTSIDER);
        p.customCustodian = address(new SettlementCustodian(address(authority)));
        x = _build(p);
        vm.expectRevert(SettlementCustodian.Unauthorized.selector);
        x.custodian.bind(x.router, x.hook, address(x.gc), address(x.raw), address(x.part));
        vm.prank(OUTSIDER);
        x.custodian.bind(x.router, x.hook, address(x.raw), address(x.gc), address(x.part)); // swapped tokens
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadWiring.selector);
        authority.admit(x.binding, x.ref);
        // (e) bound correctly by its deployer, the binder keeps no power at all
        p = _params();
        p.matchIndex = 63;
        p.skipBind = true;
        vm.prank(OUTSIDER);
        p.customCustodian = address(new SettlementCustodian(address(authority)));
        x = _build(p);
        vm.prank(OUTSIDER);
        x.custodian.bind(x.router, x.hook, address(x.gc), address(x.raw), address(x.part));
        _admit(x);
        SettlementCustodian.CustodianOp memory op = _op(x, true, true, 100_400, 0, 0, 1, 1);
        vm.startPrank(OUTSIDER);
        vm.expectRevert(SettlementCustodian.AlreadyBound.selector);
        x.custodian.bind(x.router, x.hook, address(x.gc), address(x.raw), address(x.part));
        vm.expectRevert(SettlementCustodian.Unauthorized.selector);
        x.custodian.settleSwap(op);
        vm.stopPrank();
        _swap(x, op);
        _assertConservation(x);
    }

    /// L1: every historical out-of-bounds swap fixture of U1 (still used unchanged by the U1 parity suites) is refused
    /// at admission. Quantities above the native supply need a larger token supply to be built at all, which the
    /// supply check refuses on its own.
    function test_L1_historicalOutOfBoundsFixturesRefusedAtAdmission() public {
        vm.pauseGasMetering();
        U2cLite[] memory cases = abi.decode(
            vm.parseJsonTypeArray(
                vm.readFile("test/vectors/swap_vectors.json"),
                ".cases",
                "U2cLite(string id,string pool,string reserveQty,string reserveMgc)"
            ),
            (U2cLite[])
        );
        uint256 refused;
        for (uint256 i; i < cases.length; ++i) {
            bool isRaw = keccak256(bytes(cases[i].pool)) == keccak256("RAW");
            uint256 q = vm.parseUint(cases[i].reserveQty);
            uint256 m = vm.parseUint(cases[i].reserveMgc);
            if (authority.reserveInBounds(isRaw, q, m)) continue;
            Params memory p = _params();
            p.matchIndex = uint32(10_000 + i);
            if (isRaw) {
                (p.rawQty, p.rawMgc) = (q, m);
                if (q > 16_000) p.rawSupply = q;
            } else {
                (p.partQty, p.partMgc) = (q, m);
                if (q > 6_000) p.partSupply = q;
            }
            Attempt memory x = _build(p);
            (uint256 seededQ, uint256 seededM) = x.hook.reserves((isRaw ? x.rawKey : x.partKey).toId());
            assertEq(seededQ, q, cases[i].id);
            assertEq(seededM, m, cases[i].id);
            vm.prank(OWNER);
            (bool ok, bytes memory err) = address(authority).call(abi.encodeCall(authority.admit, (x.binding, x.ref)));
            assertFalse(ok, cases[i].id);
            assertEq(bytes4(err), DeploymentAuthority.BadGenesis.selector, cases[i].id);
            ++refused;
        }
        emit log_named_uint("historical out-of-bounds fixtures refused at admission", refused);
        assertEq(refused, 22, "all 22 historical out-of-bounds start states");
    }

    struct U2cLite {
        string id;
        string pool;
        string reserveQty;
        string reserveMgc;
    }

    // =========================================================================================== operator rotation

    function test_rotateOperatorsEdges() public {
        address[9] memory bad = [
            address(0),
            address(authority),
            address(a.custodian),
            address(a.hook),
            address(a.router),
            address(manager),
            address(a.gc),
            a.seats[5],
            OWNER
        ];
        vm.startPrank(OWNER);
        for (uint256 i; i < bad.length; ++i) {
            vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
            authority.rotateOperators(a.binding.attemptId, bad[i], NEW_SHOCK);
            vm.expectRevert(DeploymentAuthority.BadSeparation.selector);
            authority.rotateOperators(a.binding.attemptId, NEW_SWAP, bad[i]);
        }
        vm.expectEmit(true, false, false, true, address(authority));
        emit DeploymentAuthority.OperatorsRotated(a.binding.attemptId, NEW_SWAP, NEW_SHOCK);
        authority.rotateOperators(a.binding.attemptId, NEW_SWAP, NEW_SHOCK);
        // Swapping the two roles is allowed (still distinct); the binding digest never changes.
        authority.rotateOperators(a.binding.attemptId, NEW_SHOCK, NEW_SWAP);
        assertEq(authority.attempt(a.binding.attemptId).bindingDigest, ExecutionBindingV2.digest(a.binding));
        authority.fence(a.binding.attemptId, bytes32(0));
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        authority.rotateOperators(a.binding.attemptId, NEW_SWAP, NEW_SHOCK);
        vm.stopPrank();
    }

    // =========================================================================================== fence and complete

    function test_fenceAndCompleteAreOneWayAndExclusive() public {
        bytes32 unknown = keccak256("never admitted");
        vm.startPrank(OWNER);
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        authority.fence(unknown, bytes32(0));
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        authority.complete(unknown, bytes32(0));
        vm.expectEmit(true, false, false, true, address(authority));
        emit DeploymentAuthority.AttemptFenced(a.binding.attemptId, keccak256("j"));
        authority.fence(a.binding.attemptId, keccak256("j"));
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        authority.complete(a.binding.attemptId, bytes32(0));
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        authority.fence(a.binding.attemptId, keccak256("other"));
        vm.stopPrank();
        assertEq(authority.attempt(a.binding.attemptId).journalDigest, keccak256("j"), "journal digest write-once");
        // The previous binding cannot be re-admitted or overwritten after the fence.
        vm.prank(OWNER);
        vm.expectRevert(DeploymentAuthority.BadIdentity.selector);
        authority.admit(a.binding, a.ref);
    }

    /// Recovery keeps the original deployment and consumed-operation state; the next attempt is a distinct
    /// authorization over isolated backing.
    function test_recoveryRetainsOriginalBindingAndConsumedState() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        _swap(a, op);
        _shock(a, 1, true, 5);
        bytes32 shockKey = OperationIdentity.logicalShockKey(
            block.chainid, address(a.hook), a.binding.matchDomain, a.binding.scenarioId, 1, a.rawKey.toId()
        );
        DeploymentAuthority.Attempt memory before = authority.attempt(a.binding.attemptId);
        Snap memory books = _snap(a);
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, keccak256("reconciled journal"));

        Params memory p = _params();
        p.attempt = 1;
        Attempt memory next = _build(p);
        _admit(next);

        DeploymentAuthority.Attempt memory kept = authority.attempt(a.binding.attemptId);
        assertEq(uint8(kept.status), uint8(DeploymentAuthority.Status.FENCED));
        assertEq(kept.bindingDigest, before.bindingDigest);
        assertEq(kept.bindingDigest, ExecutionBindingV2.digest(a.binding));
        assertEq(kept.router, address(a.router));
        assertEq(kept.hook, address(a.hook));
        assertEq(kept.vault, address(a.custodian));
        assertEq(kept.journalDigest, keccak256("reconciled journal"));
        assertTrue(a.hook.consumed(op.swap.logicalKey), "consumed swap retained");
        assertTrue(a.hook.consumed(shockKey), "consumed shock retained");
        _assertSame(books, _snap(a), "fenced books and backing untouched");
        // Distinct authorization and isolated backing.
        assertTrue(next.binding.matchDomain != a.binding.matchDomain);
        assertTrue(next.binding.attemptId != a.binding.attemptId);
        assertTrue(address(next.gc) != address(a.gc) && address(next.custodian) != address(a.custodian));
        assertEq(authority.admittedCount(a.binding.logicalMatchId), 2);
        // The old slot still cannot be re-run on the fenced deployment.
        vm.expectRevert(DeploymentAuthority.NotAdmitted.selector);
        _swap(a, op);
        // The new attempt settles on its own backing only.
        Snap memory oldBooks = _snap(a);
        _swap(next, _op(next, true, true, 100_400, 0, 0, 4, 1));
        _assertConservation(next);
        _assertSame(oldBooks, _snap(a), "new attempt never touches the fenced backing");
    }

    // =========================================================================================== operation guards

    function test_exactInputGuardsAtEveryLayer() public {
        Snap memory s0 = _snap(a);
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        // int256.min passes the authority's sign test and is refused by the custodian.
        op.swap.amountSpecified = type(int256).min;
        vm.expectRevert(SettlementCustodian.NotExactInput.selector);
        _swap(a, op);
        int256[3] memory positive = [int256(1), int256(80), type(int256).max];
        for (uint256 i; i < 3; ++i) {
            op.swap.amountSpecified = positive[i];
            vm.expectRevert(DeploymentAuthority.NotExactInput.selector);
            _swap(a, op);
            vm.prank(address(authority));
            vm.expectRevert(SettlementCustodian.NotExactInput.selector);
            a.custodian.settleSwap(op);
        }
        // Inputs beyond the buffer (including the largest representable) are refused before anything moves.
        int256[3] memory huge =
            [-int256(a.gc.balanceOf(address(a.custodian)) + 1), -int256(1 << 200), type(int256).min + 1];
        for (uint256 i; i < 3; ++i) {
            op.swap.amountSpecified = huge[i];
            vm.expectRevert(SettlementCustodian.InsufficientBuffer.selector);
            _swap(a, op);
        }
        _assertSame(s0, _snap(a), "nothing moved");
    }

    function test_deadlineAndOrdinalEdges() public {
        vm.roll(1_000);
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.deadlineBlock = 0;
        vm.expectRevert(SettlementCustodian.Expired.selector);
        _swap(a, op);
        op.deadlineBlock = 999;
        vm.expectRevert(SettlementCustodian.Expired.selector);
        _swap(a, op);
        op.deadlineBlock = type(uint64).max;
        uint64[3] memory badOrdinals = [uint64(0), 2, type(uint64).max];
        for (uint256 i; i < 3; ++i) {
            op.ordinal = badOrdinals[i];
            vm.expectRevert(SettlementCustodian.BadOrdinal.selector);
            _swap(a, op);
        }
        op.ordinal = 1;
        _swap(a, op); // the largest deadline and the next ordinal settle
        assertEq(a.custodian.lastOrdinal(), 1);
    }

    /// Keys that name the admitted hook but not one of its two pools, and same-currency pools of other hooks.
    function test_wrongPoolKeysAreRefused() public {
        Snap memory s0 = _snap(a);
        PoolKey memory k = a.rawKey;
        PoolKey[6] memory keys = [
            PoolKey(k.currency0, k.currency1, 3000, 1, k.hooks),
            PoolKey(k.currency0, k.currency1, 0, 60, k.hooks),
            PoolKey(k.currency1, k.currency0, 0, 1, k.hooks), // unsorted
            PoolKey(k.currency0, k.currency1, LPFeeLibrary.DYNAMIC_FEE_FLAG, 1, k.hooks),
            _sorted(address(a.raw), address(a.part), address(a.hook)), // no GC leg
            _sorted(address(a.gc), OUTSIDER, address(a.hook)) // foreign currency
        ];
        for (uint256 i; i < keys.length; ++i) {
            SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
            op.swap.key = keys[i];
            // An uninitialized pool reads as reserves (0, 0); claim exactly that so the stale-state check passes.
            op.expectedPrevQty = 0;
            op.expectedPrevMgc = 0;
            vm.prank(SWAP_OP);
            (bool ok,) =
                address(authority).call(abi.encodeCall(authority.executeSwap, (a.binding.attemptId, _digest(a), op)));
            assertFalse(ok, vm.toString(i));
        }
        // The controller cannot add a pool on the admitted hook either.
        vm.expectRevert();
        manager.initialize(keys[0], INITIAL_PRICE);
        // Same currencies, no hook: anyone may create it, but the authority refuses the key.
        PoolKey memory foreign = PoolKey(k.currency0, k.currency1, 3000, 60, IHooks(address(0)));
        vm.prank(OUTSIDER);
        manager.initialize(foreign, INITIAL_PRICE);
        SettlementCustodian.CustodianOp memory fop = _op(a, true, true, 100_400, 0, 0, 4, 1);
        fop.swap.key = foreign;
        vm.expectRevert(DeploymentAuthority.WrongHook.selector);
        _swap(a, fop);
        vm.prank(address(authority));
        vm.expectRevert(SettlementCustodian.BadPool.selector);
        a.custodian.settleSwap(fop);
        _assertSame(s0, _snap(a), "nothing moved");
        _swap(a, _op(a, true, true, 100_400, 0, 0, 4, 1));
        _assertConservation(a);
    }

    function _sorted(address x, address y, address hook) private pure returns (PoolKey memory) {
        (address c0, address c1) = x < y ? (x, y) : (y, x);
        return PoolKey(Currency.wrap(c0), Currency.wrap(c1), 0, 1, IHooks(hook));
    }

    /// Two admitted attempts with the same operators and the same keyless Seat addresses stay isolated.
    function test_crossAttemptOperationsAreRefused() public {
        Params memory p = _params();
        p.matchIndex = 1;
        Attempt memory b = _build(p);
        _admit(b);
        Snap memory sa = _snap(a);
        Snap memory sb = _snap(b);
        SettlementCustodian.CustodianOp memory opA = _op(a, true, true, 100_400, 0, 0, 4, 1);
        SettlementCustodian.CustodianOp memory opB = _op(b, true, true, 100_400, 0, 0, 4, 1);
        vm.startPrank(SWAP_OP);
        vm.expectRevert(DeploymentAuthority.WrongHook.selector);
        authority.executeSwap(b.binding.attemptId, _digest(b), opA);
        vm.expectRevert(DeploymentAuthority.WrongHook.selector);
        authority.executeSwap(a.binding.attemptId, _digest(a), opB);
        // Another attempt's admitted digest is not this attempt's identity.
        vm.expectRevert(DeploymentAuthority.BindingMismatch.selector);
        authority.executeSwap(a.binding.attemptId, _digest(b), opA);
        vm.stopPrank();
        DeploymentAuthority.ShockOp memory shockB = _shockOp(b, 1, true, 5);
        shockB.attemptId = a.binding.attemptId;
        shockB.bindingDigest = _digest(a);
        vm.prank(SHOCK_OP);
        vm.expectRevert(DeploymentAuthority.WrongHook.selector);
        authority.executeShock(shockB);
        // Even called as the authority, a custodian refuses another attempt's pool.
        vm.prank(address(authority));
        vm.expectRevert(SettlementCustodian.BadPool.selector);
        b.custodian.settleSwap(opA);
        // Rotating B's operators does not give them A.
        vm.prank(OWNER);
        authority.rotateOperators(b.binding.attemptId, NEW_SWAP, NEW_SHOCK);
        vm.prank(NEW_SWAP);
        vm.expectRevert(DeploymentAuthority.Unauthorized.selector);
        authority.executeSwap(a.binding.attemptId, _digest(a), opA);
        _assertSame(sa, _snap(a), "A untouched");
        _assertSame(sb, _snap(b), "B untouched");
        // Each settles on its own backing only.
        _swap(a, opA);
        _assertSame(sb, _snap(b), "B untouched by A's swap");
        SettlementCustodian.CustodianOp memory opB2 = _op(b, true, true, 100_400, 0, 0, 4, 1);
        vm.prank(NEW_SWAP);
        authority.executeSwap(b.binding.attemptId, _digest(b), opB2);
        _assertConservation(a);
        _assertConservation(b);
    }

    // =========================================================================================== rollback

    /// Every failure class leaves every balance, book, claim, Seat, ordinal and consumed key exactly unchanged.
    function test_failedSwapRollsBackAllCustody() public {
        Snap memory s0 = _snap(a);
        SettlementCustodian.CustodianOp memory op;
        // hook rejections (wrapped by the PoolManager)
        op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.swap.minOut = op.expectedAmountOut + 1;
        op.swap.payloadCommitment = _payload(a, op);
        _expectRolledBack(a, op, _hookRevert(a.hook, AgentCapitalMarketHook.SLIPPAGE.selector), s0);
        _expectRolledBack(
            a,
            _op(a, true, true, 1_000_001, 0, 0, 4, 1),
            _hookRevert(a.hook, AgentCapitalMarketHook.INPUT_CAP.selector),
            s0
        );
        _expectRolledBack(
            a,
            _op(a, true, true, 1_000_000, 0, 0, 4, 1),
            _hookRevert(a.hook, AgentCapitalMarketHook.OUTPUT_QTY_CAP.selector),
            s0
        );
        _expectRolledBack(
            a, _op(a, true, false, 81, 0, 0, 4, 1), _hookRevert(a.hook, AgentCapitalMarketHook.QTY_CAP.selector), s0
        );
        _expectRolledBack(
            a, _op(a, false, false, 41, 0, 0, 4, 1), _hookRevert(a.hook, AgentCapitalMarketHook.QTY_CAP.selector), s0
        );
        _expectRolledBack(
            a, _op(a, true, true, 1, 0, 0, 4, 1), _hookRevert(a.hook, AgentCapitalMarketHook.ZERO_OUTPUT.selector), s0
        );
        // custodian rejections
        op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.expectedPrevQty += 1;
        _expectRolledBack(a, op, abi.encodeWithSelector(SettlementCustodian.StaleState.selector), s0);
        op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.expectedAmountOut -= 1;
        _expectRolledBack(a, op, abi.encodeWithSelector(SettlementCustodian.AmountMismatch.selector), s0);
        op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.expectedAmountIn += 1;
        _expectRolledBack(a, op, abi.encodeWithSelector(SettlementCustodian.AmountMismatch.selector), s0);
        op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.deadlineBlock = uint64(block.number - 1);
        _expectRolledBack(a, op, abi.encodeWithSelector(SettlementCustodian.Expired.selector), s0);
        op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.ordinal = 2;
        _expectRolledBack(a, op, abi.encodeWithSelector(SettlementCustodian.BadOrdinal.selector), s0);
        _expectRolledBack(
            a,
            _op(a, false, false, 4_501, 0, 0, 4, 1),
            abi.encodeWithSelector(SettlementCustodian.InsufficientBuffer.selector),
            s0
        );
        op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.swap.seat = 6;
        _expectRolledBack(a, op, abi.encodeWithSelector(SettlementCustodian.BadSeat.selector), s0);
        // identity rejections: a payload that does not match the parameters
        op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        op.swap.payloadCommitment = bytes32(uint256(op.swap.payloadCommitment) ^ 1);
        _expectRolledBack(a, op, _hookRevert(a.hook, AgentCapitalMarketHook.InvalidOperationIdentity.selector), s0);

        // A reserve bound on an admitted pool sitting close to its mGC ceiling.
        Params memory p = _params();
        p.matchIndex = 70;
        p.rawMgc = 159_900_000;
        Attempt memory edge = _build(p);
        _admit(edge);
        Snap memory e0 = _snap(edge);
        _expectRolledBack(
            edge,
            _op(edge, true, true, 1_000_000, 0, 0, 4, 1),
            _hookRevert(edge.hook, AgentCapitalMarketHook.RESERVE_BOUND.selector),
            e0
        );

        // A consumed slot: the second submission with the next ordinal rolls back its funding.
        _swap(a, _op(a, true, true, 100_400, 0, 0, 4, 1));
        Snap memory s1 = _snap(a);
        _expectRolledBack(
            a,
            _op(a, true, true, 100_400, 0, 0, 4, 1),
            _hookRevert(a.hook, AgentCapitalMarketHook.OperationAlreadyConsumed.selector),
            s1
        );
        _assertConservation(a);
        _assertConservation(edge);
    }

    function _payload(Attempt memory x, SettlementCustodian.CustodianOp memory op) private view returns (bytes32) {
        address account = x.router.seatAccount(op.swap.seat);
        return OperationIdentity.swapPayload(
            op.swap.logicalKey,
            op.swap.key.toId(),
            op.swap.zeroForOne,
            op.swap.amountSpecified,
            op.swap.minOut,
            account,
            account
        );
    }

    function _expectRolledBack(
        Attempt memory x,
        SettlementCustodian.CustodianOp memory op,
        bytes memory reason,
        Snap memory s0
    ) private {
        bool consumedBefore = x.hook.consumed(op.swap.logicalKey);
        vm.prank(SWAP_OP);
        (bool ok, bytes memory err) =
            address(authority).call(abi.encodeCall(authority.executeSwap, (x.binding.attemptId, _digest(x), op)));
        assertFalse(ok, "must revert");
        assertEq(err, reason, "revert reason");
        _assertSame(s0, _snap(x), "rolled back");
        assertEq(x.hook.consumed(op.swap.logicalKey), consumedBefore, "consumed state unchanged");
    }

    // =========================================================================================== PoolManager adversary

    /// Nobody can make the PoolManager pay attempt tokens to a Seat (which would DoS the Seat through SeatNotZero) or
    /// to themselves: flash-accounting debt cannot be settled without a route, a hookless pool on the same currencies
    /// cannot be funded, the hook's ERC-6909 claims cannot be moved or burned by others, and donate has no liquidity.
    function test_poolManagerAdversaryCannotFundSeatsOrTakeBacking() public {
        ManagerAdversary adv = new ManagerAdversary(manager);
        PoolKey memory foreign = PoolKey(a.rawKey.currency0, a.rawKey.currency1, 3000, 60, IHooks(address(0)));
        manager.initialize(foreign, INITIAL_PRICE); // permissionless
        Snap memory s0 = _snap(a);
        Currency[3] memory currencies =
            [Currency.wrap(address(a.gc)), Currency.wrap(address(a.raw)), Currency.wrap(address(a.part))];
        address[2] memory targets = [a.seats[0], address(adv)];
        for (uint256 c; c < 3; ++c) {
            for (uint256 t; t < 2; ++t) {
                for (uint256 m; m < 6; ++m) {
                    PoolKey memory key = m == uint256(ManagerAdversary.Mode.DONATE) ? a.rawKey : foreign;
                    (bool ok,) = address(adv)
                        .call(abi.encodeCall(adv.run, (ManagerAdversary.Mode(m), currencies[c], targets[t], key)));
                    assertFalse(ok, string.concat("mode ", vm.toString(m)));
                }
            }
            uint256 id = currencies[c].toId();
            vm.startPrank(address(adv));
            vm.expectRevert();
            manager.transferFrom(address(a.hook), address(adv), id, 1);
            vm.expectRevert();
            manager.burn(address(a.hook), id, 1);
            vm.expectRevert();
            manager.take(currencies[c], a.seats[0], 1);
            vm.stopPrank();
        }
        _assertSame(s0, _snap(a), "nothing moved");
        _assertConservation(a);
        // Every Seat is still usable.
        for (uint8 seat; seat < 6; ++seat) {
            _swap(a, _op(a, true, true, 50_000, 0, seat, 4, seat));
        }
        _assertConservation(a);
    }

    // =========================================================================================== same Seat, one transaction

    function test_sameSeatTwiceInOneTransaction() public {
        OperatorBatch batch = new OperatorBatch(authority);
        vm.prank(OWNER);
        authority.rotateOperators(a.binding.attemptId, address(batch), SHOCK_OP);
        SettlementCustodian.CustodianOp[] memory ops = new SettlementCustodian.CustodianOp[](2);
        uint256 snapshot = vm.snapshotState();
        ops[0] = _op(a, true, true, 100_400, 0, 0, 4, 1);
        vm.prank(address(batch));
        authority.executeSwap(a.binding.attemptId, _digest(a), ops[0]);
        ops[1] = _op(a, true, false, 5, 0, 0, 4, 2); // the same Seat sells right after buying
        assertTrue(vm.revertToStateAndDelete(snapshot));

        // The identical op twice in one transaction: the second is stale and the whole batch reverts.
        SettlementCustodian.CustodianOp[] memory dup = new SettlementCustodian.CustodianOp[](2);
        (dup[0], dup[1]) = (_clone(ops[0]), _clone(ops[0]));
        Snap memory s0 = _snap(a);
        vm.expectRevert(SettlementCustodian.BadOrdinal.selector);
        batch.run(a.binding.attemptId, dup);
        // The same slot with the next ordinal in the same transaction: consumed key, whole batch reverts.
        dup[1].ordinal = 2;
        dup[1].expectedPrevQty = ops[1].expectedPrevQty;
        dup[1].expectedPrevMgc = ops[1].expectedPrevMgc;
        vm.expectRevert(_hookRevert(a.hook, AgentCapitalMarketHook.OperationAlreadyConsumed.selector));
        batch.run(a.binding.attemptId, dup);
        _assertSame(s0, _snap(a), "atomic batch rolled back");

        batch.run(a.binding.attemptId, ops);
        assertEq(a.custodian.lastOrdinal(), 2);
        _assertConservation(a);
    }

    function _clone(SettlementCustodian.CustodianOp memory op)
        private
        pure
        returns (SettlementCustodian.CustodianOp memory)
    {
        return abi.decode(abi.encode(op), (SettlementCustodian.CustodianOp));
    }

    // =========================================================================================== custody invariants

    /// RAW and PART books are independent; GC claims are shared but every pool consumes only its own mGC book.
    function test_crossPoolIndependenceAndSharedGcClaims() public {
        (uint256 pq0, uint256 pm0) = a.hook.reserves(a.partKey.toId());
        uint32 idx;
        for (uint256 i; i < 10; ++i) {
            _swap(a, _op(a, true, false, 80, 0, uint8(i % 6), 7, ++idx)); // RAW sells pay GC out of the RAW book
            (uint256 pq, uint256 pm) = a.hook.reserves(a.partKey.toId());
            assertEq(pq, pq0, "PART qty untouched");
            assertEq(pm, pm0, "PART mGC untouched");
            _assertConservation(a);
        }
        (uint256 rq0, uint256 rm0) = a.hook.reserves(a.rawKey.toId());
        for (uint256 i; i < 5; ++i) {
            _swap(a, _op(a, false, i % 2 == 0, i % 2 == 0 ? 500_000 : 20, 0, uint8(i), 8, ++idx));
            _shock(a, uint32(10 + i), i % 2 == 0, 5);
            (, uint256 rm) = a.hook.reserves(a.rawKey.toId());
            assertEq(rm, rm0, "RAW mGC untouched by PART swaps and RAW shocks");
            _assertConservation(a);
        }
        (uint256 rq1,) = a.hook.reserves(a.rawKey.toId());
        assertTrue(rq1 != rq0, "shocks moved RAW qty only");
    }

    /// P20: the declared 350 bps genesis impact limit is enforced nowhere (P20_PRICE_IMPACT_ENFORCEMENT_GAP.md); the
    /// U2 path reproduces that and adds no impact rule.
    function test_P20_priceImpactBeyond350BpsIsNotEnforced() public {
        (uint256 q0, uint256 m0) = a.hook.reserves(a.rawKey.toId());
        uint32 idx;
        for (uint256 i; i < 3; ++i) {
            _swap(a, _op(a, true, true, 800_000, 0, uint8(i), 9, ++idx));
        }
        (uint256 q1, uint256 m1) = a.hook.reserves(a.rawKey.toId());
        // marginal price m/q against genesis, in basis points
        uint256 impactBps = (m1 * q0 * 10_000) / (m0 * q1) - 10_000;
        emit log_named_uint("RAW marginal price move from genesis (bps)", impactBps);
        assertGt(impactBps, 350);
        _assertConservation(a);
    }

    // =========================================================================================== shocks

    function test_shockRefusalsLeaveEverythingUnchanged() public {
        Snap memory s0 = _snap(a);
        // PART is never shocked: the authority accepts only the admitted RAW pool key (migrated from the hook PARAMS).
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        op.key = a.partKey;
        _expectShockRevert(op, DeploymentAuthority.WrongPool.selector);
        // Another key on the admitted hook has no book (migrated from the hook PARAMS).
        op = _shockOp(a, 1, true, 5);
        op.key.fee = 3000;
        _expectShockRevert(op, DeploymentAuthority.WrongPool.selector);
        // Out of range magnitudes, a proof for another leaf, an unscheduled turn: still refused by the hook.
        op = _shockOp(a, 1, true, 4);
        op.proof = _proof(a, 1, true, 5);
        _expectShockRevert(op, AgentCapitalMarketHook.PARAMS.selector);
        op = _shockOp(a, 1, true, 11);
        op.proof = _proof(a, 1, true, 10);
        _expectShockRevert(op, AgentCapitalMarketHook.PARAMS.selector);
        op = _shockOp(a, 1, true, 5);
        op.proof = _proof(a, 1, false, 5);
        _expectShockRevert(op, AgentCapitalMarketHook.InvalidShockProof.selector);
        op = _shockOp(a, 1, true, 7);
        op.proof = _proof(a, 1, true, 5);
        _expectShockRevert(op, AgentCapitalMarketHook.InvalidShockProof.selector);
        op = _shockOp(a, 21, true, 5);
        op.proof = _proof(a, 1, true, 5);
        _expectShockRevert(op, AgentCapitalMarketHook.InvalidShockProof.selector);
        _assertSame(s0, _snap(a), "nothing moved");
        bytes32 key = OperationIdentity.logicalShockKey(
            block.chainid, address(a.hook), a.binding.matchDomain, a.binding.scenarioId, 1, a.rawKey.toId()
        );
        assertFalse(a.hook.consumed(key));
        _shock(a, 1, true, 5);
        assertTrue(a.hook.consumed(key));
    }

    function _expectShockRevert(DeploymentAuthority.ShockOp memory op, bytes4 reason) private {
        vm.prank(SHOCK_OP);
        vm.expectRevert(reason);
        authority.executeShock(op);
    }

    // =========================================================================================== route enumeration

    /// Over every actor the attempt knows, the only open routes are exactly the canonical table (4n+1 per token, plus
    /// two RAW shock routes). Completeness over all addresses follows from `routesHash` equality at admission.
    function test_routeTableIsExactlyCanonicalOverAllKnownActors() public view {
        address[16] memory actors = [
            address(this),
            OWNER,
            SWAP_OP,
            SHOCK_OP,
            OUTSIDER,
            address(authority),
            address(a.router),
            address(a.hook),
            address(manager),
            address(a.custodian),
            a.seats[0],
            a.seats[1],
            a.seats[2],
            a.seats[3],
            a.seats[4],
            a.seats[5]
        ];
        AttemptToken[3] memory tokens = [a.gc, a.raw, a.part];
        for (uint256 t; t < 3; ++t) {
            uint256 open;
            for (uint256 i; i < 16; ++i) {
                for (uint256 j; j < 16; ++j) {
                    for (uint256 k; k < 16; ++k) {
                        if (tokens[t].isRoute(actors[i], actors[j], actors[k])) ++open;
                    }
                }
            }
            assertEq(open, 4 * 6 + 1 + (t == 1 ? 2 : 0), "exactly the canonical routes");
        }
    }
}
