// Real TournamentRegistry lifecycle on Anvil, projected into the frozen chain-evidence document.
//
// Every fact in the emitted file is read back from contract state, decoded logs, receipts and blocks.
// Run: node --test contracts/anvil-tests/season-chain-evidence.mjs
// Output: $AGENTCAPITAL_CHAIN_EVIDENCE_OUT, else `--out <file>`, else <os tmp>/agentcapital-chain-evidence-*/chain-evidence.json.
//
// Transactions intentionally NOT sent (asserted below): startFinal, commitResults, finalize, recordInvalidity, cancel.
// The integration Season is an EXHIBITION Season with one entrant. Its Qualification schedule is one Match per
// Tier, so the Final and Results stages are not played here. Sending startFinal/commitResults/finalize would
// publish a result for a schedule that was never run, so the Season stays at QUALIFICATION_COMMITTED, which is
// the lifecycle state the match-runner emits.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { validateJson } from "../../tests/schema/validate.mjs";
import { STATES, codec, word, withRegistry } from "./chain-harness.mjs";
import { buildChainEvidence, diffAgainstFreshChain, registryClient } from "./season-chain-evidence-builder.mjs";

const optional = process.env.AGENTCAPITAL_SEASON_INPUTS ? JSON.parse(readFileSync(process.env.AGENTCAPITAL_SEASON_INPUTS, "utf8")) : {};
const inputs = {
    // Frozen off-chain digests. Defaults are fixtures; a runner-driven flow supplies the real ones.
    rulesetSha256: word(1), calibrationReportSha256: word(2), schedulePolicySha256: word(3), baselineSetSha256: word(4),
    artifacts: [{ artifact: word(11), source: word(12), evidence: word(13), approve: true },
        { artifact: word(14), source: word(15), evidence: word(16), approve: false }],
    qualification: { resultSha256: word(21), finalRosterKeccak256: word(22), finalMatrixSha256: word(23),
        evidenceManifestSha256: word(24), uri: "https://evidence.invalid/qualification" },
    ...optional,
};

function outPath() {
    const flag = process.argv.indexOf("--out");
    const chosen = process.env.AGENTCAPITAL_CHAIN_EVIDENCE_OUT || (flag >= 0 ? process.argv[flag + 1] : undefined);
    if (chosen) return chosen;
    return join(mkdtempSync(join(tmpdir(), "agentcapital-chain-evidence-")), "chain-evidence.json");
}

const SUBMISSION_GAP = 7200;
const MODE_EXHIBITION = 1;
const CONFIRM_DEPTH = 1;

