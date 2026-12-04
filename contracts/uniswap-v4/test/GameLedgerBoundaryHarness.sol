// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {MarketFixture} from "./MarketFixture.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {ControlledGameToken} from "../src/tokens/ControlledGameToken.sol";
import {SafeCast} from "@openzeppelin/contracts/utils/math/SafeCast.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

abstract contract GameLedgerBoundaryHarness is MarketFixture {
    string internal constant EXPECT_TYPE =
        "Expected(string status,string code,string amountIn,string amountOut,string newQty,string newMgc)";
    string internal constant VECTOR_TYPE =
        "Vector(string id,string pool,string direction,string mode,string request,string reserveQty,string reserveMgc,string amountIn,string targetOut,string minOut,string feeMgc,bool feeOnReject,string[4][3] seats,Expected expect)";
    string internal constant SWAPS = "test/vectors/swap_vectors.json";
    string internal constant ARITHMETIC = "test/vectors/arithmetic_vectors.json";
    string internal constant SEQUENCES = "test/vectors/sequence_vectors.json";
    uint256 internal constant ACTION_FEE = 1_000;

    // Readable rejection indices for the coverage histogram.
    uint256 internal constant PARAMS = 1;
    uint256 internal constant QTY_CAP = 2;
    uint256 internal constant INPUT_CAP = 3;
    uint256 internal constant INSUFFICIENT_BALANCE = 4;
    uint256 internal constant ZERO_OUTPUT = 5;
    uint256 internal constant OUTPUT_QTY_CAP = 6;
    uint256 internal constant RESERVE_BOUND = 7;
    uint256 internal constant SLIPPAGE = 8;
    uint256 internal constant NO_FEE_CASH = 9;

    struct Expected {
        string status;
        string code;
        string amountIn;
        string amountOut;
        string newQty;
        string newMgc;
    }

    struct Vector {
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
        Expected expect;
    }

    struct Counts {
        uint256[10] outcomes;
        uint256 hookExecutions;
        uint256 routerParams;
        uint256 arithmetic;
        uint256 sequenceSteps;
        uint256 provisionalExactOut;
    }

    struct Outcome {
        uint256 code;
        uint256 amountIn;
        uint256 amountOut;
        bool hitHook;
    }

    ControlledGameToken internal goods;

    function _deployBoundary() internal {
        _deployMarket(true, false);
        _initialize();
        goods = new ControlledGameToken("Goods", "GOODS", 0);
        goods.setSystemAddress(PAYER, true);
        goods.setSystemAddress(address(this), true);
    }

    function _initializeEpisode(Vector calldata first) internal {
        hook.seed(_pool(first.pool), vm.parseUint(first.reserveQty), vm.parseUint(first.reserveMgc));
        _mintSeat(gc, first.seats[0][0]);
        _mintSeat(raw, first.seats[0][1]);
        _mintSeat(part, first.seats[0][2]);
        _mintSeat(goods, first.seats[0][3]);
    }

    function _mintSeat(ControlledGameToken token, string memory value) private {
        token.mint(PAYER, vm.parseUint(value));
        token.freezeBootstrap();
    }

    function _pool(string memory pool) internal view returns (PoolKey memory) {
        if (keccak256(bytes(pool)) == keccak256("RAW")) return rawKey;
        assertEq(pool, "PART");
        return partKey;
    }

    function _checkEngineAction(Vector calldata item, bool exactOut) internal returns (Outcome memory result) {
        assertEq(item.request, "swap", item.id);
        _assertSeat(item.seats[0], item.id);
        PoolKey memory key = _pool(item.pool);
        _assertReserves(key, item.reserveQty, item.reserveMgc, item.id);
        bool buy = keccak256(bytes(item.direction)) == keccak256("BUY");
        if (!buy) assertEq(item.direction, "SELL", item.id);
        if (keccak256(bytes(item.mode)) == keccak256("EXACT_OUT")) {
            assertTrue(buy, item.id);
            assertEq(item.targetOut, item.minOut, item.id);
        } else {
            assertEq(item.mode, "EXACT_IN", item.id);
            assertEq(item.targetOut, "0", item.id);
        }
        uint256 feeBefore = gc.balanceOf(address(this));
        result = _resolveGameLedgerBoundary(item, key, buy, exactOut);
        _sameDecimal(gc.balanceOf(address(this)) - feeBefore, item.feeMgc, item.id);
        assertEq(item.feeOnReject, result.code != 0 && gc.balanceOf(address(this)) != feeBefore, item.id);

        if (result.code == 0) {
            assertEq(item.expect.status, "ACCEPTED", item.id);
            assertEq(item.expect.code, "null", item.id);
        } else {
            assertEq(item.expect.status, "REJECTED", item.id);
            assertEq(item.expect.code, _codeName(result.code), item.id);
        }
        _sameDecimal(result.amountIn, item.expect.amountIn, item.id);
        _sameDecimal(result.amountOut, item.expect.amountOut, item.id);
        _assertReserves(key, item.expect.newQty, item.expect.newMgc, item.id);
        _assertSeat(item.seats[1], item.id);
        _assertCustody();
    }

    // Engine fee first, then params/caps, then Seat funding, then the PoolManager swap.
    // crates/economy-engine/src/actions.rs:10 and :58-104.
    function _resolveGameLedgerBoundary(Vector calldata item, PoolKey memory key, bool buy, bool exactOut)
        private
        returns (Outcome memory result)
    {
        uint128 input = SafeCast.toUint128(vm.parseUint(item.amountIn));
        uint128 specified = exactOut ? SafeCast.toUint128(vm.parseUint(item.targetOut)) : input;
        Order memory order = _order(key, buy, exactOut, specified, vm.parseUint(item.minOut));
        return _resolveSeatSwap(key, order, input, PAYER, item.id);
    }

    function _resolveSeatSwap(PoolKey memory key, Order memory order, uint128 input, address seat, string memory id)
        internal
        returns (Outcome memory result)
    {
        if (gc.balanceOf(seat) < ACTION_FEE) {
            result.code = NO_FEE_CASH;
            return result;
        }
        _moveFromSeat(gc, ACTION_FEE, seat);
        bool buy = order.zeroForOne == (key.currency0 == _currency(gc));
        bool isRaw = key.currency0 == _currency(raw) || key.currency1 == _currency(raw);
        if (_isUnfunded(input, buy, isRaw, seat)) {
            result.code = INSUFFICIENT_BALANCE;
            return result;
        }
        // On a failed swap, the separate router call reverts while the game fee remains posted.
        return _executePoolManagerSwap(key, order, seat, id);
    }

    function _isUnfunded(uint128 input, bool buy, bool isRaw, address seat) private view returns (bool) {
        uint256 cap = buy ? (isRaw ? 1_000_000 : 2_000_000) : (isRaw ? 80 : 40);
        uint256 available = (buy ? gc : isRaw ? raw : part).balanceOf(seat);
        return input != 0 && input <= cap && available < input;
    }

    function _executePoolManagerSwap(PoolKey memory key, Order memory order, address seat, string memory id)
        private
        returns (Outcome memory result)
    {
        AgentCapitalSwapRouter.OperationSwap memory operation = _operation(key, order, seat, id);
        vm.prank(_executorAddress());
        (bool success, bytes memory data) = address(router).call(abi.encodeCall(router.executeSwap, (operation)));
        if (success) {
            result.hitHook = true;
            (result.amountIn, result.amountOut) = abi.decode(data, (uint256, uint256));
        } else if (order.amountSpecified == 0) {
            assertEq(data, abi.encodeWithSelector(AgentCapitalMarketHook.PARAMS.selector), id);
            result.code = PARAMS;
        } else {
            result.hitHook = true;
            bytes32 actual = keccak256(data);
            for (uint256 code = PARAMS; code <= SLIPPAGE; ++code) {
                if (code == INSUFFICIENT_BALANCE) continue;
                bytes4 selector = bytes4(keccak256(bytes(string.concat(_codeName(code), "()"))));
                if (actual == keccak256(_hookRevert(hook.beforeSwap.selector, selector))) {
                    result.code = code;
                    return result;
                }
            }
            revert(string.concat(id, " unexpected swap revert ", vm.toString(data)));
        }
    }

    function _codeName(uint256 code) internal pure returns (string memory) {
        if (code == PARAMS) return "PARAMS";
        if (code == QTY_CAP) return "QTY_CAP";
        if (code == INPUT_CAP) return "INPUT_CAP";
        if (code == INSUFFICIENT_BALANCE) return "INSUFFICIENT_BALANCE";
        if (code == ZERO_OUTPUT) return "ZERO_OUTPUT";
        if (code == OUTPUT_QTY_CAP) return "OUTPUT_QTY_CAP";
        if (code == RESERVE_BOUND) return "RESERVE_BOUND";
        if (code == SLIPPAGE) return "SLIPPAGE";
        if (code == NO_FEE_CASH) return "NO_FEE_CASH";
        revert("unrecognized rejection");
    }

    function _moveFromSeat(ControlledGameToken token, uint256 amount, address seat) private {
        if (amount == 0) return;
        vm.prank(seat);
        assertTrue(token.transfer(address(this), amount));
    }

    // Fixtures have zero facility and store upkeep. A test sink models destroyed inventory at RECORD.
    // crates/economy-engine/src/charges.rs:4-61 and docs/normative/B04_P20_RULESET_SPEC.md:53.
    function _settleRecord(string[4] calldata recordSeat, string memory id) internal returns (uint256 charged) {
        charged = _chargeRecord(PAYER);
        _assertSeat(recordSeat, id);
    }

    function _chargeRecord(address seat) internal returns (uint256 charged) {
        uint256 cash = gc.balanceOf(seat);
        uint256 due = raw.balanceOf(seat) * 100 + part.balanceOf(seat) * 125 + goods.balanceOf(seat) * 225;
        if (cash < due) {
            _moveFromSeat(gc, cash, seat);
            _moveFromSeat(raw, raw.balanceOf(seat), seat);
            _moveFromSeat(part, part.balanceOf(seat), seat);
            _moveFromSeat(goods, goods.balanceOf(seat), seat);
        } else {
            charged = due;
            _moveFromSeat(gc, due, seat);
        }
    }

    function _assertSeat(string[4] calldata expected, string memory id) internal view {
        _sameDecimal(gc.balanceOf(PAYER), expected[0], string.concat(id, " Seat GC"));
        _sameDecimal(raw.balanceOf(PAYER), expected[1], string.concat(id, " Seat RAW"));
        _sameDecimal(part.balanceOf(PAYER), expected[2], string.concat(id, " Seat PART"));
        _sameDecimal(goods.balanceOf(PAYER), expected[3], string.concat(id, " Seat GOODS"));
    }

    function _assertReserves(PoolKey memory key, string memory qty, string memory mgc, string memory id) internal view {
        (uint256 actualQty, uint256 actualMgc) = hook.reserves(key.toId());
        _sameDecimal(actualQty, qty, string.concat(id, " reserve qty"));
        _sameDecimal(actualMgc, mgc, string.concat(id, " reserve mGC"));
    }

    function _sameDecimal(uint256 actual, string memory expected, string memory id) internal pure {
        assertEq(vm.toString(actual), expected, id);
    }

    function _tally(Counts memory counts, Outcome memory outcome) internal pure {
        ++counts.outcomes[outcome.code];
        if (outcome.hitHook) ++counts.hookExecutions;
        else if (outcome.code == PARAMS) ++counts.routerParams;
    }

    function _writeCounts(string memory shard, Counts memory counts) internal {
        vm.serializeUint(shard, "accepted_swaps", counts.outcomes[0]);
        vm.serializeUint(shard, "hook_executions", counts.hookExecutions);
        vm.serializeUint(shard, "pre_hook_router_params", counts.routerParams);
        vm.serializeUint(shard, "arithmetic_comparisons", counts.arithmetic);
        vm.serializeUint(shard, "stateful_sequence_steps", counts.sequenceSteps);
        vm.serializeUint(shard, "provisional_exact_out_comparisons", counts.provisionalExactOut);
        for (uint256 code = 1; code <= NO_FEE_CASH; ++code) {
            vm.serializeUint(shard, _codeName(code), counts.outcomes[code]);
        }
        vm.writeFile(
            string.concat("test-results/", shard, ".json"),
            vm.serializeUint(shard, "contract_backed_poolmanager_settlements", counts.outcomes[0])
        );
    }
}
