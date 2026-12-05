// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

/// @notice Match identities (promoted from the U1 test helper, identical hashes). The hook takes `matchDomain` as an opaque
/// constructor argument and never recomputes it. Version V1 of each preimage is frozen: a change needs a
/// new typehash string and is a new domain, never a reinterpretation of V1.
library MatchIdentityV1 {
    bytes32 internal constant LOGICAL_MATCH_TYPEHASH_V1 =
        keccak256("AgentCapitalLogicalMatchV1(bytes32 seasonId,uint8 stage,uint32 matchIndex)");
    bytes32 internal constant ATTEMPT_TYPEHASH_V1 =
        keccak256("AgentCapitalAttemptV1(bytes32 logicalMatchId,uint32 attempt)");
    bytes32 internal constant SCENARIO_TYPEHASH_V1 =
        keccak256("AgentCapitalScenarioV1(bytes32 scenarioSeedCommitment)");
    bytes32 internal constant MATCH_DOMAIN_TYPEHASH_V1 = keccak256(
        "AgentCapitalMatchDomainV1(uint256 chainId,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256)"
    );

    function logicalMatchId(bytes32 seasonId, uint8 stage, uint32 matchIndex) internal pure returns (bytes32) {
        return keccak256(abi.encode(LOGICAL_MATCH_TYPEHASH_V1, seasonId, stage, matchIndex));
    }

    function attemptId(bytes32 logicalMatch, uint32 attempt) internal pure returns (bytes32) {
        return keccak256(abi.encode(ATTEMPT_TYPEHASH_V1, logicalMatch, attempt));
    }

    function scenarioId(bytes32 seedCommitment) internal pure returns (bytes32) {
        return keccak256(abi.encode(SCENARIO_TYPEHASH_V1, seedCommitment));
    }

    function matchDomain(uint256 chainId, bytes32 attempt, bytes32 scenario, bytes32 rulesetSha256)
        internal
        pure
        returns (bytes32)
    {
        return keccak256(abi.encode(MATCH_DOMAIN_TYPEHASH_V1, chainId, attempt, scenario, rulesetSha256));
    }
}
