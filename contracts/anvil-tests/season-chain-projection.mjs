// Chain-evidence projection and fresh-chain comparison (appended to the builder module on import).
import assert from "node:assert/strict";
import { STATES, abiType, cli, quantity } from "./chain-harness.mjs";

const NO_0X = (hex) => hex.slice(2).toLowerCase();
const dec = (value) => BigInt(value).toString();

const CONFIG_FIELDS = ["mode", "rulesetSha256", "calibrationReportSha256", "schedulePolicySha256", "baselineSetSha256",
    "registrationDeadline", "submissionDeadline", "minParticipants", "targetDistanceBlocks", "confirmDepth",
    "qualificationDuration", "finalDuration", "challengeWindow"];
const DIGEST_CONFIG = new Set(["rulesetSha256", "calibrationReportSha256", "schedulePolicySha256", "baselineSetSha256"]);

/** Season manifest document from the getSeason snapshot; digests lose their 0x prefix. */
function seasonManifest({ chainId, registry, seasonId, snapshot }) {
    const [config, , rosterKeccak, targetBlock, commitment, targetBlockHash, masterSeed] = snapshot;
    const named = Object.fromEntries(CONFIG_FIELDS.map((field, index) =>
        [field, DIGEST_CONFIG.has(field) ? NO_0X(config[index]) : dec(config[index])]));
    const { mode, rulesetSha256, calibrationReportSha256, schedulePolicySha256, baselineSetSha256, ...numbers } = named;
    return {
        schemaVersion: "0.8", chainId, registryAddress: NO_0X(registry), seasonId, mode, rulesetSha256, calibrationReportSha256,
        rosterKeccak256: NO_0X(rosterKeccak), schedulePolicySha256, baselineSetSha256, targetBlock: dec(targetBlock),
        targetBlockHash: NO_0X(targetBlockHash), seasonCommitmentKeccak256: NO_0X(commitment), masterSeed: NO_0X(masterSeed),
        config: { schemaVersion: "0.8", ...numbers },
    };
}

/**
 * Read a post-Qualification-start Season directly from an RPC endpoint using the frozen ABI.
 * Start transaction hashes are discovery hints, verified against exact calldata and canonical history.
 */
