// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AttemptToken} from "../tokens/AttemptToken.sol";

/// @notice HISTORICAL, SUPERSEDED by `ExecutionBindingV2`. Not used for admission: `DeploymentAuthority.admit` accepts
/// only V2. Kept unchanged for the historical V1 vector tests.
/// The execution binding of one attempt and its canonical derivations (U2-C section 3), version V1. The F-1 fix
/// redefined the GC part of `genesisHash` (see `gcGenesisHash`) without a new type string, and
/// `test/vectors/binding_vectors.json` was regenerated with it; that file is therefore SUPERSEDED and NON-AUTHORITATIVE
/// (the original pre-F-1 vectors are preserved in `test/vectors/historical/binding_vectors.v1_original_pre_f1.json`).
/// V2 resolves the ambiguity with explicit per-pool genesis fields under a new type string.
library ExecutionBindingV1 {
    /// @dev `vault` is also the SettlementCustodian: it is the router executor, the hook vault and the buffer.
    struct Binding {
        bytes32 logicalMatchId;
        uint32 attempt;
        bytes32 attemptId;
        bytes32 scenarioId;
        bytes32 rulesetSha256;
        uint256 chainId;
        bytes32 matchDomain;
        address poolManager;
        address hook;
        address router;
        address gc;
        address raw;
        address part;
        address vault;
        address controller;
        address authority;
        address swapOperator;
        address shockOperator;
        bytes32 shockScheduleRoot;
        bytes32 seatsHash;
        bytes32 routesHash;
        /// @dev `combine(gcGenesisHash(rawMgc, partMgc), tokenGenesisHash(rawQty), tokenGenesisHash(partQty))`: it
        /// fixes both starting reserve pairs `(rawQty, rawMgc)` and `(partQty, partMgc)` exactly.
        bytes32 genesisHash;
    }

    bytes32 internal constant BINDING_TYPEHASH_V1 = keccak256(
        "AgentCapitalExecutionBindingV1(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,bytes32 genesisHash)"
    );

    /// @dev A static struct is encoded in place, so this is the typehash word followed by the 22 field words.
    function digest(Binding memory b) internal pure returns (bytes32) {
        return keccak256(abi.encode(BINDING_TYPEHASH_V1, b));
    }

    /// @notice `keccak256(uint256 count, seat_0, ..., seat_n-1)` with every address padded to one word.
    function seatsHash(address[] memory seats) internal pure returns (bytes32) {
        return keccak256(abi.encodePacked(seats.length, seats));
    }

    /// @notice Canonical route table of one token, in this order:
    /// input leg (router, seat_i, manager), output leg (manager, manager, seat_i), custodian funding
    /// (vault, vault, seat_i), custodian pull-back (vault, seat_i, vault), pool seed (hook, controller, manager),
    /// and for RAW only the shock routes (hook, vault, manager) and (manager, manager, vault).
    function routes(
        bool isRaw,
        address router,
        address manager,
        address hook,
        address vault,
        address controller,
        address[] memory seats
    ) internal pure returns (AttemptToken.Route[] memory out) {
        uint256 n = seats.length;
        out = new AttemptToken.Route[](4 * n + 1 + (isRaw ? 2 : 0));
        uint256 k;
        for (uint256 i; i < n; ++i) {
            out[k++] = AttemptToken.Route(router, seats[i], manager);
        }
        for (uint256 i; i < n; ++i) {
            out[k++] = AttemptToken.Route(manager, manager, seats[i]);
        }
        for (uint256 i; i < n; ++i) {
            out[k++] = AttemptToken.Route(vault, vault, seats[i]);
        }
        for (uint256 i; i < n; ++i) {
            out[k++] = AttemptToken.Route(vault, seats[i], vault);
        }
        out[k++] = AttemptToken.Route(hook, controller, manager);
        if (isRaw) {
            out[k++] = AttemptToken.Route(hook, vault, manager);
            out[k++] = AttemptToken.Route(manager, manager, vault);
        }
    }

    /// @notice The hash a token stores for its route table.
    function tokenRoutesHash(AttemptToken.Route[] memory table) internal pure returns (bytes32) {
        return keccak256(abi.encode(table));
    }

    /// @notice Binding `routesHash`: the three per-token route hashes in the order GC, RAW, PART.
    function combine(bytes32 gcHash, bytes32 rawHash, bytes32 partHash) internal pure returns (bytes32) {
        return keccak256(abi.encode(gcHash, rawHash, partHash));
    }

    /// @notice Genesis allocation of GC: holders `[controller, controller, vault]` with amounts
    /// `[rawSeed, partSeed, supply - rawSeed - partSeed]`, so the mGC seed of EACH pool is bound, not only their sum
    /// (review finding F-1). `AttemptToken.finalize` sums repeated holders, so the controller still holds
    /// `rawSeed + partSeed`.
    function gcGenesisHash(address controller, address vault, uint256 rawSeed, uint256 partSeed, uint256 supply)
        internal
        pure
        returns (bytes32)
    {
        address[] memory holders = new address[](3);
        uint256[] memory amounts = new uint256[](3);
        holders[0] = controller;
        holders[1] = controller;
        holders[2] = vault;
        amounts[0] = rawSeed;
        amounts[1] = partSeed;
        amounts[2] = supply - rawSeed - partSeed;
        return keccak256(abi.encode(holders, amounts));
    }

    /// @notice Genesis allocation of RAW or PART: the controller holds the pool seed, the custodian the rest.
    function tokenGenesisHash(address controller, address vault, uint256 seed, uint256 supply)
        internal
        pure
        returns (bytes32)
    {
        address[] memory holders = new address[](2);
        uint256[] memory amounts = new uint256[](2);
        holders[0] = controller;
        holders[1] = vault;
        amounts[0] = seed;
        amounts[1] = supply - seed;
        return keccak256(abi.encode(holders, amounts));
    }
}
