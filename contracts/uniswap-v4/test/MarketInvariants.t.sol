// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {MarketFixture} from "./MarketFixture.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {ControlledGameToken} from "../src/tokens/ControlledGameToken.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {Hooks} from "@uniswap/v4-core/src/libraries/Hooks.sol";
import {Pool} from "@uniswap/v4-core/src/libraries/Pool.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {ModifyLiquidityParams} from "@uniswap/v4-core/src/types/PoolOperation.sol";

contract MarketInvariantsTest is MarketFixture {
    enum Callback {
        ShortSettlement,
        Donate,
        Add,
        Remove
    }

    function setUp() public {
        _deployMarket(true);
        _initialize();
        hook.seed(rawKey, 4_000, 40_000_000);
        hook.seed(partKey, 1_500, 43_200_000);
    }

    function testPinnedHookPermissionMaskExactly() public view {
        Hooks.Permissions memory p = hook.getHookPermissions();
        uint160 expected = Hooks.BEFORE_INITIALIZE_FLAG | Hooks.BEFORE_ADD_LIQUIDITY_FLAG
            | Hooks.BEFORE_REMOVE_LIQUIDITY_FLAG | Hooks.BEFORE_SWAP_FLAG | Hooks.BEFORE_SWAP_RETURNS_DELTA_FLAG;
        uint160 decoded;
        if (p.beforeInitialize) decoded |= Hooks.BEFORE_INITIALIZE_FLAG;
        if (p.afterInitialize) decoded |= Hooks.AFTER_INITIALIZE_FLAG;
        if (p.beforeAddLiquidity) decoded |= Hooks.BEFORE_ADD_LIQUIDITY_FLAG;
        if (p.afterAddLiquidity) decoded |= Hooks.AFTER_ADD_LIQUIDITY_FLAG;
        if (p.beforeRemoveLiquidity) decoded |= Hooks.BEFORE_REMOVE_LIQUIDITY_FLAG;
        if (p.afterRemoveLiquidity) decoded |= Hooks.AFTER_REMOVE_LIQUIDITY_FLAG;
        if (p.beforeSwap) decoded |= Hooks.BEFORE_SWAP_FLAG;
        if (p.afterSwap) decoded |= Hooks.AFTER_SWAP_FLAG;
        if (p.beforeDonate) decoded |= Hooks.BEFORE_DONATE_FLAG;
        if (p.afterDonate) decoded |= Hooks.AFTER_DONATE_FLAG;
        if (p.beforeSwapReturnDelta) decoded |= Hooks.BEFORE_SWAP_RETURNS_DELTA_FLAG;
        if (p.afterSwapReturnDelta) decoded |= Hooks.AFTER_SWAP_RETURNS_DELTA_FLAG;
        if (p.afterAddLiquidityReturnDelta) decoded |= Hooks.AFTER_ADD_LIQUIDITY_RETURNS_DELTA_FLAG;
        if (p.afterRemoveLiquidityReturnDelta) decoded |= Hooks.AFTER_REMOVE_LIQUIDITY_RETURNS_DELTA_FLAG;
        assertEq(expected, 0x2a88);
        assertEq(decoded, expected);
        assertEq(uint160(address(hook)) & Hooks.ALL_HOOK_MASK, expected);
    }

    function testIndependentPoolsAndClaimMintBurnBothDirections() public {
        uint256 gcBefore = _claims(gc);
        bytes32 partBefore = _resourceBook(partKey, part);
        _assertFill(rawKey, _order(rawKey, true, false, 100_400, 9), 100_400, 9, 3_991, 40_100_400, "RAW buy");
        assertEq(_claims(gc), gcBefore + 100_400);
        assertEq(_claims(raw), 4_000 - 9);
        assertEq(_resourceBook(partKey, part), partBefore);

        // PART still trades from genesis after the RAW fill.
        bytes32 rawBefore = _resourceBook(rawKey, raw);
        _assertFill(partKey, _order(partKey, false, false, 40, 0), 40, 1_118_798, 1_540, 42_081_202, "PART sell");
        assertEq(_claims(gc), gcBefore + 100_400 - 1_118_798);
        assertEq(_claims(part), 1_500 + 40);
        assertEq(_resourceBook(rawKey, raw), rawBefore);
    }

    function testRawCannotUsePartGcBacking() public {
        uint128 requested = 40_000_001;
        (, uint256 rawMgc) = hook.reserves(rawKey.toId());
        assertGt(requested, rawMgc);
        assertLt(requested, _claims(gc));
        bytes32 beforeState = _assetState();
        // An exact-input sell can only ask for this cash as its minimum delivery.
        _assertReject(
            rawKey,
            _order(rawKey, false, false, 80, requested),
            AgentCapitalMarketHook.SLIPPAGE.selector,
            "RAW cash floor"
        );
        _assertReject(
            rawKey, _order(rawKey, false, true, requested, 0), AgentCapitalMarketHook.PARAMS.selector, "cash exact out"
        );
        assertEq(_assetState(), beforeState);
    }

    function testRevertAfterHookAccountingRollsBackClaimsReservesAndBalances() public {
        vm.prank(PAYER);
        gc.approve(address(router), 0);
        bytes32 beforeState = _assetState();
        AgentCapitalSwapRouter.OperationSwap memory operation =
            _operation(rawKey, _order(rawKey, true, false, 100_400, 9), PAYER, "settlement rollback");
        vm.expectRevert(
            abi.encodeWithSignature("ERC20InsufficientAllowance(address,uint256,uint256)", address(router), 0, 100_400)
        );
        vm.prank(EXECUTOR);
        router.executeSwap(operation);
        assertEq(_assetState(), beforeState);
        _assertCustody();
    }

    function testShortSettlementRevertsCurrencyNotSettled() public {
        bytes32 beforeState = _assetState();
        uint256 controllerBefore = gc.balanceOf(address(this));
        vm.expectRevert(IPoolManager.CurrencyNotSettled.selector);
        manager.unlock(abi.encode(Callback.ShortSettlement, false));
        assertEq(gc.balanceOf(address(this)), controllerBefore);
        assertEq(_assetState(), beforeState);
        _assertCustody();
    }

    function testDonateRevertsWithoutCoreLiquidity() public {
        vm.expectRevert(Pool.NoLiquidityToReceiveFees.selector);
        manager.unlock(abi.encode(Callback.Donate, false));
        _assertCustody();
    }

    function testControllerAndOtherCannotModifyCoreLiquidity() public {
        _assertModifyReject(Callback.Add, false, AgentCapitalMarketHook.ConcentratedLiquidityDisabled.selector);
        _assertModifyReject(Callback.Remove, false, AgentCapitalMarketHook.ConcentratedLiquidityDisabled.selector);
        _assertModifyReject(Callback.Add, true, AgentCapitalMarketHook.Unauthorized.selector);
        _assertModifyReject(Callback.Remove, true, AgentCapitalMarketHook.Unauthorized.selector);
        _assertCustody();
    }

    function _assertModifyReject(Callback operation, bool outsider, bytes4 reason) private {
        bytes4 callback =
            operation == Callback.Add ? hook.beforeAddLiquidity.selector : hook.beforeRemoveLiquidity.selector;
        vm.expectRevert(_hookRevert(callback, reason));
        manager.unlock(abi.encode(operation, outsider));
    }

    function unlockCallback(bytes calldata data) external returns (bytes memory) {
        assertEq(msg.sender, address(manager));
        (Callback operation, bool outsider) = abi.decode(data, (Callback, bool));
        if (operation == Callback.ShortSettlement) {
            manager.sync(_currency(gc));
            assertTrue(gc.transfer(address(manager), 1));
            assertEq(manager.settle(), 1);
            manager.mint(address(hook), _currency(gc).toId(), 2);
        } else if (operation == Callback.Donate) {
            manager.donate(rawKey, 1, 1, "");
        } else {
            if (outsider) vm.prank(OUTSIDER);
            int256 amount = operation == Callback.Add ? int256(1) : -1;
            manager.modifyLiquidity(rawKey, ModifyLiquidityParams(-1, 1, amount, 0), "");
        }
        return "";
    }

    function _claims(ControlledGameToken token) private view returns (uint256) {
        return manager.balanceOf(address(hook), _currency(token).toId());
    }

    function _resourceBook(PoolKey memory key, ControlledGameToken token) private view returns (bytes32) {
        (uint256 qty, uint256 mgc) = hook.reserves(key.toId());
        return keccak256(abi.encode(qty, mgc, _claims(token)));
    }

    function _tokenState(ControlledGameToken token) private view returns (bytes32) {
        return keccak256(
            abi.encode(
                _claims(token),
                token.balanceOf(PAYER),
                token.balanceOf(RECIPIENT),
                token.balanceOf(address(manager)),
                token.balanceOf(address(hook)),
                token.balanceOf(address(router))
            )
        );
    }

    function _assetState() private view returns (bytes32) {
        return keccak256(
            abi.encode(
                _resourceBook(rawKey, raw),
                _resourceBook(partKey, part),
                _tokenState(gc),
                _tokenState(raw),
                _tokenState(part)
            )
        );
    }
}
