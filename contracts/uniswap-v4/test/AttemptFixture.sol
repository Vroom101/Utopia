// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Test} from "@uniswap/v4-core/lib/forge-std/src/Test.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {ExecutionBindingV2} from "../src/lib/ExecutionBindingV2.sol";
import {MatchIdentityV1} from "../src/lib/MatchIdentityV1.sol";
import {AttemptToken} from "../src/tokens/AttemptToken.sol";
import {MerkleSchedule} from "./MerkleSchedule.sol";
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {PoolManager} from "@uniswap/v4-core/src/PoolManager.sol";
import {Hooks} from "@uniswap/v4-core/src/libraries/Hooks.sol";
import {CustomRevert} from "@uniswap/v4-core/src/libraries/CustomRevert.sol";
import {TransientStateLibrary} from "@uniswap/v4-core/src/libraries/TransientStateLibrary.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {HookMiner} from "@uniswap/v4-periphery/src/utils/HookMiner.sol";

/// @notice U2 attempt fixture: an AttemptToken triple, a SettlementCustodian, the audited router and hook, and the
/// DeploymentAuthority as the only executor and shock controller. `fault` injects the deployment mistakes that the
/// admission checks must reject.
abstract contract AttemptFixture is Test {
    using TransientStateLibrary for IPoolManager;

    uint160 internal constant HOOK_FLAGS = 0x2a88;
    uint160 internal constant INITIAL_PRICE = 1 << 96;
    address internal constant OWNER = address(0xA11CE);
    address internal constant SWAP_OP = address(0xA0001);
    address internal constant SHOCK_OP = address(0xA0002);
    address internal constant OUTSIDER = address(0x1003);
    bytes32 internal constant SEASON = keccak256("U2C season");
    bytes32 internal constant RULESET = keccak256("U2C ruleset");
    uint256 internal constant GC_SUPPLY = 229_000_000;

    enum Fault {
        NONE,
        GC_NOT_FINALIZED,
        EXTRA_ROUTE_RAW,
        MISSING_PULL_ROUTE_GC,
        EXTRA_HOLDER_GC,
        CONTROLLER_LEFTOVER_PART
    }

    struct Params {
        uint8 stage;
        uint32 matchIndex;
        uint32 attempt;
        bytes32 seed;
        uint8 seatCount;
        uint256 rawQty;
        uint256 rawMgc;
        uint256 partQty;
        uint256 partMgc;
        uint256 gcSupply;
        bool mine;
        Fault fault;
        address controller;
        address bindingController;
        address seatOverride0;
        uint32 scheduleTurns;
        address customCustodian;
        // Checkpoint 2 qualification knobs (all default to the honest deployment).
        bool skipBind; // leave the custodian unbound (the test binds it, or not)
        uint256 rawSupply; // 0 means the native 16,000
        uint256 partSupply; // 0 means the native 6,000
        uint8 sparseSeatIndex; // with sparseSeatAccount: one extra registration after a gap
        address sparseSeatAccount;
        ScheduledShock[] shocks; // extra schedule leaves on top of the default 1..scheduleTurns grid
        uint256 seedShiftMgc; // F-1 probe: seed this much mGC more into RAW and less into PART than the genesis says
        uint32 firstTurn; // 0 means Turn 1
    }

    struct ScheduledShock {
        uint32 turn;
        bool inject;
        uint256 magnitude;
    }

    struct Attempt {
        SettlementCustodian custodian;
        AgentCapitalSwapRouter router;
        AgentCapitalMarketHook hook;
        AttemptToken gc;
        AttemptToken raw;
        AttemptToken part;
        PoolKey rawKey;
        PoolKey partKey;
        address[] seats;
        ExecutionBindingV2.Binding binding;
        DeploymentAuthority.AuthRef ref;
        Params params;
    }

    IPoolManager internal manager;
    DeploymentAuthority internal authority;
    uint256 private _hookNonce;

    function _deployInfra() internal {
        manager = new PoolManager(address(this));
        authority = new DeploymentAuthority(OWNER);
    }

    function _params() internal view returns (Params memory p) {
        p.stage = 1;
        p.seed = keccak256("U2C scenario seed");
        p.seatCount = 6;
        p.rawQty = 4_000;
        p.rawMgc = 40_000_000;
        p.partQty = 1_500;
        p.partMgc = 43_200_000;
        p.gcSupply = GC_SUPPLY;
        p.controller = address(this);
        p.bindingController = address(0);
        p.scheduleTurns = 20;
    }

    // ------------------------------------------------------------------ deployment

    function _deployAdmitted() internal returns (Attempt memory a) {
        a = _build(_params());
        _admit(a);
    }

    function _admit(Attempt memory a) internal {
        vm.prank(OWNER);
        authority.admit(a.binding, a.ref);
    }

    /// @dev Everything up to (not including) `admit`. A `controller` other than this contract deploys and seeds everything.
    function _build(Params memory p) internal returns (Attempt memory a) {
        a.params = p;
        bool pranked = p.controller != address(this);
        if (pranked) vm.startPrank(p.controller);

        a.custodian = p.customCustodian != address(0)
            ? SettlementCustodian(p.customCustodian)
            : new SettlementCustodian(address(authority));
        a.gc = new AttemptToken("Game Credit", "GC", 3);
        a.raw = new AttemptToken("Raw Material", "RAW", 0);
        a.part = new AttemptToken("Part", "PART", 0);
        a.router = new AgentCapitalSwapRouter(manager, address(a.custodian));
        a.seats = _seatAccounts(p);

        bytes32 logical = MatchIdentityV1.logicalMatchId(SEASON, p.stage, p.matchIndex);
        bytes32 attemptId = MatchIdentityV1.attemptId(logical, p.attempt);
        bytes32 scenario = MatchIdentityV1.scenarioId(p.seed);
        bytes32 domain = MatchIdentityV1.matchDomain(block.chainid, attemptId, scenario, RULESET);
        bytes32 root = MerkleSchedule.root(_scheduleLeaves(domain, scenario, address(a.raw), p));
        a.hook = _deployHook(a, domain, scenario, root, p);
        a.router.bindHook(a.hook);
        for (uint256 i; i < a.seats.length; ++i) {
            a.router.registerSeat(uint8(i), a.seats[i]);
        }
        if (p.sparseSeatAccount != address(0)) a.router.registerSeat(p.sparseSeatIndex, p.sparseSeatAccount);
        a.router.freezeSeatRegistry();
        if (!p.skipBind) a.custodian.bind(a.router, a.hook, address(a.gc), address(a.raw), address(a.part));

        _finalizeTokens(a, p);
        a.rawKey = _key(a, a.raw);
        a.partKey = _key(a, a.part);
        manager.initialize(a.rawKey, INITIAL_PRICE);
        manager.initialize(a.partKey, INITIAL_PRICE);
        // An unfinalized GC cannot move, so that fault leaves the pools unseeded.
        if (p.fault != Fault.GC_NOT_FINALIZED) {
            a.hook.seed(a.rawKey, p.rawQty, p.rawMgc + p.seedShiftMgc);
            a.hook.seed(a.partKey, p.partQty, p.partMgc - p.seedShiftMgc);
        }
        if (pranked) vm.stopPrank();

        a.binding = _binding(a, logical, attemptId, scenario, domain, root);
        a.ref = DeploymentAuthority.AuthRef(keccak256("authorization record"), SEASON, p.stage, p.matchIndex);
    }

    function _seatAccounts(Params memory p) internal pure returns (address[] memory seats) {
        seats = new address[](p.seatCount);
        for (uint256 i; i < p.seatCount; ++i) {
            seats[i] = address(uint160(0x5000 + i));
        }
        if (p.seatOverride0 != address(0)) seats[0] = p.seatOverride0;
    }

    function _deployHook(Attempt memory a, bytes32 domain, bytes32 scenario, bytes32 root, Params memory p)
        internal
        returns (AgentCapitalMarketHook hook)
    {
        bytes memory args = abi.encode(
            manager,
            a.router,
            Currency.wrap(address(a.gc)),
            Currency.wrap(address(a.raw)),
            Currency.wrap(address(a.part)),
            address(authority),
            address(a.custodian),
            domain,
            scenario,
            root
        );
        if (p.mine) {
            (, bytes32 salt) =
                HookMiner.find(address(this), HOOK_FLAGS, type(AgentCapitalMarketHook).creationCode, args);
            return new AgentCapitalMarketHook{salt: salt}(
                manager,
                address(a.router),
                Currency.wrap(address(a.gc)),
                Currency.wrap(address(a.raw)),
                Currency.wrap(address(a.part)),
                address(authority),
                address(a.custodian),
                domain,
                scenario,
                root
            );
        }
        return _etchHook(args);
    }

    /// @dev Fast path for the many-attempt suites: place the runtime at an address with the mined permission bits.
    /// The constructor reads msg.sender as the controller: it is the current prank or this contract.
    function _etchHook(bytes memory args) internal returns (AgentCapitalMarketHook) {
        address where = address(
            uint160((uint256(keccak256(abi.encode("hook", ++_hookNonce))) & ~uint256(Hooks.ALL_HOOK_MASK)) | HOOK_FLAGS)
        );
        vm.etch(where, abi.encodePacked(type(AgentCapitalMarketHook).creationCode, args));
        (bool ok, bytes memory runtime) = where.call("");
        require(ok, "hook construction failed");
        vm.etch(where, runtime);
        return AgentCapitalMarketHook(where);
    }

    function _key(Attempt memory a, AttemptToken resource) internal pure returns (PoolKey memory) {
        (address c0, address c1) =
            address(a.gc) < address(resource) ? (address(a.gc), address(resource)) : (address(resource), address(a.gc));
        return PoolKey(Currency.wrap(c0), Currency.wrap(c1), 0, 1, IHooks(address(a.hook)));
    }

    function _finalizeTokens(Attempt memory a, Params memory p) internal {
        address controller = p.controller;
        address vault = address(a.custodian);
        AttemptToken.Route[] memory gcRoutes = _faultRoutes(a, false, p.fault);
        AttemptToken.Route[] memory rawRoutes = _faultRoutes(a, true, p.fault);
        AttemptToken.Route[] memory partRoutes = _faultRoutes(a, false, Fault.NONE);
        if (p.fault == Fault.EXTRA_ROUTE_RAW) rawRoutes = _withExtra(rawRoutes, a);
        if (p.fault == Fault.MISSING_PULL_ROUTE_GC) gcRoutes = _withoutLast(gcRoutes);

        (address[] memory holders, uint256[] memory amounts) =
            _gcGenesis(controller, vault, p.rawMgc, p.partMgc, p.gcSupply);
        if (p.fault == Fault.EXTRA_HOLDER_GC) {
            holders = _append(holders, OUTSIDER);
            amounts = _append(amounts, 1);
        }
        if (p.fault != Fault.GC_NOT_FINALIZED) a.gc.finalize(gcRoutes, holders, amounts);

        (holders, amounts) = _genesis(controller, vault, p.rawQty, _rawSupply(p));
        a.raw.finalize(rawRoutes, holders, amounts);

        uint256 partController = p.fault == Fault.CONTROLLER_LEFTOVER_PART ? 1 : 0;
        (holders, amounts) = _genesis(controller, vault, p.partQty + partController, _partSupply(p));
        a.part.finalize(partRoutes, holders, amounts);
    }

    function _rawSupply(Params memory p) internal pure returns (uint256) {
        return p.rawSupply == 0 ? 16_000 : p.rawSupply;
    }

    function _partSupply(Params memory p) internal pure returns (uint256) {
        return p.partSupply == 0 ? 6_000 : p.partSupply;
    }

    function _faultRoutes(Attempt memory a, bool isRaw, Fault) internal view returns (AttemptToken.Route[] memory) {
        return ExecutionBindingV2.routes(
            isRaw,
            address(a.router),
            address(manager),
            address(a.hook),
            address(a.custodian),
            a.params.controller,
            a.seats
        );
    }

    function _withExtra(AttemptToken.Route[] memory routes, Attempt memory a)
        private
        pure
        returns (AttemptToken.Route[] memory out)
    {
        out = new AttemptToken.Route[](routes.length + 1);
        for (uint256 i; i < routes.length; ++i) {
            out[i] = routes[i];
        }
        out[routes.length] = AttemptToken.Route(OUTSIDER, a.seats[0], OUTSIDER);
    }

    function _withoutLast(AttemptToken.Route[] memory routes) private pure returns (AttemptToken.Route[] memory out) {
        // Drop the last Seat's pull-back route (index length - 2); the seed route stays last.
        out = new AttemptToken.Route[](routes.length - 1);
        for (uint256 i; i < out.length; ++i) {
            out[i] = i < routes.length - 2 ? routes[i] : routes[i + 1];
        }
    }

    function _genesis(address controller, address vault, uint256 seed, uint256 supply)
        private
        pure
        returns (address[] memory holders, uint256[] memory amounts)
    {
        holders = new address[](2);
        amounts = new uint256[](2);
        holders[0] = controller;
        holders[1] = vault;
        amounts[0] = seed;
        amounts[1] = supply - seed;
    }

    /// @dev GC genesis per ExecutionBindingV2.gcGenesisHash: the controller is listed once per pool seed.
    function _gcGenesis(address controller, address vault, uint256 rawSeed, uint256 partSeed, uint256 supply)
        private
        pure
        returns (address[] memory holders, uint256[] memory amounts)
    {
        holders = new address[](3);
        amounts = new uint256[](3);
        holders[0] = controller;
        holders[1] = controller;
        holders[2] = vault;
        amounts[0] = rawSeed;
        amounts[1] = partSeed;
        amounts[2] = supply - rawSeed - partSeed;
    }

    function _append(address[] memory xs, address x) private pure returns (address[] memory out) {
        out = new address[](xs.length + 1);
        for (uint256 i; i < xs.length; ++i) {
            out[i] = xs[i];
        }
        out[xs.length] = x;
    }

    function _append(uint256[] memory xs, uint256 x) private pure returns (uint256[] memory out) {
        out = new uint256[](xs.length + 1);
        for (uint256 i; i < xs.length; ++i) {
            out[i] = xs[i];
        }
        out[xs.length] = x;
    }

    function _binding(
        Attempt memory a,
        bytes32 logical,
        bytes32 attemptId,
        bytes32 scenario,
        bytes32 domain,
        bytes32 root
    ) internal view returns (ExecutionBindingV2.Binding memory b) {
        Params memory p = a.params;
        b.logicalMatchId = logical;
        b.attempt = p.attempt;
        b.attemptId = attemptId;
        b.scenarioId = scenario;
        b.rulesetSha256 = RULESET;
        b.chainId = block.chainid;
        b.matchDomain = domain;
        b.firstTurn = p.firstTurn == 0 ? 1 : p.firstTurn;
        b.poolManager = address(manager);
        b.hook = address(a.hook);
        b.router = address(a.router);
        b.gc = address(a.gc);
        b.raw = address(a.raw);
        b.part = address(a.part);
        b.vault = address(a.custodian);
        b.controller = p.bindingController == address(0) ? p.controller : p.bindingController;
        b.authority = address(authority);
        b.swapOperator = SWAP_OP;
        b.shockOperator = SHOCK_OP;
        b.shockScheduleRoot = root;
        b.seatsHash = ExecutionBindingV2.seatsHash(a.seats);
        b.routesHash = ExecutionBindingV2.combine(
            ExecutionBindingV2.tokenRoutesHash(_routes(a, false)),
            ExecutionBindingV2.tokenRoutesHash(_routes(a, true)),
            ExecutionBindingV2.tokenRoutesHash(_routes(a, false))
        );
        _declareGenesis(b, p);
    }

    /// @dev The V2 genesis fields that declare the genesis of `p` (the intended pool seeds and the GC supply).
    function _declareGenesis(ExecutionBindingV2.Binding memory b, Params memory p) internal pure {
        b.rawGenesisQty = p.rawQty;
        b.rawGenesisMgc = p.rawMgc;
        b.partGenesisQty = p.partQty;
        b.partGenesisMgc = p.partMgc;
        b.gcSupply = p.gcSupply;
    }

    /// @dev The admitted identity a caller presents to both execution entry points.
    function _digest(Attempt memory a) internal pure returns (bytes32) {
        return ExecutionBindingV2.digest(a.binding);
    }

    function _routes(Attempt memory a, bool isRaw) internal view returns (AttemptToken.Route[] memory) {
        return ExecutionBindingV2.routes(
            isRaw,
            address(a.router),
            address(manager),
            address(a.hook),
            address(a.custodian),
            a.params.controller,
            a.seats
        );
    }

    // ------------------------------------------------------------------ shock schedule

    /// @dev For every turn 1..turns, both directions at both endpoint magnitudes.
    function _leaves(bytes32 domain, bytes32 scenario, address rawToken, uint32 turns)
        internal
        view
        returns (bytes32[] memory leaves)
    {
        leaves = new bytes32[](uint256(turns) * 4);
        uint256 n;
        for (uint32 turn = 1; turn <= turns; ++turn) {
            for (uint256 d; d < 2; ++d) {
                for (uint256 m; m < 2; ++m) {
                    leaves[n++] = OperationIdentity.shockLeaf(
                        block.chainid, domain, scenario, turn, rawToken, d == 1, m == 0 ? 5 : 10
                    );
                }
            }
        }
    }

    /// @dev The default grid plus the attempt's extra scheduled shocks (so a root always has at least two leaves).
    function _scheduleLeaves(bytes32 domain, bytes32 scenario, address rawToken, Params memory p)
        internal
        view
        returns (bytes32[] memory leaves)
    {
        bytes32[] memory grid = _leaves(domain, scenario, rawToken, p.scheduleTurns);
        leaves = new bytes32[](grid.length + p.shocks.length);
        for (uint256 i; i < grid.length; ++i) {
            leaves[i] = grid[i];
        }
        for (uint256 i; i < p.shocks.length; ++i) {
            leaves[grid.length + i] = OperationIdentity.shockLeaf(
                block.chainid, domain, scenario, p.shocks[i].turn, rawToken, p.shocks[i].inject, p.shocks[i].magnitude
            );
        }
    }

    function _proof(Attempt memory a, uint32 turn, bool inject, uint256 magnitude)
        internal
        view
        returns (bytes32[] memory)
    {
        bytes32[] memory leaves = _scheduleLeaves(a.binding.matchDomain, a.binding.scenarioId, address(a.raw), a.params);
        bytes32 leaf = OperationIdentity.shockLeaf(
            block.chainid, a.binding.matchDomain, a.binding.scenarioId, turn, address(a.raw), inject, magnitude
        );
        for (uint256 i; i < leaves.length; ++i) {
            if (leaves[i] == leaf) return MerkleSchedule.proof(leaves, i);
        }
        return new bytes32[](0);
    }

    /// @dev The Engine shock rule (crates/economy-engine/src/shock.rs), used only to PLAN the expected post-state.
    function _plannedNextQty(uint256 prev, bool inject, uint256 magnitude) internal pure returns (uint256) {
        uint256 requested = prev * magnitude / 100;
        uint256 available = inject ? (prev < 16_000 ? 16_000 - prev : 0) : (prev > 2_000 ? prev - 2_000 : 0);
        uint256 realized = requested < available ? requested : available;
        return inject ? prev + realized : prev - realized;
    }

    /// @dev A shock op planned against the current chain state: the next ordinal, the live RAW pre-state, the planned
    /// post-state, the recomputed logical key, the admitted digest, a deadline 100 blocks ahead and the schedule proof.
    function _shockOp(Attempt memory a, uint32 turn, bool inject, uint256 magnitude)
        internal
        view
        returns (DeploymentAuthority.ShockOp memory op)
    {
        (uint256 q, uint256 m) = a.hook.reserves(a.rawKey.toId());
        op.attemptId = a.binding.attemptId;
        op.bindingDigest = _digest(a);
        op.logicalKey = OperationIdentity.logicalShockKey(
            block.chainid, address(a.hook), a.binding.matchDomain, a.binding.scenarioId, turn, a.rawKey.toId()
        );
        op.turn = turn;
        op.key = a.rawKey;
        op.inject = inject;
        op.magnitudePercent = magnitude;
        op.expectedPrevQty = q;
        op.expectedPrevMgc = m;
        op.expectedNextQty = _plannedNextQty(q, inject, magnitude);
        op.ordinal = a.custodian.lastOrdinal() + 1;
        op.deadlineBlock = uint64(block.number + 100);
        op.proof = _proof(a, turn, inject, magnitude);
    }

    function _execShock(DeploymentAuthority.ShockOp memory op) internal {
        vm.prank(SHOCK_OP);
        authority.executeShock(op);
    }

    function _shock(Attempt memory a, uint32 turn, bool inject, uint256 magnitude) internal {
        _execShock(_shockOp(a, turn, inject, magnitude));
    }

    /// @dev Plans the shock first (view calls), then expects `reason` from the authority call alone.
    function _shockReverts(Attempt memory a, uint32 turn, bool inject, uint256 magnitude, bytes memory reason)
        internal
    {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, turn, inject, magnitude);
        vm.expectRevert(reason);
        _execShock(op);
    }

    function _shockReverts(Attempt memory a, uint32 turn, bool inject, uint256 magnitude, bytes4 reason) internal {
        _shockReverts(a, turn, inject, magnitude, abi.encodeWithSelector(reason));
    }

    // ------------------------------------------------------------------ operations

    /// @dev The hook's formula in uint256, so oversized probe inputs cannot panic the test helper.
    function _quote(bool buy, uint256 q, uint256 m, uint256 amountIn) internal pure returns (uint256 out) {
        (uint256 reserveIn, uint256 reserveOut) = buy ? (m, q) : (q, m);
        uint256 effective = amountIn * 997;
        out = (effective * reserveOut) / (reserveIn * 1000 + effective);
    }

    function _op(
        Attempt memory a,
        bool rawPool,
        bool buy,
        uint128 amountIn,
        uint256 minOut,
        uint8 seat,
        uint32 turn,
        uint32 idx
    ) internal view returns (SettlementCustodian.CustodianOp memory op) {
        PoolKey memory key = rawPool ? a.rawKey : a.partKey;
        bool zeroForOne = (key.currency0 == Currency.wrap(address(a.gc))) == buy;
        op.swap = AgentCapitalSwapRouter.OperationSwap(
            key, turn, seat, idx, 0, 0, zeroForOne, -int256(uint256(amountIn)), minOut
        );
        op.swap.logicalKey = OperationIdentity.logicalSwapKey(
            block.chainid, address(a.hook), a.binding.matchDomain, a.binding.scenarioId, turn, seat, idx
        );
        address account = a.router.seatAccount(seat);
        op.swap.payloadCommitment = OperationIdentity.swapPayload(
            op.swap.logicalKey, key.toId(), zeroForOne, op.swap.amountSpecified, minOut, account, account
        );
        (uint256 q, uint256 m) = a.hook.reserves(key.toId());
        op.expectedPrevQty = q;
        op.expectedPrevMgc = m;
        op.expectedAmountIn = amountIn;
        op.expectedAmountOut = _quote(buy, q, m, amountIn);
        op.deadlineBlock = uint64(block.number + 100);
        op.ordinal = a.custodian.lastOrdinal() + 1;
    }

    function _swap(Attempt memory a, SettlementCustodian.CustodianOp memory op) internal returns (uint256, uint256) {
        vm.prank(SWAP_OP);
        return authority.executeSwap(a.binding.attemptId, _digest(a), op);
    }

    // ------------------------------------------------------------------ conservation (U2-B E1 to E6)

    function _assertConservation(Attempt memory a) internal view {
        (uint256 rq, uint256 rm) = a.hook.reserves(a.rawKey.toId());
        (uint256 pq, uint256 pm) = a.hook.reserves(a.partKey.toId());
        address mgr = address(manager);
        address hookAddr = address(a.hook);
        address vault = address(a.custodian);
        // E1: manager holdings equal the hook's claims equal the books.
        assertEq(manager.balanceOf(hookAddr, uint256(uint160(address(a.gc)))), rm + pm, "E1 gc claims");
        assertEq(a.gc.balanceOf(mgr), rm + pm, "E1 gc manager");
        assertEq(manager.balanceOf(hookAddr, uint256(uint160(address(a.raw)))), rq, "E1 raw claims");
        assertEq(a.raw.balanceOf(mgr), rq, "E1 raw manager");
        assertEq(manager.balanceOf(hookAddr, uint256(uint160(address(a.part)))), pq, "E1 part claims");
        assertEq(a.part.balanceOf(mgr), pq, "E1 part manager");
        // E3 and E4: the buffer is the complement of the books.
        assertEq(a.gc.balanceOf(vault), a.params.gcSupply - (rm + pm), "E3 gc buffer");
        assertEq(a.raw.balanceOf(vault), 16_000 - rq, "E4 raw buffer");
        assertEq(a.part.balanceOf(vault), 6_000 - pq, "E4 part buffer");
        // E5: no Seat, controller, hook or router holds anything; no open manager delta.
        for (uint256 i; i < a.seats.length; ++i) {
            assertEq(
                a.gc.balanceOf(a.seats[i]) + a.raw.balanceOf(a.seats[i]) + a.part.balanceOf(a.seats[i]), 0, "E5 seat"
            );
        }
        AttemptToken[3] memory tokens = [a.gc, a.raw, a.part];
        for (uint256 t; t < 3; ++t) {
            assertEq(tokens[t].balanceOf(a.params.controller), 0, "E5 controller");
            assertEq(tokens[t].balanceOf(hookAddr), 0, "E5 hook");
            assertEq(tokens[t].balanceOf(address(a.router)), 0, "E5 router");
            assertEq(manager.currencyDelta(hookAddr, Currency.wrap(address(tokens[t]))), 0, "E5 hook delta");
            assertEq(manager.currencyDelta(address(a.router), Currency.wrap(address(tokens[t]))), 0, "E5 router delta");
            assertTrue(tokens[t].finalized(), "E6 finalized");
            assertEq(tokens[t].deployer(), address(0), "E6 deployer cleared");
        }
        assertEq(manager.getNonzeroDeltaCount(), 0, "E5 deltas");
        assertFalse(manager.isUnlocked(), "E5 unlocked");
        // E6: supplies are fixed.
        assertEq(a.gc.totalSupply(), a.params.gcSupply, "E6 gc supply");
        assertEq(a.raw.totalSupply(), 16_000, "E6 raw supply");
        assertEq(a.part.totalSupply(), 6_000, "E6 part supply");
    }

    function _hookRevert(AgentCapitalMarketHook hook, bytes4 reason) internal pure returns (bytes memory) {
        return abi.encodeWithSelector(
            CustomRevert.WrappedError.selector,
            address(hook),
            hook.beforeSwap.selector,
            abi.encodeWithSelector(reason),
            abi.encodeWithSelector(Hooks.HookCallFailed.selector)
        );
    }
}
