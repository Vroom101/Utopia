// SPDX-License-Identifier: MIT
pragma solidity ^0.8.30;

import {FixedRouteToken} from "./FixedRouteToken.sol";

/// @dev Deterministic local-only RAW/PART market. It is a governance fixture, not U2/Uniswap.
contract LocalMarketFixture {
    error Unauthorized();
    error BadAmount();
    error Slippage();

    address public immutable administrator;
    address public adapter;
    FixedRouteToken public immutable gc;
    FixedRouteToken public immutable raw;
    FixedRouteToken public immutable part;

    constructor(address administrator_, FixedRouteToken gc_, FixedRouteToken raw_, FixedRouteToken part_) {
        administrator = administrator_;
        gc = gc_;
        raw = raw_;
        part = part_;
    }

    function setAdapter(address adapter_) external {
        if (msg.sender != administrator || adapter != address(0) || adapter_ == address(0)) revert Unauthorized();
        adapter = adapter_;
    }

    function buyRaw(address account, uint256 amountIn, uint256 minimumOut) external returns (uint256 amountOut) {
        if (msg.sender != adapter) revert Unauthorized();
        amountOut = _buy(gc, raw, account, amountIn, minimumOut);
    }

    function sellRaw(address account, uint256 amountIn, uint256 minimumOut) external returns (uint256 amountOut) {
        if (msg.sender != adapter) revert Unauthorized();
        amountOut = _sell(raw, gc, account, amountIn, minimumOut);
    }

    function buyPart(address account, uint256 amountIn, uint256 minimumOut) external returns (uint256 amountOut) {
        if (msg.sender != adapter) revert Unauthorized();
        amountOut = _buy(gc, part, account, amountIn, minimumOut);
    }

    function sellPart(address account, uint256 amountIn, uint256 minimumOut) external returns (uint256 amountOut) {
        if (msg.sender != adapter) revert Unauthorized();
        amountOut = _sell(part, gc, account, amountIn, minimumOut);
    }

    function _buy(FixedRouteToken input, FixedRouteToken output, address account, uint256 amountIn, uint256 minimumOut)
        private
        returns (uint256 amountOut)
    {
        if (amountIn == 0 || amountIn > type(uint256).max / 2) revert BadAmount();
        amountOut = amountIn * 2;
        if (amountOut < minimumOut) revert Slippage();
        input.routeMove(account, address(this), amountIn);
        output.routeMove(address(this), account, amountOut);
    }

    function _sell(FixedRouteToken input, FixedRouteToken output, address account, uint256 amountIn, uint256 minimumOut)
        private
        returns (uint256 amountOut)
    {
        if (amountIn == 0) revert BadAmount();
        amountOut = amountIn / 2;
        if (amountOut < minimumOut) revert Slippage();
        input.routeMove(account, address(this), amountIn);
        output.routeMove(address(this), account, amountOut);
    }
}
