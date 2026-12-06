// SPDX-License-Identifier: MIT
pragma solidity ^0.8.30;

import {FixedRouteToken} from "../src/FixedRouteToken.sol";
import {LocalMarketFixture} from "../src/LocalMarketFixture.sol";

contract FixtureAdapter {
    function buyRaw(LocalMarketFixture market, address account, uint256 amountIn, uint256 minimumOut)
        external
        returns (uint256)
    {
        return market.buyRaw(account, amountIn, minimumOut);
    }

    function sellRaw(LocalMarketFixture market, address account, uint256 amountIn, uint256 minimumOut)
        external
        returns (uint256)
    {
        return market.sellRaw(account, amountIn, minimumOut);
    }

    function buyPart(LocalMarketFixture market, address account, uint256 amountIn, uint256 minimumOut)
        external
        returns (uint256)
    {
        return market.buyPart(account, amountIn, minimumOut);
    }

    function sellPart(LocalMarketFixture market, address account, uint256 amountIn, uint256 minimumOut)
        external
        returns (uint256)
    {
        return market.sellPart(account, amountIn, minimumOut);
    }
}

contract LocalMarketFixtureTest {
    FixedRouteToken private gc;
    FixedRouteToken private raw;
    FixedRouteToken private part;
    LocalMarketFixture private market;
    FixtureAdapter private adapter;

    function setUp() public {
        gc = new FixedRouteToken(address(this));
        raw = new FixedRouteToken(address(this));
        part = new FixedRouteToken(address(this));
        market = new LocalMarketFixture(address(this), gc, raw, part);
        adapter = new FixtureAdapter();
        market.setAdapter(address(adapter));
        _routes(gc);
        _routes(raw);
        _routes(part);
        gc.mint(address(this), 1_000);
        gc.mint(address(market), 10_000);
        raw.mint(address(this), 1_000);
        raw.mint(address(market), 10_000);
        part.mint(address(this), 1_000);
        part.mint(address(market), 10_000);
    }

    function _routes(FixedRouteToken token) private {
        token.setRoute(address(market), address(this), address(market), true);
        token.setRoute(address(market), address(market), address(this), true);
    }

    function testFourDirectionsAndExactProtectedBalances() public {
        uint256 rawOut = adapter.buyRaw(market, address(this), 100, 200);
        uint256 gcFromRaw = adapter.sellRaw(market, address(this), 100, 50);
        uint256 partOut = adapter.buyPart(market, address(this), 100, 200);
        uint256 gcFromPart = adapter.sellPart(market, address(this), 100, 50);
        require(rawOut == 200 && partOut == 200, "buy output");
        require(gcFromRaw == 50 && gcFromPart == 50, "sell output");
        require(gc.balanceOf(address(this)) == 900, "GC balance");
        require(raw.balanceOf(address(this)) == 1_100, "RAW balance");
        require(part.balanceOf(address(this)) == 1_100, "PART balance");
    }

    function testOnlyConfiguredAdapterCanCallMarket() public {
        (bool success,) = address(market).call(abi.encodeCall(LocalMarketFixture.buyRaw, (address(this), 1, 1)));
        require(!success, "unconfigured caller accepted");
        require(gc.balanceOf(address(this)) == 1_000, "rejected call moved GC");
        require(raw.balanceOf(address(this)) == 1_000, "rejected call moved RAW");
    }
}
