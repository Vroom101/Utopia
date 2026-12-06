import { createPublicClient, http, isAddress } from 'viem';
import type { PublicClient } from 'viem';
import { mainnet, sepolia } from 'viem/chains';
import { normalize } from 'viem/ens';
import { AGENTCAPITAL_TEXT_KEYS } from './types.ts';
import type { EnsNetwork, EnsProfileRecords, EnsResolution } from './types.ts';
import { readEnsRegistration } from './ens-authority.ts';

const networks = { mainnet, sepolia } as const;
const clientCache = new Map<string, PublicClient>();

export function ensClient(network: EnsNetwork, rpcUrl?: string) {
  const key = network + '|' + (rpcUrl ?? 'chain-default');
  let client = clientCache.get(key);
  if (!client) {
    client = createPublicClient({ chain: networks[network], transport: rpcUrl ? http(rpcUrl) : http() }) as PublicClient;
    clientCache.set(key, client);
  }
  return client;
}

export function assertSupportedRpcChain(network: EnsNetwork, actualChainId: number): number {
  const expected = networks[network].id;
  if (actualChainId !== expected) {
    throw new Error(`RPC network mismatch: expected ${network} (chain ${expected}), received chain ${actualChainId}.`);
  }
  return expected;
}

export function normalizeAgentName(value: string): string {
  const candidate = value.trim();
  if (!candidate.includes('.') || candidate.length < 3) {
    throw new Error('Enter a complete ENS or imported DNS name, such as agent.eth.');
  }
  return normalize(candidate);
}

const readRecords = async (
  client: PublicClient, name: string, blockNumber: bigint,
): Promise<EnsProfileRecords> => {
  const [participant, governedAccount, artifactCommitment, artifactVersion, competitionHistory] = await Promise.all(
    Object.values(AGENTCAPITAL_TEXT_KEYS).map((key) => client.getEnsText({ name, key, blockNumber })),
  );
  return {
    participant: participant ?? null,
    governedAccount: governedAccount ?? null,
    artifactCommitment: artifactCommitment ?? null,
    artifactVersion: artifactVersion ?? null,
    competitionHistory: competitionHistory ?? null,
  };
};

export async function resolveAgentIdentity(nameInput: string, network: EnsNetwork, rpcUrlInput?: string): Promise<EnsResolution> {
  const normalizedName = normalizeAgentName(nameInput);
  const rpcUrl = rpcUrlInput?.trim() || undefined;
  let rpcEndpoint = 'Viem chain-default public RPC';
  if (rpcUrl) {
    let parsed: URL;
    try { parsed = new URL(rpcUrl); } catch { throw new Error('RPC endpoint must be a valid HTTP or HTTPS URL.'); }
    if (!['http:', 'https:'].includes(parsed.protocol)) throw new Error('RPC endpoint must use HTTP or HTTPS.');
    rpcEndpoint = parsed.origin;
  }
  const client = ensClient(network, rpcUrl);
  const actualChainId = await client.getChainId();
  const expectedChainId = assertSupportedRpcChain(network, actualChainId);
  const blockNumber = await client.getBlockNumber();
  const [block, resolvedAddress, records, registration] = await Promise.all([
    client.getBlock({ blockNumber }),
    client.getEnsAddress({ name: normalizedName, blockNumber }),
    readRecords(client, normalizedName, blockNumber),
    readEnsRegistration(client, normalizedName, blockNumber),
  ]);
  const primaryNameForResolvedAddress = resolvedAddress
    ? await client.getEnsName({ address: resolvedAddress, blockNumber })
    : null;
  const confirmationBlock = await client.getBlock({ blockNumber });
  if (confirmationBlock.hash !== block.hash) {
    throw new Error('The RPC returned inconsistent block data during ENS resolution. Retry against a stable endpoint.');
  }
  const chainId = networks[network].id as 1 | 11155111;
  return {
    network, chainId, blockNumber: blockNumber.toString(), blockHash: block.hash, rpcEndpoint, normalizedName,
    resolvedAddress, primaryNameForResolvedAddress, records,
    source: 'ENS_UNIVERSAL_RESOLVER_V2_VIEM', viemVersion: '2.35.0',
    registration,
  };
}

export function validAddressOrEmpty(value: string): boolean {
  return value.trim() === '' || isAddress(value.trim());
}
