// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Test} from "@uniswap/v4-core/lib/forge-std/src/Test.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {PoolIdLibrary} from "@uniswap/v4-core/src/types/PoolId.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {DeploymentAuthority} from "@agentcapital/u2/DeploymentAuthority.sol";
import {SettlementCustodian} from "@agentcapital/u2/SettlementCustodian.sol";
import {ExecutionBindingV2} from "@agentcapital/u2/lib/ExecutionBindingV2.sol";
import {OperationIdentity} from "@agentcapital/u2/OperationIdentity.sol";
import {GovernedU2MarketAdapter} from "../src/GovernedU2MarketAdapter.sol";

// Unit boundary only. Local SDK qualification uses the actual Authority, router and Hook.
contract CanonicalUnitU2 {
    error SettlementFailure();
    error UnexpectedReplayWrite();
    error UnexpectedReentryResult(bytes result);

    address public constant gc = address(0x1000);
    address public constant raw = address(0x2000);
    address public constant part = address(0x3000);
    address public constant SEAT = address(0x5000);
    bytes32 public constant matchDomain = bytes32(uint256(1));
    bytes32 public constant scenarioId = bytes32(uint256(2));
    mapping(bytes32 => DeploymentAuthority.Attempt) private _attempts;
    bool public fail;
    bool public reentryChecked;

    function setFail(bool next) external {
        fail = next;
    }

    function seatAccount(uint8 seat) external pure returns (address) {
        return seat == 0 ? SEAT : address(0);
    }

    function put(ExecutionBindingV2.Binding calldata b, DeploymentAuthority.Status status) external {
        DeploymentAuthority.Attempt storage a = _attempts[b.attemptId];
        a.status = status;
        a.chainId = b.chainId;
        a.bindingDigest = ExecutionBindingV2.digest(b);
        a.hook = b.hook;
        a.router = b.router;
        a.swapOperator = b.swapOperator;
        a.shockOperator = b.shockOperator;
    }

    function attempt(bytes32 id) external view returns (DeploymentAuthority.Attempt memory) {
        return _attempts[id];
    }

    function executeSwap(bytes32 attemptId, bytes32 digest, SettlementCustodian.CustodianOp calldata op)
        external
        returns (uint256, uint256)
    {
        GovernedU2MarketAdapter adapter = GovernedU2MarketAdapter(msg.sender);
        if (adapter.settledKey(attemptId, op.swap.logicalKey)) revert UnexpectedReplayWrite();
        (bool ok, bytes memory data) = address(adapter)
            .call(abi.encodeCall(GovernedU2MarketAdapter.buyRaw, (attemptId, digest, uint64(1), op, bytes(""))));
        if (ok || bytes4(data) != ReentrancyGuard.ReentrancyGuardReentrantCall.selector) {
            revert UnexpectedReentryResult(data);
        }
        reentryChecked = true;
        if (fail) revert SettlementFailure();
        return (op.expectedAmountIn, op.expectedAmountOut);
    }
}

contract CanonicalExecutionTest is Test {
    using PoolIdLibrary for PoolKey;

    GovernedU2MarketAdapter private adapter;
    CanonicalUnitU2 private u2;
    uint256 private signerKey;

    function setUp() external {
        u2 = new CanonicalUnitU2();
        address signer;
        (signer, signerKey) = makeAddrAndKey("canonical unit signer");
        adapter = new GovernedU2MarketAdapter(
            address(this), DeploymentAuthority(address(u2)), makeAddr("canonical unit governor"), signer
        );
    }

    function binding(bytes32 id) private returns (ExecutionBindingV2.Binding memory b, bytes32 digest) {
        b.attemptId = id;
        b.chainId = block.chainid;
        b.authority = address(u2);
        b.hook = address(u2);
        b.router = address(u2);
        b.swapOperator = address(adapter);
        b.shockOperator = makeAddr("canonical unit shock operator");
        u2.put(b, DeploymentAuthority.Status.ADMITTED);
        digest = ExecutionBindingV2.digest(b);
        adapter.anchorBinding(b);
        adapter.associate(id, digest, 0, address(this), makeAddr("canonical unit operator"));
    }

    function operation() private view returns (SettlementCustodian.CustodianOp memory op) {
        op.swap.key = PoolKey(Currency.wrap(u2.gc()), Currency.wrap(u2.raw()), 0, 1, IHooks(address(u2)));
        op.swap.turn = 1;
        op.swap.logicalKey =
            OperationIdentity.logicalSwapKey(block.chainid, address(u2), u2.matchDomain(), u2.scenarioId(), 1, 0, 0);
        op.swap.zeroForOne = true;
        op.swap.amountSpecified = -100;
        op.swap.minOut = 1;
        op.swap.payloadCommitment =
            OperationIdentity.swapPayload(op.swap.logicalKey, op.swap.key.toId(), true, -100, 1, u2.SEAT(), u2.SEAT());
        op.expectedAmountIn = 100;
        op.expectedAmountOut = 1;
        op.ordinal = 1;
        op.deadlineBlock = uint64(block.number);
    }

    function sign(bytes32 id, bytes32 digest, SettlementCustodian.CustodianOp memory op)
        private
        view
        returns (bytes memory)
    {
        (uint8 v, bytes32 r, bytes32 s) =
            vm.sign(signerKey, adapter.engineAuthorizationDigest(id, digest, 1, op, address(this)));
        return abi.encodePacked(r, s, v);
    }

    function testPostSuccessConsumptionReentrancyAndAttemptIsolation() external {
        bytes32 first = bytes32(uint256(10));
        bytes32 second = bytes32(uint256(11));
        (, bytes32 firstDigest) = binding(first);
        (, bytes32 secondDigest) = binding(second);
        SettlementCustodian.CustodianOp memory op = operation();
        bytes memory firstSig = sign(first, firstDigest, op);
        u2.setFail(true);
        vm.expectRevert(CanonicalUnitU2.SettlementFailure.selector);
        adapter.buyRaw(first, firstDigest, 1, op, firstSig);
        assertFalse(adapter.settledKey(first, op.swap.logicalKey));
        u2.setFail(false);
        (uint256 input, uint256 output) = adapter.buyRaw(first, firstDigest, 1, op, firstSig);
        assertEq(input, 100);
        assertEq(output, 1);
        assertTrue(u2.reentryChecked());
        assertTrue(adapter.settledKey(first, op.swap.logicalKey));
        vm.expectRevert(GovernedU2MarketAdapter.AlreadySettled.selector);
        adapter.buyRaw(first, firstDigest, 1, op, firstSig);
        assertFalse(adapter.settledKey(second, op.swap.logicalKey));
        adapter.buyRaw(second, secondDigest, 1, op, sign(second, secondDigest, op));
        assertTrue(adapter.settledKey(second, op.swap.logicalKey));
    }

    function testCompletedAttemptRefused() external {
        bytes32 id = bytes32(uint256(12));
        (ExecutionBindingV2.Binding memory b, bytes32 digest) = binding(id);
        SettlementCustodian.CustodianOp memory op = operation();
        bytes memory sig = sign(id, digest, op);
        u2.put(b, DeploymentAuthority.Status.COMPLETED);
        vm.expectRevert(GovernedU2MarketAdapter.BadAttempt.selector);
        adapter.buyRaw(id, digest, 1, op, sig);
        assertFalse(adapter.settledKey(id, op.swap.logicalKey));
    }
}
