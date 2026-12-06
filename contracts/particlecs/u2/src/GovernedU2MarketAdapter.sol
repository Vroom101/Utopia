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
import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";
import {ECDSA} from "@openzeppelin/contracts/utils/cryptography/ECDSA.sol";
import {MessageHashUtils} from "@openzeppelin/contracts/utils/cryptography/MessageHashUtils.sol";

/// @notice ParticleCS governance boundary for an admitted U2 attempt.
/// @dev Engine ECDSA authorization here is TEST-ONLY pending Person A's
/// production authorization agreement. The BasicAccount is an independent,
/// mandatory second authorization boundary: execution must arrive from the
/// Account associated to the operation's Seat.
contract GovernedU2MarketAdapter {
    using PoolIdLibrary for PoolKey;
    using MessageHashUtils for bytes32;

    error Unauthorized();
    error BadAttempt();
    error BadAssociation();
    error BadOperation();
    error BadEngineAuthorization();
    error Expired();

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
    address public immutable engineTestSigner;
    DeploymentAuthority public immutable authority;
    mapping(bytes32 => mapping(address => Association)) private _accounts;
    mapping(bytes32 => mapping(uint8 => address)) public accountForSeat;
    mapping(bytes32 => mapping(bytes32 => bool)) public operationUsed;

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
        Direction direction
    );

    constructor(address owner_, DeploymentAuthority authority_, address engineTestSigner_) {
        if (owner_ == address(0) || address(authority_).code.length == 0 || engineTestSigner_ == address(0)) {
            revert Unauthorized();
        }
        owner = owner_;
        authority = authority_;
        engineTestSigner = engineTestSigner_;
    }

    function association(bytes32 attemptId, address account) external view returns (Association memory) {
        return _accounts[attemptId][account];
    }

    /// @notice Owner-authorized binding of one official BasicAccount to one keyless U2 Seat.
    function associate(bytes32 attemptId, bytes32 bindingDigest, uint8 seat, address account, address operator)
        external
    {
        if (msg.sender != owner || account == address(0) || operator == address(0)) revert Unauthorized();
        DeploymentAuthority.Attempt memory a = authority.attempt(attemptId);
        if (
            a.status != DeploymentAuthority.Status.ADMITTED || a.bindingDigest != bindingDigest
                || a.swapOperator != address(this) || seat >= 16
        ) revert BadAttempt();
        address seatAddress = AgentCapitalSwapRouter(a.router).seatAccount(seat);
        if (
            seatAddress == address(0) || seatAddress == account || accountForSeat[attemptId][seat] != address(0)
                || _accounts[attemptId][account].configured
        ) revert BadAssociation();
        _accounts[attemptId][account] = Association(seatAddress, operator, true);
        accountForSeat[attemptId][seat] = account;
        emit SeatAssociated(attemptId, seat, account, operator);
    }

    function buyRaw(
        bytes32 attemptId,
        bytes32 digest,
        SettlementCustodian.CustodianOp calldata op,
        uint64 validUntilBlock,
        bytes calldata engineSig
    ) external returns (uint256 amountIn, uint256 amountOut) {
        return _execute(Direction.BuyRaw, attemptId, digest, op, validUntilBlock, engineSig);
    }

    function sellRaw(
        bytes32 attemptId,
        bytes32 digest,
        SettlementCustodian.CustodianOp calldata op,
        uint64 validUntilBlock,
        bytes calldata engineSig
    ) external returns (uint256 amountIn, uint256 amountOut) {
        return _execute(Direction.SellRaw, attemptId, digest, op, validUntilBlock, engineSig);
    }

    function buyPart(
        bytes32 attemptId,
        bytes32 digest,
        SettlementCustodian.CustodianOp calldata op,
        uint64 validUntilBlock,
        bytes calldata engineSig
    ) external returns (uint256 amountIn, uint256 amountOut) {
        return _execute(Direction.BuyPart, attemptId, digest, op, validUntilBlock, engineSig);
    }

    function sellPart(
        bytes32 attemptId,
        bytes32 digest,
        SettlementCustodian.CustodianOp calldata op,
        uint64 validUntilBlock,
        bytes calldata engineSig
    ) external returns (uint256 amountIn, uint256 amountOut) {
        return _execute(Direction.SellPart, attemptId, digest, op, validUntilBlock, engineSig);
    }

    function engineAuthorizationMessage(
        Direction direction,
        bytes32 attemptId,
        bytes32 digest,
        SettlementCustodian.CustodianOp calldata op,
        address account,
        uint64 validUntilBlock
    ) external view returns (bytes32) {
        return _authorizationMessage(direction, attemptId, digest, op, account, validUntilBlock);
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
        SettlementCustodian.CustodianOp calldata op,
        uint64 validUntilBlock,
        bytes calldata engineSig
    ) private returns (uint256 amountIn, uint256 amountOut) {
        if (block.number > validUntilBlock || block.number > op.deadlineBlock) {
            revert Expired();
        }
        DeploymentAuthority.Attempt memory a = authority.attempt(attemptId);
        if (
            a.status != DeploymentAuthority.Status.ADMITTED || a.bindingDigest != digest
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
                || op.expectedAmountIn != uint256(-op.swap.amountSpecified)
        ) revert BadOperation();
        bytes32 digestAuth = _authorizationMessage(direction, attemptId, digest, op, msg.sender, validUntilBlock)
            .toEthSignedMessageHash();
        if (ECDSA.recover(digestAuth, engineSig) != engineTestSigner) revert BadEngineAuthorization();
        if (operationUsed[attemptId][logical]) revert BadOperation();
        operationUsed[attemptId][logical] = true;
        (amountIn, amountOut) = authority.executeSwap(attemptId, digest, op);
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
            direction
        );
    }

    function _authorizationMessage(
        Direction direction,
        bytes32 attemptId,
        bytes32 digest,
        SettlementCustodian.CustodianOp calldata op,
        address account,
        uint64 validUntilBlock
    ) private view returns (bytes32) {
        // Exact signing preimage: keccak256(abi.encode(domain, chainid, adapter,
        // attemptId, bindingDigest, account, account's Seat, keccak256(abi.encode(CustodianOp)),
        // validUntilBlock, direction)); sign the returned body as an Ethereum
        // Signed Message. The personal-sign digest is what ECDSA.recover checks.
        bytes32 body = keccak256(
            abi.encode(
                "AgentCapitalGovernedU2OperationTestOnlyV1",
                block.chainid,
                address(this),
                attemptId,
                digest,
                account,
                op.swap.seat,
                keccak256(abi.encode(op)),
                validUntilBlock,
                uint8(direction)
            )
        );
        return body;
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
