// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {BaseHook} from "@openzeppelin/uniswap-hooks/src/base/BaseHook.sol";
import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {MerkleProof} from "@openzeppelin/contracts/utils/cryptography/MerkleProof.sol";
import {SafeERC20} from "@openzeppelin/contracts/token/ERC20/utils/SafeERC20.sol";
import {SafeCast as OZSafeCast} from "@openzeppelin/contracts/utils/math/SafeCast.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {IUnlockCallback} from "@uniswap/v4-core/src/interfaces/callback/IUnlockCallback.sol";
import {Hooks} from "@uniswap/v4-core/src/libraries/Hooks.sol";
import {SafeCast} from "@uniswap/v4-core/src/libraries/SafeCast.sol";
import {TransientStateLibrary} from "@uniswap/v4-core/src/libraries/TransientStateLibrary.sol";
import {BeforeSwapDelta, toBeforeSwapDelta} from "@uniswap/v4-core/src/types/BeforeSwapDelta.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {PoolId} from "@uniswap/v4-core/src/types/PoolId.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {ModifyLiquidityParams, SwapParams} from "@uniswap/v4-core/src/types/PoolOperation.sol";
import {OperationIdentity} from "./OperationIdentity.sol";

interface ISeatRegistry {
    function seatAccount(uint8 seat) external view returns (address);
}

