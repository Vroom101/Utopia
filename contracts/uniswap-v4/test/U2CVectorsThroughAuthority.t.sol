// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AttemptFixture} from "./AttemptFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

/// @notice U1 Engine-derived swap vectors driven THROUGH the DeploymentAuthority and the SettlementCustodian on an
/// admitted AttemptToken fixture, compared with the Engine numbers (amountIn, amountOut, new reserves, rejection code).
/// Each case builds a fresh admitted attempt seeded at the vector's start reserves, runs one operation (or one whole
/// sequence), and reverts the state. Gas metering is paused: this suite measures equality, not gas.
///
/// What is and is not compared:
/// - ACCEPTED vectors: the authority path must return exactly the Engine amountIn and amountOut, leave exactly the
///   Engine reserves, and satisfy E1 to E6.
/// - REJECTED vectors decided by the hook (PARAMS, QTY_CAP, INPUT_CAP, ZERO_OUTPUT, OUTPUT_QTY_CAP, RESERVE_BOUND,
///   SLIPPAGE): the authority path must revert with the same hook error and leave the reserves unchanged.
/// - NO_FEE_CASH and INSUFFICIENT_BALANCE are decisions of the Rust ledger (Seat cash and inventory are not on chain):
///   no operation exists, so they are counted and skipped.
/// - A zero input is refused by the authority's exact-input guard (the Engine rejects it as PARAMS natively).
/// - A sell larger than the custodian buffer fails first with InsufficientBuffer; the Engine rejects the same vectors
///   natively (QTY_CAP or RESERVE_BOUND) and derives no operation, so this is counted separately, never as a match.
/// - Start reserves outside the native bounds cannot be admitted (U1 used them only on isolated legacy pools).
contract U2CVectorsThroughAuthorityTest is AttemptFixture {
    string internal constant EXPECT_TYPE =
        "EngExpected(string status,string code,string amountIn,string amountOut,string newQty,string newMgc)";
    string internal constant VECTOR_TYPE =
        "EngVector(string id,string pool,string direction,string mode,string request,string reserveQty,string reserveMgc,string amountIn,string targetOut,string minOut,string feeMgc,bool feeOnReject,string[4][3] seats,EngExpected expect)";
    string internal constant SWAPS = "test/vectors/swap_vectors.json";
    string internal constant ARITHMETIC = "test/vectors/arithmetic_vectors.json";
    string internal constant SEQUENCES = "test/vectors/sequence_vectors.json";
    uint256 internal constant ACTION_FEE = 1_000;

    struct EngExpected {
        string status;
        string code;
        string amountIn;
        string amountOut;
        string newQty;
        string newMgc;
    }

    struct EngVector {
        string id;
        string pool;
        string direction;
        string mode;
        string request;
        string reserveQty;
        string reserveMgc;
        string amountIn;
        string targetOut;
        string minOut;
        string feeMgc;
        bool feeOnReject;
        string[4][3] seats;
        EngExpected expect;
    }

    struct EngSequence {
        string id;
        string pool;
        EngTurn[] turns;
        EngFinal finalReserves;
    }

    struct EngTurn {
        EngVector[] actions;
        string chargesMgc;
        string[4] recordSeat;
    }

    struct EngFinal {
        string reserveQty;
        string reserveMgc;
    }

    struct Tally {
        uint256 cases; // vectors examined
        uint256 accepted; // accepted by Engine and by the chain, all numbers equal
        uint256 rejectedByHook; // rejected by Engine and by the hook with the same code
        uint256 ledgerLevel; // NO_FEE_CASH or INSUFFICIENT_BALANCE: no operation exists
        uint256 zeroInput; // refused by the exact-input guard
        uint256 bufferFirst; // larger than the custodian buffer: no operation would be derived
        uint256 outOfBounds; // start reserves not admissible
        uint256 mismatches; // must stay zero
    }

    uint256 private _matchIndex;

    // ------------------------------------------------------------------------------------------ test entry points

    function testSwapVectors0() public {
        _swaps(0, 6);
    }

    function testSwapVectors1() public {
        _swaps(1, 6);
    }

    function testSwapVectors2() public {
        _swaps(2, 6);
    }

    function testSwapVectors3() public {
        _swaps(3, 6);
    }

    function testSwapVectors4() public {
        _swaps(4, 6);
    }

    function testSwapVectors5() public {
        _swaps(5, 6);
    }

    function testArithmeticVectors0() public {
        _arithmetic(0);
    }

    function testArithmeticVectors1() public {
        _arithmetic(1);
    }

    function testArithmeticVectors2() public {
        _arithmetic(2);
    }

    function testArithmeticVectors3() public {
        _arithmetic(3);
    }

    function testSequenceVectors0() public {
        _sequences(0, 4);
    }

    function testSequenceVectors1() public {
        _sequences(1, 4);
    }

    function testSequenceVectors2() public {
        _sequences(2, 4);
    }

    function testSequenceVectors3() public {
        _sequences(3, 4);
    }

    // ------------------------------------------------------------------------------------------ runners

    function _swaps(uint256 shard, uint256 shards) private {
        vm.skip(!vm.exists(SWAPS), "Engine swap vector file absent");
        vm.pauseGasMetering();
        EngVector[] memory cases = abi.decode(
            vm.parseJsonTypeArray(vm.readFile(SWAPS), ".cases", string.concat(VECTOR_TYPE, EXPECT_TYPE)), (EngVector[])
        );
        _deployInfra();
        Tally memory t;
        for (uint256 i = shard; i < cases.length; i += shards) {
            _episode(cases[i], t);
        }
        _report(string.concat("u2c-swap-", vm.toString(shard)), t);
    }

    function _arithmetic(uint256 shard) private {
        vm.skip(!vm.exists(ARITHMETIC), "Engine arithmetic vector file absent");
        vm.pauseGasMetering();
        // Slices 0 to 3 of 40 of the 10,000 cases (250 each, 1,000 in total); the oracle emits compact JSON with cases first.
        EngVector[] memory cases = abi.decode(
            vm.parseJsonTypeArray(
                string(_sliceCases(bytes(vm.readFile(ARITHMETIC)), shard)),
                ".cases",
                string.concat(VECTOR_TYPE, EXPECT_TYPE)
            ),
            (EngVector[])
        );
        _deployInfra();
        Tally memory t;
        for (uint256 i; i < cases.length; ++i) {
            _episode(cases[i], t);
        }
        _report(string.concat("u2c-arithmetic-", vm.toString(shard)), t);
    }

    /// @dev Same slicer as NativeArithmeticParityTest (oracle/src/main.rs:215 emits compact JSON, cases first).
    function _sliceCases(bytes memory document, uint256 shard) private pure returns (bytes memory sliced) {
        bytes10 header = '{"cases":[';
        bytes32 firstWord;
        assembly ("memory-safe") {
            firstWord := mload(add(document, 32))
        }
        require(bytes10(firstWord) == header, "expected compact oracle JSON");
        uint256 shards = 40;
        assembly ("memory-safe") {
            let data := add(document, 32)
            let limit := add(data, mload(document))
            let offsets := mload(0x40)
            let count := 0
            let depth := 0
            let quoted := 0
            for { let p := add(data, 10) } lt(p, limit) { p := add(p, 1) } {
                let ch := byte(0, mload(p))
                if quoted {
                    if eq(ch, 0x5c) {
                        p := add(p, 1)
                        continue
                    }
                    if eq(ch, 0x22) { quoted := 0 }
                    continue
                }
                switch ch
                case 0x22 { quoted := 1 }
                case 0x7b {
                    if iszero(depth) {
                        mstore(add(offsets, mul(count, 32)), p)
                        count := add(count, 1)
                    }
                    depth := add(depth, 1)
                }
                case 0x5b { depth := add(depth, 1) }
                case 0x7d { depth := sub(depth, 1) }
                case 0x5d {
                    if iszero(depth) {
                        mstore(add(offsets, mul(count, 32)), p)
                        break
                    }
                    depth := sub(depth, 1)
                }
            }
            let first := mload(add(offsets, mul(div(mul(count, shard), shards), 32)))
            let endIndex := div(mul(count, add(shard, 1)), shards)
            let last := mload(add(offsets, mul(endIndex, 32)))
            if lt(endIndex, count) { last := sub(last, 1) }
            if or(iszero(count), iszero(gt(last, first))) { revert(0, 0) }

            let length := sub(last, first)
            sliced := add(offsets, mul(add(count, 1), 32))
            mstore(sliced, add(length, 12))
            let output := add(sliced, 32)
            mcopy(output, data, 10)
            mcopy(add(output, 10), first, length)
            mstore8(add(add(output, 10), length), 0x5d)
            mstore8(add(add(output, 11), length), 0x7d)
            mstore(0x40, and(add(add(output, length), 43), not(31)))
        }
    }

    function _sequences(uint256 shard, uint256 shards) private {
        vm.skip(!vm.exists(SEQUENCES), "Engine sequence vector file absent");
        vm.pauseGasMetering();
        string memory types = string.concat(
            "EngSequence(string id,string pool,EngTurn[] turns,EngFinal finalReserves)",
            EXPECT_TYPE,
            "EngFinal(string reserveQty,string reserveMgc)",
            "EngTurn(EngVector[] actions,string chargesMgc,string[4] recordSeat)",
            VECTOR_TYPE
        );
        EngSequence[] memory cases =
            abi.decode(vm.parseJsonTypeArray(vm.readFile(SEQUENCES), ".cases", types), (EngSequence[]));
        _deployInfra();
        Tally memory t;
        // All 200 sequences, split across shards.
        for (uint256 i = shard; i < cases.length; i += shards) {
            _sequence(cases[i], t);
        }
        _report(string.concat("u2c-sequence-", vm.toString(shard)), t);
    }

    function _report(string memory name, Tally memory t) private {
        emit log_named_uint(string.concat(name, " cases examined"), t.cases);
        emit log_named_uint(string.concat(name, " accepted, Engine equal"), t.accepted);
        emit log_named_uint(string.concat(name, " rejected by hook, same code"), t.rejectedByHook);
        emit log_named_uint(string.concat(name, " ledger-level (no operation)"), t.ledgerLevel);
        emit log_named_uint(string.concat(name, " zero input (guard)"), t.zeroInput);
        emit log_named_uint(string.concat(name, " larger than buffer"), t.bufferFirst);
        emit log_named_uint(string.concat(name, " start reserves outside bounds"), t.outOfBounds);
        emit log_named_uint(string.concat(name, " MISMATCHES"), t.mismatches);
        string memory k = name;
        vm.serializeUint(k, "cases", t.cases);
        vm.serializeUint(k, "accepted_engine_equal", t.accepted);
        vm.serializeUint(k, "rejected_by_hook_same_code", t.rejectedByHook);
        vm.serializeUint(k, "ledger_level_no_operation", t.ledgerLevel);
        vm.serializeUint(k, "zero_input_guard", t.zeroInput);
        vm.serializeUint(k, "larger_than_buffer", t.bufferFirst);
        vm.serializeUint(k, "start_reserves_outside_bounds", t.outOfBounds);
        vm.writeFile(string.concat("test-results/", name, ".json"), vm.serializeUint(k, "mismatches", t.mismatches));
        assertEq(t.mismatches, 0, "Engine mismatches");
        assertGt(t.cases, 0);
    }

    // ------------------------------------------------------------------------------------------ one episode

    function _episode(EngVector memory v, Tally memory t) private {
        ++t.cases;
        if (!_chainRelevant(v, t)) return;
        (bool isRaw, uint256 q, uint256 m) = _start(v);
        if (!authority.reserveInBounds(isRaw, q, m)) {
            ++t.outOfBounds;
            return;
        }
        uint256 snapshot = vm.snapshotState();
        Attempt memory at = _attemptFor(isRaw, q, m);
        _execute(at, v, isRaw, 1, 1, t);
        _assertConservationOrCount(at, t);
        assertTrue(vm.revertToStateAndDelete(snapshot));
    }

    function _sequence(EngSequence memory s, Tally memory t) private {
        EngVector memory first = s.turns[0].actions[0];
        (bool isRaw, uint256 q, uint256 m) = _start(first);
        if (!authority.reserveInBounds(isRaw, q, m)) {
            ++t.outOfBounds;
            return;
        }
        uint256 snapshot = vm.snapshotState();
        Attempt memory at = _attemptFor(isRaw, q, m);
        for (uint256 turn; turn < s.turns.length; ++turn) {
            EngVector[] memory actions = s.turns[turn].actions;
            for (uint256 i; i < actions.length; ++i) {
                ++t.cases;
                if (!_chainRelevant(actions[i], t)) continue;
                _execute(at, actions[i], isRaw, uint32(turn + 1), uint32(i + 1), t);
            }
        }
        (uint256 rq, uint256 rm) = at.hook.reserves((isRaw ? at.rawKey : at.partKey).toId());
        if (
            keccak256(bytes(vm.toString(rq))) != keccak256(bytes(s.finalReserves.reserveQty))
                || keccak256(bytes(vm.toString(rm))) != keccak256(bytes(s.finalReserves.reserveMgc))
        ) {
            ++t.mismatches;
            emit log_string(string.concat("final reserves mismatch ", s.id));
        }
        _assertConservationOrCount(at, t);
        assertTrue(vm.revertToStateAndDelete(snapshot));
    }

    function _start(EngVector memory v) private pure returns (bool isRaw, uint256 q, uint256 m) {
        isRaw = keccak256(bytes(v.pool)) == keccak256("RAW");
        q = vm.parseUint(v.reserveQty);
        m = vm.parseUint(v.reserveMgc);
    }

    function _attemptFor(bool isRaw, uint256 q, uint256 m) private returns (Attempt memory at) {
        Params memory p = _params();
        p.matchIndex = uint32(++_matchIndex);
        if (isRaw) {
            p.rawQty = q;
            p.rawMgc = m;
        } else {
            p.partQty = q;
            p.partMgc = m;
        }
        at = _build(p);
        _admit(at);
    }

    /// @dev The Rust ledger decides the fee, NO_FEE_CASH and INSUFFICIENT_BALANCE before any operation exists
    /// (crates/economy-engine/src/actions.rs:10 and :58-104). Mirrors GameLedgerBoundaryHarness.
    function _chainRelevant(EngVector memory v, Tally memory t) private returns (bool) {
        uint256 cash = vm.parseUint(v.seats[0][0]);
        if (cash < ACTION_FEE) {
            ++t.ledgerLevel;
            return false;
        }
        cash -= ACTION_FEE;
        bool isRaw = keccak256(bytes(v.pool)) == keccak256("RAW");
        bool buy = keccak256(bytes(v.direction)) == keccak256("BUY");
        uint256 amountIn = vm.parseUint(v.amountIn);
        uint256 cap = buy ? (isRaw ? 1_000_000 : 2_000_000) : (isRaw ? 80 : 40);
        uint256 available = buy ? cash : vm.parseUint(v.seats[0][isRaw ? 1 : 2]);
        if (amountIn != 0 && amountIn <= cap && available < amountIn) {
            ++t.ledgerLevel;
            return false;
        }
        if (amountIn == 0 || amountIn > type(uint128).max) {
            ++t.zeroInput;
            return false;
        }
        return true;
    }

    function _execute(Attempt memory at, EngVector memory v, bool isRaw, uint32 turn, uint32 idx, Tally memory t)
        private
    {
        PoolKey memory key = isRaw ? at.rawKey : at.partKey;
        bool buy = keccak256(bytes(v.direction)) == keccak256("BUY");
        uint128 amountIn = uint128(vm.parseUint(v.amountIn));
        SettlementCustodian.CustodianOp memory op = _op(at, isRaw, buy, amountIn, vm.parseUint(v.minOut), 0, turn, idx);
        bool accepted = keccak256(bytes(v.expect.status)) == keccak256("ACCEPTED");
        (uint256 q0, uint256 m0) = at.hook.reserves(key.toId());
        // The reserves the harness started this action from must be the chain's reserves.
        if (!_same(q0, v.reserveQty) || !_same(m0, v.reserveMgc)) {
            ++t.mismatches;
            emit log_string(string.concat("pre-state mismatch ", v.id));
            return;
        }
        op.expectedAmountOut = accepted ? vm.parseUint(v.expect.amountOut) : 0;

        vm.prank(SWAP_OP);
        (bool ok, bytes memory data) =
            address(authority).call(abi.encodeCall(authority.executeSwap, (at.binding.attemptId, _digest(at), op)));
        if (accepted) {
            if (!ok) {
                ++t.mismatches;
                emit log_string(string.concat("accepted by Engine, reverted on chain ", v.id));
                emit log_bytes(data);
                return;
            }
            (uint256 gotIn, uint256 gotOut) = abi.decode(data, (uint256, uint256));
            (uint256 q1, uint256 m1) = at.hook.reserves(key.toId());
            if (
                !_same(gotIn, v.expect.amountIn) || !_same(gotOut, v.expect.amountOut) || !_same(q1, v.expect.newQty)
                    || !_same(m1, v.expect.newMgc)
            ) {
                ++t.mismatches;
                emit log_string(string.concat("numbers differ ", v.id));
                return;
            }
            ++t.accepted;
            return;
        }
        (uint256 q2, uint256 m2) = at.hook.reserves(key.toId());
        if (ok || q2 != q0 || m2 != m0) {
            ++t.mismatches;
            emit log_string(string.concat("rejected by Engine but not by chain ", v.id));
            return;
        }
        if (data.length >= 4 && bytes4(data) == SettlementCustodian.InsufficientBuffer.selector) {
            // The input exceeds the custodian buffer, which the Engine rejects natively (QTY_CAP / RESERVE_BOUND).
            ++t.bufferFirst;
            return;
        }
        bytes4 reason = bytes4(keccak256(bytes(string.concat(v.expect.code, "()"))));
        if (keccak256(data) == keccak256(_hookRevert(at.hook, reason))) {
            ++t.rejectedByHook;
        } else {
            ++t.mismatches;
            emit log_string(string.concat("different rejection ", v.id, " expected ", v.expect.code));
            emit log_bytes(data);
        }
    }

    function _assertConservationOrCount(Attempt memory at, Tally memory t) private view {
        // Reverts are not caught here: a conservation break is a hard failure, not a tallied mismatch.
        t;
        _assertConservation(at);
    }

    function _same(uint256 actual, string memory expected) private pure returns (bool) {
        return keccak256(bytes(vm.toString(actual))) == keccak256(bytes(expected));
    }
}