export async function buildChainEvidence(client, { seasonId, qualificationStartTransactionHash, finalStartTransactionHash }) {
    const id = BigInt(seasonId).toString();
    const { rpc, registry } = client;
    const head = await client.latestBlock();
    const read = (...args) => client.readAt(head.number, ...args);
    const chainId = dec(await rpc("eth_chainId"));
    const snapshot = await read("getSeason", id);
    const state = STATES[snapshot[1]];
    const season = seasonManifest({ chainId, registry, seasonId: id, snapshot });
    const blocks = new Map();
    async function byNumber(height) {
        const number = quantity(height);
        assert.ok(BigInt(number) <= BigInt(head.number), "block is after the read head");
        if (!blocks.has(number)) blocks.set(number, await rpc("eth_getBlockByNumber", [number, false]));
        const block = blocks.get(number);
        assert.equal(block?.number, number, "canonical block number");
        return block;
    }

    async function included(hash) {
        const [receipt, tx] = await Promise.all([
            rpc("eth_getTransactionReceipt", [hash]), rpc("eth_getTransactionByHash", [hash]),
        ]);
        assert.equal(receipt?.transactionHash, hash, "receipt transaction hash");
        assert.equal(BigInt(receipt.status), 1n, "successful registry transaction");
        const block = await byNumber(receipt.blockNumber);
        assert.equal(receipt.blockHash, block.hash, "canonical receipt block");
        assert.equal(tx?.hash, hash, "transaction hash");
        assert.equal(tx.to?.toLowerCase(), registry, "transaction registry");
        assert.equal(receipt.to?.toLowerCase(), registry, "receipt registry");
        assert.equal(tx.blockHash, block.hash, "canonical transaction block");
        assert.equal(tx.blockNumber, block.number, "transaction block number");
        assert.equal(block.transactions[Number(tx.transactionIndex)], hash, "canonical transaction inclusion");
        assert.equal(tx.transactionIndex, receipt.transactionIndex);
        assert.equal(tx.from.toLowerCase(), receipt.from.toLowerCase());
        return { tx, receipt, blockNumber: dec(block.number), timestamp: dec(block.timestamp), blockHash: block.hash };
    }

    function calldata(name, ...args) {
        return cli("cast", ["calldata", client.signature(client.entry("function", name)), ...args.map(String)]);
    }
    const expectCall = (position, name, ...args) =>
        assert.equal(position.tx.input.toLowerCase(), calldata(name, id, ...args).toLowerCase(), name + " calldata");

    const target = await byNumber(season.targetBlock);
    assert.equal(NO_0X(target.hash), season.targetBlockHash, "canonical target block hash");
    const qStart = await included(qualificationStartTransactionHash);
    expectCall(qStart, "startQualification");
    const proposedFinalStart = finalStartTransactionHash === undefined ? null : await included(finalStartTransactionHash);
    if (proposedFinalStart) expectCall(proposedFinalStart, "startFinal");
    const events = await client.allEvents(head.number, "0x" + BigInt(id).toString(16).padStart(64, "0"));
    const all = (name) => events.filter((item) => item.name === name);
    const single = (name, required = true) => {
        const matches = all(name);
        assert.ok(matches.length === Number(required), name + " event count");
        return matches[0];
    };
    single("SeasonCreated");
    const positions = new Map();
    for (const item of events) {
        const { log } = item;
        assert.equal(item.args.seasonId, id, "Season log topic");
        assert.equal(log.address.toLowerCase(), registry);
        assert.equal(log.removed, false);
        if (!positions.has(log.transactionHash)) positions.set(log.transactionHash, await included(log.transactionHash));
        const where = positions.get(log.transactionHash);
        assert.equal(log.blockHash, where.blockHash);
        assert.equal(dec(log.blockNumber), where.blockNumber);
        const receiptLog = where.receipt.logs.find((entry) => entry.logIndex === log.logIndex);
        for (const key of ["address", "topics", "data", "transactionHash", "blockHash", "blockNumber"]) {
            assert.deepEqual(receiptLog?.[key], log[key], "receipt log " + key);
        }
    }
    const position = (item) => positions.get(item.log.transactionHash);
    const coordinates = (item) => {
        const { blockNumber, timestamp } = position(item);
        return { blockNumber, timestamp };
    };

    const frozen = single("SeasonFrozen");
    expectCall(position(frozen), "freeze");
    assert.deepEqual([frozen.args.targetBlock, NO_0X(frozen.args.rosterKeccak), NO_0X(frozen.args.seasonCommitmentKeccak256)],
        [season.targetBlock, season.rosterKeccak256, season.seasonCommitmentKeccak256]);
    assert.equal(BigInt(season.targetBlock), BigInt(frozen.log.blockNumber) + BigInt(season.config.targetDistanceBlocks));
    const seeded = single("SeedFinalized");
    expectCall(position(seeded), "finalizeSeed");
    const seededAt = BigInt(seeded.log.blockNumber);
    const targetHeight = BigInt(season.targetBlock);
    assert.ok(seededAt > targetHeight && seededAt <= targetHeight + 256n, "seed finalization window");
    const expectedSeed = cli("cast", ["keccak", cli("cast", ["abi-encode", "f(bytes32,bytes32,bytes32)",
        cli("cast", ["keccak", "AGENTCAPITAL_MASTER_SEED_V1"]), snapshot[4], target.hash])]);
    assert.deepEqual([seeded.args.targetBlockHash, seeded.args.masterSeed, seeded.args.seedFinalizedBlock],
        [target.hash, expectedSeed, dec(snapshot[7])]);
    assert.equal(seededAt, BigInt(snapshot[7]));
    assert.equal(season.masterSeed, NO_0X(expectedSeed));

    const registrations = [];
    const roster = [];
    const submissions = [];
    const wallets = new Map();
    for (const item of all("ParticipantRegistered")) {
        const { participantId, wallet } = item.args;
        assert.ok(!wallets.has(participantId), "duplicate registration");
        expectCall(position(item), "registerParticipant", participantId, wallet);
        wallets.set(participantId, wallet);
        const where = coordinates(item);
        assert.ok(BigInt(where.timestamp) < BigInt(season.config.registrationDeadline));
        registrations.push({ participantId, ...where });
    }
    const reviewed = new Map();
    for (const item of all("SubmissionReviewed")) {
        const { participantId, slot, status, evidenceSha256 } = item.args;
        const key = participantId + "/" + slot;
        assert.ok(!reviewed.has(key) && (status === "1" || status === "2"), "legal terminal review");
        expectCall(position(item), "reviewSubmission", participantId, slot, status === "1", evidenceSha256);
        reviewed.set(key, item);
    }
    for (const item of all("SubmissionAccepted")) {
        const { participantId, slot, submissionSeq, artifactSha256, sourceManifestSha256, submissionBlock } = item.args;
        const where = coordinates(item);
        assert.equal(submissionBlock, where.blockNumber);
        assert.ok(BigInt(where.timestamp) < BigInt(season.config.submissionDeadline));
        expectCall(position(item), "submit", artifactSha256, sourceManifestSha256);
        assert.equal(position(item).tx.from.toLowerCase(), wallets.get(participantId));
        const [seq, artifact, source, status, reviewDigest] = await read("getSubmission", id, participantId, slot);
        assert.deepEqual([dec(seq), artifact, source], [submissionSeq, artifactSha256, sourceManifestSha256]);
        const key = participantId + "/" + slot;
        const review = reviewed.get(key)?.args;
        assert.deepEqual([dec(status), reviewDigest], [review?.status ?? "0", review?.evidenceSha256 ?? "0x" + "0".repeat(64)]);
        reviewed.delete(key);
        submissions.push({ participantId, slot, ...where });
        if (dec(status) === "1") roster.push({ participantId, slot, submissionSeq,
            artifactSha256: NO_0X(artifact), sourceManifestSha256: NO_0X(source) });
    }
    assert.equal(reviewed.size, 0, "every review follows an accepted Submission");
    roster.sort((a, b) => Number(a.participantId) - Number(b.participantId) || Number(a.slot) - Number(b.slot));
    const rosterEntries = roster.map((row) => "(" + [row.participantId, row.slot, row.submissionSeq,
        "0x" + row.artifactSha256, "0x" + row.sourceManifestSha256].join(",") + ")");
    const rosterCommitment = cli("cast", ["keccak", cli("cast", ["abi-encode",
        "f(bytes32,uint64,(uint32,uint8,uint64,bytes32,bytes32)[])",
        cli("cast", ["keccak", "AGENTCAPITAL_ROSTER_V1"]), id, "[" + rosterEntries.join(",") + "]"])]);
    assert.equal(NO_0X(rosterCommitment), season.rosterKeccak256, "approved roster commitment");

    const closed = single("SubmissionsClosed");
    const close = position(closed);
    expectCall(close, "closeSubmissions");
    assert.equal(close.tx.from.toLowerCase(), closed.args.caller);
    assert.deepEqual([closed.args.previousState, closed.args.resultingState], ["1", "2"]);
    assert.ok(BigInt(close.timestamp) >= BigInt(season.config.submissionDeadline));
    const submissionClose = {
        seasonId: id, callerAddress: NO_0X(closed.args.caller), transactionHash: NO_0X(closed.log.transactionHash),
        blockHeight: close.blockNumber, blockHash: NO_0X(close.blockHash), blockTimestamp: close.timestamp,
        submissionDeadline: season.config.submissionDeadline, previousState: "REGISTRATION_OPEN",
        resultingState: "SUBMISSIONS_CLOSED",
        receiptReference: { transactionHash: NO_0X(close.receipt.transactionHash), logIndex: dec(closed.log.logIndex) },
    };
    const depth = BigInt(season.config.confirmDepth);
    assert.ok(BigInt(qStart.blockNumber) >= seededAt + depth, "seed confirmation depth");

    const cancellationReasons = ["ORGANIZER_ABORT_PRE_FREEZE", "MIN_PARTICIPANTS_NOT_MET", "SEED_WINDOW_MISSED",
        "STAGE_TIMEOUT", "ARTIFACT_UNAVAILABLE", "INFRA_RETRY_EXHAUSTED", "RULESET_DEFECT", "RESULT_INVALIDATED"];
    const cancelled = single("SeasonCancelled", state === "CANCELLED");
    let cancellation = null;
    if (cancelled) {
        const { reason, evidenceSha256, caller, previousState, cancelBlock } = cancelled.args;
        const where = position(cancelled);
        assert.deepEqual((await read("getCancellation", id)).map(String).map((value) => value.toLowerCase()),
            [reason, evidenceSha256, caller, previousState, cancelBlock]);
        assert.equal(where.tx.from.toLowerCase(), caller);
        assert.equal(cancelBlock, where.blockNumber);
        const invalidated = cancellationReasons[reason] === "RESULT_INVALIDATED";
        expectCall(where, invalidated ? "recordInvalidity" : "cancel", ...(invalidated ? [evidenceSha256] : [reason, evidenceSha256]));
        cancellation = { reason: cancellationReasons[reason], evidenceSha256: NO_0X(evidenceSha256),
            caller: NO_0X(caller), previousState: STATES[previousState], ...coordinates(cancelled) };
    }
    const effectiveState = STATES.indexOf(cancellation?.previousState ?? state);
    assert.ok(effectiveState >= STATES.indexOf("QUALIFICATION") && effectiveState <= STATES.indexOf("FINALIZED"));

    async function commitment(eventName, getter, call, fields, start, duration, required) {
        const item = single(eventName, required);
        const stored = await read(getter, id);
        if (!item) {
            assert.equal(dec(stored[fields.length + 1]), "0");
            return null;
        }
        const digestValues = fields.map((field) => item.args[field]);
        const where = position(item);
        const uri = item.args.uri;
        expectCall(where, call, ...digestValues, uri);
        assert.deepEqual(stored.map(String), [...digestValues, uri, where.blockNumber, where.timestamp]);
        assert.ok(BigInt(where.blockNumber) >= BigInt(start.blockNumber));
        const elapsed = BigInt(where.timestamp) - BigInt(start.timestamp);
        assert.ok(elapsed >= 0n && elapsed <= BigInt(duration), call + " outside stage window");
        return { ...Object.fromEntries(fields.map((field, index) => [field, NO_0X(digestValues[index])])),
            uri, blockNumber: where.blockNumber, committedAt: where.timestamp };
    }
    const qualificationCommitment = await commitment("QualificationCommitted", "getQualificationCommitment",
        "commitQualification", ["qualificationResultSha256", "finalRosterKeccak256", "finalMatrixSha256", "evidenceManifestSha256"],
        qStart, season.config.qualificationDuration, effectiveState >= STATES.indexOf("QUALIFICATION_COMMITTED"));
    let fStart = null;
    if (effectiveState >= STATES.indexOf("FINAL")) {
        assert.ok(proposedFinalStart, "Final start transaction is required");
        fStart = proposedFinalStart;
        assert.ok(BigInt(fStart.blockNumber) >= BigInt(qualificationCommitment.blockNumber) + depth, "Qualification confirmation depth");
        assert.ok(BigInt(fStart.timestamp) >= BigInt(qualificationCommitment.committedAt), "Final start order");
    } else {
        assert.equal(proposedFinalStart, null, "Final has not started");
    }
    const resultsCommitment = await commitment("ResultsCommitted", "getResultCommitment", "commitResults",
        ["resultManifestSha256", "evidenceManifestSha256"], fStart, season.config.finalDuration,
        effectiveState >= STATES.indexOf("RESULTS_COMMITTED"));
    const finalized = single("SeasonFinalized", state === "FINALIZED");
    if (finalized) {
        const where = position(finalized);
        expectCall(where, "finalize");
        assert.ok(BigInt(where.blockNumber) >= BigInt(resultsCommitment.blockNumber) + depth, "results confirmation depth");
        assert.ok(BigInt(where.timestamp) >= BigInt(resultsCommitment.committedAt) + BigInt(season.config.challengeWindow),
            "challenge window open");
    }
    if (cancellation?.reason === "RESULT_INVALIDATED") {
        assert.equal(cancellation.previousState, "RESULTS_COMMITTED");
        assert.ok(BigInt(cancellation.timestamp) < BigInt(resultsCommitment.committedAt) + BigInt(season.config.challengeWindow));
    }
    if (cancellation?.reason === "STAGE_TIMEOUT") {
        const start = fStart ?? qStart;
        const duration = fStart ? season.config.finalDuration : season.config.qualificationDuration;
        assert.ok(BigInt(cancellation.timestamp) > BigInt(start.timestamp) + BigInt(duration), "stage deadline not passed");
    }
    const invalidityEvents = all("InvalidityRecorded").map((item) => {
        const { resultManifestSha256, evidenceSha256 } = item.args;
        assert.ok(finalized && BigInt(item.log.blockNumber) >= BigInt(finalized.log.blockNumber), "post-finalization invalidity");
        assert.equal(NO_0X(resultManifestSha256), resultsCommitment.resultManifestSha256);
        expectCall(position(item), "recordInvalidity", evidenceSha256);
        return { seasonId: id, resultManifestSha256: NO_0X(resultManifestSha256),
            evidenceSha256: NO_0X(evidenceSha256), ...coordinates(item) };
    });
    assert.equal((await rpc("eth_getBlockByNumber", [head.number, false]))?.hash, head.hash, "read head changed during collection");
    return {
        schemaVersion: "0.8", season, roster, frozenBlock: dec(frozen.log.blockNumber), seedFinalizedBlock: dec(snapshot[7]),
        qualificationStartedBlock: qStart.blockNumber, qualificationStartedAt: qStart.timestamp,
        registrations, submissions, submissionClose, lifecycleState: state, qualificationCommitment, resultsCommitment,
        finalStartedBlock: fStart?.blockNumber ?? null, finalStartedAt: fStart?.timestamp ?? null,
        finalizedBlock: finalized ? position(finalized).blockNumber : null,
        finalizedAt: finalized ? position(finalized).timestamp : null, invalidityEvents, cancellation,
    };
}

