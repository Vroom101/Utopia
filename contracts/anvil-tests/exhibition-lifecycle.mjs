import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { cli, quantity, withRegistry, word } from "./chain-harness.mjs";
import { fullLifecycle } from "./full-lifecycle.mjs";
import { registryClient, buildChainEvidence } from "./season-chain-evidence-builder.mjs";

test("independent reader verifies the disposable Exhibition lifecycle and invalidity", { timeout: 220_000 }, async () => {
    await withRegistry(async (ctx) => {
        const driver = {
            ...ctx, cli,
            eventLog(receipt, registry, signature) {
                const topic = cli("cast", ["keccak", signature]);
                const logs = receipt.logs.filter((log) => log.address.toLowerCase() === registry && log.topics[0] === topic);
                assert.equal(logs.length, 1, signature);
                return logs[0];
            },
        };
        await fullLifecycle(driver, { mode: 1, async observe(hints, expected) {
            const read = (rpc = ctx.rpc, input = hints) => buildChainEvidence(registryClient({ ...ctx, rpc }), input);
            if (expected.error) {
                await assert.rejects(read(), expected.error);
                return;
            }
            const evidence = await read();
            assert.equal(evidence.season.mode, "1");
            assert.equal(evidence.lifecycleState, expected.state);
            assert.equal(evidence.submissions.length, 5);
            assert.deepEqual(evidence.roster.map(({ participantId, slot }) => [participantId, slot]),
                [["1", "0"], ["2", "0"], ["3", "0"]]);
            assert.equal(evidence.season.targetBlockHash, expected.targetHash.slice(2));
            assert.equal(evidence.resultsCommitment.resultManifestSha256, expected.results[0].slice(2));
            assert.equal(evidence.invalidityEvents.length, Number(expected.invalidity));
            const output = process.env.AGENTCAPITAL_EXHIBITION_FACTS_DIR;
            if (output) {
                const name = expected.cancellation ? "challenge-cancelled" : expected.invalidity ? "invalidated" : "finalized";
                writeFileSync(join(output, name + ".json"), JSON.stringify(evidence, null, 2) + "\n");
            }
            if (expected.cancellation) {
                assert.equal(evidence.cancellation.reason, expected.cancellation);
                assert.equal(evidence.finalizedBlock, null);
                return;
            }
            assert.ok(BigInt(evidence.finalizedBlock) > BigInt(evidence.resultsCommitment.blockNumber));
            if (expected.invalidity) return;
            await assert.rejects(read(ctx.rpc, { ...hints, finalStartTransactionHash: hints.qualificationStartTransactionHash }),
                /startFinal calldata/);
            const wrongTarget = async (method, params) => {
                const result = await ctx.rpc(method, params);
                return method === "eth_getBlockByNumber" && params[0] === quantity(expected.targetBlock)
                    ? { ...result, hash: word(999) } : result;
            };
            await assert.rejects(read(wrongTarget), /canonical target block/);
            const staleReceipt = async (method, params) => {
                const result = await ctx.rpc(method, params);
                return method === "eth_getTransactionReceipt" && params[0] === hints.finalStartTransactionHash
                    ? { ...result, blockHash: word(999) } : result;
            };
            await assert.rejects(read(staleReceipt), /canonical receipt block/);
        } });
    });
});
