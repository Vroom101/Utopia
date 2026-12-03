// Thin Anvil/cast harness for the Season chain-evidence test. No domain or hashing logic lives here:
// every digest is produced by the contract, by cast, or by the canonical-codec binary.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { existsSync, readFileSync } from "node:fs";
import { createServer } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

export const contractsDir = fileURLToPath(new URL("../", import.meta.url));
const workspace = fileURLToPath(new URL("../../", import.meta.url));
const exe = process.platform === "win32" ? ".exe" : "";
export const foundry = (name) => join(homedir(), ".foundry", "bin", name + exe);

export const STATES = [
    "CREATED", "REGISTRATION_OPEN", "SUBMISSIONS_CLOSED", "FROZEN", "SEEDED",
    "QUALIFICATION", "QUALIFICATION_COMMITTED", "FINAL", "RESULTS_COMMITTED", "FINALIZED", "CANCELLED",
];
export const word = (value) => `0x${BigInt(value).toString(16).padStart(64, "0")}`;
export const quantity = (value) => `0x${BigInt(value).toString(16)}`;

/** Missing tools never skip: the caller sees a thrown error. */
export function cli(name, args, input) {
    const binary = foundry(name);
    if (!existsSync(binary)) throw new Error(`RED_MISSING_TOOL: ${binary} is not installed`);
    return execFileSync(binary, args, { cwd: contractsDir, encoding: "utf8", input, timeout: 60_000, windowsHide: true }).trim();
}

/** Calls the real Rust canonical-codec binary (AGENTCAPITAL_BIN_CODEC, else the workspace debug build). */
export function codec(op, input) {
    const binary = process.env.AGENTCAPITAL_BIN_CODEC || join(workspace, "target", "debug", `canonical-codec${exe}`);
    if (!existsSync(binary)) throw new Error(`RED_MISSING_IMPLEMENTATION: canonical-codec binary not found at ${binary}`);
    const result = spawnSync(binary, [], {
        input: JSON.stringify({ schemaVersion: "0.8", op, input }), encoding: "utf8", timeout: 60_000, windowsHide: true,
    });
    if (result.error) throw result.error;
    const response = JSON.parse(result.stdout);
    assert.equal(response.ok, true, `canonical-codec ${op}: ${JSON.stringify(response.error)}`);
    return response.output;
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

export function abiType({ type, components }) {
    return type === "tuple" ? `(${components.map(abiType).join(",")})` : type;
}

export function loadAbi() {
    cli("forge", ["build", "--quiet"]);
    const path = join(contractsDir, "out", "ITournamentRegistry.sol", "ITournamentRegistry.json");
    return JSON.parse(readFileSync(path, "utf8")).abi;
}

/** Starts Anvil, deploys the real TournamentRegistry, runs `run(ctx)` and always stops Anvil. */
export async function withRegistry(run) {
    cli("anvil", ["--version"]);
    cli("cast", ["--version"]);
    const abi = loadAbi();
    const { bytecode } = JSON.parse(readFileSync(join(contractsDir, "out", "TournamentRegistry.sol", "TournamentRegistry.json"), "utf8"));
    const port = await freePort();
    const url = `http://127.0.0.1:${port}`;
    const anvil = spawn(foundry("anvil"), ["--host", "127.0.0.1", "--port", String(port), "--hardfork", "cancun"], {
        stdio: ["ignore", "ignore", "inherit"], windowsHide: true,
    });
    const stopped = once(anvil, "close");
    let startupError;
    anvil.on("error", (error) => { startupError = error; });
    stopped.catch(() => {});

    async function rpc(method, params = []) {
        const response = await fetch(url, {
            method: "POST", headers: { "content-type": "application/json" },
            body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }), signal: AbortSignal.timeout(5000),
        });
        const { result, error } = await response.json();
        if (error) throw new Error(`${method}: ${error.message}`, { cause: error });
        return result;
    }

    const transactions = [];
    function send(from, args, label) {
        const receipt = JSON.parse(cli("cast", ["send", "--rpc-url", url, "--from", from, "--unlocked", "--json", ...args]));
        assert.equal(BigInt(receipt.status), 1n, `${label ?? args[1]} must succeed`);
        transactions.push({ label: label ?? args[1], from, to: args[0], transactionHash: receipt.transactionHash,
            blockNumber: BigInt(receipt.blockNumber).toString() });
        return receipt;
    }

    try {
        let accounts;
        for (let attempt = 0; attempt < 50 && !accounts; ++attempt) {
            if (startupError) throw startupError;
            if (anvil.exitCode !== null || anvil.signalCode !== null) throw new Error("Anvil exited during startup");
            try { accounts = await rpc("eth_accounts"); } catch { await delay(100); }
        }
        assert.ok(accounts?.length >= 6, "Anvil did not supply six local accounts");
        const [admin, publisher] = accounts;
        const constructorArgs = cli("cast", ["abi-encode", "constructor(address,address)", admin, publisher]);
        const data = bytecode.object + constructorArgs.slice(2);
        const deploymentHash = JSON.parse(cli("cast", ["rpc", "--rpc-url", url, "--raw", "eth_sendTransaction"],
            JSON.stringify([{ from: admin, data }])));
        const deployment = await rpc("eth_getTransactionReceipt", [deploymentHash]);
        assert.equal(BigInt(deployment.status), 1n);
        transactions.push({ label: "deploy TournamentRegistry", from: admin, to: null, transactionHash: deploymentHash,
            blockNumber: BigInt(deployment.blockNumber).toString() });
        await run({
            accounts: accounts.map((a) => a.toLowerCase()), url, rpc, send, abi, transactions,
            registry: deployment.contractAddress.toLowerCase(), deploymentHash,
        });
    } finally {
        if (anvil.exitCode === null && anvil.signalCode === null) anvil.kill();
        await stopped;
    }
}
