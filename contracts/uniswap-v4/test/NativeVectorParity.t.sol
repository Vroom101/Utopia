// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {GameLedgerBoundaryHarness} from "./GameLedgerBoundaryHarness.sol";

abstract contract IsolatedEngineParity is GameLedgerBoundaryHarness {
    function _readActions(string memory json) internal pure returns (Vector[] memory) {
        return abi.decode(vm.parseJsonTypeArray(json, ".cases", string.concat(VECTOR_TYPE, EXPECT_TYPE)), (Vector[]));
    }

    function runIsolated(Vector calldata item, bool exactOut) external returns (Outcome memory result) {
        uint256 snapshot = vm.snapshotState();
        _initializeEpisode(item);
        result = _checkEngineAction(item, exactOut);
        _settleRecord(item.seats[2], item.id);
        _assertCustody();
        assertTrue(vm.revertToStateAndDelete(snapshot), item.id);
    }
}

contract NativeVectorParityTest is IsolatedEngineParity {
    struct Targets {
        string[] requested;
        string[] ceiling;
        string[] actualInput;
        string[] actualOut;
    }

    struct Unreachable {
        string id;
        string status;
        string reason;
    }

    function testEngineSwapBoundaryAndProvisionalV4ExactOutFirstHalf() public {
        _swaps(0);
    }

    function testEngineSwapBoundaryAndProvisionalV4ExactOutSecondHalf() public {
        _swaps(1);
    }

    function _swaps(uint256 shard) private {
        vm.skip(!vm.exists(SWAPS), "Engine swap vector file absent");
        vm.pauseGasMetering();
        string memory json = vm.readFile(SWAPS);
        Vector[] memory cases = _readActions(json);
        Targets memory targets = _readTargets(json);
        if (shard == 0) _writeUnreachable(json);
        vm.resumeGasMetering();

        _deployBoundary();
        Counts memory counts;
        uint256 targetIndex;
        uint256 split = cases.length / 2;
        for (uint256 i; i < cases.length; ++i) {
            Vector memory item = cases[i];
            bool isTarget = keccak256(bytes(item.mode)) == keccak256("EXACT_OUT");
            if (shard == (i < split ? 0 : 1)) {
                Outcome memory result = this.runIsolated(item, false);
                _tally(counts, result);
                if (isTarget && _checkTarget(item, result, targets, targetIndex)) ++counts.provisionalExactOut;
            }
            if (isTarget) ++targetIndex;
        }
        assertGt(cases.length, 0);
        assertEq(targetIndex, targets.requested.length);
        _writeCounts(string.concat("engine-swap-", vm.toString(shard)), counts);
    }

    function _readTargets(string memory json) private pure returns (Targets memory targets) {
        string memory prefix = ".cases[?(@.mode == 'EXACT_OUT')].";
        targets.requested = abi.decode(vm.parseJson(json, string.concat(prefix, "requestedOut")), (string[]));
        targets.ceiling = abi.decode(vm.parseJson(json, string.concat(prefix, "requiredInput")), (string[]));
        targets.actualInput = abi.decode(vm.parseJson(json, string.concat(prefix, "actualInput")), (string[]));
        targets.actualOut = abi.decode(vm.parseJson(json, string.concat(prefix, "actualOut")), (string[]));
    }

    function _checkTarget(Vector memory item, Outcome memory forward, Targets memory targets, uint256 index)
        private
        returns (bool)
    {
        assertEq(item.targetOut, targets.requested[index], item.id);
        _sameDecimal(forward.amountIn, targets.actualInput[index], item.id);
        _sameDecimal(forward.amountOut, targets.actualOut[index], item.id);
        if (forward.code != 0 || keccak256(bytes(item.amountIn)) != keccak256(bytes(targets.ceiling[index]))) {
            return false;
        }
        // Compare eligible Engine BUYs with the provisional v4 entry, in an independent episode.
        Outcome memory inverse = this.runIsolated(item, true);
        _sameDecimal(inverse.amountIn, targets.ceiling[index], item.id);
        _sameDecimal(inverse.amountOut, targets.requested[index], item.id);
        return true;
    }

    function _writeUnreachable(string memory json) private {
        Unreachable[] memory excluded = abi.decode(
            vm.parseJsonTypeArray(json, ".unreachable", "Unreachable(string id,string status,string reason)"),
            (Unreachable[])
        );
        string[] memory reasons = new string[](excluded.length);
        for (uint256 i; i < excluded.length; ++i) {
            assertEq(excluded[i].status, "UNREACHABLE", excluded[i].id);
            assertGt(bytes(excluded[i].reason).length, 0, excluded[i].id);
            reasons[i] = excluded[i].reason;
        }
        vm.writeFile("test-results/unreachable.json", vm.serializeString("unreachable", "reasons", reasons));
    }
}