test("Season chain evidence derives from real registry state, events and receipts", async (t) => {
    await withRegistry(async (ctx) => {
        const client = registryClient(ctx);
        const [admin, publisher, alice, , , keeper] = ctx.accounts;
        const { transact, read, reverts, mineAt, setNextTimestamp, mineBlocks, latestBlock, inclusionBlock } = client;

        // --- Season creation: constraints are enforced, not bypassed. ---
        const now = Number((await latestBlock()).timestamp);
        const registrationDeadline = now + 3600;
        const submissionDeadline = now + SUBMISSION_GAP;
        const config = (mode, minimum, distance = 20) => `(${[mode, inputs.rulesetSha256, inputs.calibrationReportSha256,
            inputs.schedulePolicySha256, inputs.baselineSetSha256, registrationDeadline, submissionDeadline, minimum,
            distance, CONFIRM_DEPTH, 200, 200, 60].join(",")})`;

        await t.test("minimum-entrant and distance constraints cannot be bypassed", async () => {
            await reverts(admin, "createSeason", [config(MODE_EXHIBITION, 0)], "InvalidMinimumParticipants");
            // A RANKED Season needs three Participants, so the one-entrant integration Season is EXHIBITION only.
            await reverts(admin, "createSeason", [config(0, 1)], "InvalidMinimumParticipants");
            await reverts(admin, "createSeason", [config(0, 2)], "InvalidMinimumParticipants");
            await reverts(admin, "createSeason", [config(MODE_EXHIBITION, 1, 19)], "TargetDistanceBelowMinimum");
            await reverts(keeper, "createSeason", [config(MODE_EXHIBITION, 1)], "AdminRequired");
        });

        const creation = transact(admin, "createSeason", config(MODE_EXHIBITION, 1));
        const seasonId = client.event(creation, "SeasonCreated").args.seasonId;
        transact(admin, "openRegistration", seasonId);
        transact(admin, "registerParticipant", seasonId, 1, alice);

        await t.test("registration and review: one entrant, one approved Submission, one rejected", async () => {
            const sequences = [];
            for (const { artifact, source } of inputs.artifacts) {
                const receipt = transact(alice, "submit", seasonId, artifact, source);
                sequences.push(client.event(receipt, "SubmissionAccepted").args);
            }
            assert.deepEqual(sequences.map((s) => [s.participantId, s.slot, s.submissionSeq]), [["1", "0", "1"], ["1", "1", "2"]]);
            await reverts(keeper, "reviewSubmission", [seasonId, 1, 0, true, word(1)], "AdminRequired");
            await reverts(keeper, "submit", [seasonId, word(99), word(98)], "UnregisteredWallet");
            await reverts(alice, "submit", [seasonId, inputs.artifacts[0].artifact, word(98)], "DuplicateArtifact");
            for (const [slot, { evidence, approve }] of inputs.artifacts.entries()) {
                const receipt = transact(admin, "reviewSubmission", seasonId, 1, slot, approve, evidence);
                assert.equal(client.event(receipt, "SubmissionReviewed").args.status, approve ? "1" : "2");
            }
        });

        await t.test("early close reverts for admin and non-admin one second before the deadline", async () => {
            await mineAt(submissionDeadline - 1);
            for (const caller of [admin, keeper, alice]) {
                await reverts(caller, "closeSubmissions", [seasonId], "SubmissionDeadlineNotReached",
                    seasonId, submissionDeadline - 1, submissionDeadline);
            }
            assert.equal(STATES[(await read("getSeason", seasonId))[1]], "REGISTRATION_OPEN");
        });

        // Close in the block whose timestamp is exactly the deadline.
        await setNextTimestamp(submissionDeadline);
        const closure = transact(keeper, "closeSubmissions", seasonId);
        await t.test("close at exactly the deadline succeeds and emits SubmissionsClosed", async () => {
            assert.equal(Number((await inclusionBlock(closure)).timestamp), submissionDeadline);
            const closed = client.event(closure, "SubmissionsClosed").args;
            assert.deepEqual([closed.seasonId, closed.caller, STATES[closed.previousState], STATES[closed.resultingState]],
                [String(seasonId), keeper, "REGISTRATION_OPEN", "SUBMISSIONS_CLOSED"]);
            await reverts(admin, "closeSubmissions", [seasonId], "InvalidState");
        });

        const freeze = transact(admin, "freeze", seasonId);
        const frozen = client.event(freeze, "SeasonFrozen").args;
        const targetBlock = Number(frozen.targetBlock);
        assert.equal(targetBlock, Number(freeze.blockNumber) + 20);

        await t.test("seed finalizes only from a future, really mined block hash", async () => {
            await mineBlocks(targetBlock - 1 - Number((await latestBlock()).number));
            await reverts(keeper, "finalizeSeed", [seasonId], "SeedTargetNotPassed");
            await mineBlocks(1);
            const seedTx = transact(keeper, "finalizeSeed", seasonId);
            assert.ok(Number(seedTx.blockNumber) > targetBlock, "the seed transaction lands after the target block");
            const target = await ctx.rpc("eth_getBlockByNumber", [`0x${targetBlock.toString(16)}`, false]);
            const successor = await ctx.rpc("eth_getBlockByNumber", [`0x${(targetBlock + 1).toString(16)}`, false]);
            assert.equal(successor.parentHash, target.hash, "the target hash is a real chain link");
            const seeded = client.event(seedTx, "SeedFinalized").args;
            assert.equal(seeded.targetBlockHash, target.hash);
            assert.notEqual(seeded.targetBlockHash, word(0));
        });

        // startQualification emits no event; the verifier-facing fact is its own receipt.
        const seedFinalizedBlock = Number((await read("getSeason", seasonId))[7]);
        await mineBlocks(Math.max(0, seedFinalizedBlock + CONFIRM_DEPTH - 1 - Number((await latestBlock()).number)));
        const qualificationStart = transact(admin, "startQualification", seasonId);
        const q = inputs.qualification;
        transact(publisher, "commitQualification", seasonId, q.resultSha256, q.finalRosterKeccak256,
            q.finalMatrixSha256, q.evidenceManifestSha256, q.uri);

        const evidence = await buildChainEvidence(client, { seasonId, qualificationStartTransactionHash: qualificationStart.transactionHash });
        const written = outPath();
        mkdirSync(dirname(written), { recursive: true });
        writeFileSync(written, `${JSON.stringify(evidence, null, 2)}\n`);

        await t.test("emitted file validates against schemas/chain-evidence.schema.json", () => {
            validateJson("chain-evidence", readFileSync(written));
        });

        await t.test("one entrant on chain, five Baselines only through committed digests", () => {
            assert.equal(evidence.season.mode, "1");
            assert.equal(evidence.season.config.minParticipants, "1");
            assert.equal(evidence.roster.length, 1, "only approved Participant Submissions are on the chain roster");
            assert.deepEqual([evidence.roster[0].participantId, evidence.roster[0].slot, evidence.roster[0].submissionSeq], ["1", "0", "1"]);
            assert.equal(evidence.submissions.length, 2, "the rejected Submission is still a chain fact");
            assert.equal(evidence.lifecycleState, "QUALIFICATION_COMMITTED");
        });

        await t.test("derived digests match the real canonical-codec binary", async () => {
            const { season, roster } = evidence;
            const encoded = codec("encodeRoster", { seasonId: season.seasonId, entries: roster.map((r) =>
                [r.participantId, r.slot, r.submissionSeq, r.artifactSha256, r.sourceManifestSha256]) });
            assert.equal(codec("keccak256", { inputHex: encoded.abiHex }).digestHex, season.rosterKeccak256);
            const commitment = codec("deriveSeasonCommitment", { chainId: season.chainId, registryAddress: season.registryAddress,
                seasonId: season.seasonId, mode: season.mode, rulesetSha256: season.rulesetSha256,
                calibrationReportSha256: season.calibrationReportSha256, rosterKeccak256: season.rosterKeccak256,
                schedulePolicySha256: season.schedulePolicySha256, baselineSetSha256: season.baselineSetSha256,
                targetBlock: season.targetBlock }).digestHex;
            assert.equal(commitment, season.seasonCommitmentKeccak256);
            const target = await ctx.rpc("eth_getBlockByNumber", [`0x${BigInt(season.targetBlock).toString(16)}`, false]);
            assert.equal(season.targetBlockHash, target.hash.slice(2));
            assert.equal(codec("deriveMasterSeed", { seasonCommitmentKeccak256: commitment, targetBlockHash: season.targetBlockHash }).digestHex,
                season.masterSeed);
        });

        await t.test("verifier lifecycle relations hold for the chain facts", () => {
            const n = (v) => BigInt(v);
            const close = evidence.submissionClose;
            const { config } = evidence.season;
            assert.ok(n(close.blockTimestamp) >= n(config.submissionDeadline), "SUBMISSION_CLOSE_EARLY");
            assert.ok(n(close.blockHeight) <= n(evidence.frozenBlock));
            assert.equal(n(evidence.season.targetBlock), n(evidence.frozenBlock) + n(config.targetDistanceBlocks), "WRONG_TARGET_BLOCK");
            const gap = n(evidence.seedFinalizedBlock) - n(evidence.season.targetBlock);
            assert.ok(gap > 0n && gap <= 256n, "SEED_FINALIZATION_WINDOW");
            assert.ok(n(evidence.qualificationStartedBlock) >= n(evidence.seedFinalizedBlock) + n(config.confirmDepth), "SEED_CONFIRMATION_DEPTH");
            assert.ok(n(evidence.qualificationStartedAt) >= n(close.blockTimestamp));
            const commit = evidence.qualificationCommitment;
            assert.ok(n(commit.committedAt) >= n(evidence.qualificationStartedAt)
                && n(commit.committedAt) <= n(evidence.qualificationStartedAt) + n(config.qualificationDuration));
            for (const row of evidence.registrations) assert.ok(n(row.timestamp) < n(config.registrationDeadline));
            for (const row of evidence.submissions) assert.ok(n(row.timestamp) < n(config.submissionDeadline));
        });

        await t.test("emitted facts equal fresh cast reads; tampered facts are detected", async () => {
            const options = { qualificationStartTransactionHash: qualificationStart.transactionHash };
            assert.deepEqual(diffAgainstFreshChain(evidence, ctx, options), []);
            const tamper = (mutate) => {
                const copy = structuredClone(evidence);
                mutate(copy);
                return copy;
            };
            const flipped = (digest) => (digest[0] === "0" ? "1" : "0") + digest.slice(1);
            const cases = [
                ["submissionClose.blockHash", (e) => { e.submissionClose.blockHash = flipped(e.submissionClose.blockHash); }, true],
                ["submissionClose.blockTimestamp", (e) => { e.submissionClose.blockTimestamp = String(submissionDeadline - 1); }, true],
                ["submissionClose.callerAddress", (e) => { e.submissionClose.callerAddress = admin.slice(2); }, true],
                ["submissionClose.receiptReference.logIndex", (e) => { e.submissionClose.receiptReference.logIndex = "99"; }, true],
                ["season.targetBlockHash", (e) => { e.season.targetBlockHash = flipped(e.season.targetBlockHash); }, true],
                ["season.masterSeed", (e) => { e.season.masterSeed = flipped(e.season.masterSeed); }, true],
                ["season.rosterKeccak256", (e) => { e.season.rosterKeccak256 = flipped(e.season.rosterKeccak256); }, true],
                ["season.registryAddress", (e) => { e.season.registryAddress = keeper.slice(2); }, true],
                ["seedFinalizedBlock", (e) => { e.seedFinalizedBlock = String(Number(e.seedFinalizedBlock) + 1); }, true],
                ["roster[0].artifactSha256", (e) => { e.roster[0].artifactSha256 = flipped(e.roster[0].artifactSha256); }, true],
            ];
            for (const [path, mutate] of cases) {
                const tampered = tamper(mutate);
                // The schema only checks shape, so tampering is invisible to it and must be caught against the chain.
                validateJson("chain-evidence", Buffer.from(JSON.stringify(tampered)));
                const diffs = diffAgainstFreshChain(tampered, ctx, options);
                assert.ok(diffs.some((d) => d.startsWith(path)), `${path} tamper must be reported, got ${JSON.stringify(diffs)}`);
            }
        });

        await t.test("Final, Results, finalize, invalidity and cancel transactions were intentionally not sent", async () => {
            assert.equal(STATES[(await read("getSeason", seasonId))[1]], "QUALIFICATION_COMMITTED");
            assert.deepEqual((await read("getResultCommitment", seasonId)).map(String), [word(0), word(0), "", "0", "0"]);
            assert.equal(String((await read("getCancellation", seasonId))[2]), "0x0000000000000000000000000000000000000000");
            for (const label of ["startFinal", "commitResults", "finalize", "recordInvalidity", "cancel"]) {
                assert.ok(!ctx.transactions.some((tx) => tx.label === label), `${label} must not be sent`);
            }
        });

        console.log(`CHAIN_EVIDENCE_FILE ${written}`);
        console.log(`TRANSACTIONS ${JSON.stringify(ctx.transactions)}`);
    });
});
