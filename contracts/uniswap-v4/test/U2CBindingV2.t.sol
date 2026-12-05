// SPDX-License-Identifier: MIT
pragma solidity 0.8.26;

import {Test} from "@uniswap/v4-core/lib/forge-std/src/Test.sol";
import {AttemptFixture} from "./AttemptFixture.sol";
import {DeploymentAuthority} from "../src/DeploymentAuthority.sol";
import {SettlementCustodian} from "../src/SettlementCustodian.sol";
import {ExecutionBindingV1} from "../src/lib/ExecutionBindingV1.sol";
import {ExecutionBindingV2} from "../src/lib/ExecutionBindingV2.sol";
import {AttemptToken} from "../src/tokens/AttemptToken.sol";

/// @dev The pre-V2 admission ABI, to show that the authority no longer has it.
interface IAdmitV1 {
    function admit(ExecutionBindingV1.Binding calldata b, DeploymentAuthority.AuthRef calldata ref) external;
}

/// @notice The Solidity V2 digest and derivations equal the independent Rust vectors (`test/vectors/binding_v2_vectors.json`,
/// written by `identity-rs/examples/gen_binding_v2_vectors.rs`).
contract U2CBindingV2VectorTest is Test {
    string private constant FILE = "test/vectors/binding_v2_vectors.json";

    function _p(uint256 i, string memory f) private pure returns (string memory) {
        return string.concat(".binding[", vm.toString(i), "].", f);
    }

    function _row(string memory json, uint256 n) internal pure returns (ExecutionBindingV2.Binding memory b) {
        b.logicalMatchId = vm.parseJsonBytes32(json, _p(n, "logicalMatchId"));
        b.attempt = uint32(vm.parseJsonUint(json, _p(n, "attempt")));
        b.attemptId = vm.parseJsonBytes32(json, _p(n, "attemptId"));
        b.scenarioId = vm.parseJsonBytes32(json, _p(n, "scenarioId"));
        b.rulesetSha256 = vm.parseJsonBytes32(json, _p(n, "rulesetSha256"));
        b.chainId = vm.parseJsonUint(json, _p(n, "chainId"));
        b.matchDomain = vm.parseJsonBytes32(json, _p(n, "matchDomain"));
        uint256 firstTurn = vm.parseJsonUint(json, _p(n, "firstTurn"));
        assertLe(firstTurn, type(uint32).max);
        b.firstTurn = uint32(firstTurn);
        b.poolManager = vm.parseJsonAddress(json, _p(n, "poolManager"));
        b.hook = vm.parseJsonAddress(json, _p(n, "hook"));
        b.router = vm.parseJsonAddress(json, _p(n, "router"));
        b.gc = vm.parseJsonAddress(json, _p(n, "gc"));
        b.raw = vm.parseJsonAddress(json, _p(n, "raw"));
        b.part = vm.parseJsonAddress(json, _p(n, "part"));
        b.vault = vm.parseJsonAddress(json, _p(n, "vault"));
        b.controller = vm.parseJsonAddress(json, _p(n, "controller"));
        b.authority = vm.parseJsonAddress(json, _p(n, "authority"));
        b.swapOperator = vm.parseJsonAddress(json, _p(n, "swapOperator"));
        b.shockOperator = vm.parseJsonAddress(json, _p(n, "shockOperator"));
        b.shockScheduleRoot = vm.parseJsonBytes32(json, _p(n, "shockScheduleRoot"));
        b.seatsHash = vm.parseJsonBytes32(json, _p(n, "seatsHash"));
        b.routesHash = vm.parseJsonBytes32(json, _p(n, "routesHash"));
        b.rawGenesisQty = vm.parseJsonUint(json, _p(n, "rawGenesisQty"));
        b.rawGenesisMgc = vm.parseJsonUint(json, _p(n, "rawGenesisMgc"));
        b.partGenesisQty = vm.parseJsonUint(json, _p(n, "partGenesisQty"));
        b.partGenesisMgc = vm.parseJsonUint(json, _p(n, "partGenesisMgc"));
        b.gcSupply = vm.parseJsonUint(json, _p(n, "gcSupply"));
    }

    function testV2TypehashMatchesVector() public view {
        string memory json = vm.readFile(FILE);
        assertEq(vm.parseJsonString(json, ".typehash.string"), ExecutionBindingV2.BINDING_TYPE_V2);
        assertEq(ExecutionBindingV2.BINDING_TYPEHASH_V2, vm.parseJsonBytes32(json, ".typehash.hash"));
        assertEq(ExecutionBindingV2.BINDING_TYPEHASH_V2, keccak256(bytes(vm.parseJsonString(json, ".typehash.string"))));
        // The V1 typehash recorded as rejected is the historical V1 one, and differs.
        assertEq(ExecutionBindingV1.BINDING_TYPEHASH_V1, vm.parseJsonBytes32(json, ".rejectedV1Typehash.hash"));
        assertTrue(ExecutionBindingV1.BINDING_TYPEHASH_V1 != ExecutionBindingV2.BINDING_TYPEHASH_V2);
    }

    function testV2DigestAndDerivedGenesisVectors() public view {
        string memory json = vm.readFile(FILE);
        uint256 n;
        bool firstTurnVaries;
        uint32 firstTurn0;
        while (vm.keyExists(json, _p(n, "expected"))) {
            ExecutionBindingV2.Binding memory b = _row(json, n);
            assertEq(ExecutionBindingV2.digest(b), vm.parseJsonBytes32(json, _p(n, "expected")), vm.toString(n));
            assertEq(ExecutionBindingV2.gcBackingMgc(b), vm.parseJsonUint(json, _p(n, "derived.gcBackingMgc")));
            (bytes32 g, bytes32 r, bytes32 q) = ExecutionBindingV2.genesisHashes(b);
            assertEq(g, vm.parseJsonBytes32(json, _p(n, "derived.gcGenesisHash")), vm.toString(n));
            assertEq(r, vm.parseJsonBytes32(json, _p(n, "derived.rawGenesisHash")), vm.toString(n));
            assertEq(q, vm.parseJsonBytes32(json, _p(n, "derived.partGenesisHash")), vm.toString(n));
            if (n == 0) firstTurn0 = b.firstTurn;
            else if (b.firstTurn != firstTurn0) firstTurnVaries = true;
            ++n;
        }
        assertGe(n, 3);
        assertTrue(firstTurnVaries, "a row with another firstTurn");
    }

    function testV2SeatsAndRoutesVectors() public view {
        string memory json = vm.readFile(FILE);
        uint256 n;
        while (vm.keyExists(json, string.concat(".seatsHash[", vm.toString(n), "].expected"))) {
            string memory k = string.concat(".seatsHash[", vm.toString(n), "]");
            assertEq(
                ExecutionBindingV2.seatsHash(vm.parseJsonAddressArray(json, string.concat(k, ".seats"))),
                vm.parseJsonBytes32(json, string.concat(k, ".expected"))
            );
            ++n;
        }
        assertGe(n, 4);
        n = 0;
        while (vm.keyExists(json, string.concat(".routes[", vm.toString(n), "].expected"))) {
            string memory k = string.concat(".routes[", vm.toString(n), "]");
            AttemptToken.Route[] memory table = ExecutionBindingV2.routes(
                vm.parseJsonBool(json, string.concat(k, ".isRaw")),
                vm.parseJsonAddress(json, string.concat(k, ".router")),
                vm.parseJsonAddress(json, string.concat(k, ".manager")),
                vm.parseJsonAddress(json, string.concat(k, ".hook")),
                vm.parseJsonAddress(json, string.concat(k, ".vault")),
                vm.parseJsonAddress(json, string.concat(k, ".controller")),
                vm.parseJsonAddressArray(json, string.concat(k, ".seats"))
            );
            assertEq(
                ExecutionBindingV2.tokenRoutesHash(table), vm.parseJsonBytes32(json, string.concat(k, ".expected"))
            );
            ++n;
        }
        assertGe(n, 4);
    }

    /// Each of the four individual genesis reserve fields, gcSupply and firstTurn changes the digest; so do swapping
    /// the RAW and PART quantities and moving mGC between the pools (same aggregate backing).
    function testV2DigestSensitivity() public view {
        ExecutionBindingV2.Binding memory base = _row(vm.readFile(FILE), 0);
        bytes32 d = ExecutionBindingV2.digest(base);
        for (uint256 f; f < 9; ++f) {
            ExecutionBindingV2.Binding memory x = abi.decode(abi.encode(base), (ExecutionBindingV2.Binding));
            if (f == 0) x.rawGenesisQty += 1;
            if (f == 1) x.rawGenesisMgc += 1;
            if (f == 2) x.partGenesisQty += 1;
            if (f == 3) x.partGenesisMgc += 1;
            if (f == 4) x.gcSupply += 1;
            if (f == 5) x.firstTurn += 1;
            if (f == 6) (x.rawGenesisQty, x.partGenesisQty) = (base.partGenesisQty, base.rawGenesisQty);
            if (f == 7) (x.rawGenesisMgc, x.partGenesisMgc) = (base.rawGenesisMgc + 1, base.partGenesisMgc - 1);
            if (f == 8) x.firstTurn = type(uint32).max;
            assertTrue(ExecutionBindingV2.digest(x) != d, vm.toString(f));
            if (f == 7) assertEq(ExecutionBindingV2.gcBackingMgc(x), ExecutionBindingV2.gcBackingMgc(base));
        }
    }
}

