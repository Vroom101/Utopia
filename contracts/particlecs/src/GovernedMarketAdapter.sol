// SPDX-License-Identifier: MIT
pragma solidity ^0.8.30;

import {LocalMarketFixture} from "./LocalMarketFixture.sol";

/// @dev Local governance adapter fixture. The production U2 adapter must call the
/// admitted DeploymentAuthority and preserve its CustodianOp and operation identity.
contract GovernedMarketAdapter {
    error Unauthorized();
    error InvalidAssociation();
    error InvalidEngineAuthorization();
    error Expired();
    error BadOrdinal();
    error ReplayedOperation();
    error BadAmount();
    error Slippage();

    bytes32 private constant DOMAIN_TYPEHASH =
        keccak256("EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)");
    bytes32 private constant NAME_HASH = keccak256("AgentCapitalGovernedMarketAdapter");
    bytes32 private constant VERSION_HASH = keccak256("1");
    bytes32 private constant OPERATION_TYPEHASH = keccak256(
        "MarketOperation(address account,bytes32 attemptId,bytes32 bindingDigest,uint8 seatId,bytes4 operation,bytes32 logicalOperationKey,uint256 amountIn,uint256 minimumOut,uint64 ordinal,uint64 deadlineBlock)"
    );
    uint256 private constant SECP256K1_HALF_N = 0x7fffffffffffffffffffffffffffffff5d576e7357a4501ddfe92f46681b20a0;

    struct Association {
        address account;
        address seatAddress;
        bytes32 bindingDigest;
        uint8 seatId;
        bool active;
    }

    address public immutable administrator;
    address public immutable engineSigner;
    LocalMarketFixture public immutable market;
    mapping(bytes32 attemptId => mapping(address account => Association)) public association;
    mapping(bytes32 attemptId => mapping(uint8 seatId => address account)) public seatAccount;
    mapping(bytes32 attemptId => mapping(bytes32 logicalOperationKey => bool used)) public operationUsed;
    mapping(bytes32 attemptId => uint64 ordinal) public lastOrdinal;

    event SeatAccountAssociated(
        bytes32 indexed attemptId,
        uint8 indexed seatId,
        address indexed account,
        address seatAddress,
        bytes32 bindingDigest
    );
    event AgentAuthorizationRevoked(bytes32 indexed attemptId, address indexed account);
    event MarketOperationSettled(
        bytes32 indexed attemptId,
        bytes32 indexed logicalOperationKey,
        address indexed account,
        uint8 seatId,
        bytes4 operation,
        uint256 amountIn,
        uint256 amountOut,
        uint64 ordinal
    );

    constructor(address administrator_, address engineSigner_, LocalMarketFixture market_) {
        if (administrator_ == address(0) || engineSigner_ == address(0) || address(market_) == address(0)) {
            revert Unauthorized();
        }
        administrator = administrator_;
        engineSigner = engineSigner_;
        market = market_;
    }

    function associateAccount(
        bytes32 attemptId,
        bytes32 bindingDigest,
        uint8 seatId,
        address account,
        address seatAddress
    ) external {
        if (msg.sender != administrator) revert Unauthorized();
        if (
            attemptId == bytes32(0) || bindingDigest == bytes32(0) || seatId >= 6 || account == address(0)
                || seatAddress == address(0)
        ) {
            revert InvalidAssociation();
        }
        if (association[attemptId][account].account != address(0) || seatAccount[attemptId][seatId] != address(0)) {
            revert InvalidAssociation();
        }
        association[attemptId][account] = Association(account, seatAddress, bindingDigest, seatId, true);
        seatAccount[attemptId][seatId] = account;
        emit SeatAccountAssociated(attemptId, seatId, account, seatAddress, bindingDigest);
    }

    function revokeAgent(bytes32 attemptId, address account) external {
        if (msg.sender != administrator) revert Unauthorized();
        Association storage item = association[attemptId][account];
        if (item.account == address(0)) revert InvalidAssociation();
        item.active = false;
        emit AgentAuthorizationRevoked(attemptId, account);
    }

    function buyRaw(
        bytes32 attemptId,
        bytes32 bindingDigest,
        bytes32 logicalOperationKey,
        uint256 amountIn,
        uint256 minimumOut,
        uint64 ordinal,
        uint64 deadlineBlock,
        bytes calldata engineSignature
    ) external returns (uint256 amountOut) {
        return _execute(
            attemptId,
            bindingDigest,
            logicalOperationKey,
            amountIn,
            minimumOut,
            ordinal,
            deadlineBlock,
            engineSignature,
            this.buyRaw.selector
        );
    }

    function sellRaw(
        bytes32 attemptId,
        bytes32 bindingDigest,
        bytes32 logicalOperationKey,
        uint256 amountIn,
        uint256 minimumOut,
        uint64 ordinal,
        uint64 deadlineBlock,
        bytes calldata engineSignature
    ) external returns (uint256 amountOut) {
        return _execute(
            attemptId,
            bindingDigest,
            logicalOperationKey,
            amountIn,
            minimumOut,
            ordinal,
            deadlineBlock,
            engineSignature,
            this.sellRaw.selector
        );
    }

    function buyPart(
        bytes32 attemptId,
        bytes32 bindingDigest,
        bytes32 logicalOperationKey,
        uint256 amountIn,
        uint256 minimumOut,
        uint64 ordinal,
        uint64 deadlineBlock,
        bytes calldata engineSignature
    ) external returns (uint256 amountOut) {
        return _execute(
            attemptId,
            bindingDigest,
            logicalOperationKey,
            amountIn,
            minimumOut,
            ordinal,
            deadlineBlock,
            engineSignature,
            this.buyPart.selector
        );
    }

    function sellPart(
        bytes32 attemptId,
        bytes32 bindingDigest,
        bytes32 logicalOperationKey,
        uint256 amountIn,
        uint256 minimumOut,
        uint64 ordinal,
        uint64 deadlineBlock,
        bytes calldata engineSignature
    ) external returns (uint256 amountOut) {
        return _execute(
            attemptId,
            bindingDigest,
            logicalOperationKey,
            amountIn,
            minimumOut,
            ordinal,
            deadlineBlock,
            engineSignature,
            this.sellPart.selector
        );
    }

    function _execute(
        bytes32 attemptId,
        bytes32 bindingDigest,
        bytes32 logicalOperationKey,
        uint256 amountIn,
        uint256 minimumOut,
        uint64 ordinal,
        uint64 deadlineBlock,
        bytes calldata engineSignature,
        bytes4 operation
    ) private returns (uint256 amountOut) {
        Association storage item = association[attemptId][msg.sender];
        if (!item.active || item.account != msg.sender || item.bindingDigest != bindingDigest) {
            revert InvalidAssociation();
        }
        if (logicalOperationKey == bytes32(0) || amountIn == 0 || minimumOut == 0) revert BadAmount();
        if (block.number > deadlineBlock) revert Expired();
        if (ordinal != lastOrdinal[attemptId] + 1) revert BadOrdinal();
        if (operationUsed[attemptId][logicalOperationKey]) revert ReplayedOperation();
        bytes32 digest = _typedDigest(
            item, attemptId, bindingDigest, logicalOperationKey, amountIn, minimumOut, ordinal, deadlineBlock, operation
        );
        if (_recover(digest, engineSignature) != engineSigner) revert InvalidEngineAuthorization();

        // Consume before the external call; a revert rolls this write back atomically.
        operationUsed[attemptId][logicalOperationKey] = true;
        lastOrdinal[attemptId] = ordinal;
        if (operation == this.buyRaw.selector) amountOut = market.buyRaw(msg.sender, amountIn, minimumOut);
        else if (operation == this.sellRaw.selector) amountOut = market.sellRaw(msg.sender, amountIn, minimumOut);
        else if (operation == this.buyPart.selector) amountOut = market.buyPart(msg.sender, amountIn, minimumOut);
        else if (operation == this.sellPart.selector) amountOut = market.sellPart(msg.sender, amountIn, minimumOut);
        else revert Unauthorized();
        if (amountOut < minimumOut) revert Slippage();
        emit MarketOperationSettled(
            attemptId, logicalOperationKey, msg.sender, item.seatId, operation, amountIn, amountOut, ordinal
        );
    }

    function operationDigest(
        bytes32 attemptId,
        address account,
        bytes32 bindingDigest,
        bytes32 logicalOperationKey,
        uint256 amountIn,
        uint256 minimumOut,
        uint64 ordinal,
        uint64 deadlineBlock,
        bytes4 operation
    ) external view returns (bytes32) {
        Association storage item = association[attemptId][account];
        if (!item.active || item.account == address(0) || item.bindingDigest != bindingDigest) {
            revert InvalidAssociation();
        }
        return _typedDigest(
            item, attemptId, bindingDigest, logicalOperationKey, amountIn, minimumOut, ordinal, deadlineBlock, operation
        );
    }

    function _typedDigest(
        Association storage item,
        bytes32 attemptId,
        bytes32 bindingDigest,
        bytes32 logicalOperationKey,
        uint256 amountIn,
        uint256 minimumOut,
        uint64 ordinal,
        uint64 deadlineBlock,
        bytes4 operation
    ) private view returns (bytes32) {
        bytes32 domain = keccak256(abi.encode(DOMAIN_TYPEHASH, NAME_HASH, VERSION_HASH, block.chainid, address(this)));
        bytes32 body = keccak256(
            abi.encode(
                OPERATION_TYPEHASH,
                item.account,
                attemptId,
                bindingDigest,
                item.seatId,
                operation,
                logicalOperationKey,
                amountIn,
                minimumOut,
                ordinal,
                deadlineBlock
            )
        );
        return keccak256(abi.encodePacked("\x19\x01", domain, body));
    }

    function _recover(bytes32 digest, bytes calldata signature) private pure returns (address signer) {
        if (signature.length != 65) return address(0);
        bytes32 r;
        bytes32 s;
        uint8 v;
        assembly ("memory-safe") {
            r := calldataload(signature.offset)
            s := calldataload(add(signature.offset, 32))
            v := byte(0, calldataload(add(signature.offset, 64)))
        }
        if (uint256(s) > SECP256K1_HALF_N || (v != 27 && v != 28)) return address(0);
        signer = ecrecover(digest, v, r, s);
    }
}
