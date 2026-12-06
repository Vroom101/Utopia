import { isAddressEqual, keccak256, parseAbi, stringToHex, toHex, zeroAddress } from 'viem';
import type { Address, PublicClient } from 'viem';
import { packetToBytes } from 'viem/ens';
import { normalizeAgentName } from './ens.ts';
import type { AgentIdentitySnapshotV1 } from './types.ts';
import { AGENTCAPITAL_TEXT_KEYS } from './types.ts';

// ENS Labs deployment table. The helper finds the registry containing the name.
const helpers = {
  1: '0x46ae127d14683ac74ef151e46ae2117a1a25c676',
  11155111: '0xd453e5bdb62cc3bea84341b1e306319c8ffd7dfe',
} as const;
const helperAbi = parseAbi(['function findParentRegistry(bytes name) view returns (address)']);
export const permissionedRegistryAbi = parseAbi([
  'function getState(uint256 id) view returns ((uint8 status,uint64 expiry,address latestOwner,uint256 tokenId,uint256 resource))',
  'function ownerOf(uint256 tokenId) view returns (address)',
  'function getResolver(string label) view returns (address)',
  'function getSubregistry(string label) view returns (address)',
  'function roles(uint256 id,address account) view returns (uint256)',
]);
const ROLE_SET_RESOLVER = 1n << 24n;
const canonicalId = (id: bigint) => id & ~0xffffffffn;

/** Ownership evidence only: not proof that an arbitrary wallet may write records. */
export async function readEnsRegistration(client: PublicClient, name: string, blockNumber: bigint) {
  try {
    const chainId = await client.getChainId();
    if (chainId !== 1 && chainId !== 11155111 || !name.endsWith('.eth')) return null;
    const label = name.split('.')[0]!, labelId = BigInt(keccak256(stringToHex(label)));
    const registry = await client.readContract({ address: helpers[chainId], abi: helperAbi,
      functionName: 'findParentRegistry', args: [toHex(packetToBytes(name))], blockNumber });
    if (registry === zeroAddress) return null;
    const query = { address: registry, abi: permissionedRegistryAbi, blockNumber } as const;
    const [state, resolver, block] = await Promise.all([
      client.readContract({ ...query, functionName: 'getState', args: [labelId] }),
      client.readContract({ ...query, functionName: 'getResolver', args: [label] }), client.getBlock({ blockNumber }),
    ]);
    if (state.status !== 2 || state.expiry <= block.timestamp || canonicalId(state.resource) !== canonicalId(labelId) ||
        canonicalId(state.tokenId) !== canonicalId(labelId)) return null;
    const owner = await client.readContract({ ...query, functionName: 'ownerOf', args: [state.tokenId] });
    if (owner === zeroAddress || !isAddressEqual(owner, state.latestOwner)) return null;
    return { registry, resolver, owner, expiry: String(state.expiry), tokenId: String(state.tokenId), resource: String(state.resource) };
  } catch { return null; }
}

/** For directly registered .eth names and owned UserRegistry subnames. */
export async function readEnsAuthority(client: PublicClient, snapshot: AgentIdentitySnapshotV1, controller: Address) {
  const { chainId, blockNumber: captured, blockHash } = snapshot.ens;
  const name = snapshot.agentName;
  if (normalizeAgentName(name) !== name || !name.endsWith('.eth') || await client.getChainId() !== chainId) return null;
  const label = name.split('.')[0]!;
  const labelId = BigInt(keccak256(stringToHex(label)));
  const dnsName = toHex(packetToBytes(name));
  const current = await client.getBlock({ blockTag: 'latest' });
  const capture = BigInt(captured);
  if (current.number < capture) return null;

  async function inspect(blockNumber: bigint) {
    const block = await client.getBlock({ blockNumber });
    const registry = await client.readContract({
      address: helpers[chainId], abi: helperAbi, functionName: 'findParentRegistry', args: [dnsName], blockNumber,
    });
    if (registry === zeroAddress) return null;
    const query = { address: registry, abi: permissionedRegistryAbi, blockNumber } as const;
    const [state, resolver, activeResolver] = await Promise.all([
      client.readContract({ ...query, functionName: 'getState', args: [labelId] }),
      client.readContract({ ...query, functionName: 'getResolver', args: [label] }),
      client.getEnsResolver({ name, blockNumber }),
    ]);
    if (state.status !== 2 || state.expiry <= block.timestamp || typeof state.resource !== 'bigint' ||
        canonicalId(state.resource) !== canonicalId(labelId) || canonicalId(state.tokenId) !== canonicalId(labelId) || resolver === zeroAddress ||
        !isAddressEqual(resolver, activeResolver)) return null;
    const owner = await client.readContract({ ...query, functionName: 'ownerOf', args: [state.tokenId] });
    if (owner === zeroAddress || !isAddressEqual(owner, state.latestOwner)) return null;
    if (!isAddressEqual(owner, controller)) {
      // Authorize the name's resolver manager. Resolver-wide text writers and
      // registry-wide operators are outside this policy.
      const roles = await client.readContract({ ...query, functionName: 'roles', args: [state.resource, controller] });
      if ((roles & ROLE_SET_RESOLVER) === 0n) return null;
    }
    const records = await Promise.all(Object.entries(AGENTCAPITAL_TEXT_KEYS).map(async ([field, key]) => {
      const value = await client.getEnsText({ name, key, blockNumber });
      return value === snapshot.ens.records[field as keyof AgentIdentitySnapshotV1['ens']['records']];
    }));
    if (records.includes(false)) return null;
    if (blockNumber === capture) {
      const address = await client.getEnsAddress({ name, blockNumber });
      const expected = snapshot.ens.resolvedAddress;
      if (address && expected ? !isAddressEqual(address, expected) : address !== expected) return null;
      const reverse = address ? await client.getEnsName({ address, blockNumber }) : null;
      if (reverse !== snapshot.ens.primaryNameForResolvedAddress) return null;
    }
    if ((await client.getBlock({ blockNumber })).hash !== block.hash) return null;
    return { registry, resolver, owner, tokenId: state.tokenId.toString(), resource: state.resource.toString(),
      expiry: state.expiry.toString(), blockHash: block.hash };
  }

  const historical = await inspect(capture);
  if (!historical || historical.blockHash !== blockHash) return null;
  const live = await inspect(current.number);
  if (!live || live.blockHash !== current.hash || live.registry !== historical.registry || live.resolver !== historical.resolver ||
      live.owner !== historical.owner || live.resource !== historical.resource) return null;
  return { historical, current: live };
}
