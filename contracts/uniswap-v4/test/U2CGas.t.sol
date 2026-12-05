// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AttemptFixture} from "./AttemptFixture.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";

/// @notice One representative authority call per test, for `forge test --match-contract U2CGas --gas-report --isolate`
/// (each top-level call is then its own transaction, so storage and accounts start cold). Measurements, not limits.
contract U2CGasTest is AttemptFixture {
    Attempt internal a;
    Attempt internal pending;
    Attempt internal floor;

    function setUp() public {
        _deployInfra();
        a = _deployAdmitted();
        Params memory p = _params();
        p.matchIndex = 1;
        pending = _build(p);
        p = _params();
        p.matchIndex = 2;
        p.rawQty = 2_000;
        p.rawMgc = 20_000_000;
        floor = _build(p);
        _admit(floor);
    }

    function test_gas_admit6Seats() public {
        _admit(pending);
    }

    function test_gas_executeSwapRawBuy() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, true, 100_400, 0, 0, 4, 1);
        _swap(a, op);
    }

    function test_gas_executeSwapRawSell() public {
        SettlementCustodian.CustodianOp memory op = _op(a, true, false, 3, 0, 0, 4, 1);
        _swap(a, op);
    }

    function test_gas_executeSwapPartBuy() public {
        SettlementCustodian.CustodianOp memory op = _op(a, false, true, 250_000, 0, 0, 4, 1);
        _swap(a, op);
    }

    function test_gas_executeSwapPartSell() public {
        SettlementCustodian.CustodianOp memory op = _op(a, false, false, 2, 0, 0, 4, 1);
        _swap(a, op);
    }

    function test_gas_executeShockInject() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, true, 5);
        vm.prank(SHOCK_OP);
        authority.executeShock(op);
    }

    function test_gas_executeShockDrain() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(a, 1, false, 10);
        vm.prank(SHOCK_OP);
        authority.executeShock(op);
    }

    /// A zero-realized shock (drain at the 2,000 floor): it still consumes its ordinal and its logical key.
    function test_gas_executeShockDrainAtFloorRealizesZero() public {
        DeploymentAuthority.ShockOp memory op = _shockOp(floor, 1, false, 10);
        assertEq(op.expectedNextQty, op.expectedPrevQty);
        vm.prank(SHOCK_OP);
        authority.executeShock(op);
    }

    function test_gas_fence() public {
        vm.prank(OWNER);
        authority.fence(a.binding.attemptId, keccak256("journal"));
    }

    function test_gas_complete() public {
        vm.prank(OWNER);
        authority.complete(a.binding.attemptId, keccak256("journal"));
    }

    function test_gas_rotateOperators() public {
        vm.prank(OWNER);
        authority.rotateOperators(a.binding.attemptId, address(0xA0003), address(0xA0004));
    }
}
