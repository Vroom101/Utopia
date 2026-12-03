import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const states = [
    "CREATED", "REGISTRATION_OPEN", "SUBMISSIONS_CLOSED", "FROZEN", "SEEDED",
    "QUALIFICATION", "QUALIFICATION_COMMITTED", "FINAL", "RESULTS_COMMITTED", "FINALIZED", "CANCELLED",
];
const word = (value) => `0x${value.toString(16).padStart(64, "0")}`;
const quantity = (value) => `0x${value.toString(16)}`;
const digest = (value) => {
    assert.match(value, /^0x[0-9a-f]{64}$/);
    return value.slice(2);
};

function abiType({ type, components }) {
    return type === "tuple" ? `(${components.map(abiType).join(",")})` : type;
}

export async function fullLifecycle({ accounts, cli, rpc, send, eventLog, registry }, { mode = 0, observe } = {}) {
    assert.ok(accounts.length >= 6, "Anvil must supply six distinct role accounts");
    const [admin, publisher, alice, bob, carol, keeper] = accounts;
    assert.equal(new Set([admin, publisher, alice, bob, carol, keeper]).size, 6);
    const { abi } = JSON.parse(readFileSync(new URL(
        "../out/ITournamentRegistry.sol/ITournamentRegistry.json", import.meta.url,
    ), "utf8"));
    const entry = (type, name) => {
        const item = abi.find((item) => item.type === type && item.name === name);
        assert.ok(item, `${name} must be a ${type} in ITournamentRegistry`);
        return item;
    };
    const signature = ({ name, inputs }) => `${name}(${inputs.map(abiType).join(",")})`;
    const cast = (...args) => cli("cast", args);
    const decoded = (...args) => {
        const response = JSON.parse(cast(...args, "--json"));
        assert.equal(response.success, true, JSON.stringify(response.errors));
        return response.data;
    };
    const transact = (from, name, ...args) => send(from, [
        registry, signature(entry("function", name)), ...args.map(String),
    ]);

    async function read(name, ...args) {
        const method = entry("function", name);
        const calldata = cast("calldata", signature(method), ...args.map(String));
        const result = await rpc("eth_call", [{ to: registry, data: calldata }, "latest"]);
        const [tuple] = decoded("decode-abi", `${signature(method)}(${method.outputs.map(abiType).join(",")})`, result);
        return tuple;
    }

    function event(receipt, name) {
        const definition = entry("event", name);
        const log = eventLog(receipt, registry, signature(definition));
        const parameters = definition.inputs.map(({ type, indexed }) => `${type}${indexed ? " indexed" : ""}`);
        const values = decoded("decode-event", "--sig", `${name}(${parameters.join(",")})`,
            "--topics", log.topics.join(","), log.data);
        return { log, values: values.map((value, index) =>
            definition.inputs[index].type === "address" ? value.toLowerCase() : value) };
    }

    async function reverts(from, name, args, error, ...errorArgs) {
        const calldata = cast("calldata", signature(entry("function", name)), ...args.map(String));
        const errorSignature = signature(entry("error", error));
        const expected = errorArgs.length
            ? cast("calldata", errorSignature, ...errorArgs.map(String))
            : cast("sig", errorSignature);
        await assert.rejects(
            rpc("eth_call", [{ from, to: registry, data: calldata }, "latest"]),
            (failure) => {
                assert.equal(failure.cause?.data, expected, `${name} must revert with ${error}`);
                return true;
            },
            `${name} must revert with ${error}`,
        );
    }

    const latestBlock = () => rpc("eth_getBlockByNumber", ["latest", false]);
    const inclusionBlock = (receipt) => rpc("eth_getBlockByHash", [receipt.blockHash, false]);
    const setNextTimestamp = (timestamp) => rpc("anvil_setNextBlockTimestamp", [timestamp]);
    async function mineAt(timestamp) {
        await setNextTimestamp(timestamp);
        await rpc("evm_mine");
        assert.equal(Number((await latestBlock()).timestamp), timestamp);
    }

    const targetDistance = 20;
    const confirmDepth = 2;
    const challengeWindow = 30;
    const configDigests = [word(1), word(2), word(3), word(4)];
    async function createSeason(mode, minimum) {
        const registrationDeadline = Number((await latestBlock()).timestamp) + 120;
        const submissionDeadline = registrationDeadline + 120;
        const config = [mode, ...configDigests, registrationDeadline, submissionDeadline,
            minimum, targetDistance, confirmDepth, 100, 120, challengeWindow];
        const receipt = transact(admin, "createSeason", `(${config.join(",")})`);
        const { values: [id, createdMode] } = event(receipt, "SeasonCreated");
        assert.ok(id > 0);
        assert.equal(createdMode, mode);
        const [storedConfig, state] = await read("getSeason", id);
        assert.deepEqual(storedConfig, config);
        assert.equal(states[state], "CREATED");
        return { id, submissionDeadline };
    }

    async function expectState(id, expected) {
        const snapshot = await read("getSeason", id);
        assert.equal(states[snapshot[1]], expected, `Season ${id} state`);
        return snapshot;
    }

    const { id, submissionDeadline } = await createSeason(mode, 3);
    await reverts(keeper, "closeSubmissions", [id], "InvalidState");
    transact(admin, "openRegistration", id);
    await expectState(id, "REGISTRATION_OPEN");

    // The Submission order differs from the Participant ID order used by the frozen roster.
    const participants = [
        { participantId: 3, wallet: alice, seq: 1, artifact: word(11), source: word(12), evidence: word(13) },
        { participantId: 1, wallet: bob, seq: 2, artifact: word(14), source: word(15), evidence: word(16) },
        { participantId: 2, wallet: carol, seq: 3, artifact: word(17), source: word(18), evidence: word(19) },
    ];
    for (const { participantId, wallet, seq, artifact, source, evidence } of participants) {
        const registration = transact(admin, "registerParticipant", id, participantId, wallet);
        assert.deepEqual(event(registration, "ParticipantRegistered").values, [id, participantId, wallet]);
        const submission = transact(wallet, "submit", id, artifact, source);
        assert.deepEqual(event(submission, "SubmissionAccepted").values,
            [id, participantId, 0, seq, artifact, source, Number(submission.blockNumber)]);
        assert.deepEqual(await read("getSubmission", id, participantId, 0), [seq, artifact, source, 0, word(0)]);
        const review = transact(admin, "reviewSubmission", id, participantId, 0, true, evidence);
        assert.deepEqual(event(review, "SubmissionReviewed").values, [id, participantId, 0, 1, evidence]);
        assert.deepEqual(await read("getSubmission", id, participantId, 0), [seq, artifact, source, 1, evidence]);
    }
    if (observe) {
        transact(alice, "submit", id, word(81), word(82));
        transact(alice, "submit", id, word(83), word(84));
    }

    await mineAt(submissionDeadline - 1);
    for (const caller of [admin, keeper]) {
        await reverts(caller, "closeSubmissions", [id], "SubmissionDeadlineNotReached",
            id, submissionDeadline - 1, submissionDeadline);
    }
    await expectState(id, "REGISTRATION_OPEN");
    await setNextTimestamp(submissionDeadline);
    const closure = transact(keeper, "closeSubmissions", id);
    const { log, values: [closedId, caller, previousState, resultingState] } = event(closure, "SubmissionsClosed");
    const block = await inclusionBlock(closure);
    const transaction = await rpc("eth_getTransactionByHash", [closure.transactionHash]);
    const chainReceipt = await rpc("eth_getTransactionReceipt", [closure.transactionHash]);
    const [storedConfig] = await expectState(id, "SUBMISSIONS_CLOSED");
    const [chainLog] = await rpc("eth_getLogs", [{ blockHash: block.hash, address: registry, topics: [log.topics[0]] }]);
    assert.equal(BigInt(chainReceipt.status), 1n);
    assert.ok(block.transactions.includes(transaction.hash));
    assert.equal(transaction.to, registry);
    assert.equal(transaction.from, keeper);
    assert.equal(log.blockHash, block.hash);
    assert.equal(BigInt(log.blockNumber), BigInt(block.number));
    const evidence = {
        seasonId: String(closedId),
        callerAddress: caller,
        transactionHash: digest(closure.transactionHash),
        blockHeight: BigInt(block.number).toString(),
        blockHash: digest(block.hash),
        blockTimestamp: BigInt(block.timestamp).toString(),
        submissionDeadline: String(storedConfig[6]),
        previousState: states[previousState],
        resultingState: states[resultingState],
        receiptReference: { transactionHash: digest(log.transactionHash), logIndex: BigInt(log.logIndex).toString() },
    };
    assert.deepEqual(evidence, {
        seasonId: String(id),
        callerAddress: keeper,
        transactionHash: digest(transaction.hash),
        blockHeight: BigInt(chainReceipt.blockNumber).toString(),
        blockHash: digest(chainReceipt.blockHash),
        blockTimestamp: String(submissionDeadline),
        submissionDeadline: String(submissionDeadline),
        previousState: "REGISTRATION_OPEN",
        resultingState: "SUBMISSIONS_CLOSED",
        receiptReference: { transactionHash: digest(transaction.hash), logIndex: BigInt(chainLog.logIndex).toString() },
    });
    await reverts(keeper, "closeSubmissions", [id], "InvalidState");
    if (observe) {
        await reverts(keeper, "reviewSubmission", [id, 3, 1, false, word(85)], "AdminRequired");
        transact(admin, "reviewSubmission", id, 3, 1, false, word(85));
        assert.equal((await read("getSubmission", id, 3, 2))[3], 0);
    }

    // Freeze: authority and state guards, then the independently recomputed roster, target and seed.
    await reverts(keeper, "freeze", [id], "AdminRequired");
    const freezeReceipt = transact(admin, "freeze", id);
    const frozen = event(freezeReceipt, "SeasonFrozen").values;
    const frozenSnapshot = await expectState(id, "FROZEN");
    const entryTuple = "(uint32,uint8,uint64,bytes32,bytes32)";
    const rosterEntries = [participants[1], participants[2], participants[0]].map(
        ({ participantId, seq, artifact, source }) => `(${participantId},0,${seq},${artifact},${source})`);
    const expectedRoster = cast("keccak", cast("abi-encode", `f(bytes32,uint64,${entryTuple}[])`,
        cast("keccak", "AGENTCAPITAL_ROSTER_V1"), String(id), `[${rosterEntries.join(",")}]`));
    const targetBlock = Number(freezeReceipt.blockNumber) + targetDistance;
    assert.deepEqual(frozen.slice(0, 3).map(String), [String(id), expectedRoster, String(targetBlock)]);
    assert.equal(frozenSnapshot[2], expectedRoster);
    assert.equal(Number(frozenSnapshot[3]), targetBlock);
    assert.equal(frozenSnapshot[4], frozen[3]);
    await reverts(admin, "freeze", [id], "InvalidState");
    await reverts(keeper, "startQualification", [id], "AdminRequired");
    await reverts(admin, "startQualification", [id], "InvalidState");

    // Seed: not before the target block has passed, then anyone finalizes the real block hash.
    const mineBlocks = (count) => rpc("anvil_mine", [quantity(count)]);
    const blockNumber = async () => Number((await latestBlock()).number);
    await mineBlocks(targetBlock - 1 - await blockNumber());
    await reverts(keeper, "finalizeSeed", [id], "SeedTargetNotPassed");
    await mineBlocks(2 + targetBlock - await blockNumber());
    const seedReceipt = transact(keeper, "finalizeSeed", id);
    const targetHash = (await rpc("eth_getBlockByNumber", [quantity(targetBlock), false])).hash;
    const expectedSeed = cast("keccak", cast("abi-encode", "f(bytes32,bytes32,bytes32)",
        cast("keccak", "AGENTCAPITAL_MASTER_SEED_V1"), frozen[3], targetHash));
    assert.deepEqual(event(seedReceipt, "SeedFinalized").values.map(String),
        [String(id), targetHash, expectedSeed, String(Number(seedReceipt.blockNumber))]);
    const seeded = await expectState(id, "SEEDED");
    assert.deepEqual([seeded[5], seeded[6], Number(seeded[7])], [targetHash, expectedSeed, Number(seedReceipt.blockNumber)]);
    await reverts(keeper, "finalizeSeed", [id], "InvalidState");

    // Qualification: admin starts it, only the Publisher commits it, and confirmations gate the Final.
    await mineBlocks(confirmDepth);
    const qualificationStarted = transact(admin, "startQualification", id);
    await expectState(id, "QUALIFICATION");
    const qualification = [word(21), word(22), word(23), word(24)];
    const qualificationUri = "ipfs://qualification";
    const qualificationArgs = [id, ...qualification, qualificationUri];
    if (observe) {
        const snapshot = await rpc("evm_snapshot");
        try {
            const startedAt = Number((await inclusionBlock(qualificationStarted)).timestamp);
            await mineAt(startedAt + 101);
            transact(publisher, "commitQualification", ...qualificationArgs);
            await observe({ seasonId: id, qualificationStartTransactionHash: qualificationStarted.transactionHash },
                { error: /commitQualification outside stage window/ });
        } finally {
            assert.equal(await rpc("evm_revert", [snapshot]), true);
        }
    }
    await reverts(admin, "commitQualification", qualificationArgs, "PublisherRequired");
    const qualificationReceipt = transact(publisher, "commitQualification", ...qualificationArgs);
    assert.deepEqual(event(qualificationReceipt, "QualificationCommitted").values.map(String),
        [String(id), ...qualification, qualificationUri]);
    const qualificationTime = Number((await inclusionBlock(qualificationReceipt)).timestamp);
    assert.deepEqual((await read("getQualificationCommitment", id)).map(String), [...qualification, qualificationUri,
        String(Number(qualificationReceipt.blockNumber)), String(qualificationTime)]);
    await expectState(id, "QUALIFICATION_COMMITTED");
    await reverts(publisher, "commitQualification", qualificationArgs, "InvalidState");
    await reverts(admin, "startFinal", [id], "PublisherRequired");
    await reverts(publisher, "startFinal", [id], "InsufficientConfirmations");
    await mineBlocks(confirmDepth);
    const finalStarted = transact(publisher, "startFinal", id);
    await expectState(id, "FINAL");

    // Results and the challenge window: finalization is refused until the exact boundary second.
    const results = [word(31), word(32)];
    const resultsUri = "ipfs://results";
    await reverts(admin, "commitResults", [id, ...results, resultsUri], "PublisherRequired");
    const resultsReceipt = transact(publisher, "commitResults", id, ...results, resultsUri);
    assert.deepEqual(event(resultsReceipt, "ResultsCommitted").values.map(String), [String(id), ...results, resultsUri]);
    const committedAt = Number((await inclusionBlock(resultsReceipt)).timestamp);
    assert.deepEqual((await read("getResultCommitment", id)).map(String),
        [...results, resultsUri, String(Number(resultsReceipt.blockNumber)), String(committedAt)]);
    await expectState(id, "RESULTS_COMMITTED");
    await reverts(admin, "cancel", [id, 3, word(41)], "CancellationAfterResultsCommit");
    await reverts(publisher, "commitResults", [id, ...results, resultsUri], "InvalidState");
    const hints = { seasonId: id, qualificationStartTransactionHash: qualificationStarted.transactionHash,
        finalStartTransactionHash: finalStarted.transactionHash };
    if (observe) {
        const invaliditySnapshot = await rpc("evm_snapshot");
        try {
            transact(admin, "recordInvalidity", id, word(43));
            await observe(hints, { targetBlock, targetHash, results, state: "CANCELLED", invalidity: false,
                cancellation: "RESULT_INVALIDATED" });
        } finally {
            assert.equal(await rpc("evm_revert", [invaliditySnapshot]), true);
        }
        const depthSnapshot = await rpc("evm_snapshot");
        try {
            await setNextTimestamp(committedAt + challengeWindow);
            transact(keeper, "finalize", id);
            await observe(hints, { error: /results confirmation depth/ });
        } finally {
            assert.equal(await rpc("evm_revert", [depthSnapshot]), true);
        }
    }
    await mineAt(committedAt + challengeWindow - 1);
    await reverts(keeper, "finalize", [id], "ChallengeWindowOpen");
    await setNextTimestamp(committedAt + challengeWindow);
    const finalization = transact(keeper, "finalize", id);
    assert.deepEqual(event(finalization, "SeasonFinalized").values.map(String), [String(id)]);
    assert.equal(Number((await inclusionBlock(finalization)).timestamp), committedAt + challengeWindow);
    await expectState(id, "FINALIZED");
    await reverts(keeper, "finalize", [id], "InvalidState");

    if (observe) {
        await observe(hints, { targetBlock, targetHash, results, state: "FINALIZED", invalidity: false });
        await reverts(keeper, "recordInvalidity", [id, word(42)], "AdminRequired");
        transact(admin, "recordInvalidity", id, word(42));
        await observe(hints, { targetBlock, targetHash, results, state: "FINALIZED", invalidity: true });
    }

    // A separate Season is cancelled before freeze by the administrator only.
    const { id: cancelledId } = await createSeason(mode, 3);
    assert.notEqual(cancelledId, id);
    transact(admin, "openRegistration", cancelledId);
    const evidenceDigest = word(51);
    await reverts(keeper, "cancel", [cancelledId, 0, evidenceDigest], "AdminRequired");
    const cancellation = transact(admin, "cancel", cancelledId, 0, evidenceDigest);
    const cancelBlock = Number(cancellation.blockNumber);
    assert.deepEqual(event(cancellation, "SeasonCancelled").values.map(String),
        [String(cancelledId), "0", evidenceDigest, admin, "1", String(cancelBlock)]);
    assert.deepEqual((await read("getCancellation", cancelledId)).map((value) => String(value).toLowerCase()), ["0", evidenceDigest, admin, "1", String(cancelBlock)]);
    await expectState(cancelledId, "CANCELLED");
    await reverts(admin, "cancel", [cancelledId, 0, evidenceDigest], "InvalidState");
    await reverts(admin, "openRegistration", [cancelledId], "InvalidState");
    await expectState(id, "FINALIZED");
}
