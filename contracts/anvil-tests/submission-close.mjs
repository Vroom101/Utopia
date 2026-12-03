import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { readFileSync } from "node:fs";
import { createServer } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { fullLifecycle } from "./full-lifecycle.mjs";

const contractsDir = fileURLToPath(new URL("../", import.meta.url));
const foundry = (name) => join(homedir(), ".foundry", "bin", name + (process.platform === "win32" ? ".exe" : ""));

function cli(name, args, input) {
    return execFileSync(foundry(name), args, {
        cwd: contractsDir,
        encoding: "utf8",
        input,
        timeout: 30_000,
        windowsHide: true,
    }).trim();
}

const usedPorts = new Set();

async function freePort() {
    const server = createServer().listen(0, "127.0.0.1");
    await once(server, "listening");
    const { port } = server.address();
    await new Promise((resolve, reject) => server.close((error) => error ? reject(error) : resolve()));
    if (usedPorts.has(port)) return freePort();
    usedPorts.add(port);
    return port;
}

async function withRegistry(run) {
    cli("anvil", ["--version"]);
    cli("cast", ["--version"]);
    cli("forge", ["build", "--quiet"]);
    const { bytecode } = JSON.parse(readFileSync(join(contractsDir, "out", "TournamentRegistry.sol", "TournamentRegistry.json"), "utf8"));
    const port = await freePort();
    const url = `http://127.0.0.1:${port}`;
    const anvil = spawn(foundry("anvil"), ["--host", "127.0.0.1", "--port", String(port), "--hardfork", "cancun"], {
        stdio: ["ignore", "ignore", "inherit"],
        windowsHide: true,
    });
    const stopped = once(anvil, "close");
    let startupError;
    anvil.on("error", (error) => { startupError = error; });
    // Observe spawn failures through the readiness loop.
    stopped.catch(() => {});

    async function rpc(method, params = []) {
        const response = await fetch(url, {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
            signal: AbortSignal.timeout(1000),
        });
        const { result, error } = await response.json();
        if (error) throw new Error(`${method}: ${error.message}`, { cause: error });
        return result;
    }

    function send(from, args) {
        const receipt = JSON.parse(cli("cast", ["send", "--rpc-url", url, "--from", from, "--unlocked", "--json", ...args]));
        assert.equal(BigInt(receipt.status), 1n);
        return receipt;
    }

    function eventLog(receipt, registry, signature) {
        const topic = cli("cast", ["keccak", signature]);
        const matches = receipt.logs.filter((log) => log.address.toLowerCase() === registry && log.topics[0] === topic);
        assert.equal(matches.length, 1, signature);
        return matches[0];
    }

    try {
        let accounts;
        for (let attempt = 0; attempt < 50 && !accounts; ++attempt) {
            if (startupError) throw startupError;
            if (anvil.exitCode !== null || anvil.signalCode !== null) throw new Error("Anvil exited during startup");
            try {
                accounts = await rpc("eth_accounts");
            } catch {
                await delay(100);
            }
        }
        assert.ok(accounts?.length >= 4, "Anvil did not supply four local accounts");
        const [admin, publisher] = accounts;
        const constructorArgs = cli("cast", ["abi-encode", "constructor(address,address)", admin, publisher]);
        const data = bytecode.object + constructorArgs.slice(2);
        // Pipe creation bytecode through stdin to stay within Windows command-line length limits.
        const deploymentHash = JSON.parse(cli(
            "cast",
            ["rpc", "--rpc-url", url, "--raw", "eth_sendTransaction"],
            JSON.stringify([{ from: admin, data }]),
        ));
        const deployment = await rpc("eth_getTransactionReceipt", [deploymentHash]);
        assert.equal(BigInt(deployment.status), 1n);
        assert.match(deployment.contractAddress, /^0x[0-9a-f]{40}$/i);
        const registry = deployment.contractAddress.toLowerCase();
        await run({ accounts, cli, rpc, send, eventLog, registry });
    } finally {
        if (anvil.exitCode === null && anvil.signalCode === null) anvil.kill();
        await stopped;
    }
}

test("SubmissionsClosed at the deadline", async () => {
    await withRegistry(async ({ accounts, rpc, send, eventLog, registry }) => {
        const [admin, , participant, keeper] = accounts;
        const latest = await rpc("eth_getBlockByNumber", ["latest", false]);
        const registrationDeadline = BigInt(latest.timestamp) + 120n;
        const submissionDeadline = registrationDeadline + 120n;
        const word = (value) => `0x${value.toString(16).padStart(64, "0")}`;
        const config = [1, word(1), word(2), word(3), word(4), registrationDeadline, submissionDeadline, 1, 20, 2, 100, 120, 30];
        const creation = send(admin, [
            registry, "createSeason((uint8,bytes32,bytes32,bytes32,bytes32,uint64,uint64,uint32,uint64,uint64,uint64,uint64,uint64))",
            `(${config.join(",")})`,
        ]);
        const created = eventLog(creation, registry, "SeasonCreated(uint64,uint8)");
        const seasonId = BigInt(created.topics[1]);

        send(admin, [registry, "openRegistration(uint64)", String(seasonId)]);
        send(admin, [registry, "registerParticipant(uint64,uint32,address)", String(seasonId), "1", participant]);
        const submission = send(participant, [registry, "submit(uint64,bytes32,bytes32)", String(seasonId), word(11), word(12)]);
        const submitted = eventLog(submission, registry, "SubmissionAccepted(uint64,uint32,uint8,uint64,bytes32,bytes32,uint64)");
        assert.equal(BigInt(submitted.topics[1]), seasonId);
        assert.equal(BigInt(submitted.topics[2]), 1n);

        await rpc("anvil_setNextBlockTimestamp", [Number(submissionDeadline)]);
        const closure = send(keeper, [registry, "closeSubmissions(uint64)", String(seasonId)]);
        const closed = eventLog(closure, registry, "SubmissionsClosed(uint64,address,uint8,uint8)");
        assert.equal(closed.topics.length, 3);
        const indexedSeasonId = BigInt(closed.topics[1]);
        const callerAddress = `0x${closed.topics[2].slice(-40)}`;
        const decoded = JSON.parse(cli("cast", ["decode-abi", "--json", "states()(uint8,uint8)", closed.data]));
        assert.equal(decoded.success, true);
        assert.equal(indexedSeasonId, seasonId);
        assert.equal(callerAddress, keeper.toLowerCase());
        assert.deepEqual(decoded.data.map(Number), [1, 2]);

        const block = await rpc("eth_getBlockByHash", [closure.blockHash, false]);
        assert.equal(BigInt(block.timestamp), submissionDeadline);
        assert.equal(closed.transactionHash, closure.transactionHash);
        assert.equal(closed.blockHash, block.hash);
        assert.equal(BigInt(closed.blockNumber), BigInt(block.number));
        assert.ok(block.transactions.includes(closure.transactionHash));
        assert.ok(BigInt(closed.logIndex) >= 0n);

        console.log(`PASS SubmissionsClosed: seasonId=${indexedSeasonId} caller=${callerAddress} REGISTRATION_OPEN -> SUBMISSIONS_CLOSED at deadline ${submissionDeadline}`);
    });
});

test("Ranked Season lifecycle and separate cancellation", async () => {
    await withRegistry(fullLifecycle);
});
