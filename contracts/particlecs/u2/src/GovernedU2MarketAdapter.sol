// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {DeploymentAuthority} from "@agentcapital/u2/DeploymentAuthority.sol";
import {SettlementCustodian} from "@agentcapital/u2/SettlementCustodian.sol";
import {AgentCapitalSwapRouter} from "@agentcapital/u2/AgentCapitalSwapRouter.sol";
import {AgentCapitalMarketHook} from "@agentcapital/u2/AgentCapitalMarketHook.sol";
import {OperationIdentity} from "@agentcapital/u2/OperationIdentity.sol";
import {PoolId, PoolIdLibrary} from "@uniswap/v4-core/src/types/PoolId.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {ExecutionBindingV2} from "@agentcapital/u2/lib/ExecutionBindingV2.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {EngineSwapAuthorization} from "./EngineSwapAuthorization.sol";
import {ECDSA} from "@openzeppelin/contracts/utils/cryptography/ECDSA.sol";

/// @notice ParticleCS governance boundary for an admitted U2 attempt.
contract GovernedU2MarketAdapter is ReentrancyGuard {
    using PoolIdLibrary for PoolKey;

    error Unauthorized();
    error BadAttempt();
    error BadAssociation();
    error BadOperation();
    error BadEngineAuthorization();
    error Expired();
    error InvalidSignerEpoch();
    error AlreadySettled();

    enum Direction {
        BuyRaw,
        SellRaw,
        BuyPart,
        SellPart
    }

    struct Association {
        address seatAccount;
        address operator;
        bool configured;
    }

    address public immutable owner;
    address public immutable governanceAuthority;
    address public activeSigner;
    uint64 public currentEpoch;
    mapping(uint64 => address) public epochSigner;
    mapping(uint64 => uint256) public epochActivatedBlock;
    mapping(uint64 => uint256) public epochRevokedBlock;
    mapping(uint64 => bool) public epochRevoked;
    mapping(address => bool) private _excludedSigner;
    mapping(bytes32 => bytes32) public anchoredBinding;
    DeploymentAuthority public immutable authority;
    mapping(bytes32 => mapping(address => Association)) private _accounts;
    mapping(bytes32 => mapping(uint8 => address)) public accountForSeat;
    mapping(bytes32 => mapping(bytes32 => bool)) public settledKey;

    event BindingAnchored(bytes32 indexed attemptId, bytes32 indexed bindingDigest);
    event SignerRotated(
        uint64 indexed epoch, address indexed oldSigner, address indexed newSigner, uint256 activationBlock
    );
    event EpochRevoked(uint64 indexed epoch, uint256 revocationBlock);
    event SeatAssociated(bytes32 indexed attemptId, uint8 indexed seat, address indexed account, address operator);
    event GovernedOperation(
        bytes32 indexed attemptId,
        address indexed account,
        address indexed operator,
        uint8 seat,
        bytes32 logicalKey,
        bytes32 payloadCommitment,
        bytes32 bindingDigest,
        uint64 ordinal,
        uint256 amountIn,
        uint256 amountOut,
        Direction direction,
        uint64 signerEpoch,
        bytes32 authorizationDigest
    );

    constructor(address owner_, DeploymentAuthority authority_, address governanceAuthority_, address initialSigner) {
        if (
            owner_ == address(0) || address(authority_).code.length == 0 || governanceAuthority_ == address(0)
                || governanceAuthority_ == owner_ || governanceAuthority_ == address(authority_)
        ) revert Unauthorized();
        owner = owner_;
        authority = authority_;
        governanceAuthority = governanceAuthority_;
        _rotate(initialSigner);
    }

    function rotateSigner(address newSigner) external {
        if (msg.sender != governanceAuthority) revert Unauthorized();
        _rotate(newSigner);
    }

    function revokeEpoch(uint64 epoch) external {
        if (msg.sender != governanceAuthority) revert Unauthorized();
        if (epochSigner[epoch] == address(0) || epochRevoked[epoch]) revert InvalidSignerEpoch();
        epochRevoked[epoch] = true;
        epochRevokedBlock[epoch] = block.number;
        emit EpochRevoked(epoch, block.number);
    }

    function _rotate(address newSigner) private {
        if (
            newSigner == address(0) || newSigner.code.length != 0 || newSigner == governanceAuthority
                || newSigner == owner || newSigner == address(authority) || newSigner == address(this)
                || _excludedSigner[newSigner]
        ) revert Unauthorized();
        address oldSigner = activeSigner;
        uint64 epoch = ++currentEpoch;
        activeSigner = newSigner;
        epochSigner[epoch] = newSigner;
        epochActivatedBlock[epoch] = block.number;
        emit SignerRotated(epoch, oldSigner, newSigner, block.number);
    }

    /// @notice Check the original admitted binding, even if U2's live operator was later rotated.
    function anchorBinding(ExecutionBindingV2.Binding calldata binding) external {
        if (msg.sender != owner) revert Unauthorized();
        DeploymentAuthority.Attempt memory a = authority.attempt(binding.attemptId);
        bytes32 digest = ExecutionBindingV2.digest(binding);
        if (
            a.status != DeploymentAuthority.Status.ADMITTED || a.chainId != block.chainid || a.bindingDigest != digest
                || binding.authority != address(authority) || binding.swapOperator != address(this)
                || a.swapOperator != address(this) || binding.shockOperator == governanceAuthority
                || a.shockOperator == governanceAuthority || binding.shockOperator == activeSigner
                || a.shockOperator == activeSigner || anchoredBinding[binding.attemptId] != bytes32(0)
        ) revert BadAttempt();
        _excludedSigner[binding.shockOperator] = true;
        _excludedSigner[a.shockOperator] = true;
        anchoredBinding[binding.attemptId] = digest;
        emit BindingAnchored(binding.attemptId, digest);
    }

    function association(bytes32 attemptId, address account) external view returns (Association memory) {
        return _accounts[attemptId][account];
    }

    /// @notice Owner-authorized binding of one official BasicAccount to one keyless U2 Seat.
    function associate(bytes32 attemptId, bytes32 bindingDigest, uint8 seat, address account, address operator)
        external
    {
        if (
            msg.sender != owner || account.code.length == 0 || operator == address(0) || account == governanceAuthority
                || operator == governanceAuthority || operator == activeSigner
        ) revert Unauthorized();
        DeploymentAuthority.Attempt memory a = authority.attempt(attemptId);
        if (
            a.status != DeploymentAuthority.Status.ADMITTED || a.bindingDigest != bindingDigest
                || anchoredBinding[attemptId] != bindingDigest || a.chainId != block.chainid
                || a.swapOperator != address(this) || seat >= 16
        ) revert BadAttempt();
        address seatAddress = AgentCapitalSwapRouter(a.router).seatAccount(seat);
        if (
            seatAddress == address(0) || seatAddress == account || accountForSeat[attemptId][seat] != address(0)
                || _accounts[attemptId][account].configured
        ) revert BadAssociation();
        _excludedSigner[operator] = true;
        _accounts[attemptId][account] = Association(seatAddress, operator, true);
        accountForSeat[attemptId][seat] = account;
        emit SeatAssociated(attemptId, seat, account, operator);
    }

    function buyRaw(
        bytes32 attemptId,
        bytes32 digest,
        uint64 signerEpoch,
        SettlementCustodian.CustodianOp calldata op,
        bytes calldata engineSignature
    ) external nonReentrant returns (uint256 amountIn, uint256 amountOut) {
        return _execute(Direction.BuyRaw, attemptId, digest, signerEpoch, op, engineSignature);
    }

    function sellRaw(
        bytes32 attemptId,
        bytes32 digest,
        uint64 signerEpoch,
        SettlementCustodian.CustodianOp calldata op,
        bytes calldata engineSignature
    ) external nonReentrant returns (uint256 amountIn, uint256 amountOut) {
        return _execute(Direction.SellRaw, attemptId, digest, signerEpoch, op, engineSignature);
    }

    function buyPart(
        bytes32 attemptId,
        bytes32 digest,
        uint64 signerEpoch,
        SettlementCustodian.CustodianOp calldata op,
        bytes calldata engineSignature
    ) external nonReentrant returns (uint256 amountIn, uint256 amountOut) {
        return _execute(Direction.BuyPart, attemptId, digest, signerEpoch, op, engineSignature);
    }

    function sellPart(
        bytes32 attemptId,
        bytes32 digest,
        uint64 signerEpoch,
        SettlementCustodian.CustodianOp calldata op,
        bytes calldata engineSignature
    ) external nonReentrant returns (uint256 amountIn, uint256 amountOut) {
        return _execute(Direction.SellPart, attemptId, digest, signerEpoch, op, engineSignature);
    }

    function domainSeparator() public view returns (bytes32) {
        return EngineSwapAuthorization.domainSeparator(block.chainid, address(this));
    }

    function engineAuthorizationDigest(
        bytes32 attemptId,
        bytes32 bindingDigest,
        uint64 signerEpoch,
        SettlementCustodian.CustodianOp calldata op,
        address account
    ) public view returns (bytes32) {
        return EngineSwapAuthorization.digest(
            domainSeparator(),
            EngineSwapAuthorization.authorizationHash(attemptId, bindingDigest, account, signerEpoch, op)
        );
    }

    /// @notice Read-only identity derivation using the exact approved U2 library.
    function deriveOperationIdentity(
        bytes32 attemptId,
        PoolKey calldata key,
        uint32 turn,
        uint8 seat,
        uint32 intentIndex,
        bool zeroForOne,
        int256 amountSpecified,
        uint256 minOut
    ) external view returns (bytes32 logicalKey, bytes32 payloadCommitment) {
        DeploymentAuthority.Attempt memory a = authority.attempt(attemptId);
        address seatAccount = AgentCapitalSwapRouter(a.router).seatAccount(seat);
        logicalKey = OperationIdentity.logicalSwapKey(
            block.chainid,
            a.hook,
            AgentCapitalMarketHook(a.hook).matchDomain(),
            AgentCapitalMarketHook(a.hook).scenarioId(),
            turn,
            seat,
            intentIndex
        );
        payloadCommitment = OperationIdentity.swapPayload(
            logicalKey, key.toId(), zeroForOne, amountSpecified, minOut, seatAccount, seatAccount
        );
    }

    function _execute(
        Direction direction,
        bytes32 attemptId,
        bytes32 digest,
        uint64 signerEpoch,
        SettlementCustodian.CustodianOp calldata op,
        bytes calldata engineSignature
    ) private returns (uint256 amountIn, uint256 amountOut) {
        if (block.number > op.deadlineBlock) {
            revert Expired();
        }
        DeploymentAuthority.Attempt memory a = authority.attempt(attemptId);
        if (
            a.status != DeploymentAuthority.Status.ADMITTED || a.bindingDigest != digest
                || anchoredBinding[attemptId] != digest || a.chainId != block.chainid || a.shockOperator == activeSigner
                || a.swapOperator != address(this) || op.swap.key.hooks != AgentCapitalMarketHook(a.hook)
        ) revert BadAttempt();
        Association memory assoc = _accounts[attemptId][msg.sender];
        if (
            !assoc.configured || accountForSeat[attemptId][op.swap.seat] != msg.sender
                || AgentCapitalSwapRouter(a.router).seatAccount(op.swap.seat) != assoc.seatAccount
        ) revert BadAssociation();
        if (!_directionMatches(direction, op, a)) revert BadOperation();
        bytes32 logical = OperationIdentity.logicalSwapKey(
            block.chainid,
            a.hook,
            AgentCapitalMarketHook(a.hook).matchDomain(),
            AgentCapitalMarketHook(a.hook).scenarioId(),
            op.swap.turn,
            op.swap.seat,
            op.swap.intentIndex
        );
        PoolId pool = op.swap.key.toId();
        bytes32 payload = OperationIdentity.swapPayload(
            logical,
            pool,
            op.swap.zeroForOne,
            op.swap.amountSpecified,
            op.swap.minOut,
            assoc.seatAccount,
            assoc.seatAccount
        );
        if (
            op.swap.logicalKey != logical || op.swap.payloadCommitment != payload || op.swap.amountSpecified >= 0
                || op.swap.amountSpecified == type(int256).min
                || op.expectedAmountIn != uint256(-op.swap.amountSpecified)
        ) revert BadOperation();
        if (signerEpoch != currentEpoch || epochRevoked[signerEpoch]) revert InvalidSignerEpoch();
        bytes32 digestAuth = engineAuthorizationDigest(attemptId, digest, signerEpoch, op, msg.sender);
        (address signer, ECDSA.RecoverError err,) = ECDSA.tryRecover(digestAuth, engineSignature);
        if (err != ECDSA.RecoverError.NoError || signer != activeSigner) revert BadEngineAuthorization();
        if (settledKey[attemptId][logical]) revert AlreadySettled();
        (amountIn, amountOut) = authority.executeSwap(attemptId, digest, op);
        settledKey[attemptId][logical] = true;
        emit GovernedOperation(
            attemptId,
            msg.sender,
            assoc.operator,
            op.swap.seat,
            logical,
            payload,
            digest,
            op.ordinal,
            amountIn,
            amountOut,
            direction,
            signerEpoch,
            digestAuth
        );
    }

    function _directionMatches(
        Direction d,
        SettlementCustodian.CustodianOp calldata op,
        DeploymentAuthority.Attempt memory a
    ) private view returns (bool) {
        address c0 = Currency.unwrap(op.swap.key.currency0);
        address c1 = Currency.unwrap(op.swap.key.currency1);
        address gc = Currency.unwrap(AgentCapitalMarketHook(a.hook).gc());
        address resource = d == Direction.BuyRaw || d == Direction.SellRaw
            ? Currency.unwrap(AgentCapitalMarketHook(a.hook).raw())
            : Currency.unwrap(AgentCapitalMarketHook(a.hook).part());
        if (
            address(op.swap.key.hooks) != a.hook || op.swap.key.fee != 0 || op.swap.key.tickSpacing != 1
                || !((c0 == gc && c1 == resource) || (c1 == gc && c0 == resource))
        ) return false;
        bool buy = d == Direction.BuyRaw || d == Direction.BuyPart;
        bool gcIsZero = gc == c0;
        return op.swap.zeroForOne == (buy == gcIsZero);
    }
}
