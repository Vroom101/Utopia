// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Test} from "@uniswap/v4-core/lib/forge-std/src/Test.sol";
import {ECDSA} from "@openzeppelin/contracts/utils/cryptography/ECDSA.sol";
import {DeploymentAuthority} from "@agentcapital/u2/DeploymentAuthority.sol";
import {SettlementCustodian} from "@agentcapital/u2/SettlementCustodian.sol";
import {EngineSwapAuthorization} from "../src/EngineSwapAuthorization.sol";
import {GovernedU2MarketAdapter} from "../src/GovernedU2MarketAdapter.sol";

contract CanonicalAuthorizationTest is Test {
    bytes32 private constant REQUEST_TYPEHASH = keccak256(
        "EngineSwapRequestV1(bytes32 attemptId,bytes32 bindingDigest,address governedAccount,uint8 seat,OperationSwap swap,uint256 expectedPrevQty,uint256 expectedPrevMgc,uint256 expectedAmountIn,uint256 expectedAmountOut,uint64 ordinal)OperationSwap(PoolKey key,uint32 turn,uint8 seat,uint32 intentIndex,bytes32 logicalKey,bytes32 payloadCommitment,bool zeroForOne,int256 amountSpecified,uint256 minOut)PoolKey(address currency0,address currency1,uint24 fee,int24 tickSpacing,address hooks)"
    );
    address private fixtureAdapter;
    address private fixtureSigner;
    bytes32 private expectedDomain;

    function testFourTypeScriptVectorsMatchSolidity() external {
        string memory path = "../../evidence/particlecs/canonical-local/canonical-authorization-vectors.json";
        string memory fixture = vm.readFile(path);
        vm.chainId(31337);
        fixtureAdapter = vm.parseJsonAddress(fixture, ".adapter");
        fixtureSigner = vm.parseJsonAddress(fixture, ".signer");
        assertEq(EngineSwapAuthorization.POOL_KEY_TYPEHASH, vm.parseJsonBytes32(fixture, ".typehashes.PoolKey"));
        assertEq(
            EngineSwapAuthorization.OPERATION_SWAP_TYPEHASH, vm.parseJsonBytes32(fixture, ".typehashes.OperationSwap")
        );
        assertEq(EngineSwapAuthorization.CUSTODIAN_OP_TYPEHASH, vm.parseJsonBytes32(fixture, ".typehashes.CustodianOp"));
        assertEq(
            EngineSwapAuthorization.ENGINE_SWAP_AUTH_TYPEHASH,
            vm.parseJsonBytes32(fixture, ".typehashes.EngineSwapAuthorizationV1")
        );
        for (uint256 i; i < 4; ++i) {
            string memory prefix = string.concat(".vectors[", vm.toString(i), "]");
            bytes memory callData = vm.parseJsonBytes(fixture, string.concat(prefix, ".calldata"));
            address account = vm.parseJsonAddress(fixture, string.concat(prefix, ".authorization.governedAccount"));
            expectedDomain = vm.parseJsonBytes32(fixture, string.concat(prefix, ".hashes.domainSeparator"));
            bytes4 selector;
            assembly ("memory-safe") {
                selector := mload(add(callData, 32))
            }
            bytes4[4] memory selectors = [
                GovernedU2MarketAdapter.buyRaw.selector,
                GovernedU2MarketAdapter.sellRaw.selector,
                GovernedU2MarketAdapter.buyPart.selector,
                GovernedU2MarketAdapter.sellPart.selector
            ];
            assertEq(selector, selectors[i]);
            bytes32[6] memory actual = this.vectorHashes(callData, account);
            assertEq(actual[0], vm.parseJsonBytes32(fixture, string.concat(prefix, ".hashes.poolKey")));
            assertEq(actual[1], vm.parseJsonBytes32(fixture, string.concat(prefix, ".hashes.operationSwap")));
            assertEq(actual[2], vm.parseJsonBytes32(fixture, string.concat(prefix, ".hashes.custodianOp")));
            assertEq(actual[3], vm.parseJsonBytes32(fixture, string.concat(prefix, ".hashes.authorization")));
            assertEq(actual[4], vm.parseJsonBytes32(fixture, string.concat(prefix, ".hashes.digest")));
            assertEq(actual[5], vm.parseJsonBytes32(fixture, string.concat(prefix, ".hashes.requestDigest")));
        }
    }

    function vectorHashes(bytes calldata payload, address account) external returns (bytes32[6] memory) {
        _vectorAccount = account;
        (bool ok, bytes memory result) = address(this).call(abi.encodePacked(this.verifyVector.selector, payload[4:]));
        assertTrue(ok);
        return abi.decode(result, (bytes32[6]));
    }

    // Decode the exact vector calldata with unchanged offsets and an independent Solidity hash.
    function verifyVector(
        bytes32 attempt,
        bytes32 binding,
        uint64 epoch,
        SettlementCustodian.CustodianOp calldata op,
        bytes calldata signature
    ) external view returns (bytes32[6] memory hashes) {
        address account = _vectorAccount;
        bytes32 domain = EngineSwapAuthorization.domainSeparator(block.chainid, fixtureAdapter);
        assertEq(domain, expectedDomain);
        hashes[0] = EngineSwapAuthorization.poolKeyHash(op.swap.key);
        hashes[1] = EngineSwapAuthorization.swapHash(op.swap);
        hashes[2] = EngineSwapAuthorization.opHash(op);
        hashes[3] = EngineSwapAuthorization.authorizationHash(attempt, binding, account, epoch, op);
        hashes[4] = EngineSwapAuthorization.digest(domain, hashes[3]);
        hashes[5] = keccak256(
            abi.encode(
                REQUEST_TYPEHASH,
                attempt,
                binding,
                account,
                op.swap.seat,
                hashes[1],
                op.expectedPrevQty,
                op.expectedPrevMgc,
                op.expectedAmountIn,
                op.expectedAmountOut,
                op.ordinal
            )
        );
        assertEq(ECDSA.recover(hashes[4], signature), fixtureSigner);
        assertTrue(EngineSwapAuthorization.domainSeparator(block.chainid + 1, fixtureAdapter) != domain);
        assertTrue(EngineSwapAuthorization.domainSeparator(block.chainid, address(1)) != domain);
    }

    address private _vectorAccount;

    function testSignerLifecycleGovernanceAndHistory() external {
        address governor = makeAddr("governance");
        address initial = makeAddr("signer one");
        address next = makeAddr("signer two");
        DeploymentAuthority authority = new DeploymentAuthority(address(this));
        GovernedU2MarketAdapter adapter = new GovernedU2MarketAdapter(address(this), authority, governor, initial);
        assertEq(adapter.currentEpoch(), 1);
        assertEq(adapter.activeSigner(), initial);
        assertEq(adapter.epochActivatedBlock(1), block.number);
        vm.expectRevert(GovernedU2MarketAdapter.Unauthorized.selector);
        adapter.rotateSigner(next);
        vm.expectRevert(GovernedU2MarketAdapter.Unauthorized.selector);
        adapter.revokeEpoch(1);
        vm.prank(governor);
        adapter.rotateSigner(next);
        vm.prank(governor);
        adapter.revokeEpoch(2);
        assertEq(adapter.epochSigner(1), initial);
        assertEq(adapter.currentEpoch(), 2);
        assertEq(adapter.epochSigner(2), next);
        assertEq(adapter.epochActivatedBlock(2), block.number);
        assertEq(adapter.epochRevokedBlock(2), block.number);
        assertTrue(adapter.epochRevoked(2));
        assertFalse(adapter.epochRevoked(1));
        vm.prank(governor);
        vm.expectRevert(GovernedU2MarketAdapter.InvalidSignerEpoch.selector);
        adapter.revokeEpoch(3);
    }
}