contract AgentCapitalMarketHook is BaseHook, IUnlockCallback, ReentrancyGuard {
    using SafeCast for uint256;
    using SafeERC20 for IERC20;

    error PARAMS();
    error QTY_CAP();
    error INPUT_CAP();
    error ZERO_OUTPUT();
    error OUTPUT_QTY_CAP();
    error RESERVE_BOUND();
    error SLIPPAGE();

    error Unauthorized();
    error ConcentratedLiquidityDisabled();
    error AlreadySeeded();
    error SettlementMismatch();
    error DuplicateShock();
    error InvalidShockProof();
    error InvalidOperationIdentity();
    error OperationAlreadyConsumed();
    error UnlockInProgress();
    error UnexpectedUnlockCallback();

    enum UnlockAction {
        Seed,
        Inject,
        Drain
    }

    struct Reserves {
        uint256 qty;
        uint256 mgc;
    }

    struct Limits {
        uint256 minQty;
        uint256 maxQty;
        uint256 minMgc;
        uint256 maxMgc;
        uint256 qtyCap;
        uint256 inputCap;
    }

    struct Fill {
        uint256 amountIn;
        uint256 amountOut;
        Reserves next;
    }

    event CustomSwap(PoolId indexed pool, bool buy, uint256 amountIn, uint256 amountOut, uint256 qty, uint256 mgc);
    event OperationSettled(
        bytes32 indexed logicalKey,
        bytes32 indexed payloadCommitment,
        uint32 indexed turn,
        uint8 seat,
        uint32 intentIndex,
        uint256 amountIn,
        uint256 amountOut
    );
    event ShockApplied(
        PoolId indexed poolId,
        bytes32 indexed logicalKey,
        bytes32 indexed payloadCommitment,
        uint32 turn,
        bool inject,
        uint256 magnitudePercent,
        uint256 requestedQty,
        uint256 realizedQty,
        uint256 previousQty,
        uint256 newQty
    );

    // crates/economy-engine/src/shock.rs:34 and docs/normative/B04_P20_RULESET_SPEC.md:58.
    uint256 private constant MIN_DRAIN_RESERVE_QTY = 2_000;
    uint256 private constant RAW_MAX_QTY = 16_000;
    address public immutable controller;
    address public immutable router;
    address public immutable shockController;
    address public immutable vault;
    bytes32 public immutable matchDomain;
    bytes32 public immutable scenarioId;
    bytes32 public immutable shockScheduleRoot;
    Currency public immutable gc;
    Currency public immutable raw;
    Currency public immutable part;
    mapping(PoolId => bool) private _initialized;
    mapping(PoolId => Reserves) public reserves;
    // One mapping holds every consumed logical key. Swap and shock keys use distinct typehashes.
    mapping(bytes32 => bool) public consumed;
    bool private _unlockPending;

    constructor(
        IPoolManager manager,
        address router_,
        Currency gc_,
        Currency raw_,
        Currency part_,
        address shockController_,
        address vault_,
        bytes32 matchDomain_,
        bytes32 scenarioId_,
        bytes32 shockScheduleRoot_
    ) BaseHook(manager) {
        if (scenarioId_ == bytes32(0) || shockScheduleRoot_ == bytes32(0)) revert PARAMS();
        if (
            router_ == address(0) || gc_.isAddressZero() || raw_.isAddressZero() || part_.isAddressZero() || gc_ == raw_
                || gc_ == part_ || raw_ == part_
        ) revert PARAMS();
        if (
            shockController_ == address(0) || shockController_ == msg.sender || shockController_ == router_
                || shockController_ == vault_ || shockController_ == address(this) || vault_ == address(0)
                || vault_ == address(manager) || vault_ == address(this) || vault_ == router_
        ) revert PARAMS();
        controller = msg.sender;
        router = router_;
        shockController = shockController_;
        vault = vault_;
        matchDomain = matchDomain_;
        scenarioId = scenarioId_;
        shockScheduleRoot = shockScheduleRoot_;
        gc = gc_;
        raw = raw_;
        part = part_;
    }

    function getHookPermissions() public pure override returns (Hooks.Permissions memory permissions) {
        permissions.beforeInitialize = true;
        permissions.beforeAddLiquidity = true;
        permissions.beforeRemoveLiquidity = true;
        permissions.beforeSwap = true;
        permissions.beforeSwapReturnDelta = true;
    }

    function _beforeInitialize(address sender, PoolKey calldata key, uint160)
        internal
        override
        nonReentrant
        returns (bytes4)
    {
        if (sender != controller) revert Unauthorized();
        _limits(key);
        _initialized[key.toId()] = true;
        return this.beforeInitialize.selector;
    }

    function _beforeAddLiquidity(address sender, PoolKey calldata, ModifyLiquidityParams calldata, bytes calldata)
        internal
        view
        override
        returns (bytes4)
    {
        if (sender != controller) revert Unauthorized();
        revert ConcentratedLiquidityDisabled();
    }

    function _beforeRemoveLiquidity(address sender, PoolKey calldata, ModifyLiquidityParams calldata, bytes calldata)
        internal
        view
        override
        returns (bytes4)
    {
        if (sender != controller) revert Unauthorized();
        revert ConcentratedLiquidityDisabled();
    }

    function seed(PoolKey calldata key, uint256 qty, uint256 mgc) external nonReentrant {
        if (msg.sender != controller) revert Unauthorized();
        if (TransientStateLibrary.isUnlocked(poolManager)) revert UnlockInProgress();
        PoolId id = key.toId();
        if (!_initialized[id]) revert PARAMS();
        if (reserves[id].qty != 0) revert AlreadySeeded();

        if (qty == 0 || mgc == 0) revert PARAMS();
        // Native bounds apply to the post-swap reserves (crates/economy-engine/src/actions.rs:95-100).
        Reserves memory initial = Reserves(qty, mgc);
        reserves[id] = initial;
        _unlock(UnlockAction.Seed, _resource(key), qty, mgc);
    }

    function applyRawShock(
        PoolKey calldata key,
        uint32 turn,
        bool inject,
        uint256 magnitudePercent,
        bytes32[] calldata proof
    ) external nonReentrant {
        if (msg.sender != shockController) revert Unauthorized();
        if (TransientStateLibrary.isUnlocked(poolManager)) revert UnlockInProgress();
        PoolId id = key.toId();
        Reserves storage book = reserves[id];
        uint256 previous = book.qty;
        if (previous == 0 || !(_resource(key) == raw) || magnitudePercent < 5 || magnitudePercent > 10) {
            revert PARAMS();
        }
        // The proof is checked before anything is consumed. The leaf is derived here, never supplied.
        if (!MerkleProof.verifyCalldata(
                proof,
                shockScheduleRoot,
                OperationIdentity.shockLeaf(
                    block.chainid, matchDomain, scenarioId, turn, Currency.unwrap(raw), inject, magnitudePercent
                )
            )) revert InvalidShockProof();
        bytes32 logicalKey =
            OperationIdentity.logicalShockKey(block.chainid, address(this), matchDomain, scenarioId, turn, id);
        if (consumed[logicalKey]) revert DuplicateShock();
        consumed[logicalKey] = true;

        uint256 requested = previous * magnitudePercent / 100;
        uint256 available = inject
            ? (previous < RAW_MAX_QTY ? RAW_MAX_QTY - previous : 0)
            : (previous > MIN_DRAIN_RESERVE_QTY ? previous - MIN_DRAIN_RESERVE_QTY : 0);
        uint256 realized = requested < available ? requested : available;
        uint256 next = inject ? previous + realized : previous - realized;
        book.qty = next;
        emit ShockApplied(
            id,
            logicalKey,
            OperationIdentity.shockPayload(logicalKey, inject, magnitudePercent),
            turn,
            inject,
            magnitudePercent,
            requested,
            realized,
            previous,
            next
        );
        if (realized != 0) _unlock(inject ? UnlockAction.Inject : UnlockAction.Drain, raw, realized, 0);
    }

    function _unlock(UnlockAction action, Currency resource, uint256 qty, uint256 mgc) private {
        _unlockPending = true;
        if (poolManager.unlock(abi.encode(action, resource, qty, mgc)).length != 0) revert SettlementMismatch();
    }

    function unlockCallback(bytes calldata data) external onlyPoolManager returns (bytes memory) {
        if (!_unlockPending) revert UnexpectedUnlockCallback();
        _unlockPending = false;
        (UnlockAction action, Currency resource, uint256 qty, uint256 mgc) =
            abi.decode(data, (UnlockAction, Currency, uint256, uint256));
        if (action == UnlockAction.Seed) {
            _deposit(resource, controller, qty);
            _deposit(gc, controller, mgc);
        } else if (action == UnlockAction.Inject) {
            _deposit(raw, vault, qty);
        } else {
            poolManager.burn(address(this), raw.toId(), qty);
            poolManager.take(raw, vault, qty);
        }
        return "";
    }

    function _deposit(Currency currency, address from, uint256 amount) private {
        poolManager.sync(currency);
        // The unlock callback supplies the immutable controller or vault as the payer.
        // forge-lint: disable-next-line(arbitrary-send-erc20)
        IERC20(Currency.unwrap(currency)).safeTransferFrom(from, address(poolManager), amount);
        if (poolManager.settle() != amount) revert SettlementMismatch();
        poolManager.mint(address(this), currency.toId(), amount);
    }

    function _beforeSwap(address sender, PoolKey calldata key, SwapParams calldata params, bytes calldata hookData)
        internal
        override
        returns (bytes4, BeforeSwapDelta, uint24)
    {
        if (sender != router) revert Unauthorized();
        if (hookData.length != 7 * 32) revert InvalidOperationIdentity();
        OperationIdentity.SwapIdentity memory identity = abi.decode(hookData, (OperationIdentity.SwapIdentity));
        PoolId id = key.toId();
        _consumeSwap(id, params, identity);
        Reserves memory previous = reserves[id];
        if (previous.qty == 0) revert PARAMS();

        bool buy = (key.currency0 == gc) == params.zeroForOne;
        Fill memory fill = _fill(_limits(key), previous, buy, params.amountSpecified, identity.minOut);

        reserves[id] = fill.next;
        emit CustomSwap(id, buy, fill.amountIn, fill.amountOut, fill.next.qty, fill.next.mgc);
        emit OperationSettled(
            identity.logicalKey,
            identity.payloadCommitment,
            identity.turn,
            identity.seat,
            identity.intentIndex,
            fill.amountIn,
            fill.amountOut
        );
        // The return delta offsets the hook's debt from minting and credit from burning.
        poolManager.mint(address(this), (params.zeroForOne ? key.currency0 : key.currency1).toId(), fill.amountIn);
        poolManager.burn(address(this), (params.zeroForOne ? key.currency1 : key.currency0).toId(), fill.amountOut);

        int128 inputDelta = fill.amountIn.toInt128();
        int128 outputDelta = -fill.amountOut.toInt128();
        // The specified leg cancels amountSpecified, leaving the core curve with zero to execute.
        BeforeSwapDelta delta = params.amountSpecified < 0
            ? toBeforeSwapDelta(inputDelta, outputDelta)
            : toBeforeSwapDelta(outputDelta, inputDelta);
        return (this.beforeSwap.selector, delta, 0);
    }

    function _consumeSwap(PoolId pool, SwapParams calldata params, OperationIdentity.SwapIdentity memory identity)
        private
    {
        if (params.amountSpecified == type(int256).min) revert PARAMS();
        // Payer and recipient are the same frozen registry account. Both commitments are recomputed
        // from this contract's own context and the parameters the manager actually forwarded.
        bytes32 logicalKey = OperationIdentity.logicalSwapKey(
            block.chainid, address(this), matchDomain, scenarioId, identity.turn, identity.seat, identity.intentIndex
        );
        if (
            identity.account == address(0) || identity.account != ISeatRegistry(router).seatAccount(identity.seat)
                || identity.logicalKey != logicalKey
                || identity.payloadCommitment
                    != OperationIdentity.swapPayload(
                        logicalKey,
                        pool,
                        params.zeroForOne,
                        params.amountSpecified,
                        identity.minOut,
                        identity.account,
                        identity.account
                    )
        ) revert InvalidOperationIdentity();
        if (consumed[logicalKey]) revert OperationAlreadyConsumed();
        consumed[logicalKey] = true;
    }

    function _fill(Limits memory limits, Reserves memory previous, bool buy, int256 specified, uint256 minOut)
        private
        pure
        returns (Fill memory fill)
    {
        // Keep quote intermediates at Rust's checked u128 width.
        // crates/economy-engine/src/actions.rs:58-104 and crates/native-agent/src/wave3/amm.rs:94-105.
        uint256 amountIn;
        uint256 amountOut;
        if (specified < 0) {
            amountIn = OZSafeCast.toUint256(-specified);
            if (buy && amountIn > limits.inputCap) revert INPUT_CAP();
            if (!buy && amountIn > limits.qtyCap) revert QTY_CAP();
            (uint256 reserveIn, uint256 reserveOut) = buy ? (previous.mgc, previous.qty) : (previous.qty, previous.mgc);
            uint128 effective = OZSafeCast.toUint128(amountIn) * 997;
            uint128 denominator = OZSafeCast.toUint128(reserveIn) * 1000 + effective;
            amountOut = (effective * OZSafeCast.toUint128(reserveOut)) / denominator;
            if (amountOut == 0) revert ZERO_OUTPUT();
            if (buy && amountOut > limits.qtyCap) revert OUTPUT_QTY_CAP();
        } else {
            amountOut = OZSafeCast.toUint256(specified);
            if (!buy || amountOut == 0 || amountOut >= previous.qty) revert PARAMS();
            if (amountOut > limits.qtyCap) revert OUTPUT_QTY_CAP();
            uint128 numerator = 1000 * OZSafeCast.toUint128(previous.mgc) * OZSafeCast.toUint128(amountOut);
            uint128 denominator = 997 * OZSafeCast.toUint128(previous.qty - amountOut);
            amountIn = (uint256(numerator) - 1) / denominator + 1;
            if (amountIn > limits.inputCap) revert INPUT_CAP();
        }

        Reserves memory next = buy
            ? Reserves(previous.qty - amountOut, previous.mgc + amountIn)
            : Reserves(previous.qty + amountIn, previous.mgc - amountOut);
        _checkBounds(limits, next);
        if (specified < 0 && amountOut < minOut) revert SLIPPAGE();
        return Fill(amountIn, amountOut, next);
    }

    function _resource(PoolKey calldata key) private view returns (Currency) {
        if (key.currency0 == gc) return key.currency1;
        if (key.currency1 == gc) return key.currency0;
        revert PARAMS();
    }

    function _limits(PoolKey calldata key) private view returns (Limits memory) {
        if (address(key.hooks) != address(this) || key.fee != 0 || key.tickSpacing != 1) revert PARAMS();
        Currency resource = _resource(key);
        // docs/integrations/uniswap/NATIVE_AMM_SPECIFICATION.md:5-16.
        if (resource == raw) return Limits(1_000, RAW_MAX_QTY, 10_000_000, 160_000_000, 80, 1_000_000);
        if (resource == part) return Limits(375, 6_000, 10_800_000, 172_800_000, 40, 2_000_000);
        revert PARAMS();
    }

    function _checkBounds(Limits memory limits, Reserves memory value) private pure {
        if (
            value.qty < limits.minQty || value.qty > limits.maxQty || value.mgc < limits.minMgc
                || value.mgc > limits.maxMgc
        ) revert RESERVE_BOUND();
    }
}
