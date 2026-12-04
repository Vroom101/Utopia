// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Test} from "@uniswap/v4-core/lib/forge-std/src/Test.sol";
import {MerkleProof} from "@openzeppelin/contracts/utils/cryptography/MerkleProof.sol";
import {PoolId} from "@uniswap/v4-core/src/types/PoolId.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {MatchIdentity} from "./MatchIdentity.sol";
import {MerkleSchedule} from "./MerkleSchedule.sol";

/// @notice Asserts the shared cross-language vector file. Every expected value was computed with
/// `cast abi-encode` and `cast keccak`, and the same file is asserted by the Rust crate in identity-rs.
contract OperationIdentityVectorTest is Test {
    string private constant FILE = "identity-rs/vectors.json";

    function _json() private view returns (string memory) {
        return vm.readFile(FILE);
    }

    function _p(string memory name, uint256 i, string memory field) private pure returns (string memory) {
        return string.concat(".", name, "[", vm.toString(i), "].", field);
    }

    function _count(string memory json, string memory name) private view returns (uint256 n) {
        while (vm.keyExists(json, _p(name, n, "expected"))) ++n;
        assertGe(n, 6, name);
    }

    function testTypehashStringsAndConstants() public view {
        string memory json = _json();
        _typehash(json, "LOGICAL_TYPEHASH", OperationIdentity.LOGICAL_TYPEHASH);
        _typehash(json, "PAYLOAD_TYPEHASH_SWAP", OperationIdentity.PAYLOAD_TYPEHASH_SWAP);
        _typehash(json, "LOGICAL_SHOCK_TYPEHASH", OperationIdentity.LOGICAL_SHOCK_TYPEHASH);
        _typehash(json, "SHOCK_PAYLOAD_TYPEHASH", OperationIdentity.SHOCK_PAYLOAD_TYPEHASH);
        _typehash(json, "SHOCK_LEAF_TYPEHASH", OperationIdentity.SHOCK_LEAF_TYPEHASH);
        _typehash(json, "LOGICAL_MATCH_TYPEHASH_V1", MatchIdentity.LOGICAL_MATCH_TYPEHASH_V1);
        _typehash(json, "ATTEMPT_TYPEHASH_V1", MatchIdentity.ATTEMPT_TYPEHASH_V1);
        _typehash(json, "SCENARIO_TYPEHASH_V1", MatchIdentity.SCENARIO_TYPEHASH_V1);
        _typehash(json, "MATCH_DOMAIN_TYPEHASH_V1", MatchIdentity.MATCH_DOMAIN_TYPEHASH_V1);
    }

    function _typehash(string memory json, string memory name, bytes32 constant_) private pure {
        string memory base = string.concat(".typehashes.", name);
        string memory text = vm.parseJsonString(json, string.concat(base, ".string"));
        bytes32 expected = vm.parseJsonBytes32(json, string.concat(base, ".hash"));
        assertEq(keccak256(bytes(text)), expected, name);
        assertEq(constant_, expected, name);
    }

    function testLogicalSwapKeyVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "logicalSwapKey");
        for (uint256 i; i < n; ++i) {
            string memory k = "logicalSwapKey";
            bytes32 actual = OperationIdentity.logicalSwapKey(
                vm.parseJsonUint(json, _p(k, i, "chainId")),
                vm.parseJsonAddress(json, _p(k, i, "hook")),
                vm.parseJsonBytes32(json, _p(k, i, "matchDomain")),
                vm.parseJsonBytes32(json, _p(k, i, "scenarioId")),
                uint32(vm.parseJsonUint(json, _p(k, i, "turn"))),
                uint8(vm.parseJsonUint(json, _p(k, i, "seat"))),
                uint32(vm.parseJsonUint(json, _p(k, i, "intentIndex")))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p(k, i, "expected")), vm.toString(i));
        }
    }

    function testSwapPayloadVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "swapPayload");
        for (uint256 i; i < n; ++i) {
            string memory k = "swapPayload";
            bytes32 actual = OperationIdentity.swapPayload(
                vm.parseJsonBytes32(json, _p(k, i, "logicalKey")),
                PoolId.wrap(vm.parseJsonBytes32(json, _p(k, i, "poolId"))),
                vm.parseJsonBool(json, _p(k, i, "zeroForOne")),
                vm.parseJsonInt(json, _p(k, i, "amountSpecified")),
                vm.parseJsonUint(json, _p(k, i, "minOut")),
                vm.parseJsonAddress(json, _p(k, i, "payer")),
                vm.parseJsonAddress(json, _p(k, i, "recipient"))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p(k, i, "expected")), vm.toString(i));
        }
    }

    function testLogicalShockKeyVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "logicalShockKey");
        for (uint256 i; i < n; ++i) {
            string memory k = "logicalShockKey";
            bytes32 actual = OperationIdentity.logicalShockKey(
                vm.parseJsonUint(json, _p(k, i, "chainId")),
                vm.parseJsonAddress(json, _p(k, i, "hook")),
                vm.parseJsonBytes32(json, _p(k, i, "matchDomain")),
                vm.parseJsonBytes32(json, _p(k, i, "scenarioId")),
                uint32(vm.parseJsonUint(json, _p(k, i, "turn"))),
                PoolId.wrap(vm.parseJsonBytes32(json, _p(k, i, "poolId")))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p(k, i, "expected")), vm.toString(i));
        }
    }

    function testShockPayloadVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "shockPayload");
        for (uint256 i; i < n; ++i) {
            string memory k = "shockPayload";
            bytes32 actual = OperationIdentity.shockPayload(
                vm.parseJsonBytes32(json, _p(k, i, "logicalShockKey")),
                vm.parseJsonBool(json, _p(k, i, "inject")),
                vm.parseJsonUint(json, _p(k, i, "magnitudePercent"))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p(k, i, "expected")), vm.toString(i));
        }
    }

    function testShockLeafVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "shockLeaf");
        for (uint256 i; i < n; ++i) {
            string memory k = "shockLeaf";
            bytes32 actual = OperationIdentity.shockLeaf(
                vm.parseJsonUint(json, _p(k, i, "chainId")),
                vm.parseJsonBytes32(json, _p(k, i, "matchDomain")),
                vm.parseJsonBytes32(json, _p(k, i, "scenarioId")),
                uint32(vm.parseJsonUint(json, _p(k, i, "turn"))),
                vm.parseJsonAddress(json, _p(k, i, "resource")),
                vm.parseJsonBool(json, _p(k, i, "inject")),
                vm.parseJsonUint(json, _p(k, i, "magnitudePercent"))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p(k, i, "expected")), vm.toString(i));
        }
    }

    function testLogicalMatchIdVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "logicalMatchId");
        for (uint256 i; i < n; ++i) {
            string memory k = "logicalMatchId";
            bytes32 actual = MatchIdentity.logicalMatchId(
                vm.parseJsonBytes32(json, _p(k, i, "seasonId")),
                uint8(vm.parseJsonUint(json, _p(k, i, "stage"))),
                uint32(vm.parseJsonUint(json, _p(k, i, "matchIndex")))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p(k, i, "expected")), vm.toString(i));
        }
    }

    function testAttemptIdVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "attemptId");
        for (uint256 i; i < n; ++i) {
            string memory k = "attemptId";
            bytes32 actual = MatchIdentity.attemptId(
                vm.parseJsonBytes32(json, _p(k, i, "logicalMatchId")),
                uint32(vm.parseJsonUint(json, _p(k, i, "attempt")))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p(k, i, "expected")), vm.toString(i));
        }
    }

    function testScenarioIdVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "scenarioId");
        for (uint256 i; i < n; ++i) {
            bytes32 actual =
                MatchIdentity.scenarioId(vm.parseJsonBytes32(json, _p("scenarioId", i, "scenarioSeedCommitment")));
            assertEq(actual, vm.parseJsonBytes32(json, _p("scenarioId", i, "expected")), vm.toString(i));
        }
    }

    function testMatchDomainVectors() public view {
        string memory json = _json();
        uint256 n = _count(json, "matchDomain");
        for (uint256 i; i < n; ++i) {
            string memory k = "matchDomain";
            bytes32 actual = MatchIdentity.matchDomain(
                vm.parseJsonUint(json, _p(k, i, "chainId")),
                vm.parseJsonBytes32(json, _p(k, i, "attemptId")),
                vm.parseJsonBytes32(json, _p(k, i, "scenarioId")),
                vm.parseJsonBytes32(json, _p(k, i, "rulesetSha256"))
            );
            assertEq(actual, vm.parseJsonBytes32(json, _p(k, i, "expected")), vm.toString(i));
        }
    }

    function testVectorChainIsInternallyConsistent() public view {
        // The attempt, scenario, and domain tables feed each other: rebuild the chain from the manifest fields.
        string memory json = _json();
        bytes32 logical = MatchIdentity.logicalMatchId(
            vm.parseJsonBytes32(json, ".logicalMatchId[0].seasonId"),
            uint8(vm.parseJsonUint(json, ".logicalMatchId[0].stage")),
            uint32(vm.parseJsonUint(json, ".logicalMatchId[0].matchIndex"))
        );
        bytes32 attempt0 = MatchIdentity.attemptId(logical, 0);
        bytes32 scenario = MatchIdentity.scenarioId(vm.parseJsonBytes32(json, ".scenarioId[0].scenarioSeedCommitment"));
        bytes32 ruleset = vm.parseJsonBytes32(json, ".matchDomain[0].rulesetSha256");
        assertEq(
            MatchIdentity.matchDomain(1, attempt0, scenario, ruleset),
            vm.parseJsonBytes32(json, ".matchDomain[0].expected")
        );
        // A new attempt, a new scenario, a new ruleset, or another chain each give a distinct domain.
        bytes32 base = MatchIdentity.matchDomain(1, attempt0, scenario, ruleset);
        assertNotEq(base, MatchIdentity.matchDomain(1, MatchIdentity.attemptId(logical, 1), scenario, ruleset));
        assertNotEq(base, MatchIdentity.matchDomain(2, attempt0, scenario, ruleset));
        assertNotEq(
            base, MatchIdentity.matchDomain(1, attempt0, MatchIdentity.scenarioId(bytes32(uint256(1))), ruleset)
        );
        assertNotEq(base, MatchIdentity.matchDomain(1, attempt0, scenario, bytes32(uint256(1))));
    }

    function testEveryIdentityComponentChangesMatchDomainAndRecoveryPreservesIt() public pure {
        bytes32 season = bytes32(uint256(0x77));
        bytes32 seed = bytes32(uint256(0xaa));
        bytes32 ruleset = bytes32(uint256(0x88));
        bytes32 base = _domain(1, season, 1, 0, 0, seed, ruleset);
        // Recovery: identical manifest fields give the identical domain.
        assertEq(base, _domain(1, season, 1, 0, 0, seed, ruleset));
        bytes32[7] memory changed = [
            _domain(1, bytes32(uint256(0x99)), 1, 0, 0, seed, ruleset), // seasonId
            _domain(1, season, 2, 0, 0, seed, ruleset), // stage
            _domain(1, season, 1, 1, 0, seed, ruleset), // matchIndex
            _domain(1, season, 1, 0, 1, seed, ruleset), // attempt + 1: separately authorized new attempt
            _domain(1, season, 1, 0, 0, bytes32(uint256(0xbb)), ruleset), // scenario
            _domain(1, season, 1, 0, 0, seed, bytes32(uint256(0x99))), // ruleset
            _domain(2, season, 1, 0, 0, seed, ruleset) // chainId
        ];
        for (uint256 i; i < changed.length; ++i) {
            assertNotEq(changed[i], base, "component changes the domain");
            for (uint256 j = i + 1; j < changed.length; ++j) assertNotEq(changed[i], changed[j]);
        }
        // Deployment domain: the hook address and the chain id change every hook-bound commitment.
        address hookA = address(0x1111111111111111111111111111111111111111);
        address hookB = address(0x6666666666666666666666666666666666666666);
        bytes32 scenario = MatchIdentity.scenarioId(seed);
        assertNotEq(
            OperationIdentity.logicalSwapKey(1, hookA, base, scenario, 7, 2, 3),
            OperationIdentity.logicalSwapKey(1, hookB, base, scenario, 7, 2, 3)
        );
        assertNotEq(
            OperationIdentity.logicalShockKey(1, hookA, base, scenario, 7, PoolId.wrap(bytes32(uint256(3)))),
            OperationIdentity.logicalShockKey(1, hookB, base, scenario, 7, PoolId.wrap(bytes32(uint256(3))))
        );
        assertNotEq(
            OperationIdentity.logicalSwapKey(1, hookA, base, scenario, 7, 2, 3),
            OperationIdentity.logicalSwapKey(2, hookA, base, scenario, 7, 2, 3)
        );
    }

    function _domain(
        uint256 chain,
        bytes32 season,
        uint8 stage,
        uint32 matchIndex,
        uint32 attempt,
        bytes32 seed,
        bytes32 ruleset
    ) private pure returns (bytes32) {
        bytes32 attemptId = MatchIdentity.attemptId(MatchIdentity.logicalMatchId(season, stage, matchIndex), attempt);
        return MatchIdentity.matchDomain(chain, attemptId, MatchIdentity.scenarioId(seed), ruleset);
    }

    function testDomainSeparationEveryFieldChangesEveryCommitment() public pure {
        address hookA = address(0x1111111111111111111111111111111111111111);
        address hookB = address(0x6666666666666666666666666666666666666666);
        bytes32 d = bytes32(uint256(2));
        bytes32 s = bytes32(uint256(5));
        bytes32 base = OperationIdentity.logicalSwapKey(1, hookA, d, s, 7, 2, 3);
        assertNotEq(base, OperationIdentity.logicalSwapKey(2, hookA, d, s, 7, 2, 3));
        assertNotEq(base, OperationIdentity.logicalSwapKey(1, hookB, d, s, 7, 2, 3));
        assertNotEq(base, OperationIdentity.logicalSwapKey(1, hookA, s, s, 7, 2, 3));
        assertNotEq(base, OperationIdentity.logicalSwapKey(1, hookA, d, d, 7, 2, 3));
        assertNotEq(base, OperationIdentity.logicalSwapKey(1, hookA, d, s, 8, 2, 3));
        assertNotEq(base, OperationIdentity.logicalSwapKey(1, hookA, d, s, 7, 3, 3));
        assertNotEq(base, OperationIdentity.logicalSwapKey(1, hookA, d, s, 7, 2, 4));
        assertNotEq(base, OperationIdentity.logicalShockKey(1, hookA, d, s, 7, PoolId.wrap(bytes32(uint256(3)))));
    }

    function testMerkleWorkedExample() public view {
        string memory json = _json();
        bytes32[] memory leaves = vm.parseJsonBytes32Array(json, ".merkle.leaves");
        assertEq(leaves.length, 4);
        // The leaves are the first four shock-leaf vectors.
        for (uint256 i; i < 4; ++i) {
            assertEq(leaves[i], vm.parseJsonBytes32(json, _p("shockLeaf", i, "expected")));
        }
        bytes32 n01 = vm.parseJsonBytes32(json, ".merkle.n01");
        bytes32 n23 = vm.parseJsonBytes32(json, ".merkle.n23");
        bytes32 expectedRoot = vm.parseJsonBytes32(json, ".merkle.root");
        assertEq(MerkleSchedule.pair(leaves[0], leaves[1]), n01);
        assertEq(MerkleSchedule.pair(leaves[2], leaves[3]), n23);
        assertEq(MerkleSchedule.root(leaves), expectedRoot);
        for (uint256 i; i < 4; ++i) {
            bytes32[] memory expectedProof =
                vm.parseJsonBytes32Array(json, string.concat(".merkle.proofs[", vm.toString(i), "]"));
            bytes32[] memory proof = MerkleSchedule.proof(leaves, i);
            assertEq(proof.length, 2);
            assertEq(proof[0], expectedProof[0]);
            assertEq(proof[1], expectedProof[1]);
            assertTrue(MerkleProof.verify(expectedProof, expectedRoot, leaves[i]));
        }
        bytes32[] memory three = new bytes32[](3);
        for (uint256 i; i < 3; ++i) three[i] = leaves[i];
        bytes32 threeRoot = vm.parseJsonBytes32(json, ".merkle.threeLeafRoot");
        assertEq(MerkleSchedule.root(three), threeRoot);
        bytes32[] memory proof2 = MerkleSchedule.proof(three, 2);
        assertEq(proof2.length, 1);
        assertEq(proof2[0], vm.parseJsonBytes32Array(json, ".merkle.threeLeafProofForIndex2")[0]);
        assertTrue(MerkleProof.verify(proof2, threeRoot, leaves[2]));
        assertFalse(MerkleProof.verify(MerkleSchedule.proof(leaves, 0), expectedRoot, leaves[1]));
    }
}
