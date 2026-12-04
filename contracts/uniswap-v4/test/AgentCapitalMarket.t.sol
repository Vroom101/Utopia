// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {MarketFixture} from "./MarketFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {ControlledGameToken} from "../src/tokens/ControlledGameToken.sol";
import {SwapParams, ModifyLiquidityParams} from "@uniswap/v4-core/src/types/PoolOperation.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

abstract contract MarketTrades is MarketFixture {
    function _seedGenesis() private {
        hook.seed(rawKey, 4_000, 40_000_000);
        hook.seed(partKey, 1_500, 43_200_000);
        _assertCustody();
    }

    function testGenesisSells() public {
        _seedGenesis();
        // docs/integrations/uniswap/NATIVE_AMM_SPECIFICATION.md:94-95.
        _assertFill(rawKey, _order(rawKey, false, false, 80, 782_006), 80, 782_006, 4_080, 39_217_994, "RAW sell");
        _assertFill(
            partKey, _order(partKey, false, false, 40, 1_118_798), 40, 1_118_798, 1_540, 42_081_202, "PART sell"
        );
    }

    function testGenesisExactInBuys() public {
        _seedGenesis();
        // RAW reference in docs/integrations/uniswap/NATIVE_AMM_SPECIFICATION.md:103.
        _assertFill(rawKey, _order(rawKey, true, false, 100_400, 9), 100_400, 9, 3_991, 40_100_400, "RAW buy");
        _assertFill(partKey, _order(partKey, true, false, 1_000_000, 33), 1_000_000, 33, 1_467, 44_200_000, "PART buy");
    }

    function testGenesisExactOutBuys() public {
        _seedGenesis();
        // docs/integrations/uniswap/NATIVE_AMM_SPECIFICATION.md:96.
        _assertFill(rawKey, _order(rawKey, true, true, 80, 0), 818_783, 80, 3_920, 40_818_783, "RAW inverse");
        _assertFill(partKey, _order(partKey, true, true, 40, 0), 1_187_124, 40, 1_460, 44_387_124, "PART inverse");
    }

    function testExactOutOneRaw() public {
        _seedGenesis();
        _assertFill(rawKey, _order(rawKey, true, true, 1, 0), 10_033, 1, 3_999, 40_010_033, "1 RAW inverse");
    }

    function testExactInRejections() public {
        _seedGenesis();
        _reject(rawKey, true, false, 0, 0, AgentCapitalMarketHook.PARAMS.selector);
        _reject(rawKey, false, false, 81, 0, AgentCapitalMarketHook.QTY_CAP.selector);
        _reject(partKey, false, false, 41, 0, AgentCapitalMarketHook.QTY_CAP.selector);
        _reject(rawKey, true, false, 1_000_001, 0, AgentCapitalMarketHook.INPUT_CAP.selector);
        _reject(partKey, true, false, type(uint128).max, 0, AgentCapitalMarketHook.INPUT_CAP.selector);
        _reject(rawKey, true, false, 1_000_000, 0, AgentCapitalMarketHook.OUTPUT_QTY_CAP.selector);
        _reject(partKey, true, false, 2_000_000, 0, AgentCapitalMarketHook.OUTPUT_QTY_CAP.selector);
        _reject(rawKey, true, false, 10_032, 1, AgentCapitalMarketHook.ZERO_OUTPUT.selector);
        _reject(rawKey, true, false, 100_400, 10, AgentCapitalMarketHook.SLIPPAGE.selector);
        _reject(partKey, false, false, 40, 1_118_799, AgentCapitalMarketHook.SLIPPAGE.selector);
    }

    function testExactOutRejections() public {
        hook.seed(rawKey, 1_000, 160_000_000);
        hook.seed(partKey, 375, 10_800_000);
        _reject(rawKey, true, true, 0, 0, AgentCapitalMarketHook.PARAMS.selector);
        _reject(rawKey, true, true, 1_000, 0, AgentCapitalMarketHook.PARAMS.selector);
        _reject(rawKey, true, true, type(uint128).max, 0, AgentCapitalMarketHook.PARAMS.selector);
        _reject(rawKey, false, true, 1, 0, AgentCapitalMarketHook.PARAMS.selector);
        _reject(rawKey, true, true, 81, 0, AgentCapitalMarketHook.OUTPUT_QTY_CAP.selector);
        _reject(rawKey, true, true, 80, 0, AgentCapitalMarketHook.INPUT_CAP.selector);
        _reject(partKey, true, true, 1, 0, AgentCapitalMarketHook.RESERVE_BOUND.selector);
    }

    function testCashFloorAndReservePrecedence() public {
        hook.seed(rawKey, 16_000, 40_000_000);
        hook.seed(partKey, 1_000, 11_230_703);
        _assertFill(partKey, _order(partKey, false, false, 40, 0), 40, 430_703, 1_040, 10_800_000, "PART cash floor");
        _reject(partKey, false, false, 1, type(uint128).max, AgentCapitalMarketHook.RESERVE_BOUND.selector);
        _reject(rawKey, false, false, 1, type(uint128).max, AgentCapitalMarketHook.RESERVE_BOUND.selector);
    }

    function testOneBelowCashFloorRejects() public {
        hook.seed(partKey, 1_000, 11_230_702);
        _reject(partKey, false, false, 40, 0, AgentCapitalMarketHook.RESERVE_BOUND.selector);
    }

    function testBuyReserveBounds() public {
        hook.seed(rawKey, 4_000, 160_000_000);
        hook.seed(partKey, 375, 11_000_000);
        _reject(rawKey, true, false, 100_000, 0, AgentCapitalMarketHook.RESERVE_BOUND.selector);
        _reject(partKey, true, false, 100_000, 0, AgentCapitalMarketHook.RESERVE_BOUND.selector);
    }

    function _reject(PoolKey memory key, bool buy, bool exactOut, uint128 amount, uint128 minOut, bytes4 selector)
        private
    {
        _assertReject(key, _order(key, buy, exactOut, amount, minOut), selector, "native rejection");
    }
}

