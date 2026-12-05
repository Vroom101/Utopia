import { isAddress } from 'viem';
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
  if (!SHA256.test(commitment)) throw new Error('Artifact commitment must be a 32-byte SHA-256 digest.');
  if (!draft.submittedArtifactVersion.trim()) throw new Error('Submitted artifact version is required.');
  if (ens.network !== draft.network) throw new Error('ENS resolution network differs from the registration network.');
  const body = {
    schemaVersion: 'agentcapital.identity.v1' as const,
    capturedAt: new Date().toISOString(),
    participantId: draft.participantId.trim(),
    agentName: ens.normalizedName,
    governedAccount: account,
    submittedArtifactCommitment: commitment,
    submittedArtifactVersion: draft.submittedArtifactVersion.trim(),
    ens,
    recordComparison: {
      participantMatches: ens.records.participant
        ? ens.records.participant === draft.participantId.trim() : null,
      governedAccountMatches: ens.records.governedAccount && isAddress(ens.records.governedAccount)
        ? normalizedAddress(ens.records.governedAccount) === normalizedAddress(account) : null,
      artifactCommitmentMatches: ens.records.artifactCommitment
        ? ens.records.artifactCommitment.replace(/^0x/i, '').toLowerCase() === commitment : null,
      artifactVersionMatches: ens.records.artifactVersion
        ? ens.records.artifactVersion === draft.submittedArtifactVersion.trim() : null,
    },
  };
  const bytes = new TextEncoder().encode(canonicalJson(body));
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  const snapshotSha256 = [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
  return deepFreeze({ ...body, snapshotSha256 });
}

export function validateIdentitySnapshot(value: unknown): value is AgentIdentitySnapshotV1 {
  if (!value || typeof value !== 'object') return false;
  const row = value as Partial<AgentIdentitySnapshotV1>;
  return row.schemaVersion === 'agentcapital.identity.v1' && typeof row.snapshotSha256 === 'string' &&
    /^[\da-f]{64}$/.test(row.snapshotSha256) && typeof row.agentName === 'string' &&
    typeof row.participantId === 'string' && typeof row.governedAccount === 'string' &&
    typeof row.submittedArtifactCommitment === 'string' && typeof row.submittedArtifactVersion === 'string' &&
    !!row.ens && row.ens.source === 'ENS_UNIVERSAL_RESOLVER_V2_VIEM';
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
