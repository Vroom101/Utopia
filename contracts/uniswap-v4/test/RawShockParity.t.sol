// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {GameLedgerBoundaryHarness} from "./GameLedgerBoundaryHarness.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {SafeCast} from "@openzeppelin/contracts/utils/math/SafeCast.sol";
import {Vm} from "@uniswap/v4-core/lib/forge-std/src/Vm.sol";
import {PoolId} from "@uniswap/v4-core/src/types/PoolId.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

contract RawShockParityTest is GameLedgerBoundaryHarness {
    string private constant VECTORS = "test/vectors/shock_vectors.json";
    uint256 private constant VAULT_BOOTSTRAP = 32_000;
    bytes32 private constant EVENT_TOPIC =
        keccak256("ShockApplied(bytes32,bytes32,bytes32,uint32,bool,uint256,uint256,uint256,uint256,uint256)");

    string private constant POOLS_TYPE =
        "PoolBooks(ReserveBook RAW,ReserveBook PART)ReserveBook(string reserveQty,string reserveMgc)";
    string private constant SEATS_TYPE =
        "ShockSeat(string seat,string cashMgc,ShockInventory inventory)ShockInventory(string RAW,string PART,string GOODS)";
    string private constant TURN_TYPE =
        "ShockTurn(string id,string direction,string magnitudePercent,string requestedQty,string realizedQty,string previousReserveQty,string newReserveQty,PoolBooks initialReserves,PoolBooks postShockReserves,PoolBooks finalReserves,ShockSeat[] initialSeatBalances,ShockSeat[] postShockSeatBalances,ShockSeat[] finalSeatBalances,ShockSwap[] swaps)";
    string private constant SWAP_TYPE =
        "ShockSwap(string seat,string intentIndex,WireShockRequest request,string status,string code,string feeMgc,string amountIn,string amountOut,PoolBooks initialReserves,PoolBooks finalReserves)WireShockRequest(string type,string pool,string direction,string amountIn,string minOut)";

    struct ReserveBook {
        string reserveQty;
        string reserveMgc;
    }

    struct PoolBooks {
        ReserveBook RAW;
        ReserveBook PART;
    }

    struct ShockInventory {
        string RAW;
        string PART;
        string GOODS;
    }

    struct ShockSeat {
        string seat;
        string cashMgc;
        ShockInventory inventory;
    }

    struct ShockRequest {
        // The wire field is named "type", a reserved Solidity keyword.
        string requestType;
        string pool;
        string direction;
        string amountIn;
        string minOut;
    }

    struct ShockSwap {
        string seat;
        string intentIndex;
        ShockRequest request;
        string status;
        string code;
        string feeMgc;
        string amountIn;
        string amountOut;
        PoolBooks initialReserves;
        PoolBooks finalReserves;
    }

    struct ShockTurn {
        string id;
        string direction;
        string magnitudePercent;
        string requestedQty;
        string realizedQty;
        string previousReserveQty;
        string newReserveQty;
        PoolBooks initialReserves;
        PoolBooks postShockReserves;
        PoolBooks finalReserves;
        ShockSeat[] initialSeatBalances;
        ShockSeat[] postShockSeatBalances;
        ShockSeat[] finalSeatBalances;
        ShockSwap[] swaps;
    }

    struct ShockSequence {
        string id;
        ShockTurn[] turns;
    }

    struct ShockProbe {
        string id;
        string status;
        string direction;
        string magnitudePercent;
        PoolBooks initialReserves;
        ShockSeat[] initialSeatBalances;
        ProbeError error;
    }

    struct ProbeError {
        string code;
    }

    struct ShockCounts {
        uint256 cases;
        uint256 sequences;
        uint256 sequenceShocks;
        uint256 sequenceSwaps;
        uint256 inject;
        uint256 drain;
        uint256 positive;
        uint256 zero;
        uint256 unreachable;
        uint256 rejectedShocks;
        uint256 rejectedSwaps;
        uint256 invariantChecks;
    }

    function testEngineIsolatedRawShocks() public {
        vm.pauseGasMetering();
        // The hook's immutable schedule is built from the vector file before the heavy decode.
        _deployBoundary();
        ShockTurn[] memory cases =
            abi.decode(vm.parseJsonTypeArray(vm.readFile(VECTORS), ".cases", _types(TURN_TYPE)), (ShockTurn[]));
        vm.resumeGasMetering();
        assertGt(cases.length, 0);
        ShockCounts memory counts;
        for (uint256 i; i < cases.length; ++i) {
            (bool inject, bool realized) = this.runIsolatedShock(cases[i]);
            _tallyShock(counts, inject, realized);
            ++counts.cases;
        }
        _writeShockCounts("shock-isolated", counts);
    }

    function testEngineRawShockSequencesFirstHalf() public {
        _sequences(0);
    }

    function testEngineRawShockSequencesSecondHalf() public {
        _sequences(1);
    }

    function _sequences(uint256 shard) private {
        vm.pauseGasMetering();
        _deployBoundary();
        ShockSequence[] memory sequences = abi.decode(
            vm.parseJsonTypeArray(
                vm.readFile(VECTORS),
                ".sequences",
                _types(string.concat("ShockSequence(string id,ShockTurn[] turns)", TURN_TYPE))
            ),
            (ShockSequence[])
        );
        vm.resumeGasMetering();
        assertGt(sequences.length, 0);
        ShockCounts memory counts;
        uint256 end = sequences.length * (shard + 1) / 2;
        for (uint256 i = sequences.length * shard / 2; i < end; ++i) {
            ShockCounts memory episode = this.runShockSequence(sequences[i]);
            ++counts.sequences;
            counts.sequenceShocks += episode.sequenceShocks;
            counts.sequenceSwaps += episode.sequenceSwaps;
            counts.inject += episode.inject;
            counts.drain += episode.drain;
            counts.positive += episode.positive;
            counts.zero += episode.zero;
            counts.rejectedSwaps += episode.rejectedSwaps;
            counts.invariantChecks += episode.invariantChecks;
        }
        _writeShockCounts(string.concat("shock-sequence-", vm.toString(shard)), counts);
    }

    function testEngineRulesetRangeProbesRejectOnChain() public {
        vm.pauseGasMetering();
        ShockProbe[] memory probes = abi.decode(
            vm.parseJsonTypeArray(
                vm.readFile(VECTORS),
                ".unreachable",
                string.concat(
                    "ShockProbe(string id,string status,string direction,string magnitudePercent,PoolBooks initialReserves,ShockSeat[] initialSeatBalances,ProbeError error)",
                    POOLS_TYPE,
                    "ProbeError(string code)",
                    SEATS_TYPE
                )
            ),
            (ShockProbe[])
        );
        vm.resumeGasMetering();
        assertGt(probes.length, 0);
        _deployBoundary();
        ShockCounts memory counts;
        for (uint256 i; i < probes.length; ++i) {
            this.runRangeProbe(probes[i]);
            ++counts.unreachable;
            ++counts.rejectedShocks;
            ++counts.invariantChecks;
        }
        _writeShockCounts("shock-unreachable", counts);
    }

    /// @dev The hook's immutable schedule must cover every vector shock, so it is built from the vector file.
    struct LiteShock {
        string id;
        string direction;
        string magnitudePercent;
    }

    struct LiteSequence {
        LiteShock[] turns;
    }

    string private constant LITE = "LiteShock(string id,string direction,string magnitudePercent)";

    function _shockSpecs() internal view override returns (ShockSpec[] memory specs) {
        string memory json = vm.readFile(VECTORS);
        LiteShock[] memory cases = abi.decode(vm.parseJsonTypeArray(json, ".cases", LITE), (LiteShock[]));
        LiteSequence[] memory sequences = abi.decode(
            vm.parseJsonTypeArray(json, ".sequences", string.concat("LiteSequence(LiteShock[] turns)", LITE)),
            (LiteSequence[])
        );
        uint256 total = cases.length;
        for (uint256 i; i < sequences.length; ++i) {
            total += sequences[i].turns.length;
        }
        specs = new ShockSpec[](total);
        uint256 n;
        for (uint256 i; i < cases.length; ++i) {
            specs[n++] = _spec(cases[i].id, cases[i].direction, cases[i].magnitudePercent);
        }
        for (uint256 i; i < sequences.length; ++i) {
            for (uint256 j; j < sequences[i].turns.length; ++j) {
                LiteShock memory turn = sequences[i].turns[j];
                specs[n++] = _spec(turn.id, turn.direction, turn.magnitudePercent);
            }
        }
    }

    function _spec(string memory id, string memory direction, string memory magnitude)
        private
        pure
        returns (ShockSpec memory)
    {
        return ShockSpec(
            uint32(uint256(keccak256(bytes(id)))),
            keccak256(bytes(direction)) == keccak256("INJECT"),
            vm.parseUint(magnitude)
        );
    }

    function _types(string memory entry) private pure returns (string memory) {
        return string.concat(entry, POOLS_TYPE, SEATS_TYPE, SWAP_TYPE);
    }

    function runIsolatedShock(ShockTurn calldata item) external returns (bool inject, bool realized) {
        uint256 snapshot = vm.snapshotState();
        _seed(item.initialReserves, item.initialSeatBalances);
        uint256 supply = raw.totalSupply();
        (inject, realized) = _checkShock(item, supply);
        assertEq(item.swaps.length, 0, item.id);
        _checkBooks(item.finalReserves, item.id);
        _checkSeats(item.finalSeatBalances, item.id);
        assertTrue(vm.revertToStateAndDelete(snapshot), item.id);
    }

    function runShockSequence(ShockSequence calldata sequence) external returns (ShockCounts memory counts) {
        uint256 snapshot = vm.snapshotState();
        assertEq(sequence.turns.length, 2, sequence.id);
        _seed(sequence.turns[0].initialReserves, sequence.turns[0].initialSeatBalances);
        uint256 supply = raw.totalSupply();
        for (uint256 i; i < sequence.turns.length; ++i) {
            ShockTurn calldata turn = sequence.turns[i];
            (bool inject, bool realized) = _checkShock(turn, supply);
            _tallyShock(counts, inject, realized);
            ++counts.sequenceShocks;
            uint256[4][] memory expected = _seatValues(turn.postShockSeatBalances);
            for (uint256 j; j < turn.swaps.length; ++j) {
                if (_checkSwap(turn.swaps[j], expected, turn.id)) ++counts.rejectedSwaps;
                _invariants(supply, expected.length, turn.id);
                ++counts.sequenceSwaps;
                ++counts.invariantChecks;
            }
            for (uint256 seat; seat < expected.length; ++seat) _chargeRecord(_seat(seat));
            _checkBooks(turn.finalReserves, turn.id);
            _checkSeats(turn.finalSeatBalances, turn.id);
            _invariants(supply, expected.length, turn.id);
            ++counts.invariantChecks;
        }
        assertTrue(vm.revertToStateAndDelete(snapshot), sequence.id);
    }

    function runRangeProbe(ShockProbe calldata probe) external {
        uint256 snapshot = vm.snapshotState();
        _seed(probe.initialReserves, probe.initialSeatBalances);
        uint32 turn = uint32(uint256(keccak256(bytes(probe.id))));
        assertEq(probe.status, "UNREACHABLE", probe.id);
        assertEq(probe.error.code, "RULESET_RANGE", probe.id);
        uint256 magnitude = vm.parseUint(probe.magnitudePercent);
        assertTrue(magnitude == 4 || magnitude == 11, probe.id);
        uint256 supply = raw.totalSupply();
        bool inject = _inject(probe.direction, probe.id);
        bytes32 key = _logicalShockKey(rawKey, turn);
        vm.expectRevert(AgentCapitalMarketHook.PARAMS.selector);
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, turn, inject, magnitude, _proof(turn, inject, magnitude));
        assertFalse(hook.consumed(key), probe.id);
        assertEq(raw.balanceOf(RAW_VAULT), VAULT_BOOTSTRAP, probe.id);
        _checkBooks(probe.initialReserves, probe.id);
        _checkSeats(probe.initialSeatBalances, probe.id);
        _invariants(supply, probe.initialSeatBalances.length, probe.id);
        assertTrue(vm.revertToStateAndDelete(snapshot), probe.id);
    }

    function _checkShock(ShockTurn calldata item, uint256 supply) private returns (bool inject, bool realized) {
        _checkBooks(item.initialReserves, item.id);
        _checkSeats(item.initialSeatBalances, item.id);
        uint256 vaultBefore = raw.balanceOf(RAW_VAULT);
        uint256 gcClaimsBefore = manager.balanceOf(address(hook), _currency(gc).toId());
        uint256 partClaimsBefore = manager.balanceOf(address(hook), _currency(part).toId());
        inject = _inject(item.direction, item.id);
        uint256 moved = vm.parseUint(item.realizedQty);
        uint32 turn = uint32(uint256(keccak256(bytes(item.id))));
        uint256 magnitude = vm.parseUint(item.magnitudePercent);

        bytes32 key = _logicalShockKey(rawKey, turn);
        bytes32[] memory proof = _proof(turn, inject, magnitude);
        assertGt(proof.length, 0, item.id);

        vm.recordLogs();
        vm.prank(SHOCK_CONTROLLER);
        hook.applyRawShock(rawKey, turn, inject, magnitude, proof);
        _checkShockEvent(vm.getRecordedLogs(), item, turn, key, inject, magnitude);
        assertTrue(hook.consumed(key), item.id);
        assertEq(raw.balanceOf(RAW_VAULT), inject ? vaultBefore - moved : vaultBefore + moved, item.id);
        assertEq(manager.balanceOf(address(hook), _currency(gc).toId()), gcClaimsBefore, item.id);
        assertEq(manager.balanceOf(address(hook), _currency(part).toId()), partClaimsBefore, item.id);
        _checkBooks(item.postShockReserves, item.id);
        _checkSeats(item.postShockSeatBalances, item.id);
        _invariants(supply, item.postShockSeatBalances.length, item.id);
        return (inject, moved > 0);
    }

    function _checkShockEvent(
        Vm.Log[] memory logs,
        ShockTurn calldata item,
        uint32 turn,
        bytes32 key,
        bool inject,
        uint256 magnitude
    ) private view {
        uint256 found;
        for (uint256 i; i < logs.length; ++i) {
            Vm.Log memory entry = logs[i];
            if (entry.emitter != address(hook) || entry.topics[0] != EVENT_TOPIC) continue;
            ++found;
            assertEq(entry.topics.length, 4, item.id);
            assertEq(entry.topics[1], PoolId.unwrap(rawKey.toId()), item.id);
            assertEq(entry.topics[2], key, item.id);
            assertEq(entry.topics[3], OperationIdentity.shockPayload(key, inject, magnitude), item.id);
            assertEq(
                entry.data,
                abi.encode(
                    turn,
                    inject,
                    magnitude,
                    vm.parseUint(item.requestedQty),
                    vm.parseUint(item.realizedQty),
                    vm.parseUint(item.previousReserveQty),
                    vm.parseUint(item.newReserveQty)
                ),
                item.id
            );
        }
        assertEq(found, 1, item.id);
        if (vm.parseUint(item.realizedQty) == 0) assertEq(logs.length, 1, item.id);
    }

    function _checkSwap(ShockSwap calldata swap, uint256[4][] memory balances, string calldata turnId)
        private
        returns (bool rejected)
    {
        string memory id = string.concat(turnId, "/seat-", swap.seat, "/intent-", swap.intentIndex);
        _checkBooks(swap.initialReserves, id);
        assertEq(swap.request.requestType, "swap", id);
        uint256 index = vm.parseUint(swap.seat);
        address actor = _seat(index);
        bool buy = keccak256(bytes(swap.request.direction)) == keccak256("buy");
        if (!buy) assertEq(swap.request.direction, "sell", id);
        PoolKey memory key = _pool(swap.request.pool);
        uint128 input = SafeCast.toUint128(vm.parseUint(swap.request.amountIn));
        Order memory order = _order(key, buy, false, input, vm.parseUint(swap.request.minOut));
        uint256 feeBefore = gc.balanceOf(address(this));
        Outcome memory actual = _resolveSeatSwap(key, order, input, actor, id);
        _sameDecimal(gc.balanceOf(address(this)) - feeBefore, swap.feeMgc, id);
        _sameDecimal(actual.amountIn, swap.amountIn, id);
        _sameDecimal(actual.amountOut, swap.amountOut, id);
        rejected = actual.code != 0;
        assertEq(swap.status, rejected ? "REJECTED" : "ACCEPTED", id);
        assertEq(swap.code, rejected ? _codeName(actual.code) : "null", id);
        _updateExpectedSeat(swap, balances[index], buy);
        for (uint256 i; i < balances.length; ++i) _checkSeatValues(balances[i], i, id);
        _checkBooks(swap.finalReserves, id);
    }

    // The trace records fees and fills per action, and all Seat balances at START and RECORD.
    function _updateExpectedSeat(ShockSwap calldata swap, uint256[4] memory values, bool buy) private pure {
        uint256 resource = keccak256(bytes(swap.request.pool)) == keccak256("RAW") ? 1 : 2;
        uint256 paid = vm.parseUint(swap.amountIn);
        uint256 received = vm.parseUint(swap.amountOut);
        values[0] -= vm.parseUint(swap.feeMgc);
        if (buy) {
            values[0] -= paid;
            values[resource] += received;
        } else {
            values[resource] -= paid;
            values[0] += received;
        }
    }

    function _seed(PoolBooks calldata books, ShockSeat[] calldata seats) private {
        hook.seed(rawKey, vm.parseUint(books.RAW.reserveQty), vm.parseUint(books.RAW.reserveMgc));
        hook.seed(partKey, vm.parseUint(books.PART.reserveQty), vm.parseUint(books.PART.reserveMgc));
        raw.mint(RAW_VAULT, VAULT_BOOTSTRAP);
        vm.prank(RAW_VAULT);
        raw.approve(address(hook), type(uint256).max);
        for (uint256 i; i < seats.length; ++i) {
            address account = _seat(i);
            gc.setSystemAddress(account, true);
            raw.setSystemAddress(account, true);
            part.setSystemAddress(account, true);
            goods.setSystemAddress(account, true);
            uint256[4] memory balances = _values(seats[i]);
            gc.mint(account, balances[0]);
            raw.mint(account, balances[1]);
            part.mint(account, balances[2]);
            goods.mint(account, balances[3]);
            vm.startPrank(account);
            gc.approve(address(router), type(uint256).max);
            raw.approve(address(router), type(uint256).max);
            part.approve(address(router), type(uint256).max);
            vm.stopPrank();
        }
        gc.freezeBootstrap();
        raw.freezeBootstrap();
        part.freezeBootstrap();
        goods.freezeBootstrap();
    }

    function _invariants(uint256 supply, uint256 seats, string memory id) private view {
        _assertCustody();
        uint256 accounted = raw.balanceOf(RAW_VAULT) + raw.balanceOf(address(manager)) + raw.balanceOf(address(this));
        for (uint256 i; i < seats; ++i) accounted += raw.balanceOf(_seat(i));
        assertEq(raw.totalSupply(), supply, id);
        assertEq(accounted, supply, id);
    }

    function _checkBooks(PoolBooks calldata books, string memory id) private view {
        _assertReserves(rawKey, books.RAW.reserveQty, books.RAW.reserveMgc, id);
        _assertReserves(partKey, books.PART.reserveQty, books.PART.reserveMgc, id);
    }

    function _checkSeats(ShockSeat[] calldata seats, string memory id) private view {
        for (uint256 i; i < seats.length; ++i) {
            assertEq(seats[i].seat, vm.toString(i), id);
            _checkSeatValues(_values(seats[i]), i, id);
        }
    }

    function _seatValues(ShockSeat[] calldata seats) private pure returns (uint256[4][] memory values) {
        values = new uint256[4][](seats.length);
        for (uint256 i; i < seats.length; ++i) values[i] = _values(seats[i]);
    }

    function _values(ShockSeat calldata seat) private pure returns (uint256[4] memory) {
        return [
            vm.parseUint(seat.cashMgc),
            vm.parseUint(seat.inventory.RAW),
            vm.parseUint(seat.inventory.PART),
            vm.parseUint(seat.inventory.GOODS)
        ];
    }

    function _checkSeatValues(uint256[4] memory values, uint256 index, string memory id) private view {
        address account = _seat(index);
        assertEq(gc.balanceOf(account), values[0], id);
        assertEq(raw.balanceOf(account), values[1], id);
        assertEq(part.balanceOf(account), values[2], id);
        assertEq(goods.balanceOf(account), values[3], id);
    }

    function _seat(uint256 index) private pure returns (address) {
        return address(uint160(0x2000 + index));
    }

    function _inject(string calldata direction, string calldata id) private pure returns (bool inject) {
        inject = keccak256(bytes(direction)) == keccak256("INJECT");
        if (!inject) assertEq(direction, "DRAIN", id);
    }

    function _tallyShock(ShockCounts memory counts, bool inject, bool realized) private pure {
        if (inject) ++counts.inject;
        else ++counts.drain;
        if (realized) ++counts.positive;
        else ++counts.zero;
        ++counts.invariantChecks;
    }

    function _writeShockCounts(string memory segment, ShockCounts memory counts) private {
        vm.serializeUint(segment, "isolated_cases", counts.cases);
        vm.serializeUint(segment, "sequences", counts.sequences);
        vm.serializeUint(segment, "sequence_shocks", counts.sequenceShocks);
        vm.serializeUint(segment, "sequence_swaps", counts.sequenceSwaps);
        vm.serializeUint(segment, "inject", counts.inject);
        vm.serializeUint(segment, "drain", counts.drain);
        vm.serializeUint(segment, "realized_positive", counts.positive);
        vm.serializeUint(segment, "realized_zero", counts.zero);
        vm.serializeUint(segment, "unreachable", counts.unreachable);
        vm.serializeUint(segment, "rejected_shocks", counts.rejectedShocks);
        vm.serializeUint(segment, "rejected_swaps", counts.rejectedSwaps);
        vm.writeFile(
            string.concat("test-results/", segment, ".json"),
            vm.serializeUint(segment, "invariant_checks", counts.invariantChecks)
        );
    }
}
