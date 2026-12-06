// Read-only public verification of utopia.eth and the six Agent identities on Sepolia.
import { readFileSync, writeFileSync } from 'node:fs';
import { createPublicClient, http, parseAbi, keccak256, stringToHex, getAddress } from 'viem';
import { sepolia } from 'viem/chains';
const RPC = process.env.UTOPIA_SEPOLIA_RPC_URL ?? 'https://ethereum-sepolia-rpc.publicnode.com';
const UR = '0xeEeEEEeE14D718C2B47D9923Deab1335E144EeEe';
const client = createPublicClient({ chain: { ...sepolia, contracts: { ...sepolia.contracts, ensUniversalResolver: { address: UR } } }, transport: http(RPC) });
const state = JSON.parse(readFileSync(new URL('../../evidence/sepolia-provision/state.json', import.meta.url)));
const registry = '0xd4ebcbbdf463c9c45784603db0ddd499bc44a8b4';
const abi = parseAbi(['function getState(uint256) view returns ((uint8 status,uint64 expiry,address latestOwner,uint256 tokenId,uint256 resource))',
  'function getResolver(string) view returns (address)', 'function getSubregistry(string) view returns (address)']);
const keys = ['participant', 'governedAccount', 'artifactCommitment', 'artifactVersion', 'competitionHistory'].map(k => `agentcapital.${k}`);
const block = await client.getBlock();
const out = { chainId: 11155111, network: 'Sepolia (ENSv2)', blockNumber: String(block.number), blockHash: block.hash, registry,
  resolver: state.resolver, userRegistry: state.userRegistry, transactions: state.txs.map(({ step, hash, block, blockHash, gasUsed }) => ({ step, hash, block, blockHash, gasUsed, explorer: `https://sepolia.etherscan.io/tx/${hash}` })), names: [] };
const parentSt = await client.readContract({ address: registry, abi, functionName: 'getState', args: [BigInt(keccak256(stringToHex('utopia')))], blockNumber: block.number });
out.names.push({ name: 'utopia.eth', owner: parentSt.latestOwner, status: parentSt.status, expiry: String(parentSt.expiry),
  resolver: await client.readContract({ address: registry, abi, functionName: 'getResolver', args: ['utopia'] }),
  subregistry: await client.readContract({ address: registry, abi, functionName: 'getSubregistry', args: ['utopia'] }) });
const labels = ['idle', 'holder', 'producer', 'manufacturer', 'trader', 'adaptive'];
for (const l of labels) {
  const name = `${l}.utopia.eth`; const row = { name };
  try {
    const st = await client.readContract({ address: state.userRegistry, abi, functionName: 'getState', args: [BigInt(keccak256(stringToHex(l)))], blockNumber: block.number });
    Object.assign(row, { owner: st.latestOwner, status: st.status, expiry: String(st.expiry),
      resolverInRegistry: await client.readContract({ address: state.userRegistry, abi, functionName: 'getResolver', args: [l] }) });
  } catch (e) { row.registryError = e.shortMessage; }
  row.records = {};
  for (const k of keys) { try { row.records[k] = await client.getEnsText({ name, key: k, blockNumber: block.number }); } catch (e) { row.records[k] = `ERROR: ${e.shortMessage}`; } }
  try { row.universalResolverResolver = await client.getEnsResolver({ name, blockNumber: block.number }); } catch (e) { row.universalResolverResolver = `ERROR: ${e.shortMessage}`; }
  out.names.push(row);
}
writeFileSync(new URL('../../evidence/sepolia-provision/verification.json', import.meta.url), JSON.stringify(out, (_, v) => typeof v === 'bigint' ? String(v) : v, 2));
console.log(JSON.stringify(out.names, null, 1));
