// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Script} from "@uniswap/v4-core/lib/forge-std/src/Script.sol";
import {PoolManager} from "@uniswap/v4-core/src/PoolManager.sol";
import {IPoolManager} from "@uniswap/v4-core/src/interfaces/IPoolManager.sol";
import {IHooks} from "@uniswap/v4-core/src/interfaces/IHooks.sol";
import {Currency} from "@uniswap/v4-core/src/types/Currency.sol";
import {PoolKey} from "@uniswap/v4-core/src/types/PoolKey.sol";
import {PoolId, PoolIdLibrary} from "@uniswap/v4-core/src/types/PoolId.sol";
import {HookMiner} from "@uniswap/v4-periphery/src/utils/HookMiner.sol";
import {AgentCapitalMarketHook} from "../src/AgentCapitalMarketHook.sol";
import {AgentCapitalSwapRouter} from "../src/AgentCapitalSwapRouter.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {AttemptToken} from "../src/tokens/AttemptToken.sol";
import {ExecutionBindingV2} from "../src/lib/ExecutionBindingV2.sol";
import {OperationIdentity} from "../src/OperationIdentity.sol";
import {Strings} from "@openzeppelin/contracts/utils/Strings.sol";
import {MatchIdentityV1} from "../src/lib/MatchIdentityV1.sol";

/// The hook and router take their controller from msg.sender. The deterministic proxy creates
/// this controller, which creates and seeds the hook in its own call context.
contract U2AttemptController {
    address public immutable deployer;
    bool public setupSealed;

    constructor(address deployer_) {
        deployer = deployer_;
    }

    modifier duringSetup() {
        require(msg.sender == deployer && !setupSealed, "setup unavailable");
        _;
    }

    function deploy(bytes calldata initCode, bytes32 salt, bool deterministic)
        external
        duringSetup
        returns (address instance)
    {
        bytes memory code = initCode;
        assembly ("memory-safe") {
            switch deterministic
            case 0 { instance := create(0, add(code, 32), mload(code)) }
            default { instance := create2(0, add(code, 32), mload(code), salt) }
        }
        require(instance != address(0), "creation failed");
    }

    function setup(address target, bytes calldata data) external duringSetup {
        (bool ok, bytes memory result) = target.call(data);
        if (!ok) {
            assembly ("memory-safe") { revert(add(result, 32), mload(result)) }
        }
    }

    function seal() external duringSetup {
        setupSealed = true;
    }
}

