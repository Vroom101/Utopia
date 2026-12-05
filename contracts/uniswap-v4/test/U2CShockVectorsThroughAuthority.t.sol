// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AttemptFixture} from "./AttemptFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {Vm} from "@uniswap/v4-core/lib/forge-std/src/Vm.sol";
import {PoolId} from "@uniswap/v4-core/src/types/PoolId.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

/// @notice The U1 Engine RAW-shock vectors (`test/vectors/shock_vectors.json`, unchanged) driven THROUGH
/// `DeploymentAuthority.executeShock` and, for the shock sequences, the swaps through `executeSwap` and the
/// SettlementCustodian, each on a freshly admitted attempt seeded at the vector's start books. Every shock op carries the
/// expected pre-state (the vector's previous RAW qty and the Turn's starting RAW mGC), the expected post-state (the
/// vector's new RAW qty) and an ordinal derived from the vector (one shared sequence: each shock and each
/// Engine-ACCEPTED swap takes the next ordinal; rejected swaps take none). Compared with the Engine: the ShockApplied
/// event payload (requested, realized, previous, new), the authority ShockSettled receipt, the vault RAW movement, the
/// books after the shock and after every turn, and every swap's amounts or rejection code. E1 to E6 after every step.
contract U2CShockVectorsThroughAuthorityTest is AttemptFixture {
    string internal constant VECTORS = "test/vectors/shock_vectors.json";
    bytes32 internal constant SHOCK_TOPIC =
        keccak256("ShockApplied(bytes32,bytes32,bytes32,uint32,bool,uint256,uint256,uint256,uint256,uint256)");
    bytes32 internal constant SETTLED_TOPIC =
        keccak256("ShockSettled(bytes32,uint64,bytes32,uint32,bool,uint256,uint256,uint256,uint256)");
    string internal constant POOLS_TYPE =
        "U2cPoolBooks(U2cReserveBook RAW,U2cReserveBook PART)U2cReserveBook(string reserveQty,string reserveMgc)";
    string internal constant TURN_TYPE =
        "U2cShockTurn(string id,string direction,string magnitudePercent,string requestedQty,string realizedQty,string previousReserveQty,string newReserveQty,U2cPoolBooks initialReserves,U2cPoolBooks postShockReserves,U2cPoolBooks finalReserves,U2cShockSwap[] swaps)";
    string internal constant SWAP_TYPE =
        "U2cShockSwap(string seat,string intentIndex,U2cWireShockRequest request,string status,string code,string amountIn,string amountOut)U2cWireShockRequest(string type,string pool,string direction,string amountIn,string minOut)";

    struct U2cReserveBook {
        string reserveQty;
        string reserveMgc;
    }

    struct U2cPoolBooks {
        U2cReserveBook RAW;
        U2cReserveBook PART;
    }

    struct U2cShockRequest {
        string requestType;
        string pool;
        string direction;
        string amountIn;
        string minOut;
    }

    struct U2cShockSwap {
        string seat;
        string intentIndex;
        U2cShockRequest request;
        string status;
        string code;
        string amountIn;
        string amountOut;
    }

    struct U2cShockTurn {
        string id;
        string direction;
        string magnitudePercent;
        string requestedQty;
        string realizedQty;
        string previousReserveQty;
        string newReserveQty;
        U2cPoolBooks initialReserves;
        U2cPoolBooks postShockReserves;
        U2cPoolBooks finalReserves;
        U2cShockSwap[] swaps;
    }

    struct U2cShockSequence {
        string id;
        U2cShockTurn[] turns;
    }

    struct U2cProbe {
        string id;
        string direction;
        string magnitudePercent;
        U2cPoolBooks initialReserves;
    }

    struct Tally {
        uint256 shocks;
        uint256 inject;
        uint256 drain;
        uint256 realizedZero;
        uint256 swapsAccepted;
        uint256 swapsRejectedSameCode;
        uint256 swapsZeroInputGuard;
        uint256 swapsLargerThanBuffer;
    }

    uint256 private _matchIndex;
    /// @dev Ordinal expected from the vectors in the current episode (shocks plus Engine-accepted swaps so far).
    uint64 private _vectorOrdinal;

    function _types(string memory entry) private pure returns (string memory) {
        return string.concat(entry, POOLS_TYPE, SWAP_TYPE);
    }

    // ------------------------------------------------------------------------------------------ entry points

    function testIsolatedShocksThroughAuthority() public {
        vm.pauseGasMetering();
        U2cShockTurn[] memory cases =
            abi.decode(vm.parseJsonTypeArray(vm.readFile(VECTORS), ".cases", _types(TURN_TYPE)), (U2cShockTurn[]));
        _deployInfra();
        Tally memory t;
        for (uint256 i; i < cases.length; ++i) {
            assertEq(cases[i].swaps.length, 0, cases[i].id);
            U2cShockTurn[] memory one = new U2cShockTurn[](1);
            one[0] = cases[i];
            _episode(one, t);
        }
        _report("isolated", t);
        assertEq(t.shocks, 244, "every isolated Engine shock");
    }

    function testShockSequencesThroughAuthority0() public {
        _sequences(0);
    }

    function testShockSequencesThroughAuthority1() public {
        _sequences(1);
    }

    function testRulesetRangeProbesRejectedThroughAuthority() public {
        vm.pauseGasMetering();
        U2cProbe[] memory probes = abi.decode(
            vm.parseJsonTypeArray(
                vm.readFile(VECTORS),
                ".unreachable",
                string.concat(
                    "U2cProbe(string id,string direction,string magnitudePercent,U2cPoolBooks initialReserves)",
                    POOLS_TYPE
                )
            ),
            (U2cProbe[])
        );
        _deployInfra();
        for (uint256 i; i < probes.length; ++i) {
            uint256 snapshot = vm.snapshotState();
            Params memory p = _paramsFor(probes[i].initialReserves);
            Attempt memory at = _build(p);
            _admit(at);
            uint256 magnitude = vm.parseUint(probes[i].magnitudePercent);
            assertTrue(magnitude == 4 || magnitude == 11, probes[i].id);
            bool inject = keccak256(bytes(probes[i].direction)) == keccak256("INJECT");
            DeploymentAuthority.ShockOp memory op = _shockOp(at, 1, inject, magnitude);
            op.expectedPrevQty = vm.parseUint(probes[i].initialReserves.RAW.reserveQty);
            op.expectedPrevMgc = vm.parseUint(probes[i].initialReserves.RAW.reserveMgc);
            op.expectedNextQty = op.expectedPrevQty;
            op.ordinal = 1;
            op.proof = _proof(at, 1, inject, 5);
            vm.prank(SHOCK_OP);
            vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
            authority.executeShock(op);
            assertEq(at.custodian.lastOrdinal(), 0, probes[i].id);
            _checkBooks(at, probes[i].initialReserves, probes[i].id);
            _assertConservation(at);
            assertTrue(vm.revertToStateAndDelete(snapshot));
        }
        assertEq(probes.length, 4);
    }

    function _sequences(uint256 shard) private {
        vm.pauseGasMetering();
        U2cShockSequence[] memory sequences = abi.decode(
            vm.parseJsonTypeArray(
                vm.readFile(VECTORS),
                ".sequences",
                _types(string.concat("U2cShockSequence(string id,U2cShockTurn[] turns)", TURN_TYPE))
            ),
            (U2cShockSequence[])
        );
        _deployInfra();
        Tally memory t;
        uint256 end = sequences.length * (shard + 1) / 2;
        for (uint256 i = sequences.length * shard / 2; i < end; ++i) {
            _episode(sequences[i].turns, t);
        }
        _report(string.concat("sequence-", vm.toString(shard)), t);
        assertEq(t.shocks, 100, "two shocks per sequence, 50 sequences per shard");
    }

    function _report(string memory name, Tally memory t) private {
        emit log_named_uint(string.concat(name, " shocks through authority, Engine equal"), t.shocks);
        emit log_named_uint(string.concat(name, " inject"), t.inject);
        emit log_named_uint(string.concat(name, " drain"), t.drain);
        emit log_named_uint(string.concat(name, " realized zero"), t.realizedZero);
        emit log_named_uint(string.concat(name, " swaps accepted, Engine equal"), t.swapsAccepted);
        emit log_named_uint(string.concat(name, " swaps rejected by hook, same code"), t.swapsRejectedSameCode);
        emit log_named_uint(string.concat(name, " swaps zero input (authority guard)"), t.swapsZeroInputGuard);
        emit log_named_uint(
            string.concat(name, " swaps larger than buffer (Engine RESERVE_BOUND)"), t.swapsLargerThanBuffer
        );
    }

    // ------------------------------------------------------------------------------------------ one episode

    function _paramsFor(U2cPoolBooks memory books) private returns (Params memory p) {
        p = _params();
        p.matchIndex = uint32(++_matchIndex);
        p.rawQty = vm.parseUint(books.RAW.reserveQty);
        p.rawMgc = vm.parseUint(books.RAW.reserveMgc);
        p.partQty = vm.parseUint(books.PART.reserveQty);
        p.partMgc = vm.parseUint(books.PART.reserveMgc);
    }

    function _episode(U2cShockTurn[] memory turns, Tally memory t) private {
        uint256 snapshot = vm.snapshotState();
        Params memory p = _paramsFor(turns[0].initialReserves);
        p.shocks = new ScheduledShock[](turns.length);
        for (uint256 i; i < turns.length; ++i) {
            p.shocks[i] = ScheduledShock(
                uint32(i + 1),
                keccak256(bytes(turns[i].direction)) == keccak256("INJECT"),
                vm.parseUint(turns[i].magnitudePercent)
            );
        }
        Attempt memory at = _build(p);
        _admit(at);
        _vectorOrdinal = 0;
        for (uint256 i; i < turns.length; ++i) {
            _turn(at, turns[i], uint32(i + 1), t);
        }
        assertTrue(vm.revertToStateAndDelete(snapshot));
    }

    function _turn(Attempt memory at, U2cShockTurn memory turn, uint32 number, Tally memory t) private {
        _checkBooks(at, turn.initialReserves, turn.id);
        bool inject = keccak256(bytes(turn.direction)) == keccak256("INJECT");
        uint256 magnitude = vm.parseUint(turn.magnitudePercent);
        uint256 realized = vm.parseUint(turn.realizedQty);
        uint256 vaultRaw = at.raw.balanceOf(address(at.custodian));
        uint256 gcClaims = manager.balanceOf(address(at.hook), uint256(uint160(address(at.gc))));
        uint256 partClaims = manager.balanceOf(address(at.hook), uint256(uint160(address(at.part))));

        // The op is planned from the VECTOR (not from the chain): pre-state, post-state and ordinal.
        DeploymentAuthority.ShockOp memory op = _shockOp(at, number, inject, magnitude);
        op.expectedPrevQty = vm.parseUint(turn.previousReserveQty);
        op.expectedPrevMgc = vm.parseUint(turn.initialReserves.RAW.reserveMgc);
        op.expectedNextQty = vm.parseUint(turn.newReserveQty);
        op.ordinal = ++_vectorOrdinal;
        vm.recordLogs();
        _execShock(op);
        Vm.Log[] memory logs = vm.getRecordedLogs();
        _checkEvent(at, logs, turn, number, inject, magnitude);
        _checkReceipt(at, logs, op, turn.id);
        assertEq(at.custodian.lastOrdinal(), _vectorOrdinal, turn.id);
        assertEq(at.raw.balanceOf(address(at.custodian)), inject ? vaultRaw - realized : vaultRaw + realized, turn.id);
        assertEq(manager.balanceOf(address(at.hook), uint256(uint160(address(at.gc)))), gcClaims, turn.id);
        assertEq(manager.balanceOf(address(at.hook), uint256(uint160(address(at.part)))), partClaims, turn.id);
        _checkBooks(at, turn.postShockReserves, turn.id);
        _assertConservation(at);
        ++t.shocks;
        if (inject) ++t.inject;
        else ++t.drain;
        if (realized == 0) ++t.realizedZero;

        for (uint256 j; j < turn.swaps.length; ++j) {
            _swapCase(at, turn.swaps[j], number, turn.id, t);
            _assertConservation(at);
        }
        _checkBooks(at, turn.finalReserves, turn.id);
    }

    function _checkEvent(
        Attempt memory at,
        Vm.Log[] memory logs,
        U2cShockTurn memory turn,
        uint32 number,
        bool inject,
        uint256 magnitude
    ) private view {
        bytes32 key = OperationIdentity.logicalShockKey(
            block.chainid, address(at.hook), at.binding.matchDomain, at.binding.scenarioId, number, at.rawKey.toId()
        );
        uint256 found;
        for (uint256 i; i < logs.length; ++i) {
            if (logs[i].emitter != address(at.hook) || logs[i].topics[0] != SHOCK_TOPIC) continue;
            ++found;
            assertEq(logs[i].topics[1], PoolId.unwrap(at.rawKey.toId()), turn.id);
            assertEq(logs[i].topics[2], key, turn.id);
            assertEq(logs[i].topics[3], OperationIdentity.shockPayload(key, inject, magnitude), turn.id);
            assertEq(
                logs[i].data,
                abi.encode(
                    number,
                    inject,
                    magnitude,
                    vm.parseUint(turn.requestedQty),
                    vm.parseUint(turn.realizedQty),
                    vm.parseUint(turn.previousReserveQty),
                    vm.parseUint(turn.newReserveQty)
                ),
                turn.id
            );
        }
        assertEq(found, 1, turn.id);
        assertTrue(at.hook.consumed(key), turn.id);
    }

    function _checkReceipt(
        Attempt memory at,
        Vm.Log[] memory logs,
        DeploymentAuthority.ShockOp memory op,
        string memory id
    ) private view {
        uint256 found;
        for (uint256 i; i < logs.length; ++i) {
            if (logs[i].emitter != address(authority) || logs[i].topics[0] != SETTLED_TOPIC) continue;
            ++found;
            assertEq(logs[i].topics[1], at.binding.attemptId, id);
            assertEq(uint256(logs[i].topics[2]), op.ordinal, id);
            assertEq(logs[i].topics[3], op.logicalKey, id);
            assertEq(
                logs[i].data,
                abi.encode(
                    op.turn, op.inject, op.magnitudePercent, op.expectedPrevQty, op.expectedPrevMgc, op.expectedNextQty
                ),
                id
            );
        }
        assertEq(found, 1, id);
    }

    function _swapCase(Attempt memory at, U2cShockSwap memory s, uint32 number, string memory turnId, Tally memory t)
        private
    {
        string memory id = string.concat(turnId, "/seat-", s.seat, "/intent-", s.intentIndex);
        bool isRaw = keccak256(bytes(s.request.pool)) == keccak256("RAW");
        bool buy = keccak256(bytes(s.request.direction)) == keccak256("buy");
        uint256 amountIn = vm.parseUint(s.request.amountIn);
        bool accepted = keccak256(bytes(s.status)) == keccak256("ACCEPTED");
        if (amountIn == 0) {
            // The Engine rejects a zero input as PARAMS natively; no operation exists and the authority refuses it.
            assertFalse(accepted, id);
            assertEq(s.code, "PARAMS", id);
            SettlementCustodian.CustodianOp memory zero = _op(at, isRaw, buy, 1, 0, 0, number, 999);
            zero.swap.amountSpecified = 0;
            zero.ordinal = _vectorOrdinal + 1;
            vm.prank(SWAP_OP);
            vm.expectRevert(DeploymentAuthority.NotExactInput.selector);
            authority.executeSwap(at.binding.attemptId, _digest(at), zero);
            ++t.swapsZeroInputGuard;
            return;
        }
        SettlementCustodian.CustodianOp memory op = _op(
            at,
            isRaw,
            buy,
            uint128(amountIn),
            vm.parseUint(s.request.minOut),
            uint8(vm.parseUint(s.seat)),
            number,
            uint32(vm.parseUint(s.intentIndex))
        );
        op.expectedAmountOut = accepted ? vm.parseUint(s.amountOut) : 0;
        op.ordinal = _vectorOrdinal + 1; // derived from the vectors, not read from the chain
        PoolKey memory key = isRaw ? at.rawKey : at.partKey;
        (uint256 q0, uint256 m0) = at.hook.reserves(key.toId());
        vm.prank(SWAP_OP);
        (bool ok, bytes memory data) =
            address(authority).call(abi.encodeCall(authority.executeSwap, (at.binding.attemptId, _digest(at), op)));
        if (accepted) {
            assertTrue(ok, id);
            ++_vectorOrdinal;
            assertEq(at.custodian.lastOrdinal(), _vectorOrdinal, id);
            (uint256 gotIn, uint256 gotOut) = abi.decode(data, (uint256, uint256));
            assertEq(gotIn, vm.parseUint(s.amountIn), id);
            assertEq(gotOut, vm.parseUint(s.amountOut), id);
            ++t.swapsAccepted;
        } else if (bytes4(data) == SettlementCustodian.InsufficientBuffer.selector) {
            // A RAW sell when the pool is at its 16,000 ceiling: the buffer (always 16,000 minus the book) is empty, so
            // the custodian refuses first. The Engine rejects the same request natively (RESERVE_BOUND), so no
            // operation exists in integrated mode; counted separately, never as a match.
            assertFalse(ok, id);
            assertEq(s.code, "RESERVE_BOUND", id);
            (uint256 q1, uint256 m1) = at.hook.reserves(key.toId());
            assertEq(q1, q0, id);
            assertEq(m1, m0, id);
            ++t.swapsLargerThanBuffer;
        } else {
            assertFalse(ok, id);
            bytes4 reason = bytes4(keccak256(bytes(string.concat(s.code, "()"))));
            assertEq(data, _hookRevert(at.hook, reason), id);
            (uint256 q1, uint256 m1) = at.hook.reserves(key.toId());
            assertEq(q1, q0, id);
            assertEq(m1, m0, id);
            ++t.swapsRejectedSameCode;
        }
    }

    function _checkBooks(Attempt memory at, U2cPoolBooks memory books, string memory id) private view {
        (uint256 rq, uint256 rm) = at.hook.reserves(at.rawKey.toId());
        (uint256 pq, uint256 pm) = at.hook.reserves(at.partKey.toId());
        assertEq(rq, vm.parseUint(books.RAW.reserveQty), id);
        assertEq(rm, vm.parseUint(books.RAW.reserveMgc), id);
        assertEq(pq, vm.parseUint(books.PART.reserveQty), id);
        assertEq(pm, vm.parseUint(books.PART.reserveMgc), id);
    }
}
