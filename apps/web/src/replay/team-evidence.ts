import { isAddress } from 'viem';
import { namehash, normalize } from 'viem/ens';
import type { RetailReplay } from './retail.ts';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';

const word = (value: unknown): value is string => typeof value === 'string' && /^0x[0-9a-f]{64}$/.test(value);
const chain = (value: unknown): value is string => typeof value === 'string' && /^[1-9]\d*$/.test(value);
const object = (value: unknown): value is Record<string, unknown> => !!value && typeof value === 'object' && !Array.isArray(value);
const verdict = (value: unknown): value is string => value === 'PASS' || value === 'FAIL' || value === 'NOT_EVALUATED';

export function readIdentityRoster(input: unknown, replay: RetailReplay) {
  if (!object(input) || input.format !== 'utopia-identity-roster/v1' ||
      !Array.isArray(input.seats) || input.seats.length !== replay.matchManifest.seats.length) {
    throw new Error('Expected a Utopia identity roster with one row per replay Seat.');
  }
  return input.seats.map((row: unknown, index) => {
    const seat = replay.matchManifest.seats[index] as { participantId?: string; artifactSha256?: string };
    if (!object(row) || row.seatIndex !== String(index) || typeof row.ensName !== 'string' ||
        normalize(row.ensName) !== row.ensName || namehash(row.ensName) !== row.namehash ||
        typeof row.agentId !== 'string' || !row.agentId || typeof row.participantId !== 'string' ||
        row.participantId !== seat.participantId || typeof row.governedAccount !== 'string' ||
        !isAddress(row.governedAccount) || !chain(row.accountChainId) ||
        !word(row.artifactSha256) || row.artifactSha256.slice(2) !== seat.artifactSha256?.replace(/^0x/, '') ||
        !word(row.snapshotSha256)) throw new Error('Identity roster mismatch at Seat ' + index + '.');
    return {
      agentId: row.agentId, ensName: row.ensName, governedAccount: row.governedAccount,
      accountChainId: row.accountChainId, snapshotSha256: row.snapshotSha256,
    };
  });
}

export function readContractOverlay(input: unknown) {
  if (!object(input) || !word(input.bundleSha256) || !word(input.attemptId) || !word(input.bindingDigest) ||
      !chain(input.chainId) || !word(input.completionTxHash) || !Array.isArray(input.turns)) {
    throw new Error('Expected a U3/U4 contract evidence reference.');
  }
  const turns = new Map<string, string[]>();
  for (const row of input.turns) {
    if (!object(row) || typeof row.turn !== 'string' || !/^(?:[1-9]|[1-5]\d|60)$/.test(row.turn) ||
        turns.has(row.turn) || !Array.isArray(row.txHashes) || !row.txHashes.every(word)) {
      throw new Error('Invalid Turn or transaction reference in the contract evidence.');
    }
    turns.set(row.turn, row.txHashes);
  }
  return {
    bundleSha256: input.bundleSha256, attemptId: input.attemptId, bindingDigest: input.bindingDigest,
    chainId: input.chainId, completionTxHash: input.completionTxHash, turns,
  };
}

export function readContractReport(input: unknown, overlay: ReturnType<typeof readContractOverlay>) {
  if (!object(input) || input.format !== 'utopia-contract-verification-report/v1' ||
      input.profile !== 'TRUSTED_LOCAL_RPC' || input.execution !== 'EXECUTION_NOT_VERIFIED' ||
      input.calibration !== 'UNCALIBRATED' || input.ranked !== 'RANKED_NOT_AUTHORIZED' ||
      !object(input.anchors) || input.anchors.bundleSha256 !== overlay.bundleSha256 ||
      input.anchors.attemptId !== overlay.attemptId || input.anchors.bindingDigest !== overlay.bindingDigest ||
      !object(input.results)) throw new Error('Verifier report has incompatible anchors or profile.');
  const { A_nativeReplay, B_contractReconciliation, C_chainEvidence } = input.results;
  if (!verdict(A_nativeReplay) || !verdict(B_contractReconciliation) || !verdict(C_chainEvidence)) {
    throw new Error('Verifier report is missing an A, B, or C result.');
  }
  const expected = [A_nativeReplay, B_contractReconciliation, C_chainEvidence].every((result) => result === 'PASS')
    ? 'CONTRACT_BACKED_VERIFIED' : 'REJECTED';
  if (input.overall !== expected) throw new Error('Verifier report overall status disagrees with its results.');
  const logicalMatchId = word(input.anchors.logicalMatchId) ? input.anchors.logicalMatchId : undefined;
  return { overall: expected, logicalMatchId, A_nativeReplay, B_contractReconciliation, C_chainEvidence };
}

export function readMarketOperations(input: unknown, overlay: ReturnType<typeof readContractOverlay>) {
  if (!Array.isArray(input)) throw new Error('Expected an operations.json list from the U4 bundle.');
  const keys = new Set<string>();
  return input.map((row: unknown, index) => {
    if (!object(row) || typeof row.turn !== 'string' || !word(row.logicalKey) ||
        !word(row.payloadCommitment) || !word(row.txHash) || row.ordinal !== String(index + 1) ||
        (row.kind !== 'SWAP' && row.kind !== 'SHOCK') || !overlay.turns.get(row.turn)?.includes(row.txHash) ||
        keys.has(row.logicalKey)) throw new Error('U4 operation does not match the supplied Turn references.');
    keys.add(row.logicalKey);
    return {
      turn: row.turn, kind: row.kind, ordinal: row.ordinal, logicalKey: row.logicalKey,
      payloadCommitment: row.payloadCommitment, txHash: row.txHash,
    };
  });
}

// Presentation adapter for the existing web governance shape. Person B's
// producer maps its actual evidence into this shape after the team agrees it.
export function readGovernanceDisplay(input: unknown): GovernanceEvidenceV1 {
  const text = (item: unknown) => typeof item === 'string' && item.length > 0;
  const ref = (item: unknown) => item === null || text(item);
  const eventRefs = (row: Record<string, unknown>) => (row.transactionReference === null || word(row.transactionReference)) &&
    ref(row.evidenceReference) && (row.transactionReference !== null || row.evidenceReference !== null);
  const list = (value: unknown, check: (row: Record<string, unknown>) => boolean) =>
    Array.isArray(value) && value.every((row) => object(row) && eventRefs(row) && check(row));
  if (!object(input) || input.schemaVersion !== 'agentcapital.governance-evidence.v1' ||
      input.evidenceClass !== 'CONTRACT_BACKED' || typeof input.governedAccount !== 'string' || !isAddress(input.governedAccount) ||
      !['UNKNOWN', 'ACTIVE', 'REVOKED'].includes(String(input.accountStatus)) ||
      !list(input.marketOperations, (row) => text(row.operation) && ['AUTHORIZED','REJECTED','PENDING'].includes(String(row.status))) ||
      !list(input.treasuryReleases, (row) => ref(row.amount) && ref(row.asset) &&
        ['PENDING','RELEASED','CANCELLED'].includes(String(row.status)) &&
        ['WAITING','READY','EXECUTED','UNKNOWN'].includes(String(row.timelockStatus))) ||
      !list(input.reviewerActions, (row) => text(row.action) && ref(row.reviewer))) {
    throw new Error('Expected a governance display sidecar with source references.');
  }
  return input as unknown as GovernanceEvidenceV1;
}
