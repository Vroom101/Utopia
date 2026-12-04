// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {MarketFixture} from "./MarketFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

contract RawShockControlsTest is MarketFixture {
    uint32 private constant SHOCK = 1;

    function testDrainClampsAt2000WithRealBacking() public {
        _prepare(2_007, 0, 0);
        _shock(SHOCK, false, 5);
        _assertRawAndVault(2_000, 7);
    }

    function testDrainAtAndBelowFloorConsumesZeroRealizationIds() public {
        _prepare(1_999, 0, 0);
        _shock(SHOCK, false, 5);
        _assertRawAndVault(1_999, 0);
        assertTrue(hook.consumed(_logicalShockKey(rawKey, SHOCK)));
        _expectDuplicate(SHOCK, true);
    }

    function testDrainAtFloorDoesNotMoveTokens() public {
        _prepare(2_000, 0, 0);
        _shock(SHOCK, false, 10);
        _assertRawAndVault(2_000, 0);
    }

    function testInjectClampsAt16000AndCeilingShockNeedsNoVaultFunding() public {
        _prepare(15_993, 7, 7);
        _shock(SHOCK, true, 5);
        _assertRawAndVault(16_000, 0);
        _expectDuplicate(SHOCK, false);
        uint32 atCeiling = 2;
        _shock(atCeiling, true, 10);
        assertTrue(hook.consumed(_logicalShockKey(rawKey, atCeiling)));
        _expectDuplicate(atCeiling, true);
        _assertRawAndVault(16_000, 0);
    }

    function testAuthorizedShockThenSwapRejectsNativeReserveBound() public {
        _prepare(15_993, 7, 7);
        _shock(SHOCK, true, 5);
        _assertReject(
            rawKey, _order(rawKey, false, false, 1, 0), AgentCapitalMarketHook.RESERVE_BOUND.selector, "shock then sell"
        );
        _assertRawAndVault(16_000, 0);
    }

    function testOnlyDedicatedShockControllerCanApply() public {
        _prepare(4_000, 1_000, 1_000);
        assertEq(hook.shockController(), SHOCK_CONTROLLER);
        assertEq(hook.vault(), RAW_VAULT);
        address[6] memory unauthorized =
            [OUTSIDER, address(router), hook.controller(), RAW_VAULT, address(hook), address(manager)];
        for (uint256 i; i < unauthorized.length; ++i) {
            vm.expectRevert(AgentCapitalMarketHook.Unauthorized.selector);
            vm.prank(unauthorized[i]);
            hook.applyRawShock(rawKey, SHOCK, true, 5, _proof(SHOCK, true, 5));
        }
        assertFalse(hook.consumed(_logicalShockKey(rawKey, SHOCK)));
        _assertRawAndVault(4_000, 1_000);
    }

    function testPartAndUnknownPoolRejectWithoutConsumingId() public {
        _prepare(4_000, 1_000, 1_000);
        PoolKey memory unknown = rawKey;
        unknown.tickSpacing = 2;
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(partKey, SHOCK, true, 5, _proof(SHOCK, true, 5));
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(unknown, SHOCK, true, 5, _proof(SHOCK, true, 5));
        assertFalse(hook.consumed(_logicalShockKey(rawKey, SHOCK)));
        _assertRawAndVault(4_000, 1_000);
    }

    function testInjectionInsufficientAllowanceRollsBackAndIdCanBeRetried() public {
        _prepare(4_000, 200, 199);
        uint256 supply = raw.totalSupply();
        vm.expectRevert(
            abi.encodeWithSignature("ERC20InsufficientAllowance(address,uint256,uint256)", address(hook), 199, 200)
        );
        _shock(SHOCK, true, 5);
        _assertRollback(supply, 200, 199);
        vm.prank(RAW_VAULT);
        raw.approve(address(hook), 200);
        _shock(SHOCK, true, 5);
        _assertRawAndVault(4_200, 0);
    }

    function testInjectionInsufficientBalanceRollsBackAllowanceAndId() public {
        _prepare(4_000, 199, 200);
        uint256 supply = raw.totalSupply();
        vm.expectRevert(
            abi.encodeWithSignature("ERC20InsufficientBalance(address,uint256,uint256)", RAW_VAULT, 199, 200)
        );
        _shock(SHOCK, true, 5);
        _assertRollback(supply, 199, 200);
        assertEq(raw.balanceOf(PAYER), 80);
    }

    function _prepare(uint256 qty, uint256 vaultQty, uint256 allowance) private {
        _deployMarket(true, false);
        _initialize();
        raw.mint(RAW_VAULT, vaultQty);
        raw.mint(PAYER, 80);
        raw.freezeBootstrap();
        part.freezeBootstrap();
        gc.freezeBootstrap();
        vm.prank(RAW_VAULT);
        raw.approve(address(hook), allowance);
        hook.seed(rawKey, qty, 40_000_000);
        hook.seed(partKey, 1_500, 43_200_000);
    }

    function _expectDuplicate(uint32 id, bool inject) private {
        vm.expectRevert(AgentCapitalMarketHook.DuplicateShock.selector);
        _shock(id, inject, 5);
    }

    function _assertRollback(uint256 supply, uint256 vaultQty, uint256 allowance) private view {
        assertFalse(hook.consumed(_logicalShockKey(rawKey, SHOCK)));
        assertEq(raw.totalSupply(), supply);
        assertEq(raw.allowance(RAW_VAULT, address(hook)), allowance);
        _assertRawAndVault(4_000, vaultQty);
    }

    function _assertRawAndVault(uint256 expectedQty, uint256 expectedVault) private view {
        (uint256 qty, uint256 cash) = hook.reserves(rawKey.toId());
        assertEq(qty, expectedQty);
        assertEq(cash, 40_000_000);
        assertEq(raw.balanceOf(RAW_VAULT), expectedVault);
        assertEq(raw.totalSupply(), expectedVault + qty + raw.balanceOf(PAYER) + raw.balanceOf(address(this)));
        _assertCustody();
    }
}

