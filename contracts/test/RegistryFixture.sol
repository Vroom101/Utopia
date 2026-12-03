// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import {ITournamentRegistry as Registry} from "../src/ITournamentRegistry.sol";

interface Vm {
    struct Log {
        bytes32[] topics;
        bytes data;
        address emitter;
    }

    function getCode(string calldata artifact) external returns (bytes memory);
    function prank(address caller) external;
    function warp(uint256 timestamp) external;
    function roll(uint256 height) external;
    function getBlockTimestamp() external view returns (uint256);
    function getBlockNumber() external view returns (uint256);
    function setBlockhash(uint256 height, bytes32 hash) external;
    function expectRevert(bytes calldata revertData) external;
    function expectEmit(bool checkTopic1, bool checkTopic2, bool checkTopic3, bool checkData, address emitter) external;
    function recordLogs() external;
    function getRecordedLogs() external returns (Log[] memory);
}

abstract contract RegistryFixture {
    Vm internal constant vm = Vm(address(uint160(uint256(keccak256("hevm cheat code")))));
    address internal constant ADMIN = address(0xA001);
    address internal constant PUBLISHER = address(0xA002);
    address internal constant ALICE = address(0xB001);
    address internal constant BOB = address(0xB002);
    address internal constant CAROL = address(0xB003);
    address internal constant OUTSIDER = address(0xC001);

    // Scenario inputs for the tests. D uses the minimum from Schemas ?8.
    uint64 internal constant DISTANCE = 20;
    uint64 internal constant CONFIRM_DEPTH = 2;
    uint64 internal constant QUALIFICATION_DURATION = 100;
    uint64 internal constant FINAL_DURATION = 120;
    uint64 internal constant CHALLENGE_WINDOW = 30;
    uint64 internal constant SEED_WINDOW = 256;
    bytes32 internal constant RULESET = bytes32(uint256(1));
    bytes32 internal constant CALIBRATION = bytes32(uint256(2));
    bytes32 internal constant SCHEDULE_POLICY = bytes32(uint256(3));
    bytes32 internal constant BASELINES = bytes32(uint256(4));
    bytes32 internal constant REVIEW_EVIDENCE = bytes32(uint256(5));
    bytes32 internal constant DEFECT_EVIDENCE = bytes32(uint256(6));
    bytes32 internal constant ARTIFACT = bytes32(uint256(11));
    bytes32 internal constant SOURCE = bytes32(uint256(12));
    bytes32 internal constant TARGET_HASH = bytes32(uint256(13));
    bytes32 internal constant QUALIFICATION_RESULT = bytes32(uint256(21));
    bytes32 internal constant FINAL_ROSTER = bytes32(uint256(22));
    bytes32 internal constant FINAL_MATRIX = bytes32(uint256(23));
    bytes32 internal constant QUALIFICATION_EVIDENCE = bytes32(uint256(24));
    bytes32 internal constant RESULT = bytes32(uint256(31));
    bytes32 internal constant RESULT_EVIDENCE = bytes32(uint256(32));
    string internal constant QUALIFICATION_URI = "ipfs://qualification-fixture";
    string internal constant RESULT_URI = "ipfs://result-fixture";

    Registry internal registry;
    uint64 internal registrationDeadline;
    uint64 internal submissionDeadline;

    function setUp() public virtual {
        // SPEC-GAP: Schemas ?8 names roles but omits deployment ABI.
        bytes memory creationCode = abi.encodePacked(
            vm.getCode("TournamentRegistry.sol:TournamentRegistry"), abi.encode(ADMIN, PUBLISHER)
        );
        address deployed;
        assembly ("memory-safe") {
            deployed := create(0, add(creationCode, 0x20), mload(creationCode))
        }
        require(deployed.code.length != 0, "deploy TournamentRegistry with (admin, publisher)");
        registry = Registry(deployed);

        uint256 timestamp = vm.getBlockTimestamp();
        registrationDeadline = uint64(timestamp + 10);
        submissionDeadline = uint64(timestamp + 30);
    }

    function _config(Registry.Mode mode, uint32 minimum) internal view returns (Registry.SeasonConfig memory) {
        return Registry.SeasonConfig({
            mode: mode,
            rulesetSha256: RULESET,
            calibrationReportSha256: CALIBRATION,
            schedulePolicySha256: SCHEDULE_POLICY,
            baselineSetSha256: BASELINES,
            registrationDeadline: registrationDeadline,
            submissionDeadline: submissionDeadline,
            minParticipants: minimum,
            targetDistanceBlocks: DISTANCE,
            confirmDepth: CONFIRM_DEPTH,
            qualificationDuration: QUALIFICATION_DURATION,
            finalDuration: FINAL_DURATION,
            challengeWindow: CHALLENGE_WINDOW
        });
    }

    function _create(Registry.Mode mode, uint32 minimum) internal returns (uint64) {
        Registry.SeasonConfig memory config = _config(mode, minimum);
        vm.prank(ADMIN);
        return registry.createSeason(config);
    }

    function _open(Registry.Mode mode, uint32 minimum) internal returns (uint64 id) {
        id = _create(mode, minimum);
        vm.prank(ADMIN);
        registry.openRegistration(id);
    }

    function _register(uint64 id, uint32 participantId, address wallet) internal {
        vm.prank(ADMIN);
        registry.registerParticipant(id, participantId, wallet);
    }

    function _registered() internal returns (uint64 id) {
        id = _open(Registry.Mode.EXHIBITION, 1);
        _register(id, 1, ALICE);
    }

    function _submit(uint64 id, address wallet, bytes32 artifact) internal {
        vm.prank(wallet);
        registry.submit(id, artifact, SOURCE);
    }

    function _review(uint64 id, uint32 participantId, uint8 slot, bool approved) internal {
        vm.prank(ADMIN);
        registry.reviewSubmission(id, participantId, slot, approved, REVIEW_EVIDENCE);
    }

    function _close(uint64 id) internal {
        vm.warp(submissionDeadline + 1);
        vm.prank(OUTSIDER);
        registry.closeSubmissions(id);
        _state(id, Registry.State.SUBMISSIONS_CLOSED);
    }

    function _closed() internal returns (uint64 id) {
        id = _registered();
        _submit(id, ALICE, ARTIFACT);
        _review(id, 1, 0, true);
        _close(id);
    }

    function _freeze(uint64 id) internal {
        vm.prank(ADMIN);
        registry.freeze(id);
        _state(id, Registry.State.FROZEN);
    }

    function _frozen() internal returns (uint64 id, uint64 target) {
        id = _closed();
        target = uint64(vm.getBlockNumber() + DISTANCE);
        _freeze(id);
    }

    function _seeded() internal returns (uint64 id) {
        uint64 target;
        (id, target) = _frozen();
        vm.roll(uint256(target) + 1);
        vm.setBlockhash(target, TARGET_HASH);
        vm.prank(OUTSIDER);
        registry.finalizeSeed(id);
        _state(id, Registry.State.SEEDED);
    }

    function _qualification() internal returns (uint64 id) {
        id = _seeded();
        vm.prank(ADMIN);
        registry.startQualification(id);
        _state(id, Registry.State.QUALIFICATION);
    }

    function _commitQualification(uint64 id) internal {
        vm.prank(PUBLISHER);
        registry.commitQualification(
            id, QUALIFICATION_RESULT, FINAL_ROSTER, FINAL_MATRIX, QUALIFICATION_EVIDENCE, QUALIFICATION_URI
        );
        _state(id, Registry.State.QUALIFICATION_COMMITTED);
    }

    function _finalStage() internal returns (uint64 id) {
        id = _qualification();
        _commitQualification(id);
        vm.roll(vm.getBlockNumber() + CONFIRM_DEPTH);
        vm.warp(vm.getBlockTimestamp() + 1);
        vm.prank(PUBLISHER);
        registry.startFinal(id);
        _state(id, Registry.State.FINAL);
    }

    function _results() internal returns (uint64 id) {
        id = _finalStage();
        _commitResults(id);
    }

    function _commitResults(uint64 id) internal {
        vm.prank(PUBLISHER);
        registry.commitResults(id, RESULT, RESULT_EVIDENCE, RESULT_URI);
        _state(id, Registry.State.RESULTS_COMMITTED);
    }

    function _state(uint64 id, Registry.State expected) internal view {
        require(registry.getSeason(id).state == expected, "unexpected Season state");
    }

    function _submission(
        uint64 id,
        uint32 participant,
        uint8 slot,
        uint64 seq,
        bytes32 artifact,
        Registry.SubmissionStatus status,
        bytes32 evidence
    ) internal view {
        Registry.Submission memory submission = registry.getSubmission(id, participant, slot);
        require(submission.submissionSeq == seq, "wrong sequence");
        require(submission.artifactSha256 == artifact, "wrong artifact");
        require(submission.sourceManifestSha256 == SOURCE, "wrong source manifest");
        require(submission.status == status, "wrong review status");
        require(submission.reviewEvidenceSha256 == evidence, "wrong review evidence");
    }

    function _result(uint64 id) internal view {
        Registry.ResultCommitment memory commitment = registry.getResultCommitment(id);
        require(commitment.resultManifestSha256 == RESULT, "wrong result digest");
        require(commitment.evidenceManifestSha256 == RESULT_EVIDENCE, "wrong result evidence");
        require(keccak256(bytes(commitment.uri)) == keccak256(bytes(RESULT_URI)), "wrong result URI");
    }
}
