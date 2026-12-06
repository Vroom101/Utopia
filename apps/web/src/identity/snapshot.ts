import { isAddress } from 'viem';
import { normalize } from 'viem/ens';
import type { AgentIdentityDraft, AgentIdentitySnapshotV1, EnsResolution } from './types.ts';

const SHA256 = /^(?:0x)?[\da-fA-F]{64}$/;
const normalizedAddress = (value: string) => value.trim().toLowerCase();

export function canonicalJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonicalJson).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    const record = value as Record<string, unknown>;
    return `{${Object.keys(record).sort().map((key) => `${JSON.stringify(key)}:${canonicalJson(record[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

export async function createIdentitySnapshot(draft: AgentIdentityDraft, ens: EnsResolution): Promise<AgentIdentitySnapshotV1> {
  const account = draft.governedAccount.trim();
  const commitment = draft.submittedArtifactCommitment.trim().replace(/^0x/i, '').toLowerCase();
  if (!draft.participantId.trim()) throw new Error('Participant identity is required.');
  if (!isAddress(account)) throw new Error('Governed Account must be a valid EVM address.');
  const accountChainId = draft.accountChainId ?? 11155111;
  if (accountChainId !== 31337 && accountChainId !== 11155111) throw new Error('Account chain must be Local Anvil or Sepolia.');
  if (!SHA256.test(commitment)) throw new Error('Artifact commitment must be a 32-byte SHA-256 digest.');
  if (!draft.submittedArtifactVersion.trim()) throw new Error('Submitted artifact version is required.');
  if (ens.network !== draft.network) throw new Error('ENS resolution network differs from the registration network.');
  if (ens.normalizedName !== normalize(ens.normalizedName)) throw new Error('ENS name is not normalized.');
  if (normalize(draft.agentName.trim()) !== ens.normalizedName) throw new Error('ENS resolution differs from the submitted name.');
  if (ens.chainId !== (ens.network === 'mainnet' ? 1 : 11155111)) throw new Error('ENS chain ID does not match the selected network.');
  if (ens.resolvedAddress && !isAddress(ens.resolvedAddress)) throw new Error('ENS resolved address is malformed.');
  if (ens.records.governedAccount && !isAddress(ens.records.governedAccount)) throw new Error('ENS Governed Account record is malformed.');
  if (ens.records.artifactCommitment && !SHA256.test(ens.records.artifactCommitment.replace(/^0x/i, ''))) {
    throw new Error('ENS artifact commitment record is malformed.');
  }
  const recordComparison = {
    participantMatches: ens.records.participant ? ens.records.participant === draft.participantId.trim() : null,
    governedAccountMatches: ens.records.governedAccount
      ? normalizedAddress(ens.records.governedAccount) === normalizedAddress(account) : null,
    artifactCommitmentMatches: ens.records.artifactCommitment
      ? ens.records.artifactCommitment.replace(/^0x/i, '').toLowerCase() === commitment : null,
    artifactVersionMatches: ens.records.artifactVersion
      ? ens.records.artifactVersion === draft.submittedArtifactVersion.trim() : null,
  };
  if (Object.values(recordComparison).some((match) => match !== true)) {
    throw new Error('Registration requires matching ENS participant, Governed Account, artifact commitment, and artifact version records.');
  }
  const body = {
    schemaVersion: 'agentcapital.identity.v1' as const,
    capturedAt: new Date().toISOString(),
    participantId: draft.participantId.trim(),
    agentName: ens.normalizedName,
    governedAccount: account,
    accountChainId,
    submittedArtifactCommitment: commitment,
    submittedArtifactVersion: draft.submittedArtifactVersion.trim(),
    ens,
    recordComparison,
  };
  const bytes = new TextEncoder().encode(canonicalJson(body));
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  const snapshotSha256 = [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
  return deepFreeze({ ...body, snapshotSha256 });
}

export function validateIdentitySnapshot(value: unknown): value is AgentIdentitySnapshotV1 {
  const object = (input: unknown): input is Record<string, unknown> => !!input && typeof input === 'object' && !Array.isArray(input);
  const hasKeys = (input: Record<string, unknown>, expected: string[]) =>
    Object.keys(input).length === expected.length && expected.every((key) => Object.hasOwn(input, key));
  const nullableString = (input: unknown): input is string | null => input === null || typeof input === 'string';
  if (!object(value) || !hasKeys(value, ['schemaVersion','capturedAt','participantId','agentName','governedAccount',
    'submittedArtifactCommitment','submittedArtifactVersion','ens','recordComparison','snapshotSha256',
    ...(Object.hasOwn(value, 'accountChainId') ? ['accountChainId'] : [])])) return false;
  const row = value as unknown as AgentIdentitySnapshotV1;
  if (row.schemaVersion !== 'agentcapital.identity.v1' || !/^[\da-f]{64}$/.test(row.snapshotSha256) ||
      typeof row.capturedAt !== 'string' || !Number.isFinite(Date.parse(row.capturedAt)) ||
      typeof row.participantId !== 'string' || !row.participantId.trim() || row.participantId !== row.participantId.trim() ||
      typeof row.submittedArtifactVersion !== 'string' || !row.submittedArtifactVersion.trim() ||
      typeof row.submittedArtifactCommitment !== 'string' || !/^[\da-f]{64}$/.test(row.submittedArtifactCommitment) ||
      typeof row.governedAccount !== 'string' || !isAddress(row.governedAccount) ||
      row.accountChainId !== undefined && row.accountChainId !== 31337 && row.accountChainId !== 11155111 ||
      typeof row.agentName !== 'string') return false;
  try { if (normalize(row.agentName) !== row.agentName) return false; } catch { return false; }
  const ens = row.ens as unknown;
  if (!object(ens) || !hasKeys(ens, ['network','chainId','blockNumber','blockHash','rpcEndpoint','normalizedName',
    'resolvedAddress','primaryNameForResolvedAddress','records','source','viemVersion',
    ...(Object.hasOwn(ens, 'registration') ? ['registration'] : [])])) return false;
  if (!(['mainnet','sepolia'].includes(String(ens.network))) ||
      ens.chainId !== (ens.network === 'mainnet' ? 1 : 11155111) ||
      typeof ens.blockNumber !== 'string' || !/^(0|[1-9]\d*)$/.test(ens.blockNumber) ||
      typeof ens.blockHash !== 'string' || !/^0x[\da-fA-F]{64}$/.test(ens.blockHash) ||
      typeof ens.rpcEndpoint !== 'string' || !ens.rpcEndpoint ||
      typeof ens.normalizedName !== 'string' || ens.normalizedName !== row.agentName ||
      !(ens.resolvedAddress === null || typeof ens.resolvedAddress === 'string' && isAddress(ens.resolvedAddress)) ||
      !nullableString(ens.primaryNameForResolvedAddress) ||
      ens.source !== 'ENS_UNIVERSAL_RESOLVER_V2_VIEM' || ens.viemVersion !== '2.35.0') return false;
  if (ens.rpcEndpoint !== 'Viem chain-default public RPC') {
    try { const url = new URL(ens.rpcEndpoint); if (!['http:','https:'].includes(url.protocol) || url.origin !== ens.rpcEndpoint) return false; }
    catch { return false; }
  }
  if (ens.registration !== undefined && ens.registration !== null) {
    const registration = ens.registration;
    if (!object(registration) || !hasKeys(registration, ['registry','resolver','owner','expiry','tokenId','resource']) ||
        !['registry','resolver','owner'].every(key => typeof registration[key] === 'string' && isAddress(registration[key] as string)) ||
        !['expiry','tokenId','resource'].every(key => typeof registration[key] === 'string' && /^(0|[1-9]\d*)$/.test(registration[key] as string))) return false;
  }
  if (!object(ens.records) || !hasKeys(ens.records, ['participant','governedAccount','artifactCommitment','artifactVersion','competitionHistory']) ||
      !Object.values(ens.records).every(nullableString) ||
      ens.records.governedAccount !== null && !isAddress(ens.records.governedAccount as string) ||
      ens.records.artifactCommitment !== null && !/^(?:0x)?[\da-fA-F]{64}$/.test(ens.records.artifactCommitment as string)) return false;
  const comparison = row.recordComparison as unknown;
  if (!object(comparison) || !hasKeys(comparison, ['participantMatches','governedAccountMatches','artifactCommitmentMatches','artifactVersionMatches']) ||
      !Object.values(comparison).every((entry) => entry === null || typeof entry === 'boolean')) return false;
  const expectedComparison = {
    participantMatches: ens.records.participant === null ? null : ens.records.participant === row.participantId,
    governedAccountMatches: ens.records.governedAccount === null ? null :
      normalizedAddress(ens.records.governedAccount as string) === normalizedAddress(row.governedAccount),
    artifactCommitmentMatches: ens.records.artifactCommitment === null ? null :
      (ens.records.artifactCommitment as string).replace(/^0x/i, '').toLowerCase() === row.submittedArtifactCommitment,
    artifactVersionMatches: ens.records.artifactVersion === null ? null : ens.records.artifactVersion === row.submittedArtifactVersion,
  };
  if (canonicalJson(comparison) !== canonicalJson(expectedComparison)) return false;
  return true;
}

export async function verifyIdentitySnapshot(value: unknown): Promise<boolean> {
  if (!validateIdentitySnapshot(value)) return false;
  const { snapshotSha256, ...body } = value;
  const bytes = new TextEncoder().encode(canonicalJson(body));
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  const actual = [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
  return actual === snapshotSha256;
}

function deepFreeze<T>(value: T): T {
  if (value && typeof value === 'object' && !Object.isFrozen(value)) {
    Object.freeze(value);
    Object.values(value).forEach(deepFreeze);
  }
  return value;
}
