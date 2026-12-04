// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {PoolId} from "@uniswap/v4-core/src/types/PoolId.sol";

/// @notice Two-level operation identity.
/// The logical key names a slot and is consumed once on success. The payload commitment binds the
/// economic request that filled the slot and is emitted as a receipt. See OPERATION_IDENTITY.md.
library OperationIdentity {
    uint8 internal constant OP_SWAP = 1;
    uint8 internal constant OP_SHOCK = 2;

    bytes32 internal constant LOGICAL_TYPEHASH = keccak256(
        "AgentCapitalLogicalOperationV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,uint8 seat,uint32 intentIndex,uint8 opType)"
    );
    bytes32 internal constant PAYLOAD_TYPEHASH_SWAP = keccak256(
        "AgentCapitalSwapPayloadV1(bytes32 logicalKey,bytes32 poolId,bool zeroForOne,int256 amountSpecified,uint256 minOut,address payer,address recipient)"
    );
    bytes32 internal constant LOGICAL_SHOCK_TYPEHASH = keccak256(
        "AgentCapitalLogicalShockV1(uint256 chainId,address hook,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,bytes32 poolId,uint8 opType)"
    );
    bytes32 internal constant SHOCK_PAYLOAD_TYPEHASH =
        keccak256("AgentCapitalShockPayloadV1(bytes32 logicalShockKey,bool inject,uint256 magnitudePercent)");
    // The leaf cannot name the hook or the pool id: both are CREATE2 outputs that commit to the
    // schedule root through the constructor arguments. It names the resource token instead.
    bytes32 internal constant SHOCK_LEAF_TYPEHASH = keccak256(
        "AgentCapitalShockLeafV1(uint256 chainId,bytes32 matchDomain,bytes32 scenarioId,uint32 turn,address resource,bool inject,uint256 magnitudePercent)"
    );

    /// @dev Router-to-hook hookData: seven ABI words.
    struct SwapIdentity {
        bytes32 logicalKey;
        bytes32 payloadCommitment;
        uint32 turn;
        uint8 seat;
        uint32 intentIndex;
        uint256 minOut;
        address account;
    }

    function logicalSwapKey(
        uint256 chainId,
        address hook,
        bytes32 matchDomain,
        bytes32 scenarioId,
        uint32 turn,
        uint8 seat,
        uint32 intentIndex
    ) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(LOGICAL_TYPEHASH, chainId, hook, matchDomain, scenarioId, turn, seat, intentIndex, OP_SWAP)
        );
    }

    function swapPayload(
        bytes32 logicalKey,
        PoolId poolId,
        bool zeroForOne,
        int256 amountSpecified,
        uint256 minOut,
        address payer,
        address recipient
    ) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(PAYLOAD_TYPEHASH_SWAP, logicalKey, poolId, zeroForOne, amountSpecified, minOut, payer, recipient)
        );
    }

    function logicalShockKey(
        uint256 chainId,
        address hook,
        bytes32 matchDomain,
        bytes32 scenarioId,
        uint32 turn,
        PoolId poolId
    ) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(LOGICAL_SHOCK_TYPEHASH, chainId, hook, matchDomain, scenarioId, turn, poolId, OP_SHOCK)
        );
    }

    function shockPayload(bytes32 logicalKey, bool inject, uint256 magnitudePercent) internal pure returns (bytes32) {
        return keccak256(abi.encode(SHOCK_PAYLOAD_TYPEHASH, logicalKey, inject, magnitudePercent));
    }

    function shockLeaf(
        uint256 chainId,
        bytes32 matchDomain,
        bytes32 scenarioId,
        uint32 turn,
        address resource,
        bool inject,
        uint256 magnitudePercent
    ) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(SHOCK_LEAF_TYPEHASH, chainId, matchDomain, scenarioId, turn, resource, inject, magnitudePercent)
        );
    }
}
