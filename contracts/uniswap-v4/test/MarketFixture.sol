// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Test} from "@uniswap/v4-core/lib/forge-std/src/Test.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {ControlledGameToken} from "../src/tokens/ControlledGameToken.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {MerkleSchedule} from "./MerkleSchedule.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {PoolManager} from "@uniswap/v4-core/src/PoolManager.sol";
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {CustomRevert} from "@uniswap/v4-core/src/libraries/CustomRevert.sol";
import {Hooks} from "@uniswap/v4-core/src/libraries/Hooks.sol";
import {StateLibrary} from "@uniswap/v4-core/src/libraries/StateLibrary.sol";
import {TransientStateLibrary} from "@uniswap/v4-core/src/libraries/TransientStateLibrary.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {HookMiner} from "@uniswap/v4-periphery/src/utils/HookMiner.sol";

abstract contract MarketFixture is Test {
    using StateLibrary for IPoolManager;
    using TransientStateLibrary for IPoolManager;

    uint160 internal constant HOOK_FLAGS = 0x2a88;
    uint160 internal constant INITIAL_PRICE = 1 << 96;
    address internal constant PAYER = address(0x1001);
    address internal constant RECIPIENT = address(0x1002);
    address internal constant OUTSIDER = address(0x1003);
    address internal constant SHOCK_CONTROLLER = address(0x1004);
    address internal constant RAW_VAULT = address(0x1005);
    address internal constant EXECUTOR = address(0x1006);
    bytes32 internal constant DOMAIN = keccak256("AgentCapital fixture match");
    bytes32 internal constant SCENARIO = keccak256("AgentCapital fixture scenario");

    struct ShockSpec {
        uint32 turn;
        bool inject;
        uint256 magnitude;
    }

    struct Order {
        bool zeroForOne;
        int256 amountSpecified;
        uint256 minOut;
    }

    IPoolManager internal manager;
    AgentCapitalMarketHook internal hook;
    AgentCapitalSwapRouter internal router;
    ControlledGameToken internal gc;
    ControlledGameToken internal raw;
    ControlledGameToken internal part;
    PoolKey internal rawKey;
    PoolKey internal partKey;
    // Leaves of the primary hook's schedule. Proofs are rebuilt on demand from these.
    bytes32[] internal _schedule;
    mapping(bytes32 => uint256) private _scheduleIndexPlusOne;

    function _deployMarket(bool gcFirst) internal {
        _deployMarket(gcFirst, true);
    }

    function _deployMarket(bool gcFirst, bool fundDefaultSeat) internal {
        manager = new PoolManager(address(this));
        _deployOrderedTokens(gcFirst);
        router = new AgentCapitalSwapRouter(manager, _executorAddress());
        _storeSchedule();
        hook = _deployHook(router, DOMAIN);
        router.bindHook(hook);
        _registerSeats(router);
        _bootstrap(gc, 1_000_000_000, fundDefaultSeat);
        _bootstrap(raw, 1_000_000, fundDefaultSeat);
        _bootstrap(part, 1_000_000, fundDefaultSeat);

        rawKey = _key(raw, gcFirst);
        partKey = _key(part, gcFirst);
    }

    function _deployHook(AgentCapitalSwapRouter target, bytes32 domain)
        internal
        returns (AgentCapitalMarketHook deployed)
    {
        bytes32[] memory leaves = domain == DOMAIN ? _schedule : _leaves(domain, SCENARIO);
        return _deployHookWith(target, domain, SCENARIO, MerkleSchedule.root(leaves));
    }

    function _deployHookWith(AgentCapitalSwapRouter target, bytes32 domain, bytes32 scenario, bytes32 root)
        internal
        returns (AgentCapitalMarketHook deployed)
    {
        bytes memory args = abi.encode(
            manager,
            target,
            _currency(gc),
            _currency(raw),
            _currency(part),
            _shockControllerAddress(),
            RAW_VAULT,
            domain,
            scenario,
            root
        );
        (address predicted, bytes32 salt) =
            HookMiner.find(address(this), HOOK_FLAGS, type(AgentCapitalMarketHook).creationCode, args);
        deployed = new AgentCapitalMarketHook{salt: salt}(
            manager,
            address(target),
            _currency(gc),
            _currency(raw),
            _currency(part),
            _shockControllerAddress(),
            RAW_VAULT,
            domain,
            scenario,
            root
        );
        assertEq(address(deployed), predicted);
        assertEq(uint160(address(deployed)) & Hooks.ALL_HOOK_MASK, HOOK_FLAGS);
        emit log_named_address("Local mined hook", address(deployed));
    }

    /// @dev Default schedule: every direction and endpoint magnitude for turns 1 to 8.
    function _shockSpecs() internal view virtual returns (ShockSpec[] memory specs) {
        specs = new ShockSpec[](32);
        uint256 n;
        for (uint32 turn = 1; turn <= 8; ++turn) {
            for (uint256 d; d < 2; ++d) {
                for (uint256 m; m < 2; ++m) specs[n++] = ShockSpec(turn, d == 1, m == 0 ? 5 : 10);
            }
        }
    }

    function _leaves(bytes32 domain, bytes32 scenario) internal view returns (bytes32[] memory leaves) {
        ShockSpec[] memory specs = _shockSpecs();
        leaves = new bytes32[](specs.length);
        for (uint256 i; i < specs.length; ++i) {
            leaves[i] = _leaf(domain, scenario, specs[i].turn, specs[i].inject, specs[i].magnitude);
        }
    }

    function _leaf(bytes32 domain, bytes32 scenario, uint32 turn, bool inject, uint256 magnitude)
        internal
        view
        returns (bytes32)
    {
        return OperationIdentity.shockLeaf(block.chainid, domain, scenario, turn, address(raw), inject, magnitude);
    }

    function _storeSchedule() private {
        _schedule = _leaves(DOMAIN, SCENARIO);
        for (uint256 i; i < _schedule.length; ++i) _scheduleIndexPlusOne[_schedule[i]] = i + 1;
    }

    /// @dev Proof for the primary hook. An unscheduled tuple gets an empty proof.
    function _proof(uint32 turn, bool inject, uint256 magnitude) internal view returns (bytes32[] memory) {
        return _proofForLeaf(_leaf(DOMAIN, SCENARIO, turn, inject, magnitude));
    }

    function _proofForLeaf(bytes32 leaf) internal view returns (bytes32[] memory) {
        uint256 index = _scheduleIndexPlusOne[leaf];
        if (index == 0) return new bytes32[](0);
        return MerkleSchedule.proof(_schedule, index - 1);
    }

    function _shock(uint32 turn, bool inject, uint256 magnitude) internal {
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, turn, inject, magnitude, _proof(turn, inject, magnitude));
    }

    function _logicalShockKey(PoolKey memory key, uint32 turn) internal view returns (bytes32) {
        return OperationIdentity.logicalShockKey(block.chainid, address(hook), DOMAIN, SCENARIO, turn, key.toId());
    }

    function _otherMarket(bytes32 domain, bytes32 scenario, bytes32 root)
        internal
        returns (AgentCapitalSwapRouter otherRouter, AgentCapitalMarketHook otherHook, PoolKey memory otherKey)
    {
        otherRouter = new AgentCapitalSwapRouter(manager, EXECUTOR);
        otherHook = _deployHookWith(otherRouter, domain, scenario, root);
        otherRouter.bindHook(otherHook);
        _registerSeats(otherRouter);
        _allowOtherMarket(raw, otherRouter, otherHook);
        _allowOtherMarket(gc, otherRouter, otherHook);
        otherKey = rawKey;
        otherKey.hooks = IHooks(address(otherHook));
        manager.initialize(otherKey, INITIAL_PRICE);
        otherHook.seed(otherKey, 4_000, 40_000_000);
    }

    function _hookRevertFor(AgentCapitalMarketHook market, bytes4 reason) internal pure returns (bytes memory) {
        return abi.encodeWithSelector(
            bytes4(keccak256("WrappedError(address,bytes4,bytes,bytes)")),
            address(market),
            market.beforeSwap.selector,
            abi.encodeWithSelector(reason),
            abi.encodeWithSignature("HookCallFailed()")
        );
    }

    function _allowOtherMarket(ControlledGameToken token, AgentCapitalSwapRouter target, AgentCapitalMarketHook market)
        internal
    {
        token.setSystemAddress(address(target), true);
        token.setSystemAddress(address(market), true);
        token.approve(address(market), type(uint256).max);
        vm.prank(PAYER);
        token.approve(address(target), type(uint256).max);
    }

    function _registerSeats(AgentCapitalSwapRouter target) internal {
        target.registerSeat(0, PAYER);
        for (uint8 i; i < 6; ++i) target.registerSeat(i + 1, address(uint160(0x2000 + uint256(i))));
        target.freezeSeatRegistry();
    }

    function _executorAddress() internal view virtual returns (address) {
        return EXECUTOR;
    }

    function _shockControllerAddress() internal view virtual returns (address) {
        return SHOCK_CONTROLLER;
    }

    function _newGc() internal virtual returns (ControlledGameToken) {
        return new ControlledGameToken("Game Credit", "GC", 3);
    }

    function _deployOrderedTokens(bool gcFirst) private {
        // Select three consecutive CREATE addresses so the same suite can reverse both pool orderings.
        uint64 nonce = vm.getNonce(address(this));
        while (true) {
            address first = vm.computeCreateAddress(address(this), nonce);
            address second = vm.computeCreateAddress(address(this), nonce + 1);
            address third = vm.computeCreateAddress(address(this), nonce + 2);
            if (gcFirst ? first < second && first < third : third > first && third > second) break;
            ++nonce;
        }
        vm.setNonce(address(this), nonce);
        if (gcFirst) gc = _newGc();
        raw = new ControlledGameToken("Raw Material", "RAW", 0);
        part = new ControlledGameToken("Part", "PART", 0);
        if (!gcFirst) gc = _newGc();
        assertEq(address(gc) < address(raw), gcFirst);
        assertEq(address(gc) < address(part), gcFirst);
    }

    function _bootstrap(ControlledGameToken token, uint256 balance, bool fundDefaultSeat) private {
        token.setSystemAddress(address(this), true);
        token.setSystemAddress(address(manager), true);
        token.setSystemAddress(address(hook), true);
        token.setSystemAddress(address(router), true);
        token.setSystemAddress(PAYER, true);
        token.setSystemAddress(RECIPIENT, true);
        if (token == raw) token.setSystemAddress(RAW_VAULT, true);
        token.mint(address(this), balance);
        if (fundDefaultSeat) {
            token.mint(PAYER, balance);
            token.freezeBootstrap();
        }
        token.approve(address(hook), type(uint256).max);
        vm.prank(PAYER);
        token.approve(address(router), type(uint256).max);
    }

    function _initialize() internal {
        manager.initialize(rawKey, INITIAL_PRICE);
        manager.initialize(partKey, INITIAL_PRICE);
    }

    function _key(ControlledGameToken resource, bool gcFirst) private view returns (PoolKey memory) {
        (Currency first, Currency second) =
            gcFirst ? (_currency(gc), _currency(resource)) : (_currency(resource), _currency(gc));
        return PoolKey(first, second, 0, 1, IHooks(address(hook)));
    }

    function _currency(ControlledGameToken token) internal pure returns (Currency) {
        return Currency.wrap(address(token));
    }

    function _order(PoolKey memory key, bool buy, bool exactOut, uint128 amount, uint256 minOut)
        internal
        view
        returns (Order memory)
    {
        int256 specified = int256(uint256(amount));
        return Order((key.currency0 == _currency(gc)) == buy, exactOut ? specified : -specified, minOut);
    }

    function _operation(PoolKey memory key, Order memory order, address actor, string memory label)
        internal
        view
        returns (AgentCapitalSwapRouter.OperationSwap memory)
    {
        uint256 digest = uint256(keccak256(bytes(label)));
        uint8 seat = actor == PAYER ? 0 : uint8(uint160(actor) - 0x2000 + 1);
        return _operationAt(key, order, seat, uint32(digest), uint32(digest >> 32));
    }

    function _operationAt(PoolKey memory key, Order memory order, uint8 seat, uint32 turn, uint32 index)
        internal
        view
        returns (AgentCapitalSwapRouter.OperationSwap memory operation)
    {
        operation = AgentCapitalSwapRouter.OperationSwap(
            key, turn, seat, index, 0, 0, order.zeroForOne, order.amountSpecified, order.minOut
        );
        operation.logicalKey = _logicalKey(operation, address(hook), DOMAIN, SCENARIO);
        operation.payloadCommitment = _payloadCommitment(operation, router.seatAccount(seat));
    }

    function _logicalKey(
        AgentCapitalSwapRouter.OperationSwap memory operation,
        address market,
        bytes32 domain,
        bytes32 scenario
    ) internal view returns (bytes32) {
        return OperationIdentity.logicalSwapKey(
            block.chainid, market, domain, scenario, operation.turn, operation.seat, operation.intentIndex
        );
    }

    function _payloadCommitment(AgentCapitalSwapRouter.OperationSwap memory operation, address account)
        internal
        pure
        returns (bytes32)
    {
        return OperationIdentity.swapPayload(
            operation.logicalKey,
            operation.key.toId(),
            operation.zeroForOne,
            operation.amountSpecified,
            operation.minOut,
            account,
            account
        );
    }

    function _identity(AgentCapitalSwapRouter.OperationSwap memory operation, address account)
        internal
        pure
        returns (OperationIdentity.SwapIdentity memory)
    {
        return OperationIdentity.SwapIdentity(
            operation.logicalKey,
            operation.payloadCommitment,
            operation.turn,
            operation.seat,
            operation.intentIndex,
            operation.minOut,
            account
        );
    }

    function _assertFill(
        PoolKey memory key,
        Order memory order,
        uint256 expectedIn,
        uint256 expectedOut,
        uint256 expectedQty,
        uint256 expectedMgc,
        string memory label
    ) internal {
        (uint256 qtyBefore, uint256 mgcBefore) = hook.reserves(key.toId());
        this.assertTrade(key, order, expectedIn, expectedOut, label);
        (uint256 qtyAfter, uint256 mgcAfter) = hook.reserves(key.toId());
        assertEq(qtyAfter, expectedQty, label);
        assertEq(mgcAfter, expectedMgc, label);
        assertGe(qtyAfter * mgcAfter, qtyBefore * mgcBefore, label);
        _assertCustody();
    }

    function assertTrade(
        PoolKey calldata key,
        Order calldata order,
        uint256 expectedIn,
        uint256 expectedOut,
        string calldata label
    ) external {
        ControlledGameToken input =
            ControlledGameToken(Currency.unwrap(order.zeroForOne ? key.currency0 : key.currency1));
        ControlledGameToken output =
            ControlledGameToken(Currency.unwrap(order.zeroForOne ? key.currency1 : key.currency0));
        uint256 startInput = input.balanceOf(PAYER);
        uint256 startOutput = output.balanceOf(PAYER);
        AgentCapitalSwapRouter.OperationSwap memory operation = _operation(key, order, PAYER, label);
        vm.prank(_executorAddress());
        (uint256 actualIn, uint256 actualOut) = router.executeSwap(operation);
        assertEq(actualIn, expectedIn, label);
        assertEq(actualOut, expectedOut, label);
        assertEq(input.balanceOf(PAYER), startInput - expectedIn, label);
        assertEq(output.balanceOf(PAYER), startOutput + expectedOut, label);
    }

    function _assertReject(PoolKey memory key, Order memory order, bytes4 selector, string memory label) internal {
        (uint256 qtyBefore, uint256 mgcBefore) = hook.reserves(key.toId());
        bytes memory expected = order.amountSpecified == 0
            ? abi.encodeWithSelector(selector)
            : _hookRevert(hook.beforeSwap.selector, selector);
        AgentCapitalSwapRouter.OperationSwap memory operation = _operation(key, order, PAYER, label);
        vm.prank(_executorAddress());
        (bool success, bytes memory result) = address(router).call(abi.encodeCall(router.executeSwap, (operation)));
        assertFalse(success, label);
        assertEq(result, expected, label);
        (uint256 qtyAfter, uint256 mgcAfter) = hook.reserves(key.toId());
        assertEq(qtyAfter, qtyBefore, label);
        assertEq(mgcAfter, mgcBefore, label);
        _assertCustody();
    }

    function _hookRevert(bytes4 callback, bytes4 reason) internal view returns (bytes memory) {
        return abi.encodeWithSelector(
            CustomRevert.WrappedError.selector,
            address(hook),
            callback,
            abi.encodeWithSelector(reason),
            abi.encodeWithSelector(Hooks.HookCallFailed.selector)
        );
    }

    function _assertCustody() internal view {
        (uint256 rawQty, uint256 rawMgc) = hook.reserves(rawKey.toId());
        (uint256 partQty, uint256 partMgc) = hook.reserves(partKey.toId());
        _assertCurrency(raw, rawQty);
        _assertCurrency(part, partQty);
        _assertCurrency(gc, rawMgc + partMgc);
        assertEq(manager.getNonzeroDeltaCount(), 0);
        assertFalse(manager.isUnlocked());
        _assertCoreCurveUntouched(rawKey);
        _assertCoreCurveUntouched(partKey);
    }

    function _assertCurrency(ControlledGameToken token, uint256 aggregateReserve) private view {
        Currency currency = _currency(token);
        uint256 aggregateClaims = manager.balanceOf(address(hook), currency.toId());
        assertEq(aggregateClaims, aggregateReserve, "aggregate hook claims vs internal reserves");
        // This fixture has no other positions or claims on the tested currencies.
        assertEq(token.balanceOf(address(manager)), aggregateClaims, "manager ERC-20 vs backed claims");
        assertEq(token.balanceOf(address(hook)), 0);
        assertEq(token.balanceOf(address(router)), 0);
        assertEq(manager.currencyDelta(address(hook), currency), 0);
        assertEq(manager.currencyDelta(address(router), currency), 0);
    }

    function _assertCoreCurveUntouched(PoolKey memory key) private view {
        (uint160 price, int24 tick, uint24 protocolFee, uint24 lpFee) = manager.getSlot0(key.toId());
        assertEq(price, INITIAL_PRICE);
        assertEq(tick, 0);
        assertEq(protocolFee, 0);
        assertEq(lpFee, 0);
        assertEq(manager.getLiquidity(key.toId()), 0);
    }
}
