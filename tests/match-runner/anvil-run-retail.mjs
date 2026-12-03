// Version-anchored retail 0.9 Season on one live local Anvil registry: the existing TournamentRegistry ABI,
// real transactions and receipts, the Runner's `season-inputs`, a draft Qualification run, the
// commitment transaction and the final committed Qualification run. Every chain fact comes from Anvil.
// The economy version is the host's explicit `--economy 0.9` anchor plus the committed P20 Ruleset file;
// nothing is read from the chain to decide it. The registry only ever sees opaque digests.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { STATES, cli, foundry, withRegistry, word } from "../../contracts/anvil-tests/chain-harness.mjs";
import { buildChainEvidence, diffAgainstFreshChain, registryClient } from "../../contracts/anvil-tests/season-chain-evidence-builder.mjs";

const [runner, agent, out, ruleset, verifier] = process.argv.slice(2);
const capture = process.env.AGENTCAPITAL_CAPTURE_DELIVERED === "1";
const economy = ["--economy", "0.9", "--ruleset", ruleset];
const callRunner = (...args) => JSON.parse(execFileSync(runner, [...args, ...economy, "--agent-bin", agent], {
    encoding: "utf8", timeout: 600_000, windowsHide: true, maxBuffer: 256 * 1024 * 1024,
}));
const write = (name, value) => {
    const path = join(out, name);
    writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
    return path;
};
const read = (name) => JSON.parse(readFileSync(join(out, name), "utf8"));
const inputs = callRunner("season-inputs");
write("season-inputs.json", inputs);

