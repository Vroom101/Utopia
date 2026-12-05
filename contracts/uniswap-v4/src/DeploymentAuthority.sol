// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {AgentCapitalMarketHook} from "./AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "./AgentCapitalSwapRouter.sol";
import {SettlementCustodian} from "./SettlementCustodian.sol";
import {ExecutionBindingV2} from "./lib/ExecutionBindingV2.sol";
import {MatchIdentityV1} from "./lib/MatchIdentityV1.sol";
import {OperationIdentity} from "./OperationIdentity.sol";
import {AttemptToken} from "./tokens/AttemptToken.sol";
import {ReentrancyGuard} from "@openzeppelin/contracts/utils/ReentrancyGuard.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {PoolId} from "@uniswap/v4-core/src/types/PoolId.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";

/// @notice Singleton deployment authority (U2-C section 4, reconciled with U2-B in the Checkpoint 1 handoff).
/// It is the hook `shockController` and the only caller of each attempt's custodian (which is the router executor).
/// It holds one write-once binding per attempt (execution binding V2 only), a revocable swap and shock operator, and a
/// one-way fence. Every admission check reads chain state; no supplied value is trusted. Both execution entry points
/// take the expected binding digest; a shock is bound to its logical key, the RAW pool, the expected pre- and
/// post-state, a deadline and the next ordinal of the attempt's one swap-and-shock sequence (review finding F-2).
contract DeploymentAuthority is ReentrancyGuard {
    error Unauthorized();
    error WrongChain();
    error NotAdmitted();
    error WrongHook();
    error NotExactInput();
    error BadIdentity();
    error BadWiring();
    error BadSeats();
    error BadSeparation();
    error BadToken();
    error BadGenesis();
    error AlreadyUsed();
    error PreviousAttemptNotFenced();
    error BindingMismatch();
    error WrongPool();
    error BadShockKey();
    error TurnBeforeFirstTurn();
    error StaleState();
    error ShockMismatch();

    enum Status {
        NONE,
        ADMITTED,
        FENCED,
        COMPLETED
    }

    /// @dev `authorization` is a pointer (digest) to the owner's authorization record, kept only for audit.
    /// The season, stage and index are the inputs of `logicalMatchId`, which is recomputed, never asserted.
    struct AuthRef {
        bytes32 authorization;
        bytes32 seasonId;
        uint8 stage;
        uint32 matchIndex;
    }

    struct Attempt {
        Status status;
        uint32 attempt;
        uint32 firstTurn;
        uint256 chainId;
        bytes32 logicalMatchId;
        bytes32 bindingDigest;
        bytes32 rawPoolId;
        bytes32 journalDigest;
        address router;
        address hook;
        address vault;
        address controller;
        address poolManager;
        address swapOperator;
        address shockOperator;
    }

    /// @notice One shock operation of the shared sequence (F-2). `turn`, `inject` and `magnitudePercent` are checked by
    /// the hook against the schedule root through `proof`; `logicalKey` must equal the recomputed key of the attempt's
    /// RAW pool for `turn`; the RAW pool must hold `(expectedPrevQty, expectedPrevMgc)` before and
    /// `(expectedNextQty, expectedPrevMgc)` after the shock; `ordinal` must be the next ordinal of the attempt and
    /// `deadlineBlock` (inclusive) not passed. All in one transaction: any failure reverts everything.
    struct ShockOp {
        bytes32 attemptId;
        bytes32 bindingDigest;
        bytes32 logicalKey;
        uint32 turn;
        PoolKey key;
        bool inject;
        uint256 magnitudePercent;
        uint256 expectedPrevQty;
        uint256 expectedPrevMgc;
        uint256 expectedNextQty;
        uint64 ordinal;
        uint64 deadlineBlock;
        bytes32[] proof;
    }

    event AttemptAdmitted(
        bytes32 indexed logicalMatchId,
        bytes32 indexed attemptId,
        bytes32 bindingDigest,
        bytes32 authorization,
        ExecutionBindingV2.Binding binding
    );
    event ShockSettled(
        bytes32 indexed attemptId,
        uint64 indexed ordinal,
        bytes32 indexed logicalKey,
        uint32 turn,
        bool inject,
        uint256 magnitudePercent,
        uint256 prevQty,
        uint256 prevMgc,
        uint256 nextQty
    );
    event OperatorsRotated(bytes32 indexed attemptId, address swapOperator, address shockOperator);
    event AttemptFenced(bytes32 indexed attemptId, bytes32 journalDigest);
    event AttemptCompleted(bytes32 indexed attemptId, bytes32 journalDigest);

    // Native reserve bounds, copied from AgentCapitalMarketHook._limits (private there). A parity test keeps the
    // copy honest (decision D6 of U2-C).
    uint256 public constant RAW_MIN_QTY = 1_000;
    uint256 public constant RAW_MAX_QTY = 16_000;
    uint256 public constant RAW_MIN_MGC = 10_000_000;
    uint256 public constant RAW_MAX_MGC = 160_000_000;
    uint256 public constant PART_MIN_QTY = 375;
    uint256 public constant PART_MAX_QTY = 6_000;
    uint256 public constant PART_MIN_MGC = 10_800_000;
    uint256 public constant PART_MAX_MGC = 172_800_000;
    uint256 public constant MAX_SEATS = 16;

    address public immutable owner;
    mapping(bytes32 => Attempt) private _attempts;
    mapping(bytes32 => uint32) public admittedCount;
    mapping(bytes32 => bytes32) public activeAttemptId;
    mapping(address => bool) public hookUsed;
    mapping(address => bool) public routerUsed;
    mapping(address => bool) public vaultUsed;
    mapping(address => bool) public tokenUsed;
    mapping(bytes32 => bool) public domainUsed;

    constructor(address owner_) {
        if (owner_ == address(0)) revert Unauthorized();
        owner = owner_;
    }

    modifier onlyOwner() {
        if (msg.sender != owner) revert Unauthorized();
        _;
    }

    // ---------------------------------------------------------------- views

    function attempt(bytes32 attemptId) external view returns (Attempt memory) {
        return _attempts[attemptId];
    }

    function status(bytes32 attemptId) external view returns (Status) {
        return _attempts[attemptId].status;
    }

    /// @notice Whether post-swap reserves lie inside the native bounds of the pool (RAW when `isRaw`, else PART).
    function reserveInBounds(bool isRaw, uint256 qty, uint256 mgc) public pure returns (bool) {
        return isRaw
            ? (qty >= RAW_MIN_QTY && qty <= RAW_MAX_QTY && mgc >= RAW_MIN_MGC && mgc <= RAW_MAX_MGC)
            : (qty >= PART_MIN_QTY && qty <= PART_MAX_QTY && mgc >= PART_MIN_MGC && mgc <= PART_MAX_MGC);
    }

    // ---------------------------------------------------------------- admission

    /// @notice Admits an attempt described by an execution binding V2. A V1 binding has another ABI and is not accepted.
    function admit(ExecutionBindingV2.Binding calldata b, AuthRef calldata ref) external nonReentrant onlyOwner {
        if (b.chainId != block.chainid) revert WrongChain();
        _checkIdentity(b, ref);
        _checkWiring(b);
        address[] memory seats = _checkSeats(b);
        _checkSeparation(_roles(b), seats);
        PoolId rawPool = _checkBacking(b, seats);
        _recordUnique(b);

        bytes32 digest = ExecutionBindingV2.digest(b);
        _attempts[b.attemptId] = Attempt({
            status: Status.ADMITTED,
            attempt: b.attempt,
            firstTurn: b.firstTurn,
            chainId: b.chainId,
            logicalMatchId: b.logicalMatchId,
            bindingDigest: digest,
            rawPoolId: PoolId.unwrap(rawPool),
            journalDigest: bytes32(0),
            router: b.router,
            hook: b.hook,
            vault: b.vault,
            controller: b.controller,
            poolManager: b.poolManager,
            swapOperator: b.swapOperator,
            shockOperator: b.shockOperator
        });
        admittedCount[b.logicalMatchId] = b.attempt + 1;
        activeAttemptId[b.logicalMatchId] = b.attemptId;
        emit AttemptAdmitted(b.logicalMatchId, b.attemptId, digest, ref.authorization, b);
    }

    /// @dev Rows 1 and 2: chain, logical Match, dense attempt, previous attempt fenced, recomputed identities, and a
    /// non-zero first Turn (Turn numbers start at 1).
    function _checkIdentity(ExecutionBindingV2.Binding calldata b, AuthRef calldata ref) private view {
        if (b.firstTurn == 0) revert BadIdentity();
        if (b.logicalMatchId != MatchIdentityV1.logicalMatchId(ref.seasonId, ref.stage, ref.matchIndex)) {
            revert BadIdentity();
        }
        if (b.attempt != admittedCount[b.logicalMatchId]) revert BadIdentity();
        if (b.attempt > 0) {
            bytes32 previous = MatchIdentityV1.attemptId(b.logicalMatchId, b.attempt - 1);
            if (_attempts[previous].status != Status.FENCED) revert PreviousAttemptNotFenced();
        }
        if (b.attemptId != MatchIdentityV1.attemptId(b.logicalMatchId, b.attempt)) revert BadIdentity();
        AgentCapitalMarketHook hook = AgentCapitalMarketHook(b.hook);
        if (b.scenarioId == bytes32(0) || b.scenarioId != hook.scenarioId() || b.rulesetSha256 == bytes32(0)) {
            revert BadIdentity();
        }
        bytes32 domain = MatchIdentityV1.matchDomain(b.chainId, b.attemptId, b.scenarioId, b.rulesetSha256);
        if (b.matchDomain != domain || hook.matchDomain() != domain) revert BadIdentity();
        if (b.shockScheduleRoot != hook.shockScheduleRoot()) revert BadIdentity();
    }

    /// @dev Row 3: every role is read back from the contracts themselves, and the binding names this authority.
    function _checkWiring(ExecutionBindingV2.Binding calldata b) private view {
        if (b.authority != address(this)) revert BadWiring();
        AgentCapitalMarketHook hook = AgentCapitalMarketHook(b.hook);
        AgentCapitalSwapRouter router = AgentCapitalSwapRouter(b.router);
        if (
            hook.router() != b.router || address(router.hook()) != b.hook
                || address(hook.poolManager()) != b.poolManager || address(router.poolManager()) != b.poolManager
                || router.executor() != b.vault || hook.shockController() != address(this)
                || hook.controller() != b.controller || router.controller() != b.controller || hook.vault() != b.vault
                || !router.registryFrozen() || Currency.unwrap(hook.gc()) != b.gc
                || Currency.unwrap(hook.raw()) != b.raw || Currency.unwrap(hook.part()) != b.part
        ) revert BadWiring();
        SettlementCustodian custodian = SettlementCustodian(b.vault);
        if (
            custodian.authorizer() != address(this) || !custodian.bound() || address(custodian.router()) != b.router
                || address(custodian.hook()) != b.hook || custodian.gc() != b.gc || custodian.raw() != b.raw
                || custodian.part() != b.part
        ) revert BadWiring();
    }

    /// @dev Row 4: dense Seat map of 1 to MAX_SEATS non-zero accounts, nothing registered after the first gap, and the
    /// hash. The audited router accepts any uint8 index, so a registration after a gap would be a Seat that the binding,
    /// the route tables and the separation check (L3) do not see.
    function _checkSeats(ExecutionBindingV2.Binding calldata b) private view returns (address[] memory seats) {
        AgentCapitalSwapRouter router = AgentCapitalSwapRouter(b.router);
        seats = _readSeats(router);
        if (seats.length == 0 || ExecutionBindingV2.seatsHash(seats) != b.seatsHash) revert BadSeats();
        for (uint256 i = seats.length + 1; i <= type(uint8).max; ++i) {
            if (router.seatAccount(uint8(i)) != address(0)) revert BadSeats();
        }
    }

    function _readSeats(AgentCapitalSwapRouter router) private view returns (address[] memory seats) {
        address[] memory buffer = new address[](MAX_SEATS);
        uint256 count;
        while (true) {
            address account = router.seatAccount(uint8(count));
            if (account == address(0)) break;
            if (count == MAX_SEATS) revert BadSeats();
            buffer[count++] = account;
        }
        seats = new address[](count);
        for (uint256 i; i < count; ++i) {
            seats[i] = buffer[i];
        }
    }

    function _roles(ExecutionBindingV2.Binding calldata b) private view returns (address[] memory roles) {
        roles = new address[](12);
        roles[0] = b.controller;
        roles[1] = address(this);
        roles[2] = b.swapOperator;
        roles[3] = b.shockOperator;
        roles[4] = b.vault;
        roles[5] = b.hook;
        roles[6] = b.router;
        roles[7] = b.poolManager;
        roles[8] = owner;
        roles[9] = b.gc;
        roles[10] = b.raw;
        roles[11] = b.part;
    }

    /// @dev Row 5 (L3): every role and every Seat is non-zero and pairwise distinct. This subsumes: Seats disjoint
    /// from controller, authority, operators, vault, hook, router, manager, owner and tokens; the two operators
    /// distinct and disjoint from controller, vault, Seats and owner; controller none of the other roles.
    function _checkSeparation(address[] memory roles, address[] memory seats) private pure {
        uint256 total = roles.length + seats.length;
        address[] memory all = new address[](total);
        for (uint256 i; i < roles.length; ++i) {
            all[i] = roles[i];
        }
        for (uint256 i; i < seats.length; ++i) {
            all[roles.length + i] = seats[i];
        }
        for (uint256 i; i < total; ++i) {
            if (all[i] == address(0)) revert BadSeparation();
            for (uint256 j = i + 1; j < total; ++j) {
                if (all[i] == all[j]) revert BadSeparation();
            }
        }
    }

    /// @dev Rows 6 and 7: finalized tokens with the derived route tables, the exact genesis state declared by the V2
    /// binding, exact genesis allocation and funding, and seeded reserves inside the native bounds. Each of the four
    /// genesis reserve fields and `gcSupply` is compared with its live counterpart on its own; the token genesis
    /// hashes and the funding are then derived from that live state (equal to the fields by then), GC per pool seed
    /// (review finding F-1). Returns the RAW pool id, the only pool a shock may name.
    function _checkBacking(ExecutionBindingV2.Binding calldata b, address[] memory seats)
        private
        view
        returns (PoolId rawPool)
    {
        AgentCapitalMarketHook hook = AgentCapitalMarketHook(b.hook);
        bytes32 gcRoutes = _checkToken(b, AttemptToken(b.gc), false, seats);
        bytes32 rawRoutes = _checkToken(b, AttemptToken(b.raw), true, seats);
        bytes32 partRoutes = _checkToken(b, AttemptToken(b.part), false, seats);
        if (ExecutionBindingV2.combine(gcRoutes, rawRoutes, partRoutes) != b.routesHash) revert BadToken();

        rawPool = _poolId(b.gc, b.raw, b.hook);
        (uint256 rawQty, uint256 rawMgc) = hook.reserves(rawPool);
        (uint256 partQty, uint256 partMgc) = hook.reserves(_poolId(b.gc, b.part, b.hook));
        if (rawQty != b.rawGenesisQty) revert BadGenesis();
        if (rawMgc != b.rawGenesisMgc) revert BadGenesis();
        if (partQty != b.partGenesisQty) revert BadGenesis();
        if (partMgc != b.partGenesisMgc) revert BadGenesis();
        if (!reserveInBounds(true, rawQty, rawMgc) || !reserveInBounds(false, partQty, partMgc)) revert BadGenesis();

        // Native RAW and PART supply equal the pool maximum, so the custodian buffer can never be short (U2-B 7.2).
        if (AttemptToken(b.raw).totalSupply() != RAW_MAX_QTY || AttemptToken(b.part).totalSupply() != PART_MAX_QTY) {
            revert BadGenesis();
        }
        if (AttemptToken(b.gc).totalSupply() != b.gcSupply) revert BadGenesis();
        _checkGenesis(b, AttemptToken(b.gc), true, rawMgc, partMgc);
        _checkGenesis(b, AttemptToken(b.raw), false, rawQty, 0);
        _checkGenesis(b, AttemptToken(b.part), false, partQty, 0);
    }

    function _checkToken(ExecutionBindingV2.Binding calldata b, AttemptToken token, bool isRaw, address[] memory seats)
        private
        view
        returns (bytes32 routesHash)
    {
        if (!token.finalized() || token.deployer() != address(0)) revert BadToken();
        routesHash = ExecutionBindingV2.tokenRoutesHash(
            ExecutionBindingV2.routes(isRaw, b.router, b.poolManager, b.hook, b.vault, b.controller, seats)
        );
        if (token.routesHash() != routesHash) revert BadToken();
    }

    /// @dev For GC (`isGc`) the pool seeds are `seedA` = RAW-pool mGC and `seedB` = PART-pool mGC, hashed separately;
    /// for RAW or PART `seedA` is the pool quantity and `seedB` is zero.
    function _checkGenesis(
        ExecutionBindingV2.Binding calldata b,
        AttemptToken token,
        bool isGc,
        uint256 seedA,
        uint256 seedB
    ) private view {
        uint256 seed = seedA + seedB;
        uint256 supply = token.totalSupply();
        if (supply < seed) revert BadGenesis();
        bytes32 genesis = isGc
            ? ExecutionBindingV2.gcGenesisHash(b.controller, b.vault, seedA, seedB, supply)
            : ExecutionBindingV2.tokenGenesisHash(b.controller, b.vault, seed, supply);
        if (token.genesisHash() != genesis) revert BadGenesis();
        // Exact funding: the manager holds the seed (ERC-20 and the hook's ERC-6909 claim); the custodian holds the rest;
        // nobody else (controller, hook, router, Seats) holds anything.
        uint256 claims = IPoolManager(b.poolManager).balanceOf(b.hook, uint256(uint160(address(token))));
        if (
            claims != seed || token.balanceOf(b.poolManager) != seed || token.balanceOf(b.vault) != supply - seed
                || token.balanceOf(b.controller) != 0 || token.balanceOf(b.hook) != 0 || token.balanceOf(b.router) != 0
        ) revert BadGenesis();
    }

    /// @dev Row 8: every artifact is single-use across attempts.
    function _recordUnique(ExecutionBindingV2.Binding calldata b) private {
        if (
            hookUsed[b.hook] || routerUsed[b.router] || vaultUsed[b.vault] || tokenUsed[b.gc] || tokenUsed[b.raw]
                || tokenUsed[b.part] || domainUsed[b.matchDomain] || _attempts[b.attemptId].status != Status.NONE
        ) revert AlreadyUsed();
        hookUsed[b.hook] = true;
        routerUsed[b.router] = true;
        vaultUsed[b.vault] = true;
        tokenUsed[b.gc] = true;
        tokenUsed[b.raw] = true;
        tokenUsed[b.part] = true;
        domainUsed[b.matchDomain] = true;
    }

    function _poolId(address gcToken, address resource, address hook) private pure returns (PoolId) {
        (address c0, address c1) = gcToken < resource ? (gcToken, resource) : (resource, gcToken);
        return PoolKey(Currency.wrap(c0), Currency.wrap(c1), 0, 1, IHooks(hook)).toId();
    }

    // ---------------------------------------------------------------- execution (admitted attempts only)

    /// @notice One swap of the attempt's sequence. `bindingDigest` must be the admitted V2 digest of `attemptId` and the
    /// swap Turn (carried in the operation and bound into its logical key by the hook) must not precede the attempt's
    /// `firstTurn`; the custodian checks the deadline, the next ordinal, the expected pre-state and the exact amounts.
    function executeSwap(bytes32 attemptId, bytes32 bindingDigest, SettlementCustodian.CustodianOp calldata op)
        external
        nonReentrant
        returns (uint256 amountIn, uint256 amountOut)
    {
        Attempt storage a = _live(attemptId);
        if (msg.sender != a.swapOperator) revert Unauthorized();
        if (bindingDigest != a.bindingDigest) revert BindingMismatch();
        if (op.swap.turn < a.firstTurn) revert TurnBeforeFirstTurn();
        if (address(op.swap.key.hooks) != a.hook) revert WrongHook();
        if (op.swap.amountSpecified >= 0) revert NotExactInput();
        return SettlementCustodian(a.vault).settleSwap(op);
    }

    /// @notice One RAW shock of the attempt's sequence (the only shock entry point; the hook accepts shocks from this
    /// contract only). Validation, ordinal consumption, the hook's shock and the post-state check run in one
    /// transaction. The hook still verifies the Merkle proof, the magnitude range and duplicates (`DuplicateShock`), and
    /// alone performs the reserve adjustment. A zero-realized shock consumes its ordinal and its logical key. A shock for a
    /// Turn before the attempt's `firstTurn` is refused (`TurnBeforeFirstTurn`).
    function executeShock(ShockOp calldata op) external nonReentrant {
        Attempt storage a = _live(op.attemptId);
        if (msg.sender != a.shockOperator) revert Unauthorized();
        if (op.bindingDigest != a.bindingDigest) revert BindingMismatch();
        if (address(op.key.hooks) != a.hook) revert WrongHook();
        PoolId pool = op.key.toId();
        if (PoolId.unwrap(pool) != a.rawPoolId) revert WrongPool();
        if (op.turn < a.firstTurn) revert TurnBeforeFirstTurn();
        AgentCapitalMarketHook hook = AgentCapitalMarketHook(a.hook);
        if (
            op.logicalKey
                != OperationIdentity.logicalShockKey(
                    block.chainid, address(hook), hook.matchDomain(), hook.scenarioId(), op.turn, pool
                )
        ) revert BadShockKey();
        (uint256 prevQty, uint256 prevMgc) = hook.reserves(pool);
        if (prevQty != op.expectedPrevQty || prevMgc != op.expectedPrevMgc) revert StaleState();
        SettlementCustodian(a.vault).consumeShockOrdinal(op.ordinal, op.deadlineBlock, op.logicalKey);
        hook.applyRawShock(op.key, op.turn, op.inject, op.magnitudePercent, op.proof);
        (uint256 nextQty, uint256 nextMgc) = hook.reserves(pool);
        if (nextQty != op.expectedNextQty || nextMgc != prevMgc) revert ShockMismatch();
        emit ShockSettled(
            op.attemptId, op.ordinal, op.logicalKey, op.turn, op.inject, op.magnitudePercent, prevQty, prevMgc, nextQty
        );
    }

    function _live(bytes32 attemptId) private view returns (Attempt storage a) {
        a = _attempts[attemptId];
        if (a.status != Status.ADMITTED) revert NotAdmitted();
        if (block.chainid != a.chainId) revert WrongChain();
    }

    // ---------------------------------------------------------------- governance

    /// @notice Replace the operator keys without redeploying anything. The separation rule is re-run.
    function rotateOperators(bytes32 attemptId, address newSwapOperator, address newShockOperator)
        external
        nonReentrant
        onlyOwner
    {
        Attempt storage a = _live(attemptId);
        AgentCapitalMarketHook hook = AgentCapitalMarketHook(a.hook);
        address[] memory roles = new address[](12);
        roles[0] = a.controller;
        roles[1] = address(this);
        roles[2] = newSwapOperator;
        roles[3] = newShockOperator;
        roles[4] = a.vault;
        roles[5] = a.hook;
        roles[6] = a.router;
        roles[7] = a.poolManager;
        roles[8] = owner;
        roles[9] = Currency.unwrap(hook.gc());
        roles[10] = Currency.unwrap(hook.raw());
        roles[11] = Currency.unwrap(hook.part());
        _checkSeparation(roles, _readSeats(AgentCapitalSwapRouter(a.router)));
        a.swapOperator = newSwapOperator;
        a.shockOperator = newShockOperator;
        emit OperatorsRotated(attemptId, newSwapOperator, newShockOperator);
    }

    /// @notice Irreversible. Both entry points revert from now on, and because the custodian accepts only this
    /// contract the attempt is inert.
    function fence(bytes32 attemptId, bytes32 journalDigest) external onlyOwner {
        Attempt storage a = _attempts[attemptId];
        if (a.status != Status.ADMITTED) revert NotAdmitted();
        a.status = Status.FENCED;
        a.journalDigest = journalDigest;
        if (activeAttemptId[a.logicalMatchId] == attemptId) activeAttemptId[a.logicalMatchId] = bytes32(0);
        emit AttemptFenced(attemptId, journalDigest);
    }

    /// @notice Irreversible. A completed logical Match admits no further attempt (the next one needs `FENCED`).
    function complete(bytes32 attemptId, bytes32 journalDigest) external onlyOwner {
        Attempt storage a = _attempts[attemptId];
        if (a.status != Status.ADMITTED) revert NotAdmitted();
        a.status = Status.COMPLETED;
        a.journalDigest = journalDigest;
        if (activeAttemptId[a.logicalMatchId] == attemptId) activeAttemptId[a.logicalMatchId] = bytes32(0);
        emit AttemptCompleted(attemptId, journalDigest);
    }
}