contract NativeArithmeticParityTest is IsolatedEngineParity {
    uint256 private constant SHARDS = 10;

    function testArithmetic00() public {
        _arithmetic(0);
    }

    function testArithmetic01() public {
        _arithmetic(1);
    }

    function testArithmetic02() public {
        _arithmetic(2);
    }

    function testArithmetic03() public {
        _arithmetic(3);
    }

    function testArithmetic04() public {
        _arithmetic(4);
    }

    function testArithmetic05() public {
        _arithmetic(5);
    }

    function testArithmetic06() public {
        _arithmetic(6);
    }

    function testArithmetic07() public {
        _arithmetic(7);
    }

    function testArithmetic08() public {
        _arithmetic(8);
    }

    function testArithmetic09() public {
        _arithmetic(9);
    }

    function _arithmetic(uint256 shard) private {
        vm.skip(!vm.exists(ARITHMETIC), "Engine arithmetic vector file absent");
        // Meter executions, excluding JSON decoding in the test fixture.
        vm.pauseGasMetering();
        Vector[] memory cases = this.readArithmeticShard(shard);
        vm.resumeGasMetering();
        assertGt(cases.length, 0);
        _deployBoundary();
        Counts memory counts;
        for (uint256 i; i < cases.length; ++i) {
            _tally(counts, this.runIsolated(cases[i], false));
            ++counts.arithmetic;
        }
        _writeCounts(string.concat("arithmetic-", vm.toString(shard)), counts);
    }

    function readArithmeticShard(uint256 shard) external view returns (Vector[] memory) {
        bytes memory document = bytes(vm.readFile(ARITHMETIC));
        return _readActions(string(_sliceCases(document, shard)));
    }

    function _sliceCases(bytes memory document, uint256 shard) private pure returns (bytes memory sliced) {
        // The oracle emits compact JSON with cases first (oracle/src/main.rs:215).
        bytes10 header = '{"cases":[';
        bytes32 firstWord;
        assembly ("memory-safe") { firstWord := mload(add(document, 32)) }
        require(bytes10(firstWord) == header, "expected compact oracle JSON");
        uint256 shards = SHARDS;

        // Record each top-level object offset. Honor string escapes and nested arrays/objects.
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
            if lt(endIndex, count) { last := sub(last, 1) } // discard the comma before the next case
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
}

contract NativeSequenceParityTest is GameLedgerBoundaryHarness {
    struct Sequence {
        string id;
        string pool;
        Turn[] turns;
        FinalReserves finalReserves;
    }

    struct Turn {
        Vector[] actions;
        string chargesMgc;
        string[4] recordSeat;
    }

    struct FinalReserves {
        string reserveQty;
        string reserveMgc;
    }

    function testStatefulEngineSequencesIncludingReverts() public {
        vm.skip(!vm.exists(SEQUENCES), "Engine sequence vector file absent");
        vm.pauseGasMetering();
        string memory types = string.concat(
            "Sequence(string id,string pool,Turn[] turns,FinalReserves finalReserves)",
            "Expected(string status,string code,string amountIn,string amountOut,string newQty,string newMgc)",
            "FinalReserves(string reserveQty,string reserveMgc)",
            "Turn(Vector[] actions,string chargesMgc,string[4] recordSeat)",
            VECTOR_TYPE
        );
        Sequence[] memory cases =
            abi.decode(vm.parseJsonTypeArray(vm.readFile(SEQUENCES), ".cases", types), (Sequence[]));
        vm.resumeGasMetering();
        assertGt(cases.length, 0);
        _deployBoundary();
        Counts memory counts;
        for (uint256 i; i < cases.length; ++i) {
            (uint256[10] memory outcomes, uint256 hitHook, uint256 routerParams, uint256 steps) =
                this.runSequence(cases[i]);
            for (uint256 code; code <= NO_FEE_CASH; ++code) counts.outcomes[code] += outcomes[code];
            counts.hookExecutions += hitHook;
            counts.routerParams += routerParams;
            counts.sequenceSteps += steps;
        }
        _writeCounts("engine-sequence", counts);
    }

    function runSequence(Sequence calldata sequence) external returns (uint256[10] memory, uint256, uint256, uint256) {
        uint256 snapshot = vm.snapshotState();
        _initializeEpisode(sequence.turns[0].actions[0]);
        Counts memory counts;
        for (uint256 t; t < sequence.turns.length; ++t) {
            Turn calldata turn = sequence.turns[t];
            for (uint256 i; i < turn.actions.length; ++i) {
                Vector calldata item = turn.actions[i];
                assertEq(item.pool, sequence.pool, item.id);
                _tally(counts, _checkEngineAction(item, false));
                ++counts.sequenceSteps;
            }
            _sameDecimal(_settleRecord(turn.recordSeat, sequence.id), turn.chargesMgc, sequence.id);
            for (uint256 i; i < turn.actions.length; ++i) {
                _assertSeat(turn.actions[i].seats[2], turn.actions[i].id);
            }
            _assertCustody();
        }
        _assertReserves(
            _pool(sequence.pool), sequence.finalReserves.reserveQty, sequence.finalReserves.reserveMgc, sequence.id
        );
        assertTrue(vm.revertToStateAndDelete(snapshot), sequence.id);
        return (counts.outcomes, counts.hookExecutions, counts.routerParams, counts.sequenceSteps);
    }
}