contract MarketGcFirstTest is MarketTrades {
    function setUp() public {
        _deployMarket(true);
        _initialize();
    }
}

contract MarketGcLastTest is MarketTrades {
    function setUp() public {
        _deployMarket(false);
        _initialize();
    }
}

contract MarketControlsTest is MarketFixture {
    function setUp() public {
        _deployMarket(true);
    }

    function testControllerInitializesAndSeedsOnlyOnce() public {
        vm.expectRevert(_hookRevert(hook.beforeInitialize.selector, AgentCapitalMarketHook.Unauthorized.selector));
        vm.prank(OUTSIDER);
        manager.initialize(rawKey, INITIAL_PRICE);
        _initialize();
        vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
        vm.prank(OUTSIDER);
        hook.seed(rawKey, 4_000, 40_000_000);
        hook.seed(rawKey, 4_000, 40_000_000);
        vm.expectRevert(AgentCapitalMarketHook.AlreadySeeded.selector);
        hook.seed(rawKey, 4_000, 40_000_000);
        _assertCustody();
    }

    function testRestrictedSwapAndCoreLiquidity() public {
        _initialize();
        hook.seed(rawKey, 4_000, 40_000_000);
        vm.expectRevert(_hookRevert(hook.beforeSwap.selector, AgentCapitalMarketHook.Unauthorized.selector));
        manager.unlock(abi.encode(uint8(0)));
        vm.expectRevert(
            _hookRevert(hook.beforeAddLiquidity.selector, AgentCapitalMarketHook.ConcentratedLiquidityDisabled.selector)
        );
        manager.unlock(abi.encode(uint8(1)));
        vm.expectRevert(
            _hookRevert(
                hook.beforeRemoveLiquidity.selector, AgentCapitalMarketHook.ConcentratedLiquidityDisabled.selector
            )
        );
        manager.unlock(abi.encode(uint8(2)));
        _assertCustody();
    }

    function unlockCallback(bytes calldata data) external returns (bytes memory) {
        assertEq(msg.sender, address(manager));
        uint8 operation = abi.decode(data, (uint8));
        if (operation == 0) {
            manager.swap(rawKey, SwapParams(true, -100_000, 0), abi.encode(uint256(0)));
        } else {
            manager.modifyLiquidity(rawKey, ModifyLiquidityParams(-1, 1, operation == 1 ? int256(1) : -1, 0), "");
        }
        return "";
    }

    function testFrozenSupplyAndTransferControls() public {
        assertEq(gc.decimals(), 3);
        assertEq(raw.decimals(), 0);
        assertEq(part.decimals(), 0);
        assertEq(gc.bootstrapMinter(), address(0));
        vm.expectRevert(ControlledGameToken.Unauthorized.selector);
        gc.mint(PAYER, 1);
        vm.expectRevert(ControlledGameToken.Unauthorized.selector);
        gc.setSystemAddress(OUTSIDER, true);
        vm.expectRevert(ControlledGameToken.RouteDenied.selector);
        gc.transfer(OUTSIDER, 1);
        vm.expectRevert(ControlledGameToken.RouteDenied.selector);
        gc.approve(OUTSIDER, 1);
        (bool canBurn,) = address(gc).call(abi.encodeWithSignature("burn(uint256)", uint256(1)));
        assertFalse(canBurn);
    }
}
