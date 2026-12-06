import { isAddress, sha256, toBytes } from 'viem';
import { namehash, normalize } from 'viem/ens';
import { canonicalJson } from '../identity/snapshot.ts';
import type { RetailReplay } from './retail.ts';
import type { GovernanceEvidenceV1 } from '../identity/governance.ts';

const word = (value: unknown): value is string => typeof value === 'string' && /^0x[0-9a-f]{64}$/.test(value);
const digest = (value: unknown): string | undefined => typeof value === 'string' && /^(?:0x)?[0-9a-f]{64}$/.test(value) ? value.replace(/^0x/, '') : undefined;
const chain = (value: unknown): value is string => typeof value === 'string' && /^[1-9]\d*$/.test(value);
const object = (value: unknown): value is Record<string, unknown> => !!value && typeof value === 'object' && !Array.isArray(value);
const verdict = (value: unknown): value is string => value === 'PASS' || value === 'FAIL' || value === 'NOT_EVALUATED';
const uint = (value: unknown): value is string => typeof value === 'string' && /^(?:0|[1-9]\d*)$/.test(value);
function unwrap(input: unknown) {
  if (object(input) && Object.hasOwn(input, 'ok')) {
    if (input.ok !== true || !object(input.output)) throw new Error('Verifier response is unsuccessful or malformed.');
    return input.output;
  }
  return input;
}
function alias(input: Record<string, unknown>, first: string, second: string) {
  if (input[first] !== undefined && input[second] !== undefined && canonicalJson(input[first]) !== canonicalJson(input[second])) {
    throw new Error('Conflicting evidence aliases: ' + first + ' / ' + second + '.');
  }
  return input[first] ?? input[second];
}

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

export function readContractOverlay(input: unknown, reportInput?: unknown) {
  if (!object(input) || input.format !== undefined && input.format !== 'utopia-contract-evidence-ref/v1' ||
      !digest(input.bundleSha256) || !word(input.attemptId) || !word(input.bindingDigest)) {
    throw new Error('Expected a U3/U4 contract evidence reference.');
  }
  const completionTxHash = alias(input, 'completionTransaction', 'completionTxHash');
  const rows = alias(input, 'txHashesByTurn', 'turns');
  if (!word(completionTxHash) || !Array.isArray(rows) || input.chainId !== undefined && !chain(input.chainId) ||
      input.admissionTransaction !== undefined && !word(input.admissionTransaction)) throw new Error('Expected a U3/U4 contract evidence reference.');
  const turns = new Map<string, string[]>(), transactions = new Set<string>();
  let completionSeen = false;
  for (const row of rows) {
    if (!object(row) || !chain(row.turn) || turns.has(row.turn) || !Array.isArray(row.txHashes) || !row.txHashes.every(word)) {
      throw new Error('Invalid Turn or transaction reference in the contract evidence.');
    }
    for (const hash of row.txHashes) {
      // Some older evidence bundles include the match-completion transaction
      // in the final turn list. It is accepted once for compatibility, but it
      // remains distinct from market-operation references and duplicates are
      // still rejected.
      if (transactions.has(hash) || hash === completionTxHash && completionSeen) throw new Error('Duplicate transaction in Turn references.');
      if (hash === completionTxHash) completionSeen = true;
      transactions.add(hash);
    }
    turns.set(row.turn, [...row.txHashes]);
  }
  const overlay = {
    bundleSha256: digest(input.bundleSha256)!, attemptId: input.attemptId, bindingDigest: input.bindingDigest,
    chainId: chain(input.chainId) ? input.chainId : undefined, completionTxHash, turns,
    admissionTxHash: word(input.admissionTransaction) ? input.admissionTransaction : undefined,
  };
  // Published references omit chainId; it is supplied by the matching verifier
  // anchors, never guessed from a local default or the transaction hash.
  if (reportInput !== undefined) overlay.chainId = readContractReport(reportInput, overlay).chainId;
  return overlay;
}