contract DeployU2Attempt is Script {
    using PoolIdLibrary for PoolKey;

    address private constant FACTORY = 0x4e59b44847b379578588920cA78FbF26c0B4956C;

    function run(string calldata inputPath, string calldata outputPath) external {
        string memory input = vm.readFile(inputPath);
        ExecutionBindingV2.Binding memory b;
        DeploymentAuthority.AuthRef memory ref;
        b.chainId = vm.parseJsonUint(input, ".chainId");
        require(b.chainId == 31337 && b.chainId == block.chainid, "local chain 31337 required");
        ref.seasonId = vm.parseJsonBytes32(input, ".seasonId");
        uint256 stage = vm.parseJsonUint(input, ".stage");
        uint256 index = vm.parseJsonUint(input, ".matchIndex");
        uint256 first = vm.parseJsonUint(input, ".firstTurn");
        uint256 count = vm.parseJsonUint(input, ".seatCount");
        uint256 turns = vm.parseJsonUint(input, ".scenarioTurns");
        uint256 authorizedFirst = vm.parseJsonUint(input, ".authorizedFirstTurn");
        uint256 authorizedLast = vm.parseJsonUint(input, ".authorizedLastTurn");
        require(
            authorizedFirst > 0 && authorizedFirst <= first && first <= authorizedLast && authorizedLast <= turns
                && turns <= type(uint32).max,
            "execution range"
        );
        uint256[] memory shockTurns = vm.parseJsonUintArray(input, ".shockTurns");
        bool[] memory inject = vm.parseJsonBoolArray(input, ".shockInject");
        uint256[] memory magnitude = vm.parseJsonUintArray(input, ".shockMagnitudePercent");
        require(shockTurns.length == inject.length && inject.length == magnitude.length, "shock array lengths");
        uint256 prior;
        for (uint256 i; i < shockTurns.length; ++i) {
            require(prior < shockTurns[i] && shockTurns[i] <= turns, "shock turns must be unique and ordered");
            require(magnitude[i] <= type(uint64).max, "shock magnitude");
            prior = shockTurns[i];
        }
        require(stage <= type(uint8).max && index <= type(uint32).max, "match range");
        require(first > 0 && first <= type(uint32).max && count > 0 && count <= 16, "turn or seats");
        ref.stage = uint8(stage);
        ref.matchIndex = uint32(index);
        b.firstTurn = uint32(first);
        b.scenarioId = vm.parseJsonBytes32(input, ".scenarioId");
        b.rulesetSha256 = vm.parseJsonBytes32(input, ".rulesetSha256");
        b.shockScheduleRoot = vm.parseJsonBytes32(input, ".shockScheduleRoot");
        b.rawGenesisQty = _amount(input, ".rawQty");
        b.rawGenesisMgc = _amount(input, ".rawMgc");
        b.partGenesisQty = _amount(input, ".partQty");
        b.partGenesisMgc = _amount(input, ".partMgc");
        b.gcSupply = _amount(input, ".gcSupply");

        address owner = vm.parseJsonAddress(input, ".owner");
        address deployer = vm.parseJsonAddress(input, ".controllerDeployer");
        b.swapOperator = vm.parseJsonAddress(input, ".swapOperator");
        b.shockOperator = vm.parseJsonAddress(input, ".shockOperator");
        require(
            deployer != address(0) && owner != address(0) && b.swapOperator != address(0)
                && b.shockOperator != address(0) && deployer != owner && deployer != b.swapOperator
                && deployer != b.shockOperator && owner != b.swapOperator && owner != b.shockOperator
                && b.swapOperator != b.shockOperator,
            "distinct roles"
        );
        if (vm.keyExistsJson(input, ".authority")) b.authority = vm.parseJsonAddress(input, ".authority");
        if (b.authority == address(0)) {
            vm.broadcast(deployer);
            b.authority = address(new DeploymentAuthority(owner));
        }
        DeploymentAuthority authority = DeploymentAuthority(b.authority);
        require(authority.owner() == owner, "authority owner");

        b.logicalMatchId = MatchIdentityV1.logicalMatchId(ref.seasonId, ref.stage, ref.matchIndex);
        b.attempt = authority.admittedCount(b.logicalMatchId);
        b.attemptId = MatchIdentityV1.attemptId(b.logicalMatchId, b.attempt);
        b.matchDomain = MatchIdentityV1.matchDomain(b.chainId, b.attemptId, b.scenarioId, b.rulesetSha256);
        ref.authorization = keccak256(abi.encode("U2 local attempt", b.attemptId));
        address[] memory seats = new address[](count);
        for (uint256 i; i < count; ++i) seats[i] = address(uint160(0x5000 + i));
        b.seatsHash = ExecutionBindingV2.seatsHash(seats);

        vm.startBroadcast(deployer);
        b.poolManager = address(new PoolManager(deployer));
        U2AttemptController controller = new U2AttemptController{salt: b.attemptId}(deployer);
        require(
            address(controller)
                == HookMiner.computeAddress(
                    FACTORY,
                    uint256(b.attemptId),
                    abi.encodePacked(type(U2AttemptController).creationCode, abi.encode(deployer))
                ),
            "unexpected CREATE2 factory"
        );
        b.controller = address(controller);
        (PoolKey memory rawKey, PoolKey memory partKey) = _setup(controller, b, seats);
        vm.stopBroadcast();

        require(_scheduleRoot(b, shockTurns, inject, magnitude) == b.shockScheduleRoot, "shock schedule root");
        vm.broadcast(owner);
        authority.admit(b, ref);
        DeploymentAuthority.Attempt memory admitted = authority.attempt(b.attemptId);
        _write(outputPath, b, admitted.bindingDigest, rawKey, partKey, seats, owner, deployer);
    }

    function _scheduleRoot(
        ExecutionBindingV2.Binding memory b,
        uint256[] memory turns,
        bool[] memory inject,
        uint256[] memory magnitude
    ) private pure returns (bytes32) {
        if (turns.length == 0) return keccak256("U2 empty shock schedule");
        bytes32[] memory leaves = new bytes32[](turns.length);
        for (uint256 i; i < turns.length; ++i) {
            leaves[i] = OperationIdentity.shockLeaf(
                b.chainId, b.matchDomain, b.scenarioId, uint32(turns[i]), b.raw, inject[i], magnitude[i]
            );
        }
        for (uint256 length = leaves.length; length > 1; length = (length + 1) / 2) {
            for (uint256 i; i < length / 2; ++i) {
                (bytes32 a, bytes32 c) = (leaves[2 * i], leaves[2 * i + 1]);
                leaves[i] = a < c ? keccak256(abi.encode(a, c)) : keccak256(abi.encode(c, a));
            }
            if (length % 2 != 0) leaves[length / 2] = leaves[length - 1];
        }
        return leaves[0];
    }

    function _amount(string memory input, string memory key) private pure returns (uint256 amount) {
        amount = vm.parseJsonUint(input, key);
        require(amount <= type(uint128).max, "amount exceeds u128");
    }

    function _setup(U2AttemptController c, ExecutionBindingV2.Binding memory b, address[] memory seats)
        private
        returns (PoolKey memory rawKey, PoolKey memory partKey)
    {
        b.vault = c.deploy(abi.encodePacked(type(SettlementCustodian).creationCode, abi.encode(b.authority)), 0, false);
        b.gc = _token(c, "Game Credit", "GC", 3);
        b.raw = _token(c, "Raw Material", "RAW", 0);
        b.part = _token(c, "Part", "PART", 0);
        b.router = c.deploy(
            abi.encodePacked(type(AgentCapitalSwapRouter).creationCode, abi.encode(b.poolManager, b.vault)), 0, false
        );
        bytes memory args = abi.encode(
            b.poolManager,
            b.router,
            b.gc,
            b.raw,
            b.part,
            b.authority,
            b.vault,
            b.matchDomain,
            b.scenarioId,
            b.shockScheduleRoot
        );
        (address predicted, bytes32 salt) =
            HookMiner.find(address(c), 0x2a88, type(AgentCapitalMarketHook).creationCode, args);
        b.hook = c.deploy(abi.encodePacked(type(AgentCapitalMarketHook).creationCode, args), salt, true);
        require(predicted == b.hook, "hook address");
        c.setup(b.router, abi.encodeCall(AgentCapitalSwapRouter.bindHook, (AgentCapitalMarketHook(b.hook))));
        for (uint256 i; i < seats.length; ++i) {
            c.setup(b.router, abi.encodeCall(AgentCapitalSwapRouter.registerSeat, (uint8(i), seats[i])));
        }
        c.setup(b.router, abi.encodeCall(AgentCapitalSwapRouter.freezeSeatRegistry, ()));
        c.setup(
            b.vault,
            abi.encodeCall(
                SettlementCustodian.bind,
                (AgentCapitalSwapRouter(b.router), AgentCapitalMarketHook(b.hook), b.gc, b.raw, b.part)
            )
        );

        AttemptToken.Route[] memory common =
            ExecutionBindingV2.routes(false, b.router, b.poolManager, b.hook, b.vault, b.controller, seats);
        AttemptToken.Route[] memory rawRoutes =
            ExecutionBindingV2.routes(true, b.router, b.poolManager, b.hook, b.vault, b.controller, seats);
        bytes32 commonHash = ExecutionBindingV2.tokenRoutesHash(common);
        b.routesHash = ExecutionBindingV2.combine(commonHash, ExecutionBindingV2.tokenRoutesHash(rawRoutes), commonHash);
        _finalize(c, b, b.gc, common, b.rawGenesisMgc, b.partGenesisMgc, b.gcSupply);
        _finalize(c, b, b.raw, rawRoutes, b.rawGenesisQty, 0, 16_000);
        _finalize(c, b, b.part, common, b.partGenesisQty, 0, 6_000);
        rawKey = _key(b, b.raw);
        partKey = _key(b, b.part);
        _seed(c, b, rawKey, b.rawGenesisQty, b.rawGenesisMgc);
        _seed(c, b, partKey, b.partGenesisQty, b.partGenesisMgc);
        c.seal();
    }

    function _token(U2AttemptController c, string memory name, string memory symbol, uint8 decimals)
        private
        returns (address)
    {
        return c.deploy(abi.encodePacked(type(AttemptToken).creationCode, abi.encode(name, symbol, decimals)), 0, false);
    }

    function _finalize(
        U2AttemptController c,
        ExecutionBindingV2.Binding memory b,
        address token,
        AttemptToken.Route[] memory routes,
        uint256 seed,
        uint256 secondSeed,
        uint256 supply
    ) private {
        uint256 vaultIndex = token == b.gc ? 2 : 1;
        address[] memory holders = new address[](vaultIndex + 1);
        uint256[] memory amounts = new uint256[](vaultIndex + 1);
        holders[0] = b.controller;
        amounts[0] = seed;
        if (vaultIndex == 2) {
            holders[1] = b.controller;
            amounts[1] = secondSeed;
        }
        holders[vaultIndex] = b.vault;
        amounts[vaultIndex] = supply - seed - secondSeed;
        c.setup(token, abi.encodeCall(AttemptToken.finalize, (routes, holders, amounts)));
    }

    function _key(ExecutionBindingV2.Binding memory b, address resource) private pure returns (PoolKey memory) {
        (address c0, address c1) = b.gc < resource ? (b.gc, resource) : (resource, b.gc);
        return PoolKey(Currency.wrap(c0), Currency.wrap(c1), 0, 1, IHooks(b.hook));
    }

    function _seed(
        U2AttemptController c,
        ExecutionBindingV2.Binding memory b,
        PoolKey memory key,
        uint256 qty,
        uint256 mgc
    ) private {
        c.setup(b.poolManager, abi.encodeCall(IPoolManager.initialize, (key, uint160(1 << 96))));
        c.setup(b.hook, abi.encodeCall(AgentCapitalMarketHook.seed, (key, qty, mgc)));
    }

    function _write(
        string calldata path,
        ExecutionBindingV2.Binding memory b,
        bytes32 digest,
        PoolKey memory rawKey,
        PoolKey memory partKey,
        address[] memory seats,
        address owner,
        address deployer
    ) private {
        string memory k = "binding";
        vm.serializeBytes32(k, "logicalMatchId", b.logicalMatchId);
        vm.serializeUint(k, "attempt", b.attempt);
        vm.serializeBytes32(k, "attemptId", b.attemptId);
        vm.serializeBytes32(k, "scenarioId", b.scenarioId);
        vm.serializeBytes32(k, "rulesetSha256", b.rulesetSha256);
        vm.serializeUint(k, "chainId", b.chainId);
        vm.serializeBytes32(k, "matchDomain", b.matchDomain);
        vm.serializeUint(k, "firstTurn", b.firstTurn);
        vm.serializeAddress(k, "poolManager", b.poolManager);
        vm.serializeAddress(k, "hook", b.hook);
        vm.serializeAddress(k, "router", b.router);
        vm.serializeAddress(k, "gc", b.gc);
        vm.serializeAddress(k, "raw", b.raw);
        vm.serializeAddress(k, "part", b.part);
        vm.serializeAddress(k, "vault", b.vault);
        vm.serializeAddress(k, "controller", b.controller);
        vm.serializeAddress(k, "authority", b.authority);
        vm.serializeAddress(k, "swapOperator", b.swapOperator);
        vm.serializeAddress(k, "shockOperator", b.shockOperator);
        vm.serializeBytes32(k, "shockScheduleRoot", b.shockScheduleRoot);
        vm.serializeBytes32(k, "seatsHash", b.seatsHash);
        vm.serializeBytes32(k, "routesHash", b.routesHash);
        vm.serializeString(k, "rawGenesisQty", Strings.toString(b.rawGenesisQty));
        vm.serializeString(k, "rawGenesisMgc", Strings.toString(b.rawGenesisMgc));
        vm.serializeString(k, "partGenesisQty", Strings.toString(b.partGenesisQty));
        vm.serializeString(k, "partGenesisMgc", Strings.toString(b.partGenesisMgc));
        string memory bindingJson = vm.serializeString(k, "gcSupply", Strings.toString(b.gcSupply));
        k = "attempt";
        vm.serializeBytes32(k, "attemptId", b.attemptId);
        vm.serializeBytes32(k, "bindingDigest", digest);
        vm.serializeAddress(k, "owner", owner);
        vm.serializeAddress(k, "controllerDeployer", deployer);
        vm.serializeAddress(k, "create2Factory", FACTORY);
        vm.serializeAddress(k, "seats", seats);
        vm.serializeString(k, "binding", "");
        vm.serializeString(k, "rawPool", "");
        vm.writeJson(vm.serializeString(k, "partPool", ""), path);
        vm.writeJson(bindingJson, path, ".binding");
        vm.writeJson(_poolJson("rawPool", rawKey), path, ".rawPool");
        vm.writeJson(_poolJson("partPool", partKey), path, ".partPool");
    }

    function _poolJson(string memory k, PoolKey memory key) private returns (string memory) {
        vm.serializeAddress(k, "currency0", Currency.unwrap(key.currency0));
        vm.serializeAddress(k, "currency1", Currency.unwrap(key.currency1));
        vm.serializeUint(k, "fee", key.fee);
        vm.serializeInt(k, "tickSpacing", key.tickSpacing);
        vm.serializeAddress(k, "hooks", address(key.hooks));
        return vm.serializeBytes32(k, "poolId", PoolId.unwrap(key.toId()));
    }
}

