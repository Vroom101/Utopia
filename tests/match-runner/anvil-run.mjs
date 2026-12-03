// Exercise the two Qualification phases on one live Anvil registry.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { STATES, withRegistry, word } from "../../contracts/anvil-tests/chain-harness.mjs";
import { buildChainEvidence, diffAgainstFreshChain, registryClient } from "../../contracts/anvil-tests/season-chain-evidence-builder.mjs";

const [runner, agent, out] = process.argv.slice(2);
const callRunner = (...args) => JSON.parse(execFileSync(runner, [...args, "--agent-bin", agent], {
    encoding: "utf8", timeout: 240_000, windowsHide: true,
}));
const write = (name, value) => {
    const path = join(out, name);
    writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
    return path;
};
const read = (name) => JSON.parse(readFileSync(join(out, name), "utf8"));
const inputs = callRunner("season-inputs");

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

    // The contract test's projector requires a committed Season. On this disposable chain,
    // project the common facts inside a snapshot, then revert to the actual QUALIFICATION state.
    const snapshot = await ctx.rpc("evm_snapshot");
    commit({ resultSha256: word(21), finalRosterKeccak256: word(22), finalMatrixSha256: word(23),
        evidenceManifestSha256: word(24), uri: "https://evidence.invalid/temporary" });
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

    // Publish the computed digests on the same registry and re-read the real inclusion receipt.
    const startedAt = Number((await inclusionBlock(start)).timestamp);
    await setNextTimestamp(startedAt + 1);
    commit(draft.qualificationInputs);
    const published = await buildChainEvidence(client, projection);
    assert.deepEqual(diffAgainstFreshChain(published, ctx, projection), []);
    const path = write("committed-chain.json", published);
    callRunner("run", "--chain-evidence", path, "--out", join(out, "committed"));
    assert.deepEqual(read("committed/chain-evidence.json"), published);
    assert.equal(STATES[(await client.read("getSeason", seasonId))[1]], "QUALIFICATION_COMMITTED");
    assert.ok(!ctx.transactions.some(({ label }) => ["startFinal", "commitResults", "finalize"].includes(label)));
});