export function readContractReport(reportInput: unknown, overlay: ReturnType<typeof readContractOverlay>, replay?: RetailReplay) {
  const input = unwrap(reportInput);
  if (!object(input) || input.format !== 'utopia-contract-verification-report/v1' ||
      input.profile !== 'TRUSTED_LOCAL_RPC' || input.execution !== 'EXECUTION_NOT_VERIFIED' ||
      input.calibration !== 'UNCALIBRATED' || input.ranked !== 'RANKED_NOT_AUTHORIZED' || !object(input.anchors) || !object(input.results)) {
    throw new Error('Verifier report has incompatible anchors or profile.');
  }
  const anchors = input.anchors;
  // New publications distinguish the core digest in the replay reference from
  // the index-file digest in bundleSha256. Never fall back when a core exists.
  const anchorBundle = digest(anchors.bundleCoreSha256 ?? anchors.bundleSha256);
  const chainId = anchors.chainId ?? overlay.chainId;
  if (anchorBundle !== overlay.bundleSha256 || anchors.attemptId !== overlay.attemptId || anchors.bindingDigest !== overlay.bindingDigest ||
      !chain(chainId) || overlay.chainId !== undefined && chainId !== overlay.chainId ||
      anchors.completionTx !== undefined && anchors.completionTx !== overlay.completionTxHash ||
      overlay.admissionTxHash !== undefined && anchors.admissionTx !== overlay.admissionTxHash ||
      anchors.bundleAnchor === 'BUNDLE_INDEX_SHA256' && digest(anchors.bundleIndexSha256) !== digest(anchors.bundleSha256)) {
    throw new Error('Verifier report has incompatible anchors or profile.');
  }
  const { A_nativeReplay, B_contractReconciliation, C_chainEvidence } = input.results;
  if (!verdict(A_nativeReplay) || !verdict(B_contractReconciliation) || !verdict(C_chainEvidence)) throw new Error('Verifier report is missing an A, B, or C result.');
  const expected = [A_nativeReplay, B_contractReconciliation, C_chainEvidence].every(result => result === 'PASS') ? 'CONTRACT_BACKED_VERIFIED' : 'REJECTED';
  if (input.overall !== expected) throw new Error('Verifier report overall status disagrees with its results.');
  const counts = object(input.counts) ? input.counts : {};
  if (replay) {
    const manifestDigest = sha256(toBytes('AGENTCAPITAL_MATCH_MANIFEST_V1\0' + canonicalJson(replay.matchManifest))).slice(2);
    if (digest(anchors.matchManifestSha256) !== manifestDigest || digest(anchors.rulesetSha256) !== digest(replay.matchManifest.rulesetSha256)) {
      throw new Error('Verifier report does not bind the loaded economic replay manifest.');
    }
    const maximumTurn = replay.events.reduce((max, event) => Math.max(max, Number(event.turn)), 0);
    for (const turn of overlay.turns.keys()) if (Number(turn) > maximumTurn) throw new Error('Contract reference Turn is outside the loaded Match.');
    const actual = { turns: String(maximumTurn), swaps: String(replay.events.filter(e => e.type === 'SWAP_EXECUTED').length),
      shocks: String(replay.events.filter(e => e.type === 'SHOCK_APPLIED').length) };
    for (const [key, value] of Object.entries(actual)) if (counts[key] !== undefined && counts[key] !== value) throw new Error('Verifier counts disagree with native replay: ' + key + '.');
  }
  return { overall: expected, chainId, logicalMatchId: word(anchors.logicalMatchId) ? anchors.logicalMatchId : undefined,
    A_nativeReplay, B_contractReconciliation, C_chainEvidence, replayLinked: !!replay,
    counts: Object.fromEntries(Object.entries(counts).filter((entry): entry is [string, string] => uint(entry[1]))),
    trustedFacts: Array.isArray(input.trustedFacts) ? input.trustedFacts.filter((fact): fact is string => typeof fact === 'string') : [] };
}

