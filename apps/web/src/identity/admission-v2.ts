import { isAddress, type PublicClient } from 'viem';
import { AGENTCAPITAL_TEXT_KEYS, type AccountChainId, type AgentIdentitySnapshotV1, type EnsNetwork } from './types.ts';
import { canonicalJson, verifyIdentitySnapshot } from './snapshot.ts';
import { normalizeAgentName } from './ens.ts';

/** Challenge-bound admission proof. It remains a sidecar to frozen replay and economic schemas. */
export interface IdentityAdmissionV2Message {
  schemaVersion: 'agentcapital.identity-admission.v2';
  competitionId: string;
  matchId: string;
  participantId: string;
  seatId: string;
  network: EnsNetwork;
  chainId: 1 | 11155111;
  ensChainId: 1 | 11155111;
  accountChainId: AccountChainId;
  agentName: string;
  authorizedEnsController: `0x${string}`;
  governedAccount: `0x${string}`;
  artifactCommitment: string;
  artifactVersion: string;
  identitySnapshotSha256: string;
  ensBlockNumber: string;
  ensBlockHash: `0x${string}`;
  admissionNonce: `0x${string}`;
  expiresAtUnixSeconds: number;
}

export interface IdentityAdmissionV2 extends IdentityAdmissionV2Message {
  ensControllerSignature: `0x${string}`;
  governedAccountSignature: `0x${string}`;
}

export interface AdmissionChallengeV2 {
  competitionId: string;
  matchId: string;
  participantId: string;
  seatId: string;
  admissionNonce: `0x${string}`;
  expiresAtUnixSeconds: number;
  authorizedEnsController: `0x${string}`;
  accountChainId?: AccountChainId;
}

export interface AdmissionExpectedContextV2 {
  /** Must come from the backend's authenticated participant session. */
  participantId: string;
  competitionId: string;
  matchId: string;
  /** Must be the Seat allocated by the authoritative roster service. */
  seatId: string;
  ensChainId?: 1 | 11155111;
  accountChainId?: AccountChainId;
}

/** Supplied by the host after agreeing the actual Account authentication ABI. */
export interface GovernedAccountAuthorizationV2 {
  client: Pick<PublicClient, 'getChainId'>;
  verify(input: { address: `0x${string}`; chainId: AccountChainId; message: string; signature: `0x${string}` }): Promise<boolean>;
}

/** Adapter must read ENSv2 ownership and resolver permissions at the snapshot block. */
export interface EnsNameControllerReaderV2 {
  isAuthorizedController(input: {
    network: EnsNetwork;
    chainId: 1 | 11155111;
    normalizedName: string;
    controller: `0x${string}`;
    blockNumber: bigint;
    blockHash: `0x${string}`;
    requiredTextKeys: readonly string[];
  }): Promise<boolean>;
}

/** Must be backed by an atomic, durable server-side nonce table in production. */
export interface AdmissionReplayGuardV2 {
  consume(scope: string, nonce: `0x${string}`): Promise<boolean>;
}

const chainFor = (network: EnsNetwork) => network === 'mainnet' ? 1 : 11155111;
const isHex = (value: unknown, minBytes = 1, maxBytes = 16_384): value is `0x${string}` =>
  typeof value === 'string' && /^0x(?:[\da-fA-F]{2})+$/.test(value) &&
  value.length >= 2 + minBytes * 2 && value.length <= 2 + maxBytes * 2;

