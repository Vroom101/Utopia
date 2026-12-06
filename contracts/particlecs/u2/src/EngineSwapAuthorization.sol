// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AgentCapitalSwapRouter} from "@agentcapital/u2/AgentCapitalSwapRouter.sol";
import {SettlementCustodian} from "@agentcapital/u2/SettlementCustodian.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";

library EngineSwapAuthorization {
    bytes32 internal constant POOL_KEY_TYPEHASH =
        keccak256("PoolKey(address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)");
    bytes32 internal constant OPERATION_SWAP_TYPEHASH = keccak256(
        "OperationSwap(PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut)PoolKey(address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)"
    );
    bytes32 internal constant CUSTODIAN_OP_TYPEHASH = keccak256(
        "CustodianOp(OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 deadlineBlock,uint64 ordinal)OperationSwap(PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut)PoolKey(address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)"
    );
    bytes32 internal constant ENGINE_SWAP_AUTH_TYPEHASH = keccak256(
        "EngineSwapAuthorizationV1(bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,uint64 signerEpoch,CustodianOp op)CustodianOp(OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 deadlineBlock,uint64 ordinal)OperationSwap(PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut)PoolKey(address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)"
    );
    bytes32 internal constant DOMAIN_TYPEHASH =
        keccak256("EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)");

    function domainSeparator(uint256 chainId, address adapter) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(DOMAIN_TYPEHASH, keccak256("UtopiaEngineAuthorization"), keccak256("1"), chainId, adapter)
        );
    }

    function poolKeyHash(PoolKey calldata key) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(
                POOL_KEY_TYPEHASH,
                Currency.unwrap(key.currency0),
                Currency.unwrap(key.currency1),
                key.fee,
                key.tickSpacing,
                address(key.hooks)
            )
        );
    }

    function swapHash(AgentCapitalSwapRouter.OperationSwap calldata swap) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(
                OPERATION_SWAP_TYPEHASH,
                poolKeyHash(swap.key),
                swap.turn,
                swap.seat,
                swap.intentIndex,
                swap.logicalKey,
                swap.payloadCommitment,
                swap.zeroForOne,
                swap.amountSpecified,
                swap.minOut
            )
        );
    }

    function opHash(SettlementCustodian.CustodianOp calldata op) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(
                CUSTODIAN_OP_TYPEHASH,
                swapHash(op.swap),
                op.expectedPrevQty,
                op.expectedPrevMgc,
                op.expectedAmountIn,
                op.expectedAmountOut,
                op.deadlineBlock,
                op.ordinal
            )
        );
    }

    function authorizationHash(
        bytes32 attemptId,
        bytes32 bindingDigest,
        address account,
        uint64 epoch,
        SettlementCustodian.CustodianOp calldata op
    ) internal pure returns (bytes32) {
        return keccak256(
            abi.encode(ENGINE_SWAP_AUTH_TYPEHASH, attemptId, bindingDigest, account, op.swap.seat, epoch, opHash(op))
        );
    }

    function digest(bytes32 domain, bytes32 authorization) internal pure returns (bytes32) {
        return keccak256(abi.encodePacked(hex"1901", domain, authorization));
    }
}