await withRegistry(async (ctx) => {
    const client = registryClient(ctx);
    const { transact, event, latestBlock, inclusionBlock, mineBlocks, setNextTimestamp } = client;
    const [admin, publisher, entrant, , , keeper] = ctx.accounts;
    const now = Number((await latestBlock()).timestamp);
    const submissionDeadline = now + 7200;
    const config = `(${[1, inputs.rulesetSha256, inputs.calibrationReportSha256, inputs.schedulePolicySha256,
        inputs.baselineSetSha256, now + 3600, submissionDeadline, 1, 20, 1, 200, 200, 60].join(",")})`;
    const creation = transact(admin, "createSeason", config);
    const { seasonId } = event(creation, "SeasonCreated").args;
    transact(admin, "openRegistration", seasonId);
    transact(admin, "registerParticipant", seasonId, 1, entrant);
    for (const { artifact, source } of inputs.artifacts) {
        transact(entrant, "submit", seasonId, artifact, source);
    }
    for (const [slot, { evidence, approve }] of inputs.artifacts.entries()) {
        transact(admin, "reviewSubmission", seasonId, 1, slot, approve, evidence);
    }
    await setNextTimestamp(submissionDeadline);
    transact(keeper, "closeSubmissions", seasonId);
    const frozen = transact(admin, "freeze", seasonId);
    const target = Number(event(frozen, "SeasonFrozen").args.targetBlock);
    await mineBlocks(target - Number(frozen.blockNumber));
    transact(keeper, "finalizeSeed", seasonId);
    const start = transact(admin, "startQualification", seasonId);
    const projection = { seasonId, qualificationStartTransactionHash: start.transactionHash };
    const commit = ({ resultSha256, finalRosterKeccak256, finalMatrixSha256, evidenceManifestSha256, uri }) =>
        transact(publisher, "commitQualification", seasonId, resultSha256, finalRosterKeccak256,
            finalMatrixSha256, evidenceManifestSha256, uri);

    if (verifier) {
        const before = await buildChainEvidence(client, projection);
        const draft = write("qualification-chain.json", before);
        const args = ["coordinate-qualification", "--out", out];
        if (capture) args.push("--capture-delivered", "true");
        const prepared = callRunner(...args, "--chain-evidence", draft);
        write("prepared-run-summary.json", prepared);
        assert.deepEqual(prepared.matches.map((match) => [match.matchIndex, match.attempt]), [["0", "1"], ["1", "1"], ["2", "1"]]);
        for (const match of prepared.matches) {
            assert.equal(new Set(match.seats.map((seat) => seat.pid)).size, 6);
            assert.ok(match.seats.every((seat) => seat.failure === null));
        }
        await setNextTimestamp(Number((await inclusionBlock(start)).timestamp) + 1);
        const committed = commit(prepared.qualificationInputs);
        const published = await buildChainEvidence(client, projection);
        assert.deepEqual(diffAgainstFreshChain(published, ctx, projection), []);
        const committedPath = write("committed-chain.json", published);
        const resumed = callRunner(...args, "--chain-evidence", committedPath);
        assert.equal(resumed.scope, "QUALIFICATION_ONLY");
        assert.deepEqual(resumed.matches, []);
        assert.equal(published.lifecycleState, "QUALIFICATION_COMMITTED");
        assert.equal(published.resultsCommitment, null);
        assert.ok(!ctx.transactions.some(({ label }) => ["startFinal", "commitResults", "finalize"].includes(label)));
        write("qualification-commit-receipt.json", await ctx.rpc("eth_getTransactionReceipt", [committed.transactionHash]));

        const request = callRunner("verification-request", "--run", out);
        assert.deepEqual(request.input.chain, published);
        const verify = (input) => JSON.parse(execFileSync(verifier, [], {
            input: JSON.stringify(input), timeout: 120_000, maxBuffer: 32 * 1024 * 1024, windowsHide: true,
        }));
        const report = verify(request);
        write("verification-report.json", report);
        assert.equal(report.ok, true);
        for (const [field, expected] of Object.entries({
            mode: "EXHIBITION", commitment: "COMMITMENT_VERIFIED", evidence: "COMPLETE",
            transitions: "TRACE_VERIFIED", execution: "EXECUTION_NOT_VERIFIED", ruleset: "NOT_CALIBRATED",
        })) {
            assert.equal(report.output[field], expected, JSON.stringify(report));
        }
        assert.deepEqual(report.output.failedChecks, []);
        const trace = "matches/0-0/attempt-1/trace.jsonl";
        request.input.bundle[trace] = Buffer.from("arbitrary trace").toString("base64");
        const tampered = verify(request);
        write("tampered-verification-report.json", tampered);
        assert.equal(tampered.ok, true);
        assert.equal(tampered.output.transitions, "VERIFICATION_FAILED");
        assert.notEqual(tampered.output.commitment, "COMMITMENT_VERIFIED");
        return;
    }

    // The contract test's projector requires a committed Season. On this disposable chain, project the common
    // facts inside a snapshot, then revert to the actual QUALIFICATION state. The reverted transaction is not
    // part of the evidence (excluded below by its hash).
    const snapshot = await ctx.rpc("evm_snapshot");
    commit({ resultSha256: word(21), finalRosterKeccak256: word(22), finalMatrixSha256: word(23),
        evidenceManifestSha256: word(24), uri: "https://evidence.invalid/temporary" });
    const temporaryHash = ctx.transactions.at(-1).transactionHash;
    const before = await buildChainEvidence(client, projection);
    assert.equal(await ctx.rpc("evm_revert", [snapshot]), true);
    assert.equal(STATES[(await client.read("getSeason", seasonId))[1]], "QUALIFICATION");
    assert.equal(String((await client.read("getQualificationCommitment", seasonId))[5]), "0");
    before.lifecycleState = "QUALIFICATION";
    before.qualificationCommitment = null;
    const draftPath = write("qualification-chain.json", before);
    const draft = callRunner("run", "--chain-evidence", draftPath, "--out", join(out, "draft"));
    assert.deepEqual(read("draft/chain-evidence.json"), before);
    assert.equal(draft.matches.length, 3);
    assert.equal(draft.economyVersion, "0.9");

    // Publish the computed digests on the same registry and re-read the real inclusion receipt.
    const startedAt = Number((await inclusionBlock(start)).timestamp);
    await setNextTimestamp(startedAt + 1);
    commit(draft.qualificationInputs);
    const published = await buildChainEvidence(client, projection);
    assert.deepEqual(diffAgainstFreshChain(published, ctx, projection), []);
    const path = write("committed-chain.json", published);
    const committedArgs = ["run", "--chain-evidence", path, "--out", join(out, "committed")];
    if (capture) committedArgs.push("--capture-delivered", "true");
    const committed = callRunner(...committedArgs);
    assert.deepEqual(read("committed/chain-evidence.json"), published);
    assert.equal(committed.economyVersion, "0.9");
    assert.equal(STATES[(await client.read("getSeason", seasonId))[1]], "QUALIFICATION_COMMITTED");
    assert.ok(!ctx.transactions.some(({ label }) => ["startFinal", "commitResults", "finalize"].includes(label)));

    // Preserve the complete transaction and receipt evidence (read back from the chain, not from the driver).
    const evidence = [];
    for (const row of ctx.transactions.filter(({ transactionHash }) => transactionHash !== temporaryHash)) {
        evidence.push({
            ...row,
            transaction: await ctx.rpc("eth_getTransactionByHash", [row.transactionHash]),
            receipt: await ctx.rpc("eth_getTransactionReceipt", [row.transactionHash]),
        });
    }
    write("chain-transactions.json", {
        note: "Real local Anvil transactions against the unchanged TournamentRegistry ABI. The temporary commitment used to project common facts inside an evm_snapshot was reverted and is excluded.",
        chainId: await ctx.rpc("eth_chainId"), registry: ctx.registry, deploymentTransactionHash: ctx.deploymentHash,
        anvilVersion: cli("anvil", ["--version"]), hardfork: "cancun", forgeVersion: cli("forge", ["--version"]).split("\n")[0],
        accounts: { admin, publisher, entrant, keeper }, seasonId: String(seasonId),
        economyAnchor: "0.9 (host flag --economy plus the committed P20 Ruleset; not read from the chain)",
        transactions: evidence,
    });
    void foundry;
});
