import { isAddress, type PublicClient } from 'viem';
import type { AgentIdentitySnapshotV1, EnsNetwork } from './types.ts';
import { canonicalJson, verifyIdentitySnapshot } from './snapshot.ts';

/** Separately versioned sidecar. It is not part of the frozen economic replay schema. */
export interface IdentityAdmissionV1 {
  schemaVersion: 'agentcapital.identity-admission.v1';
  competitionId: string;
  matchId: string;
  participantId: string;
  seatId: string;
  network: EnsNetwork;
  chainId: 1 | 11155111;
  agentName: string;
  governedAccount: `0x${string}`;
  artifactCommitment: string;
  artifactVersion: string;
  identitySnapshotSha256: string;
  ensBlockNumber: string;
  ensBlockHash: `0x${string}`;
  signature: `0x${string}`;
}

type AdmissionMessage = Omit<IdentityAdmissionV1, 'signature'>;
const supportedChain = (network: EnsNetwork) => network === 'mainnet' ? 1 : 11155111;

export async function createAdmissionMessage(snapshot: AgentIdentitySnapshotV1, competitionId: string,
  matchId: string, seatId: string): Promise<AdmissionMessage> {
  if (!await verifyIdentitySnapshot(snapshot)) throw new Error('Identity snapshot is malformed or its digest is invalid.');
  if (!competitionId.trim() || !matchId.trim() || !/^\d+$/.test(seatId)) throw new Error('Competition, Match, and numeric Seat context are required.');
  if (snapshot.ens.chainId !== supportedChain(snapshot.ens.network)) throw new Error('ENS chain ID does not match the selected network.');
  if (Object.values(snapshot.recordComparison).some((match) => match !== true)) throw new Error('Admission requires all submitted identity fields to match the captured ENS records.');
  return {
    schemaVersion: 'agentcapital.identity-admission.v1', competitionId: competitionId.trim(), matchId: matchId.trim(),
    participantId: snapshot.participantId, seatId, network: snapshot.ens.network, chainId: snapshot.ens.chainId,
    agentName: snapshot.agentName, governedAccount: snapshot.governedAccount as `0x${string}`,
    artifactCommitment: snapshot.submittedArtifactCommitment, artifactVersion: snapshot.submittedArtifactVersion,
    identitySnapshotSha256: snapshot.snapshotSha256, ensBlockNumber: snapshot.ens.blockNumber, ensBlockHash: snapshot.ens.blockHash,
  };
}

export function admissionSigningText(message: AdmissionMessage): string {
  return `AgentCapital competition identity authorization\n\n${canonicalJson(message)}`;
}

export async function verifyAdmissionAuthorization(client: PublicClient, admission: IdentityAdmissionV1,
  snapshot: AgentIdentitySnapshotV1): Promise<boolean> {
  if (admission.schemaVersion !== 'agentcapital.identity-admission.v1' || !isAddress(admission.governedAccount) ||
      admission.chainId !== supportedChain(admission.network) || !/^0x[\da-fA-F]{64}$/.test(admission.ensBlockHash) ||
      !/^\d+$/.test(admission.ensBlockNumber) || !/^[\da-f]{64}$/.test(admission.identitySnapshotSha256) ||
      !/^0x(?:[\da-fA-F]{2})+$/.test(admission.signature)) return false;
  const { signature, ...message } = admission;
  try {
    const expected = await createAdmissionMessage(snapshot, admission.competitionId, admission.matchId, admission.seatId);
    if (canonicalJson(expected) !== canonicalJson(message)) return false;
    if (await client.getChainId() !== admission.chainId) return false;
    return await client.verifyMessage({ address: admission.governedAccount, message: admissionSigningText(message), signature });
  } catch { return false; }
}

/** Validates roster uniqueness without forbidding distinct participants from sharing an artifact hash. */
export function validateAdmissionRoster(admissions: readonly IdentityAdmissionV1[]): boolean {
  const participants = new Set<string>();
  const seats = new Set<string>();
  for (const row of admissions) {
    if (row.schemaVersion !== 'agentcapital.identity-admission.v1') return false;
    const participant = `${row.competitionId}/${row.matchId}/${row.participantId}`.toLowerCase();
    const seat = `${row.competitionId}/${row.matchId}/${row.seatId}`.toLowerCase();
    if (participants.has(participant) || seats.has(seat)) return false;
    participants.add(participant);
    seats.add(seat);
  }
  return true;
}
