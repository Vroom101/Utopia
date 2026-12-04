// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {MarketFixture} from "./MarketFixture.sol";
import {ControlledGameToken} from "../src/tokens/ControlledGameToken.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {BaseHook} from "@openzeppelin/uniswap-hooks/src/base/BaseHook.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";

contract CallbackProbeToken is ControlledGameToken {
    address private immutable _fixture = msg.sender;
    address private _target;
    bytes private _payload;

    constructor() ControlledGameToken("Callback Probe GC", "GC", 3) {}

    function arm(address target, bytes calldata payload) external {
        require(msg.sender == _fixture);
        _target = target;
        _payload = payload;
    }

    function transferFrom(address from, address to, uint256 value) public override returns (bool) {
        if (_target != address(0)) {
            (bool success, bytes memory result) = _target.call(_payload);
            if (!success) {
                assembly ("memory-safe") {
                    revert(add(result, 32), mload(result))
                }
            }
        }
        return super.transferFrom(from, to, value);
    }
}

contract SecurityReentrancyTest is MarketFixture {
    function setUp() public {
        _deployMarket(true);
        _initialize();
        hook.seed(rawKey, 4_000, 40_000_000);
        hook.seed(partKey, 1_500, 43_200_000);
    }

    function testReentrancyTokenCannotReenterExecutorSwap() public {
        AgentCapitalSwapRouter.OperationSwap memory nested =
            _operationAt(rawKey, _order(rawKey, true, false, 100_400, 0), 0, 2, 0);
        _assertCallbackRejected(
            address(router),
            abi.encodeCall(router.executeSwap, (nested)),
            ReentrancyGuard.ReentrancyGuardReentrantCall.selector
        );
        assertFalse(hook.consumed(nested.logicalKey));
    }

    function testReentrancyTokenCannotApplyShockDuringSettlement() public {
        bytes32 key = _logicalShockKey(rawKey, 2);
        _assertCallbackRejected(
            address(hook),
            abi.encodeCall(hook.applyRawShock, (rawKey, 2, false, 5, _proof(2, false, 5))),
            AgentCapitalMarketHook.UnlockInProgress.selector
        );
        assertFalse(hook.consumed(key));
    }

    function testReentrancyTokenCannotCallUnlockCallbackDuringSettlement() public {
        _assertCallbackRejected(
            address(hook), abi.encodeCall(hook.unlockCallback, ("")), BaseHook.NotPoolManager.selector
        );
    }

    function _assertCallbackRejected(address target, bytes memory payload, bytes4 reason) private {
        AgentCapitalSwapRouter.OperationSwap memory outer =
            _operationAt(rawKey, _order(rawKey, true, false, 100_400, 0), 0, 1, 0);
        CallbackProbeToken(address(gc)).arm(target, payload);
        uint256 seatCash = gc.balanceOf(PAYER);
        uint256 seatRaw = raw.balanceOf(PAYER);
        vm.expectRevert(reason);
        vm.prank(address(gc));
        router.executeSwap(outer);
        assertFalse(hook.consumed(outer.logicalKey));
        assertEq(gc.balanceOf(PAYER), seatCash);
        assertEq(raw.balanceOf(PAYER), seatRaw);
        (uint256 qty, uint256 cash) = hook.reserves(rawKey.toId());
        assertEq(qty, 4_000);
        assertEq(cash, 40_000_000);
        _assertCustody();
    }

    function _newGc() internal override returns (ControlledGameToken) {
        return new CallbackProbeToken();
    }

    function _executorAddress() internal view override returns (address) {
        return address(gc);
    }

    function _shockControllerAddress() internal view override returns (address) {
        return address(gc);
    }
}
