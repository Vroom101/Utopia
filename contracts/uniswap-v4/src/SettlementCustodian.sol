// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AgentCapitalMarketHook} from "./AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "./AgentCapitalSwapRouter.sol";
import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {PoolId} from "@uniswap/v4-core/src/types/PoolId.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

/// @notice Per-attempt settlement custody (U2-B section 5.1 reconciled with U2-C). It is the router `executor`, the
/// hook `vault` and the buffer holder of GC, RAW and PART. Seat accounts are keyless addresses with zero balance at rest.
/// A swap funds the Seat with exactly the input, runs the router, pulls the output back and checks conservation, all in
/// one transaction. Only the `authorizer` (the DeploymentAuthority) may call `settleSwap` or `consumeShockOrdinal`; the
/// custodian has no other entry point that moves tokens or ordinals, so a fenced attempt is inert once the authority
/// refuses.
contract SettlementCustodian is ReentrancyGuard {
    error Unauthorized();
    error AlreadyBound();
    error NotBound();
    error Expired();
    error BadOrdinal();
    error NotExactInput();
    error BadPool();
    error BadSeat();
    error StaleState();
    error InsufficientBuffer();
    error TokenTransferFailed();
    error AmountMismatch();
    error SeatNotZero();
    error BufferConservation();
    error ZeroAddress();

    struct CustodianOp {
        AgentCapitalSwapRouter.OperationSwap swap;
        uint256 expectedPrevQty;
        uint256 expectedPrevMgc;
        uint256 expectedAmountIn;
        uint256 expectedAmountOut;
        uint64 deadlineBlock;
        uint64 ordinal;
    }

    event Bound(address router, address hook, address gc, address raw, address part);
    /// @dev `ordinal` is the attempt's single operation ordinal, shared by swaps and shocks.
    event Settled(
        bytes32 indexed logicalKey,
        bytes32 indexed payloadCommitment,
        uint64 indexed ordinal,
        uint8 seat,
        address tokenIn,
        uint256 amountIn,
        address tokenOut,
        uint256 amountOut
    );
    /// @dev A shock took the next ordinal of the shared sequence (the shock itself is applied by the authority).
    event ShockOrdinalConsumed(uint64 indexed ordinal, bytes32 indexed logicalKey);

    address public immutable authorizer;
    address public immutable binder;
    AgentCapitalSwapRouter public router;
    AgentCapitalMarketHook public hook;
    address public gc;
    address public raw;
    address public part;
    bool public bound;
    /// @notice Last consumed ordinal of the attempt's ONE operation sequence: swaps (`settleSwap`) and shocks
    /// (`consumeShockOrdinal`) interleave in it, each taking exactly `lastOrdinal + 1`.
    uint64 public lastOrdinal;

    constructor(address authorizer_) {
        if (authorizer_ == address(0)) revert ZeroAddress();
        authorizer = authorizer_;
        binder = msg.sender;
    }

    /// @notice One-shot wiring by the deployer, needed because the router, hook and tokens are created after the
    /// custodian (their constructors and route tables name it).
    function bind(
        AgentCapitalSwapRouter router_,
        AgentCapitalMarketHook hook_,
        address gc_,
        address raw_,
        address part_
    ) external {
        if (msg.sender != binder) revert Unauthorized();
        if (bound) revert AlreadyBound();
        if (
            address(router_) == address(0) || address(hook_) == address(0) || gc_ == address(0) || raw_ == address(0)
                || part_ == address(0)
        ) revert ZeroAddress();
        bound = true;
        router = router_;
        hook = hook_;
        gc = gc_;
        raw = raw_;
        part = part_;
        emit Bound(address(router_), address(hook_), gc_, raw_, part_);
    }

    function settleSwap(CustodianOp calldata op) external nonReentrant returns (uint256 amountIn, uint256 amountOut) {
        if (msg.sender != authorizer) revert Unauthorized();
        if (!bound) revert NotBound();
        if (block.number > op.deadlineBlock) revert Expired();
        if (op.ordinal != lastOrdinal + 1) revert BadOrdinal();
        // Exact-input only: the hook's exact-output path ignores minOut (review L2).
        int256 specified = op.swap.amountSpecified;
        if (specified >= 0 || specified == type(int256).min) revert NotExactInput();

        (address tokenIn, address tokenOut) = _tokens(op.swap.key, op.swap.zeroForOne);
        address seat = router.seatAccount(op.swap.seat);
        if (seat == address(0)) revert BadSeat();

        PoolId poolId = op.swap.key.toId();
        (uint256 prevQty, uint256 prevMgc) = hook.reserves(poolId);
        if (prevQty != op.expectedPrevQty || prevMgc != op.expectedPrevMgc) revert StaleState();

        amountIn = uint256(-specified);
        uint256 bufferIn = IERC20(tokenIn).balanceOf(address(this));
        uint256 bufferOut = IERC20(tokenOut).balanceOf(address(this));
        if (bufferIn < amountIn) revert InsufficientBuffer();
        _requireSeatEmpty(seat);

        // Fund exactly the input; the router pulls it, the manager pays the output to the Seat.
        _ok(IERC20(tokenIn).transfer(seat, amountIn));
        (uint256 in_, uint256 out_) = router.executeSwap(op.swap);
        if (in_ != amountIn || in_ != op.expectedAmountIn || out_ != op.expectedAmountOut) revert AmountMismatch();
        _ok(IERC20(tokenOut).transferFrom(seat, address(this), out_));
        _requireSeatEmpty(seat);
        if (
            IERC20(tokenIn).balanceOf(address(this)) != bufferIn - in_
                || IERC20(tokenOut).balanceOf(address(this)) != bufferOut + out_
        ) revert BufferConservation();

        lastOrdinal = op.ordinal;
        emit Settled(
            op.swap.logicalKey, op.swap.payloadCommitment, op.ordinal, op.swap.seat, tokenIn, in_, tokenOut, out_
        );
        return (in_, out_);
    }

    /// @notice Takes the next ordinal for a shock that the authority applies in the same transaction (F-2). The same
    /// deadline (inclusive block number) and strict-ordinal rules as `settleSwap`. Moves no token. If the shock fails
    /// afterwards, the whole transaction reverts and the ordinal is not consumed.
    function consumeShockOrdinal(uint64 ordinal, uint64 deadlineBlock, bytes32 logicalKey) external nonReentrant {
        if (msg.sender != authorizer) revert Unauthorized();
        if (!bound) revert NotBound();
        if (block.number > deadlineBlock) revert Expired();
        if (ordinal != lastOrdinal + 1) revert BadOrdinal();
        lastOrdinal = ordinal;
        emit ShockOrdinalConsumed(ordinal, logicalKey);
    }

    function _tokens(PoolKey calldata key, bool zeroForOne) private view returns (address tokenIn, address tokenOut) {
        address c0 = Currency.unwrap(key.currency0);
        address c1 = Currency.unwrap(key.currency1);
        address g = gc;
        bool valid = (c0 == g && (c1 == raw || c1 == part)) || (c1 == g && (c0 == raw || c0 == part));
        if (!valid || address(key.hooks) != address(hook)) revert BadPool();
        (tokenIn, tokenOut) = zeroForOne ? (c0, c1) : (c1, c0);
    }

    function _requireSeatEmpty(address seat) private view {
        if (IERC20(gc).balanceOf(seat) != 0 || IERC20(raw).balanceOf(seat) != 0 || IERC20(part).balanceOf(seat) != 0) {
            revert SeatNotZero();
        }
    }

    function _ok(bool success) private pure {
        if (!success) revert TokenTransferFailed();
    }
}