export function createAdmissionMessageV2(
  snapshot: AgentIdentitySnapshotV1,
  challenge: AdmissionChallengeV2,
): IdentityAdmissionV2Message {
  if (!snapshot || !/^0x[\da-fA-F]{64}$/.test(challenge.admissionNonce) ||
      !Number.isSafeInteger(challenge.expiresAtUnixSeconds) || !isAddress(challenge.authorizedEnsController)) {
    throw new Error('Admission challenge is malformed.');
  }
  if (!challenge.competitionId.trim() || !challenge.matchId.trim() || !challenge.participantId.trim() ||
      !/^\d+$/.test(challenge.seatId)) throw new Error('Authenticated competition, Match, participant, and Seat context are required.');
  if (challenge.participantId.trim() !== snapshot.participantId) throw new Error('Challenge participant differs from the identity snapshot.');
  if (!Object.values(snapshot.recordComparison).every((match) => match === true)) {
    throw new Error('Admission requires matching participant, Governed Account, artifact commitment, and version records.');
  }
  if (snapshot.ens.chainId !== chainFor(snapshot.ens.network)) throw new Error('ENS chain ID does not match the snapshot network.');
  const accountChainId = challenge.accountChainId ?? snapshot.accountChainId ?? 11155111;
  if (accountChainId !== 31337 && accountChainId !== 11155111 ||
      snapshot.accountChainId !== undefined && snapshot.accountChainId !== accountChainId) {
    throw new Error('Account chain does not match the identity snapshot.');
  }
  return {
    schemaVersion: 'agentcapital.identity-admission.v2',
    competitionId: challenge.competitionId.trim(), matchId: challenge.matchId.trim(),
    participantId: snapshot.participantId, seatId: challenge.seatId,
    network: snapshot.ens.network, chainId: snapshot.ens.chainId,
    ensChainId: snapshot.ens.chainId, accountChainId,
    agentName: snapshot.agentName,
    authorizedEnsController: challenge.authorizedEnsController.toLowerCase() as `0x${string}`,
    governedAccount: snapshot.governedAccount.toLowerCase() as `0x${string}`,
    artifactCommitment: snapshot.submittedArtifactCommitment,
    artifactVersion: snapshot.submittedArtifactVersion,
    identitySnapshotSha256: snapshot.snapshotSha256,
    ensBlockNumber: snapshot.ens.blockNumber, ensBlockHash: snapshot.ens.blockHash,
    admissionNonce: challenge.admissionNonce.toLowerCase() as `0x${string}`,
    expiresAtUnixSeconds: challenge.expiresAtUnixSeconds,
  };
}

/** EIP-191 signed message with an explicit protocol and purpose prefix. */
export function admissionSigningTextV2(message: IdentityAdmissionV2Message): string {
  return `AgentCapital Identity Admission\nProtocol: agentcapital.identity-admission.v2\nPurpose: competition-roster-admission\n\n${canonicalJson(message)}`;
}

/**
 * Verifies a challenge-bound proof. This is not authoritative admission by itself:
 * the injected ENS reader and replay guard must be server backed, and the final
 * service must atomically allocate the Seat, enforce participant limits, and
 * commit the roster.
 */
