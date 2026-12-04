// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {MarketFixture} from "./MarketFixture.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

contract SecurityRegressionTest is MarketFixture {
    struct LegacyOrder {
        bool zeroForOne;
        bool exactOut;
        uint128 amount;
        uint256 minOut;
        address recipient;
    }

    function testFundedSeatCannotUseLegacyDirectSwap() public {
        _deployMarket(true);
        _initialize();
        hook.seed(rawKey, 4_000, 40_000_000);
        bytes memory legacy = abi.encodeWithSignature(
            "swap((address,address,uint24,int24,address),(bool,bool,uint128,uint256,address))",
            rawKey,
            LegacyOrder(true, false, 100_400, 9, RECIPIENT)
        );
        vm.prank(PAYER);
        (bool ok,) = address(router).call(legacy);
        assertFalse(ok, "only the typed executor entry may submit a swap");
    }

    function testShockWithoutBoundIdentityCannotMoveReserves() public {
        _deployMarket(true);
        _initialize();
        hook.seed(rawKey, 4_000, 40_000_000);
        bytes memory legacy = abi.encodeWithSignature(
            "applyRawShock((address,address,uint24,int24,address),bytes32,bool,uint256)",
            rawKey,
            bytes32(uint256(1)),
            false,
            uint256(5)
        );
        vm.prank(SHOCK_CONTROLLER);
        (bool ok,) = address(hook).call(legacy);
        assertFalse(ok, "a controller-supplied arbitrary ID cannot authorize a shock");
    }

    function testShockWithCallerSelectedIdentifierSignatureIsGone() public {
        _deployMarket(true);
        _initialize();
        hook.seed(rawKey, 4_000, 40_000_000);
        // The previous entry point took a domain and a caller-selected shock identifier.
        bytes memory previous = abi.encodeWithSignature(
            "applyRawShock((address,address,uint24,int24,address),bytes32,uint32,bytes32,bool,uint256)",
            rawKey,
            DOMAIN,
            uint32(1),
            keccak256("any identifier"),
            false,
            uint256(5)
        );
        vm.prank(SHOCK_CONTROLLER);
        (bool ok,) = address(hook).call(previous);
        assertFalse(ok, "no caller-selected identifier entry point may exist");
        (uint256 qty,) = hook.reserves(rawKey.toId());
        assertEq(qty, 4_000);
    }
}
