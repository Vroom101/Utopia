// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AttemptToken} from "../tokens/AttemptToken.sol";

/// @notice The authoritative execution binding of one attempt, version V2, and its canonical derivations. It is the only
/// version `DeploymentAuthority.admit` accepts. Frozen: a field change is a new type string (V3), never a reinterpretation.
///
/// Differences from V1 (`ExecutionBindingV1`, historical): the opaque `genesisHash` is replaced by the four individual
/// genesis reserve obligations (RAW pool qty and mGC, PART pool qty and mGC) and the GC total supply; `firstTurn` is
/// added. Every other field has the V1 meaning. The aggregate GC backing (`gcBackingMgc`) and the three token genesis
/// hashes are DERIVED from these fields, never carried. RAW and PART supplies are fixed constants (16,000 and 6,000,
/// the native pool maxima), so they are not fields.
library ExecutionBindingV2 {
    /// @dev `vault` is also the SettlementCustodian: it is the router executor, the hook vault and the buffer.
    struct Binding {
        bytes32 logicalMatchId;
        uint32 attempt;
        bytes32 attemptId;
        bytes32 scenarioId;
        bytes32 rulesetSha256;
        uint256 chainId;
        bytes32 matchDomain;
        /// @dev First Turn the attempt's journal may commit (external anchor of the journal start). Non-zero.
        uint32 firstTurn;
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
        /// @dev Genesis `hook.reserves` of the RAW pool: resource quantity and mGC.
        uint256 rawGenesisQty;
        uint256 rawGenesisMgc;
        /// @dev Genesis `hook.reserves` of the PART pool: resource quantity and mGC.
        uint256 partGenesisQty;
        uint256 partGenesisMgc;
        /// @dev Total GC supply fixed at `finalize`. Not derivable from the reserves (the buffer is the rest).
        uint256 gcSupply;
    }

    string internal constant BINDING_TYPE_V2 =
        "AgentCapitalExecutionBindingV2(bytes32 logicalMatchId,uint32 attempt,bytes32 attemptId,bytes32 scenarioId,bytes32 rulesetSha256,uint256 chainId,bytes32 matchDomain,uint32 firstTurn,address poolManager,address hook,address router,address gc,address raw,address part,address vault,address controller,address authority,address swapOperator,address shockOperator,bytes32 shockScheduleRoot,bytes32 seatsHash,bytes32 routesHash,uint256 rawGenesisQty,uint256 rawGenesisMgc,uint256 partGenesisQty,uint256 partGenesisMgc,uint256 gcSupply)";
    bytes32 internal constant BINDING_TYPEHASH_V2 = keccak256(bytes(BINDING_TYPE_V2));

    /// @dev Native supplies of the resource tokens (equal to the pool maxima, so the custodian buffer is never short).
    uint256 internal constant RAW_SUPPLY = 16_000;
    uint256 internal constant PART_SUPPLY = 6_000;

    /// @dev A static struct is encoded in place: the typehash word followed by the 27 field words.
    function digest(Binding memory b) internal pure returns (bytes32) {
        return keccak256(abi.encode(BINDING_TYPEHASH_V2, b));
    }

    /// @notice Aggregate GC backing held by the PoolManager for the hook at genesis: derived, never a field.
    function gcBackingMgc(Binding memory b) internal pure returns (uint256) {
        return b.rawGenesisMgc + b.partGenesisMgc;
    }

    /// @notice The genesis hashes the three tokens must store, derived from the binding fields (GC, RAW, PART).
    /// Requires `gcSupply >= gcBackingMgc` and each resource seed at most its supply (else the subtraction reverts).
    function genesisHashes(Binding memory b) internal pure returns (bytes32 gcHash, bytes32 rawHash, bytes32 partHash) {
        gcHash = gcGenesisHash(b.controller, b.vault, b.rawGenesisMgc, b.partGenesisMgc, b.gcSupply);
        rawHash = tokenGenesisHash(b.controller, b.vault, b.rawGenesisQty, RAW_SUPPLY);
        partHash = tokenGenesisHash(b.controller, b.vault, b.partGenesisQty, PART_SUPPLY);
    }

    /// @notice `keccak256(uint256 count, seat_0, ..., seat_n-1)` with every address padded to one word.
    function seatsHash(address[] memory seats) internal pure returns (bytes32) {
        return keccak256(abi.encodePacked(seats.length, seats));
    }

    /// @notice Canonical route table of one token, in this order:
    /// input leg (router, seat_i, manager), output leg (manager, manager, seat_i), custodian funding
    /// (vault, vault, seat_i), custodian pull-back (vault, seat_i, vault), pool seed (hook, controller, manager),
    /// and for RAW only the shock routes (hook, vault, manager) and (manager, manager, vault). Same as V1.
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
    /// `[rawSeed, partSeed, supply - rawSeed - partSeed]`, so the mGC seed of EACH pool is in the token genesis.
    /// `AttemptToken.finalize` sums repeated holders, so the controller holds `rawSeed + partSeed`.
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