export async function verifyAdmissionAuthorizationV2(
  client: PublicClient,
  proof: IdentityAdmissionV2,
  snapshot: AgentIdentitySnapshotV1,
  expected: AdmissionExpectedContextV2,
  nowUnixSeconds: number,
  ensReader: EnsNameControllerReaderV2,
  replayGuard: AdmissionReplayGuardV2,
  accountAuthorization?: GovernedAccountAuthorizationV2,
): Promise<boolean> {
  try {
    if (!proof || proof.schemaVersion !== 'agentcapital.identity-admission.v2' ||
        proof.chainId !== chainFor(proof.network) || proof.ensChainId !== proof.chainId ||
        ![31337, 11155111].includes(proof.accountChainId) || !accountAuthorization || !isAddress(proof.authorizedEnsController) ||
        !isAddress(proof.governedAccount) || !/^0x[\da-fA-F]{64}$/.test(proof.ensBlockHash) ||
        !/^(0|[1-9]\d*)$/.test(proof.ensBlockNumber) || !/^0x[\da-fA-F]{64}$/.test(proof.admissionNonce) ||
        !Number.isSafeInteger(proof.expiresAtUnixSeconds) || proof.expiresAtUnixSeconds <= nowUnixSeconds ||
        !isHex(proof.ensControllerSignature) || !isHex(proof.governedAccountSignature) ||
        !expected.participantId.trim() || !expected.competitionId.trim() || !expected.matchId.trim() ||
        !/^\d+$/.test(expected.seatId)) return false;

    if (proof.participantId !== expected.participantId || proof.competitionId !== expected.competitionId ||
        proof.matchId !== expected.matchId || proof.seatId !== expected.seatId) return false;
    if (expected.ensChainId !== undefined && expected.ensChainId !== proof.ensChainId ||
        expected.accountChainId !== undefined && expected.accountChainId !== proof.accountChainId) return false;
    if (!await verifyIdentitySnapshot(snapshot)) return false;

    const { ensControllerSignature, governedAccountSignature, ...message } = proof;
    const expectedMessage = createAdmissionMessageV2(snapshot, {
      competitionId: proof.competitionId, matchId: proof.matchId, participantId: proof.participantId,
      seatId: proof.seatId, admissionNonce: proof.admissionNonce,
      expiresAtUnixSeconds: proof.expiresAtUnixSeconds,
      authorizedEnsController: proof.authorizedEnsController,
      accountChainId: proof.accountChainId,
    });
    if (canonicalJson(message) !== canonicalJson(expectedMessage) || await client.getChainId() !== proof.ensChainId ||
        await accountAuthorization.client.getChainId() !== proof.accountChainId) return false;

    const controllerAuthorized = await ensReader.isAuthorizedController({
      network: proof.network, chainId: proof.chainId, normalizedName: proof.agentName,
      controller: proof.authorizedEnsController, blockNumber: BigInt(proof.ensBlockNumber),
      blockHash: proof.ensBlockHash, requiredTextKeys: Object.values(AGENTCAPITAL_TEXT_KEYS),
    });
    if (!controllerAuthorized) return false;

    const text = admissionSigningTextV2(message);
    const [controllerSignatureValid, governedAccountSignatureValid] = await Promise.all([
      client.verifyMessage({ address: proof.authorizedEnsController, message: text, signature: ensControllerSignature }),
      accountAuthorization.verify({ address: proof.governedAccount, chainId: proof.accountChainId, message: text, signature: governedAccountSignature }),
    ]);
    if (!controllerSignatureValid || !governedAccountSignatureValid) return false;

    const nonceScope = `${proof.chainId}/${proof.competitionId}/${proof.matchId}/${proof.participantId}`;
    return await replayGuard.consume(nonceScope, proof.admissionNonce);
  } catch {
    return false;
  }
}

/** Per-Match structural check only; the authoritative service enforces global constraints. */
export function validateAdmissionRosterV2(proofs: readonly IdentityAdmissionV2[]): boolean {
  const participants = new Set<string>();
  const seats = new Set<string>();
  const accounts = new Set<string>();
  const names = new Set<string>();
  for (const proof of proofs) {
    if (proof.schemaVersion !== 'agentcapital.identity-admission.v2' || !isAddress(proof.governedAccount) ||
        ![31337, 11155111].includes(proof.accountChainId) || proof.ensChainId !== chainFor(proof.network)) return false;
    const participant = `${proof.competitionId}/${proof.matchId}/${proof.participantId}`.toLowerCase();
    const seat = `${proof.competitionId}/${proof.matchId}/${proof.seatId}`.toLowerCase();
    let name: string;
    try { name = normalizeAgentName(proof.agentName); } catch { return false; }
    const account = `${proof.competitionId}/${proof.matchId}/${proof.accountChainId}/${proof.governedAccount}`.toLowerCase();
    const identity = `${proof.competitionId}/${proof.matchId}/${proof.ensChainId}/${name}`.toLowerCase();
    if (participants.has(participant) || seats.has(seat) || accounts.has(account) || names.has(identity)) return false;
    participants.add(participant);
    seats.add(seat);
    accounts.add(account); names.add(identity);
  }
  return true;
}