/// @notice Admission accepts only V2 and verifies the exact production initialization against the V2 fields; both
/// execution entry points require the admitted V2 digest; `firstTurn` is an immutable per-attempt anchor that both
/// entry points enforce.
contract U2CBindingV2AdmissionTest is AttemptFixture {
    Attempt internal a;

    function setUp() public {
        _deployInfra();
        a = _deployAdmitted();
    }

    function _copy(ExecutionBindingV2.Binding memory b) private pure returns (ExecutionBindingV2.Binding memory c) {
        c = abi.decode(abi.encode(b), (ExecutionBindingV2.Binding));
    }

    function _fresh(uint32 matchIndex) private returns (Attempt memory x) {
        Params memory p = _params();
        p.matchIndex = matchIndex;
        x = _build(p);
    }

    function _admitReverts(Attempt memory x, ExecutionBindingV2.Binding memory b, bytes4 reason) private {
        vm.prank(OWNER);
        vm.expectRevert(reason);
        authority.admit(b, x.ref);
    }

    /// The V1 binding of the same deployment (F-1 genesis meaning): what an un-migrated caller would present.
    function _v1Of(Attempt memory x) internal view returns (ExecutionBindingV1.Binding memory v) {
        ExecutionBindingV2.Binding memory b = x.binding;
        v.logicalMatchId = b.logicalMatchId;
        v.attempt = b.attempt;
        v.attemptId = b.attemptId;
        v.scenarioId = b.scenarioId;
        v.rulesetSha256 = b.rulesetSha256;
        v.chainId = b.chainId;
        v.matchDomain = b.matchDomain;
        v.poolManager = b.poolManager;
        v.hook = b.hook;
        v.router = b.router;
        v.gc = b.gc;
        v.raw = b.raw;
        v.part = b.part;
        v.vault = b.vault;
        v.controller = b.controller;
        v.authority = address(authority);
        v.swapOperator = b.swapOperator;
        v.shockOperator = b.shockOperator;
        v.shockScheduleRoot = b.shockScheduleRoot;
        v.seatsHash = b.seatsHash;
        v.routesHash = b.routesHash;
        v.genesisHash = ExecutionBindingV1.combine(
            ExecutionBindingV1.gcGenesisHash(b.controller, b.vault, b.rawGenesisMgc, b.partGenesisMgc, b.gcSupply),
            ExecutionBindingV1.tokenGenesisHash(b.controller, b.vault, b.rawGenesisQty, 16_000),
            ExecutionBindingV1.tokenGenesisHash(b.controller, b.vault, b.partGenesisQty, 6_000)
        );
    }

    // ------------------------------------------------------------------------------------------ admission

    function test_admittedDigestIsTheV2Digest() public view {
        DeploymentAuthority.Attempt memory s = authority.attempt(a.binding.attemptId);
        assertEq(s.bindingDigest, ExecutionBindingV2.digest(a.binding));
        assertEq(s.firstTurn, 1);
        assertEq(s.rawPoolId, keccak256(abi.encode(a.rawKey)));
        assertEq(ExecutionBindingV2.gcBackingMgc(a.binding), 83_200_000);
    }

    /// Each individual genesis field (and gcSupply) that does not match the live deployment is refused.
    function test_eachGenesisFieldMismatchIsBadGenesis() public {
        Attempt memory x = _fresh(1);
        for (uint256 f; f < 10; ++f) {
            ExecutionBindingV2.Binding memory b = _copy(x.binding);
            if (f == 0) b.rawGenesisQty += 1;
            if (f == 1) b.rawGenesisQty -= 1;
            if (f == 2) b.rawGenesisMgc += 1;
            if (f == 3) b.rawGenesisMgc -= 1;
            if (f == 4) b.partGenesisQty += 1;
            if (f == 5) b.partGenesisQty -= 1;
            if (f == 6) b.partGenesisMgc += 1;
            if (f == 7) b.partGenesisMgc -= 1;
            if (f == 8) b.gcSupply += 1;
            if (f == 9) b.gcSupply -= 1;
            _admitReverts(x, b, DeploymentAuthority.BadGenesis.selector);
        }
        _admit(x);
    }

    function test_swappedRawPartValuesAreBadGenesis() public {
        Attempt memory x = _fresh(2);
        ExecutionBindingV2.Binding memory b = _copy(x.binding);
        (b.rawGenesisQty, b.partGenesisQty) = (b.partGenesisQty, b.rawGenesisQty);
        _admitReverts(x, b, DeploymentAuthority.BadGenesis.selector);
        b = _copy(x.binding);
        (b.rawGenesisMgc, b.partGenesisMgc) = (b.partGenesisMgc, b.rawGenesisMgc);
        _admitReverts(x, b, DeploymentAuthority.BadGenesis.selector);
        b = _copy(x.binding);
        (b.rawGenesisQty, b.rawGenesisMgc, b.partGenesisQty, b.partGenesisMgc) =
        (b.partGenesisQty, b.partGenesisMgc, b.rawGenesisQty, b.rawGenesisMgc);
        _admitReverts(x, b, DeploymentAuthority.BadGenesis.selector);
    }

    /// Moving mGC between the pools keeps the aggregate backing and is still refused, in both directions and for a
    /// pool that was seeded with the moved split but declared with the intended one.
    function test_movingMgcBetweenPoolsIsBadGenesis() public {
        Attempt memory x = _fresh(3);
        ExecutionBindingV2.Binding memory b = _copy(x.binding);
        b.rawGenesisMgc += 5_000_000;
        b.partGenesisMgc -= 5_000_000;
        assertEq(ExecutionBindingV2.gcBackingMgc(b), ExecutionBindingV2.gcBackingMgc(x.binding));
        _admitReverts(x, b, DeploymentAuthority.BadGenesis.selector);
        b = _copy(x.binding);
        b.rawGenesisMgc -= 1;
        b.partGenesisMgc += 1;
        _admitReverts(x, b, DeploymentAuthority.BadGenesis.selector);
        // Seeded with a shifted split, declared with the intended one (tokens per the intended split).
        Params memory p = _params();
        p.matchIndex = 4;
        p.seedShiftMgc = 1;
        Attempt memory y = _build(p);
        _admitReverts(y, y.binding, DeploymentAuthority.BadGenesis.selector);
    }

    function test_firstTurnZeroIsRefused() public {
        Attempt memory x = _fresh(5);
        ExecutionBindingV2.Binding memory b = _copy(x.binding);
        b.firstTurn = 0;
        _admitReverts(x, b, DeploymentAuthority.BadIdentity.selector);
    }

    /// The pre-V2 admission ABI does not exist: a V1 binding cannot be admitted at all.
    function test_v1AdmitAbiIsNotAccepted() public {
        Attempt memory x = _fresh(6);
        ExecutionBindingV1.Binding memory v1 = _v1Of(x);
        assertTrue(IAdmitV1.admit.selector != DeploymentAuthority.admit.selector);
        vm.prank(OWNER);
        vm.expectRevert();
        IAdmitV1(address(authority)).admit(v1, x.ref);
        assertEq(uint8(authority.status(x.binding.attemptId)), uint8(DeploymentAuthority.Status.NONE));
        _admit(x);
    }

    /// The real V1 digest of the same deployment is not the identity of the attempt on either entry point.
    function test_v1DigestExecutionIsBindingMismatch() public {
        bytes32 v1 = ExecutionBindingV1.digest(_v1Of(a));
        assertTrue(v1 != _digest(a));
        SettlementCustodian.CustodianOp memory swap = _op(a, true, true, 100_400, 0, 0, 1, 1);
        vm.prank(SWAP_OP);
        vm.expectRevert(DeploymentAuthority.BindingMismatch.selector);
        authority.executeSwap(a.binding.attemptId, v1, swap);
        DeploymentAuthority.ShockOp memory shock = _shockOp(a, 1, true, 5);
        shock.bindingDigest = v1;
        vm.prank(SHOCK_OP);
        vm.expectRevert(DeploymentAuthority.BindingMismatch.selector);
        authority.executeShock(shock);
        assertEq(a.custodian.lastOrdinal(), 0);
        _swap(a, swap);
        _shock(a, 1, true, 5);
    }

    // ------------------------------------------------------------------------------------------ firstTurn

    function _withFirstTurn(uint32 matchIndex, uint32 firstTurn) private returns (Attempt memory x) {
        Params memory p = _params();
        p.matchIndex = matchIndex;
        p.firstTurn = firstTurn;
        x = _build(p);
        _admit(x);
    }

    /// Shocks: turn = firstTurn - 1 is refused, turn = firstTurn and a later turn are accepted.
    function test_firstTurnGuardsShocks() public {
        Attempt memory x = _withFirstTurn(10, 3);
        DeploymentAuthority.ShockOp memory early = _shockOp(x, 2, true, 5);
        vm.prank(SHOCK_OP);
        vm.expectRevert(DeploymentAuthority.TurnBeforeFirstTurn.selector);
        authority.executeShock(early);
        early = _shockOp(x, 1, true, 5);
        vm.prank(SHOCK_OP);
        vm.expectRevert(DeploymentAuthority.TurnBeforeFirstTurn.selector);
        authority.executeShock(early);
        assertEq(x.custodian.lastOrdinal(), 0);
        _shock(x, 3, true, 5);
        _shock(x, 9, false, 10);
        assertEq(x.custodian.lastOrdinal(), 2);
    }

    /// Swaps carry their Turn in the operation (and the hook binds it into the logical key), so the authority enforces
    /// the same rule: turn = firstTurn - 1 is refused, turn = firstTurn and a later turn are accepted.
    function test_firstTurnGuardsSwaps() public {
        Attempt memory x = _withFirstTurn(11, 3);
        SettlementCustodian.CustodianOp memory early = _op(x, true, true, 100_400, 0, 0, 2, 1);
        vm.expectRevert(DeploymentAuthority.TurnBeforeFirstTurn.selector);
        _swap(x, early);
        early = _op(x, true, true, 100_400, 0, 0, 0, 1);
        vm.expectRevert(DeploymentAuthority.TurnBeforeFirstTurn.selector);
        _swap(x, early);
        assertEq(x.custodian.lastOrdinal(), 0);
        _swap(x, _op(x, true, true, 100_400, 0, 0, 3, 1));
        _swap(x, _op(x, true, true, 100_400, 0, 0, 7, 1));
        assertEq(x.custodian.lastOrdinal(), 2);
    }

    /// firstTurn is stored at admission and never changes: rotation, swaps, shocks and the fence leave it (and the
    /// digest) untouched. There is no setter.
    function test_firstTurnIsImmutableForTheAttempt() public {
        Attempt memory x = _withFirstTurn(12, 4);
        bytes32 digest = authority.attempt(x.binding.attemptId).bindingDigest;
        assertEq(authority.attempt(x.binding.attemptId).firstTurn, 4);
        vm.prank(OWNER);
        authority.rotateOperators(x.binding.attemptId, address(0xA0003), address(0xA0004));
        assertEq(authority.attempt(x.binding.attemptId).firstTurn, 4);
        SettlementCustodian.CustodianOp memory swap = _op(x, true, true, 100_400, 0, 0, 4, 1);
        vm.prank(address(0xA0003));
        authority.executeSwap(x.binding.attemptId, digest, swap);
        DeploymentAuthority.ShockOp memory shock = _shockOp(x, 5, true, 5);
        vm.prank(address(0xA0004));
        authority.executeShock(shock);
        assertEq(authority.attempt(x.binding.attemptId).firstTurn, 4);
        vm.prank(OWNER);
        authority.rotateOperators(x.binding.attemptId, SWAP_OP, SHOCK_OP);
        vm.prank(OWNER);
        authority.fence(x.binding.attemptId, keccak256("journal"));
        DeploymentAuthority.Attempt memory s = authority.attempt(x.binding.attemptId);
        assertEq(s.firstTurn, 4);
        assertEq(s.bindingDigest, digest);
        assertEq(s.bindingDigest, ExecutionBindingV2.digest(x.binding));
    }

    /// firstTurn, the ordinal and the block deadline are independent: the first op of an attempt starting at Turn 5
    /// has ordinal 1, ordinal 1 may carry a later Turn, a deadline numerically below the Turn is still a block number,
    /// and only firstTurn is in the binding digest.
    function test_firstTurnOrdinalAndDeadlineAreDistinct() public {
        vm.roll(50);
        Attempt memory x = _withFirstTurn(13, 5);
        // ordinal 1, Turn 8 > firstTurn 5: accepted.
        SettlementCustodian.CustodianOp memory op = _op(x, true, true, 100_400, 0, 0, 8, 1);
        assertEq(op.ordinal, 1);
        // A deadline equal to the Turn number (8) is a block number in the past: Expired.
        op.deadlineBlock = 8;
        vm.expectRevert(SettlementCustodian.Expired.selector);
        _swap(x, op);
        // A deadline equal to the current block, unrelated to the Turn, is valid.
        op.deadlineBlock = uint64(block.number);
        _swap(x, op);
        // The next op is a shock of Turn 5 (= firstTurn) with ordinal 2 (!= firstTurn).
        DeploymentAuthority.ShockOp memory shock = _shockOp(x, 5, false, 10);
        assertEq(shock.ordinal, 2);
        shock.deadlineBlock = uint64(block.number + 1);
        _execShock(shock);
        assertEq(x.custodian.lastOrdinal(), 2);
        // A different firstTurn changes the digest; ordinals and deadlines are not binding fields, so consuming them
        // never changes the admitted digest.
        ExecutionBindingV2.Binding memory other = _copy(x.binding);
        other.firstTurn = 6;
        assertTrue(ExecutionBindingV2.digest(other) != ExecutionBindingV2.digest(x.binding));
        assertEq(authority.attempt(x.binding.attemptId).bindingDigest, ExecutionBindingV2.digest(x.binding));
    }
}