export function readMarketOperations(input: unknown, overlay: ReturnType<typeof readContractOverlay>, replay?: RetailReplay) {
  const wrapped = object(input) && Array.isArray(input.operations);
  if (wrapped && input.claims !== 'PRODUCER_CLAIMS_NOT_VERIFIED') throw new Error('Unrecognized producer claims label.');
  const rows = wrapped ? input.operations : input;
  if (!Array.isArray(rows)) throw new Error('Expected an operations.json list or producer claims wrapper from the U4 bundle.');
  const keys = new Set<string>(), hashes = new Set<string>();
  const economicEvents = replay?.events.filter(e => e.type === 'SWAP_EXECUTED' || e.type === 'SHOCK_APPLIED');
  if (economicEvents && economicEvents.length !== rows.length) throw new Error('Operation count does not match native replay settlements.');
  const operations = rows.map((row: unknown, index) => {
    if (!object(row) || !chain(row.turn) || !word(row.logicalKey) || !word(row.payloadCommitment) || !word(row.txHash) ||
        row.ordinal !== String(index + 1) || row.kind !== 'SWAP' && row.kind !== 'SHOCK' ||
        !overlay.turns.get(row.turn)?.includes(row.txHash) || keys.has(row.logicalKey) || hashes.has(row.txHash)) {
      throw new Error('U4 operation does not match the supplied Turn references.');
    }
    keys.add(row.logicalKey); hashes.add(row.txHash);
    const event = economicEvents?.[index];
    if (event) {
      const p = event.payload, pre = object(row.pre) ? row.pre : {}, post = object(row.post) ? row.post : {};
      const swapped = event.type === 'SWAP_EXECUTED';
      const matches = row.turn === event.turn && (swapped
        ? row.kind === 'SWAP' && row.seat === p.seat && row.intentIndex === p.intentIndex && row.pool === p.pool && row.direction === p.direction &&
          row.amountIn === p.amountIn && row.expectedOut === p.amountOut && pre.qty === p.previousReserves.reserveQty && pre.mgc === p.previousReserves.reserveMgc &&
          post.qty === p.newReserves.reserveQty && post.mgc === p.newReserves.reserveMgc
        : row.kind === 'SHOCK' && row.pool === 'RAW' && row.inject === (p.direction === 'INJECT') && row.realized === p.realizedQty && row.requested === p.requestedQty &&
          pre.qty === p.previousReserveQty && post.qty === p.newReserveQty);
      if (!matches) throw new Error('U4 operation disagrees with economic replay event ' + event.sequence + '.');
    }
    return { turn: row.turn, kind: row.kind, ordinal: row.ordinal, logicalKey: row.logicalKey, payloadCommitment: row.payloadCommitment, txHash: row.txHash,
      blockNumber: uint(row.blockNumber) ? row.blockNumber : undefined, gasUsed: uint(row.gasUsed) ? row.gasUsed : undefined,
      eventSequence: event?.sequence };
  });
  const referenced = [...overlay.turns.values()].flat();
  if (referenced.length !== hashes.size || referenced.some(hash => !hashes.has(hash))) throw new Error('Operations omit supplied Turn references.');
  return operations;
}

// Read-only presentation references; these are not governance authorization.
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
      !list(input.marketOperations, row => text(row.operation) && ['AUTHORIZED','REJECTED','PENDING'].includes(String(row.status))) ||
      !list(input.treasuryReleases, row => ref(row.amount) && ref(row.asset) && ['PENDING','RELEASED','CANCELLED'].includes(String(row.status)) && ['WAITING','READY','EXECUTED','UNKNOWN'].includes(String(row.timelockStatus))) ||
      !list(input.reviewerActions, row => text(row.action) && ref(row.reviewer))) throw new Error('Expected a governance display sidecar with source references.');
  return input as unknown as GovernanceEvidenceV1;
}
