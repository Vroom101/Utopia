// Registry client, chain-evidence projection and fresh-chain comparison.
// Contains no hashing: digests come from the contract; independent recomputation lives in codec().
import assert from "node:assert/strict";
import { STATES, abiType, cli, quantity } from "./chain-harness.mjs";

const NO_0X = (hex) => hex.slice(2).toLowerCase();
const dec = (value) => BigInt(value).toString();
const definitionsByAbi = new WeakMap();

export function registryClient({ abi, url, rpc, registry, send }) {
    const entry = (type, name) => {
        const item = abi.find((candidate) => candidate.type === type && candidate.name === name);
        assert.ok(item, `${name} must be a ${type} in ITournamentRegistry`);
        return item;
    };
    const signature = ({ name, inputs }) => `${name}(${inputs.map(abiType).join(",")})`;
    const decoded = (...args) => {
        const response = JSON.parse(cli("cast", [...args, "--json"]));
        assert.equal(response.success, true, JSON.stringify(response.errors));
        return response.data;
    };
    let eventDefinitions = definitionsByAbi.get(abi);
    if (!eventDefinitions) {
        eventDefinitions = abi.filter((item) => item.type === "event").map((definition) => ({
            definition, topic0: cli("cast", ["keccak", signature(definition)]),
        }));
        definitionsByAbi.set(abi, eventDefinitions);
    }

    const transact = (from, name, ...args) => send(from, [registry, signature(entry("function", name)), ...args.map(String)], name);

    async function readAt(block, name, ...args) {
        const method = entry("function", name);
        const calldata = cli("cast", ["calldata", signature(method), ...args.map(String)]);
        const result = await rpc("eth_call", [{ to: registry, data: calldata }, block]);
        const [tuple] = decoded("decode-abi", `${signature(method)}(${method.outputs.map(abiType).join(",")})`, result);
        return tuple;
    }
    const read = (...args) => readAt("latest", ...args);

    /** Decode one log against the interface ABI, with named arguments rendered as strings. */
    function decodeLog(log) {
        const match = eventDefinitions.find(({ topic0 }) => topic0 === log.topics[0]);
        if (!match) return undefined;
        const { definition } = match;
        const parameters = definition.inputs.map(({ type, indexed }) => `${type}${indexed ? " indexed" : ""}`);
        const values = decoded("decode-event", "--sig", `${definition.name}(${parameters.join(",")})`,
            "--topics", log.topics.join(","), log.data);
        const args = {};
        definition.inputs.forEach(({ name }, index) => {
            const value = values[index];
            args[name] = typeof value === "string" && value.startsWith("0x") ? value.toLowerCase() : String(value);
        });
        return { name: definition.name, args, log };
    }

    function event(receipt, name) {
        const matches = receipt.logs.filter((log) => log.address.toLowerCase() === registry)
            .map(decodeLog).filter((item) => item?.name === name);
        assert.equal(matches.length, 1, `${name} must be emitted exactly once`);
        return matches[0];
    }

    async function reverts(from, name, args, error, ...errorArgs) {
        const calldata = cli("cast", ["calldata", signature(entry("function", name)), ...args.map(String)]);
        const errorSignature = signature(entry("error", error));
        const expected = errorArgs.length ? cli("cast", ["calldata", errorSignature, ...errorArgs.map(String)])
            : cli("cast", ["sig", errorSignature]);
        await assert.rejects(rpc("eth_call", [{ from, to: registry, data: calldata }, "latest"]), (failure) => {
            assert.equal(failure.cause?.data, expected, `${name} must revert with ${error}`);
            return true;
        }, `${name} must revert with ${error}`);
    }

    /** Every registry log on the chain, decoded; the evidence is derived from these, not from the driver. */
    async function allEvents(toBlock = "latest", seasonTopic) {
        const logs = await rpc("eth_getLogs", [{ address: registry, fromBlock: "0x0", toBlock,
            ...(seasonTopic && { topics: [null, seasonTopic] }) }]);
        return logs.map(decodeLog).filter(Boolean);
    }

    const latestBlock = () => rpc("eth_getBlockByNumber", ["latest", false]);
    const blockByNumber = (number) => rpc("eth_getBlockByNumber", [quantity(number), false]);
    const inclusionBlock = (receipt) => rpc("eth_getBlockByHash", [receipt.blockHash, false]);
    const setNextTimestamp = (timestamp) => rpc("anvil_setNextBlockTimestamp", [timestamp]);
    async function mineAt(timestamp) {
        await setNextTimestamp(timestamp);
        await rpc("evm_mine");
    }
    const mineBlocks = (count) => (count > 0 ? rpc("anvil_mine", [quantity(count)]) : undefined);

    return { transact, read, readAt, reverts, event, allEvents, decodeLog, latestBlock, blockByNumber, inclusionBlock,
        setNextTimestamp, mineAt, mineBlocks, rpc, registry, url, signature, entry };
}


export { buildChainEvidence, diffAgainstFreshChain } from "./season-chain-projection.mjs";