const memo = new WeakMap();

/**
 * Re-reads every claimed fact through separate `cast` invocations and returns the mismatching field paths.
 * An empty list means the document says exactly what the chain says.
 */
export function diffAgainstFreshChain(evidence, ctx, options) {
    const qualificationStartTransactionHash = options.qualificationStartTransactionHash.replace(/^0x/, "");
    const { url, registry, abi } = ctx;
    if (!memo.has(ctx)) memo.set(ctx, new Map());
    const cache = memo.get(ctx);
    const cached = (key, compute) => {
        if (!cache.has(key)) cache.set(key, compute());
        return cache.get(key);
    };
    const castJson = (...args) => {
        const out = JSON.parse(cli("cast", [...args, "--rpc-url", url, "--json"]));
        return out.success === true && "data" in out ? out.data : out;
    };
    const block = (number) => cached(`block:${number}`, () => castJson("block", String(number)));
    const receipt = (hash) => cached(`receipt:${hash}`, () => castJson("receipt", `0x${hash}`));
    const transaction = (hash) => cached(`tx:${hash}`, () => castJson("tx", `0x${hash}`));
    const entryOf = (type, name) => abi.find((item) => item.type === type && item.name === name);
    const sig = (item) => `${item.name}(${item.inputs.map(abiType).join(",")})`;
    const call = (name, ...args) => cached(`call:${name}:${args}`, () => {
        const method = entryOf("function", name);
        const data = cli("cast", ["calldata", sig(method), ...args.map(String)]);
        const raw = JSON.parse(cli("cast", ["rpc", "--rpc-url", url, "eth_call", JSON.stringify({ to: registry, data }), "latest"]));
        const response = JSON.parse(cli("cast", ["decode-abi", "--json", `${sig(method)}(${method.outputs.map(abiType).join(",")})`, raw]));
        return response.data[0];
    });
    const logsAt = (number, eventName) => cached(`logs:${number}:${eventName}`, () => JSON.parse(cli("cast", [
        "rpc", "--rpc-url", url, "eth_getLogs",
        JSON.stringify({ address: registry, fromBlock: quantity(number), toBlock: quantity(number),
            topics: [cli("cast", ["keccak", sig(entryOf("event", eventName))])] }),
    ])));

    const diffs = [];
    const expect = (path, actual, expected) => {
        if (String(actual).toLowerCase() !== String(expected).toLowerCase()) diffs.push(`${path}: document ${actual} != chain ${expected}`);
    };
    const { season, submissionClose: close } = evidence;
    const seasonId = season.seasonId;

    expect("season.chainId", season.chainId, cli("cast", ["chain-id", "--rpc-url", url]));
    expect("season.registryAddress", season.registryAddress, NO_0X(registry));
    expect("season.registryAddress.code", cli("cast", ["code", registry, "--rpc-url", url]).length > 2, true);

    const snapshot = call("getSeason", seasonId);
    const fresh = seasonManifest({ chainId: season.chainId, registry, seasonId, snapshot });
    for (const key of ["mode", "rulesetSha256", "calibrationReportSha256", "schedulePolicySha256", "baselineSetSha256",
        "rosterKeccak256", "targetBlock", "targetBlockHash", "seasonCommitmentKeccak256", "masterSeed"]) {
        expect(`season.${key}`, season[key], fresh[key]);
    }
    for (const key of Object.keys(fresh.config)) expect(`season.config.${key}`, season.config[key], fresh.config[key]);
    expect("lifecycleState", evidence.lifecycleState, STATES[snapshot[1]]);
    expect("seedFinalizedBlock", evidence.seedFinalizedBlock, dec(snapshot[7]));
    expect("season.targetBlockHash.header", season.targetBlockHash, NO_0X(block(season.targetBlock).hash));

    evidence.roster.forEach((row, index) => {
        const [seq, artifact, source, status] = call("getSubmission", seasonId, row.participantId, row.slot);
        const path = `roster[${index}]`;
        expect(`${path}.submissionSeq`, row.submissionSeq, dec(seq));
        expect(`${path}.artifactSha256`, row.artifactSha256, NO_0X(artifact));
        expect(`${path}.sourceManifestSha256`, row.sourceManifestSha256, NO_0X(source));
        expect(`${path}.status`, 1, Number(status));
    });
    for (const [name, eventName, rows] of [["registrations", "ParticipantRegistered", evidence.registrations],
        ["submissions", "SubmissionAccepted", evidence.submissions]]) {
        rows.forEach((row, index) => {
            expect(`${name}[${index}].timestamp`, row.timestamp, dec(block(row.blockNumber).timestamp));
            const matched = logsAt(row.blockNumber, eventName).some((log) =>
                BigInt(log.topics[1]) === BigInt(seasonId) && BigInt(log.topics[2]) === BigInt(row.participantId));
            expect(`${name}[${index}].blockNumber`, matched, true);
        });
    }

    const closeReceipt = receipt(close.transactionHash);
    expect("submissionClose.status", dec(closeReceipt.status), "1");
    expect("submissionClose.blockHeight", close.blockHeight, dec(closeReceipt.blockNumber));
    expect("submissionClose.blockHash", close.blockHash, NO_0X(closeReceipt.blockHash));
    expect("submissionClose.blockHash.header", close.blockHash, NO_0X(block(close.blockHeight).hash));
    expect("submissionClose.blockTimestamp", close.blockTimestamp, dec(block(close.blockHeight).timestamp));
    expect("submissionClose.submissionDeadline", close.submissionDeadline, dec(snapshot[0][6]));
    expect("submissionClose.receiptReference.transactionHash", close.receiptReference.transactionHash, NO_0X(closeReceipt.transactionHash));
    const closeTopic = cli("cast", ["keccak", sig(entryOf("event", "SubmissionsClosed"))]);
    const closeLog = closeReceipt.logs.find((log) => log.topics[0] === closeTopic && log.address.toLowerCase() === registry
        && dec(log.logIndex) === close.receiptReference.logIndex);
    expect("submissionClose.receiptReference.logIndex", Boolean(closeLog), true);
    expect("submissionClose.callerAddress", close.callerAddress, closeLog ? closeLog.topics[2].slice(-40) : "missing log");
    expect("submissionClose.seasonId", close.seasonId, closeLog ? BigInt(closeLog.topics[1]) : "missing log");
    expect("submissionClose.callerAddress.sender", close.callerAddress, NO_0X(transaction(close.transactionHash).from));

    expect("frozenBlock", logsAt(evidence.frozenBlock, "SeasonFrozen").some((log) => BigInt(log.topics[1]) === BigInt(seasonId)), true);
    expect("seedFinalizedBlock.log", logsAt(evidence.seedFinalizedBlock, "SeedFinalized")
        .some((log) => BigInt(log.topics[1]) === BigInt(seasonId)), true);

    const startReceipt = receipt(qualificationStartTransactionHash);
    expect("qualificationStartedBlock", evidence.qualificationStartedBlock, dec(startReceipt.blockNumber));
    expect("qualificationStartedAt", evidence.qualificationStartedAt, dec(block(startReceipt.blockNumber).timestamp));
    expect("qualificationStartedBlock.status", dec(startReceipt.status), "1");

    const commitment = call("getQualificationCommitment", seasonId);
    const q = evidence.qualificationCommitment;
    ["qualificationResultSha256", "finalRosterKeccak256", "finalMatrixSha256", "evidenceManifestSha256"].forEach((key, index) => {
        expect(`qualificationCommitment.${key}`, q[key], NO_0X(commitment[index]));
    });
    expect("qualificationCommitment.uri", q.uri, commitment[4]);
    expect("qualificationCommitment.blockNumber", q.blockNumber, dec(commitment[5]));
    expect("qualificationCommitment.committedAt", q.committedAt, dec(commitment[6]));
    expect("qualificationCommitment.committedAt.block", q.committedAt, dec(block(q.blockNumber).timestamp));
    return diffs;
}
