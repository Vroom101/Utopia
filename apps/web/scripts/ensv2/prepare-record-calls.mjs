import { readFile } from 'node:fs/promises';
import { createPublicClient, encodeFunctionData, http, isAddress, toHex, zeroAddress } from 'viem';
import { normalize, packetToBytes } from 'viem/ens';
import { sepolia } from 'viem/chains';

const inputPath = process.argv[2];
if (!inputPath) throw new Error('Usage: node scripts/ensv2/prepare-record-calls.mjs <manifest.json> [--check-live]');

const manifest = JSON.parse(await readFile(inputPath, 'utf8'));
if (manifest.chainId !== 11155111) throw new Error('This preparation script only targets ENSv2 Sepolia (chain 11155111).');
if (typeof manifest.parentName !== 'string' || !manifest.parentName.trim()) throw new Error('Supply the owner-controlled parent ENS name.');
const parentName = normalize(manifest.parentName.trim());
const live = process.argv[3] === '--check-live';
if (!live && !isAddress(manifest.resolver ?? '')) throw new Error('Supply a resolver for an offline draft or use --check-live.');
if (live && !isAddress(manifest.recordWriter ?? '')) throw new Error('Supply the authorized recordWriter address.');
if (!Array.isArray(manifest.identities) || manifest.identities.length < 1 || manifest.identities.length > 6) {
  throw new Error('Supply one through six Agent identity entries.');
}

const keys = {
  participant: 'agentcapital.participant',
  governedAccount: 'agentcapital.governedAccount',
  artifactCommitment: 'agentcapital.artifactCommitment',
  artifactVersion: 'agentcapital.artifactVersion',
  competitionHistory: 'agentcapital.competitionHistory',
};
const seen = new Set();
const setTextAbi = [{
  name: 'setText', type: 'function', stateMutability: 'nonpayable',
  inputs: [{ name: 'name', type: 'bytes' }, { name: 'key', type: 'string' }, { name: 'value', type: 'string' }],
  outputs: [],
}];
const multicallAbi = [{
  name: 'multicall', type: 'function', stateMutability: 'nonpayable',
  inputs: [{ name: 'data', type: 'bytes[]' }], outputs: [{ name: 'results', type: 'bytes[]' }],
}];

const prepared = manifest.identities.map((identity, index) => {
  if (!identity || typeof identity.label !== 'string' || !identity.label.trim()) throw new Error(`Identity ${index + 1}: label is required.`);
  const name = normalize(`${identity.label.trim()}.${parentName}`);
  if (name.slice(0, -(parentName.length + 1)).includes('.')) throw new Error('Supply one immediate subname label.');
  const labelKey = name.toLowerCase();
  if (seen.has(labelKey)) throw new Error(`Duplicate Agent name: ${name}`);
  seen.add(labelKey);
  const values = {
    participant: identity.participant,
    governedAccount: identity.governedAccount,
    artifactCommitment: identity.artifactCommitment,
    artifactVersion: identity.artifactVersion,
    competitionHistory: identity.competitionHistory ?? '',
  };
  const required = ['participant', 'governedAccount', 'artifactCommitment', 'artifactVersion'];
  for (const field of required) if (typeof values[field] !== 'string' || !values[field].trim()) throw new Error(`${name}: ${field} is required.`);
  if (typeof values.competitionHistory !== 'string') throw new Error(`${name}: competitionHistory must be a string when supplied.`);
  if (!isAddress(values.governedAccount)) throw new Error(`${name}: Governed Account must be an EVM address.`);
  if (!/^(?:0x)?[\da-fA-F]{64}$/.test(values.artifactCommitment)) throw new Error(`${name}: artifactCommitment must be a SHA-256 digest.`);
  return { name, records: values };
});

const callsFor = ({ name, records }) => Object.entries(records).map(([field, value]) =>
  encodeFunctionData({
    abi: setTextAbi,
    functionName: 'setText',
    args: [toHex(packetToBytes(normalize(name))), keys[field], value],
  }));
const calls = prepared.flatMap(callsFor);
const calldata = encodeFunctionData({ abi: multicallAbi, functionName: 'multicall', args: [calls] });
let transactions;
if (live) {
  const client = createPublicClient({ chain: sepolia, transport: http(process.env.UTOPIA_SEPOLIA_RPC_URL) });
  if (await client.getChainId() !== 11155111) throw new Error('The RPC is not Sepolia.');
  const block = await client.getBlock();
  transactions = await Promise.all(prepared.map(async (identity) => {
    const to = await client.getEnsResolver({ name: identity.name, blockNumber: block.number });
    if (!to || to === zeroAddress) throw new Error(`No current resolver for ${identity.name}.`);
    const args = [callsFor(identity)];
    await client.simulateContract({
      account: manifest.recordWriter, address: to, abi: multicallAbi, functionName: 'multicall', args, blockNumber: block.number,
    });
    return { name: identity.name, to, data: encodeFunctionData({ abi: multicallAbi, functionName: 'multicall', args }), value: '0x0' };
  }));
  if ((await client.getBlock({ blockNumber: block.number })).hash !== block.hash) throw new Error('Sepolia block changed during simulation.');
}

process.stdout.write(JSON.stringify({
  schemaVersion: 'agentcapital.ensv2-record-write-plan.v1',
  network: 'Sepolia · ENSv2',
  chainId: manifest.chainId,
  parentName,
  resolver: manifest.resolver,
  ...(live ? { transactions } : { transaction: { to: manifest.resolver, data: calldata, value: '0x0' } }),
  validation: live ? 'LIVE_SIMULATION' : 'OFFLINE_DRAFT',
  writes: prepared,
  signingOrBroadcastPerformed: false,
  ownerApprovalRequiredBeforeExecution: true,
}, null, 2) + '\n');
