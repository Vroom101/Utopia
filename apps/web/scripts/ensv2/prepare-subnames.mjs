import { readFile } from 'node:fs/promises';
import { createPublicClient, encodeFunctionData, http, isAddress, isAddressEqual, keccak256, parseAbi, stringToHex, zeroAddress } from 'viem';
import { normalize } from 'viem/ens';
import { sepolia } from 'viem/chains';
import { permissionedRegistryAbi } from '../../src/identity/ens-authority.ts';

const file = process.argv[2];
if (!file) throw new Error('Usage: node scripts/ensv2/prepare-subnames.mjs <reviewed-ownership-manifest.json>');
const { parentName: suppliedParent = 'utopia.eth', userRegistry, parentController, registrar, identities } =
  JSON.parse(await readFile(file, 'utf8'));
const parentName = normalize(suppliedParent);
if (!/^[^.]+\.eth$/.test(parentName)) throw new Error('Choose a second-level .eth parent.');
if (![userRegistry, parentController, registrar].every((address) => isAddress(address ?? '') && address !== zeroAddress)) {
  throw new Error('Supply the reviewed UserRegistry, parent controller and subname registrar account.');
}
if (!Array.isArray(identities) || identities.length < 1 || identities.length > 6) {
  throw new Error('Supply one to six identities.');
}
const client = createPublicClient({ chain: sepolia, transport: http(process.env.UTOPIA_SEPOLIA_RPC_URL) });
if (await client.getChainId() !== sepolia.id) throw new Error('Expected Sepolia.');
const { number: blockNumber, hash: blockHash, timestamp } = await client.getBlock();
const ethRegistry = '0xd4ebcbbdf463c9c45784603db0ddd499bc44a8b4';
const labelId = (label) => BigInt(keccak256(stringToHex(label)));
const parentLabel = parentName.split('.')[0];
const entry = { address: ethRegistry, abi: permissionedRegistryAbi, blockNumber };
const [parent, attached, registryCode] = await Promise.all([
  client.readContract({ ...entry, functionName: 'getState', args: [labelId(parentLabel)] }),
  client.readContract({ ...entry, functionName: 'getSubregistry', args: [parentLabel] }),
  client.getCode({ address: userRegistry, blockNumber }),
]);
if (parent.status !== 2 || parent.expiry <= timestamp || !registryCode || registryCode === '0x') {
  throw new Error('Register the parent and initialize the reviewed UserRegistry before preparing subnames.');
}
const writeAbi = parseAbi([
  'function setSubregistry(uint256 id,address registry)',
  'function register(string label,address owner,address registry,address resolver,uint256 roleBitmap,uint64 expiry) returns (uint256)',
]);
async function plan(address, account, functionName, args) {
  await client.simulateContract({ address, abi: writeAbi, account, functionName, args, blockNumber });
  return { to: address, data: encodeFunctionData({ abi: writeAbi, functionName, args }), value: '0x0' };
}
let transactions;
if (attached === zeroAddress) {
  transactions = [{ step: 'ATTACH_USER_REGISTRY', ...await plan(ethRegistry, parentController, 'setSubregistry', [parent.tokenId, userRegistry]) }];
} else {
  if (!isAddressEqual(attached, userRegistry)) throw new Error('The parent points to a different registry.');
  const seen = new Set();
  transactions = [];
  for (const row of identities) {
    if (typeof row?.label !== 'string' || !row.label.trim()) throw new Error('Supply a subname label.');
    const fullName = normalize(`${row.label}.${parentName}`);
    const label = fullName.slice(0, -(parentName.length + 1));
    if (!label || label.includes('.') || seen.has(label) || !isAddress(row.owner ?? '') || row.owner === zeroAddress ||
        !isAddress(row.resolver ?? '') || row.resolver === zeroAddress ||
        typeof row.expiry !== 'string' || !/^[1-9]\d{0,19}$/.test(row.expiry)) throw new Error('Invalid subname manifest row.');
    seen.add(label);
    const expiry = BigInt(row.expiry);
    if (expiry <= timestamp || expiry > parent.expiry) throw new Error('Subname expiry must follow the current block and fit within its parent expiry.');
    const resolverCode = await client.getCode({ address: row.resolver, blockNumber });
    if (!resolverCode || resolverCode === '0x') throw new Error('Resolver must already be deployed.');
    const role = 1n << 24n;
    const roleBitmap = role | (role << 128n) | (1n << 156n);
    transactions.push({ step: 'REGISTER_SUBNAME', name: fullName, ...await plan(userRegistry, registrar, 'register',
      [label, row.owner, zeroAddress, row.resolver, roleBitmap, expiry]) });
  }
}
if ((await client.getBlock({ blockNumber })).hash !== blockHash) throw new Error('Sepolia block changed during simulation.');
console.log(JSON.stringify({ parentName, blockNumber: String(blockNumber), blockHash, transactions }, null, 2));
