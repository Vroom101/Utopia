// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AgentCapitalMarketHook} from "./AgentCapitalMarketHook.sol";
import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {SafeERC20} from "@openzeppelin/contracts/token/ERC20/utils/SafeERC20.sol";
import {SafeCast} from "@openzeppelin/contracts/utils/math/SafeCast.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {IUnlockCallback} from "@uniswap/v4-core/src/interfaces/callback/IUnlockCallback.sol";
import {BalanceDelta} from "@uniswap/v4-core/src/types/BalanceDelta.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {SwapParams} from "@uniswap/v4-core/src/types/PoolOperation.sol";
import {OperationIdentity} from "./OperationIdentity.sol";

contract AgentCapitalSwapRouter is IUnlockCallback, ReentrancyGuard {
    using SafeERC20 for IERC20;

    error Unauthorized();
    error SettlementMismatch();
    error RegistryFrozen();
    error RegistryNotFrozen();
    error InvalidSeatAccount();
    error UnregisteredSeat();
    error UnexpectedUnlockCallback();

    event HookBound(AgentCapitalMarketHook indexed hook);
    event SeatRegistered(uint8 indexed seat, address indexed account);
    event SeatRegistryFrozen();

    struct OperationSwap {
        PoolKey key;
        uint32 turn;
        uint8 seat;
        uint32 intentIndex;
        bytes32 logicalKey;
        bytes32 payloadCommitment;
        bool zeroForOne;
        int256 amountSpecified;
        uint256 minOut;
    }

    IPoolManager public immutable poolManager;
    address public immutable controller;
    address public immutable executor;
    AgentCapitalMarketHook public hook;
    mapping(uint8 => address) public seatAccount;
    mapping(address => bool) private _registeredAccount;
    bool public registryFrozen;
    bool private _unlockPending;

    constructor(IPoolManager manager, address executor_) {
        if (executor_ == address(0) || executor_ == msg.sender) revert Unauthorized();
        poolManager = manager;
        controller = msg.sender;
        executor = executor_;
    }

    function bindHook(AgentCapitalMarketHook hook_) external {
        if (msg.sender != controller || address(hook) != address(0)) revert Unauthorized();
        if (address(hook_).code.length == 0 || hook_.router() != address(this) || hook_.poolManager() != poolManager) {
            revert Unauthorized();
        }
        hook = hook_;
        emit HookBound(hook_);
    }

    function registerSeat(uint8 seat, address account) external {
        if (msg.sender != controller) revert Unauthorized();
        if (registryFrozen) revert RegistryFrozen();
        if (
            address(hook) == address(0) || account == address(0) || account == address(this)
                || account == address(poolManager) || account == address(hook) || account == hook.vault()
                || seatAccount[seat] != address(0) || _registeredAccount[account]
        ) revert InvalidSeatAccount();
        seatAccount[seat] = account;
        _registeredAccount[account] = true;
        emit SeatRegistered(seat, account);
    }

    function freezeSeatRegistry() external {
        if (msg.sender != controller) revert Unauthorized();
        if (registryFrozen) revert RegistryFrozen();
        registryFrozen = true;
        emit SeatRegistryFrozen();
    }

    function executeSwap(OperationSwap calldata operation)
        external
        nonReentrant
        returns (uint256 amountIn, uint256 amountOut)
    {
        if (msg.sender != executor) revert Unauthorized();
        if (!registryFrozen) revert RegistryNotFrozen();
        address account = seatAccount[operation.seat];
        if (account == address(0)) revert UnregisteredSeat();
        // Normalize zero before PoolManager can substitute its own SwapAmountCannotBeZero error.
        if (
            operation.amountSpecified == 0 || operation.amountSpecified == type(int256).min
                || address(hook) == address(0) || address(operation.key.hooks) != address(hook)
        ) revert AgentCapitalMarketHook.PARAMS();
        OperationIdentity.SwapIdentity memory identity = OperationIdentity.SwapIdentity(
            operation.logicalKey,
            operation.payloadCommitment,
            operation.turn,
            operation.seat,
            operation.intentIndex,
            operation.minOut,
            account
        );
        _unlockPending = true;
        return abi.decode(
            poolManager.unlock(abi.encode(operation.key, operation.zeroForOne, operation.amountSpecified, identity)),
            (uint256, uint256)
        );
    }

    function unlockCallback(bytes calldata data) external returns (bytes memory) {
        if (msg.sender != address(poolManager)) revert Unauthorized();
        if (!_unlockPending) revert UnexpectedUnlockCallback();
        _unlockPending = false;
        (PoolKey memory key, bool zeroForOne, int256 specified, OperationIdentity.SwapIdentity memory identity) =
            abi.decode(data, (PoolKey, bool, int256, OperationIdentity.SwapIdentity));
        BalanceDelta delta = poolManager.swap(key, SwapParams(zeroForOne, specified, 0), abi.encode(identity));

        (int128 debt, int128 credit, Currency input, Currency output) = zeroForOne
            ? (delta.amount0(), delta.amount1(), key.currency0, key.currency1)
            : (delta.amount1(), delta.amount0(), key.currency1, key.currency0);
        if (debt >= 0 || credit <= 0) revert SettlementMismatch();
        uint256 amountIn = SafeCast.toUint256(-int256(debt));
        uint256 amountOut = SafeCast.toUint256(int256(credit));
        poolManager.sync(input);
        // The frozen Seat registry supplies both ends of the settlement.
        // forge-lint: disable-next-line(arbitrary-send-erc20)
        IERC20(Currency.unwrap(input)).safeTransferFrom(identity.account, address(poolManager), amountIn);
        if (poolManager.settle() != amountIn) revert SettlementMismatch();
        poolManager.take(output, identity.account, amountOut);
        return abi.encode(amountIn, amountOut);
    }
}
