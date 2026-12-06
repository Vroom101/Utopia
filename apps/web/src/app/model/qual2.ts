import type { ReplayEvent } from '../../replay/types.ts';
import { chainRef } from './explorer.ts';
import type { ChainRef } from './explorer.ts';

// Adapter for the published contract-backed Match evidence (utopia-contract-match/v1 publication).
// It reads the formats exactly as published and validates their agreement; it never completes missing fields.
const word = (v: unknown): v is string => typeof v === 'string' && /^0x[0-9a-f]{64}$/.test(v);
const obj = (v: unknown): v is Record<string, any> => !!v && typeof v === 'object' && !Array.isArray(v);
const result = (v: unknown) => v === 'PASS' || v === 'FAIL' || v === 'NOT_EVALUATED';

export interface Operation {
  kind: 'SWAP' | 'SHOCK'; ordinal: string; turn: string; txHash: string; blockNumber: string; gasUsed: string;
  pool: string; pre: { mgc: string; qty: string }; post: { mgc: string; qty: string };
  seat?: string; intentIndex?: string; direction?: string; amountIn?: string; expectedOut?: string;
  inject?: boolean; realized?: string; requested?: string; magnitudePercent?: string;
}
export interface Qual2Evidence {
  chainId: string; chain: ChainRef; attemptId: string; bindingDigest: string; admissionTx: string; completionTx: string;
  authority: string; logicalMatchId: string; bundleSha256: string; captureSha256: string; journalDigest: string;
  verification: { overall: string; profile: string; execution: string; calibration: string; ranked: string;
    A_nativeReplay: string; B_contractReconciliation: string; C_chainEvidence: string };
  counts: Record<string, string>;
  anchorAck: { verified: boolean; signer: string };
  operations: Operation[];
  txByTurn: Map<string, string[]>;
}

export function readQual2Evidence({ ref, report, operations }: { ref: unknown; report: unknown; operations: unknown }): Qual2Evidence {
  if (!obj(ref) || ref.format !== 'utopia-contract-evidence-ref/v1') throw new Error('Unsupported contract evidence reference format.');
  if (!word(ref.attemptId) || !word(ref.bindingDigest) || !word(ref.completionTransaction) || !word(ref.admissionTransaction) ||
      !Array.isArray(ref.txHashesByTurn)) throw new Error('Contract evidence reference is missing anchors.');
  const txByTurn = new Map<string, string[]>();
  for (const row of ref.txHashesByTurn) {
    if (!obj(row) || typeof row.turn !== 'string' || txByTurn.has(row.turn) || !Array.isArray(row.txHashes) || !row.txHashes.every(word)) {
      throw new Error('Invalid Turn transaction list in the contract evidence reference.');
    }
    txByTurn.set(row.turn, row.txHashes);
  }
  const out = obj(report) && report.ok === true ? report.output : undefined;
  if (!obj(out) || out.format !== 'utopia-contract-verification-report/v1') throw new Error('Unsupported verification report format.');
  if (out.profile !== 'TRUSTED_LOCAL_RPC' || out.execution !== 'EXECUTION_NOT_VERIFIED' || out.calibration !== 'UNCALIBRATED' ||
      out.ranked !== 'RANKED_NOT_AUTHORIZED') throw new Error('Verification report has unexpected status labels.');
  const a = out.anchors;
  if (!obj(a) || a.attemptId !== ref.attemptId || a.bindingDigest !== ref.bindingDigest) throw new Error('Verification report attempt or binding does not match the evidence reference.');
  if (a.completionTx !== ref.completionTransaction) throw new Error('Verification report completion transaction does not match the evidence reference.');
  const r = out.results;
  if (!obj(r) || !result(r.A_nativeReplay) || !result(r.B_contractReconciliation) || !result(r.C_chainEvidence)) throw new Error('Verification report results are incomplete.');
  const expected = r.A_nativeReplay === 'PASS' && r.B_contractReconciliation === 'PASS' && r.C_chainEvidence === 'PASS' ? 'CONTRACT_BACKED_VERIFIED' : 'REJECTED';
  if (out.overall !== expected) throw new Error('Verification report overall verdict disagrees with its results.');
  if (!obj(operations) || !Array.isArray(operations.operations)) throw new Error('Unsupported settlement operations file.');
  const ops: Operation[] = operations.operations;
  ops.forEach((op, index) => {
    if (!obj(op) || op.ordinal !== String(index + 1) || (op.kind !== 'SWAP' && op.kind !== 'SHOCK')) throw new Error('Settlement operations are not in dense ordinal order.');
    if (!word(op.txHash) || !txByTurn.get(op.turn)?.includes(op.txHash)) throw new Error(`Settlement transaction ${index + 1} is not in the evidence reference for Turn ${op.turn}.`);
  });
  return {
    chainId: String(a.chainId), chain: chainRef(Number(a.chainId), ref.completionTransaction), attemptId: ref.attemptId,
    bindingDigest: ref.bindingDigest, admissionTx: ref.admissionTransaction, completionTx: ref.completionTransaction,
    authority: String(a.authority), logicalMatchId: String(a.logicalMatchId), bundleSha256: String(a.bundleSha256),
    captureSha256: String(out.captureSha256), journalDigest: String(a.journalDigest),
    verification: { overall: expected, profile: out.profile, execution: out.execution, calibration: out.calibration, ranked: out.ranked,
      A_nativeReplay: r.A_nativeReplay, B_contractReconciliation: r.B_contractReconciliation, C_chainEvidence: r.C_chainEvidence },
    counts: out.counts ?? {},
    anchorAck: { verified: out.anchor?.ackVerified === true, signer: String(out.anchor?.signer ?? '') },
    operations: ops, txByTurn,
  };
}

export interface TxInfo { txHash: string; ordinal: string; blockNumber: string; gasUsed: string; kind: 'SWAP' | 'SHOCK' }
/** Checks every on-chain settlement against the authoritative replay event it claims to settle. */
export function reconcileOperations(operations: Operation[], events: ReplayEvent[]) {
  const mismatches: string[] = [];
  const bySequence = new Map<string, TxInfo>();
  const settled = events.filter((e) => e.type === 'SWAP_EXECUTED' || e.type === 'SHOCK_APPLIED');
  if (settled.length !== operations.length) mismatches.push(`count: replay has ${settled.length} settlements, evidence has ${operations.length}`);
  settled.forEach((event, i) => {
    const op = operations[i];
    if (!op) return;
    const p = event.payload;
    const bad = (what: string) => mismatches.push(`ordinal ${op.ordinal} (${event.type} #${event.sequence}): ${what}`);
    if (op.turn !== event.turn) bad('turn');
    if (event.type === 'SWAP_EXECUTED') {
      if (op.kind !== 'SWAP') return bad('kind');
      if (op.seat !== p.seat || op.intentIndex !== p.intentIndex || op.pool !== p.pool || op.direction !== p.direction) bad('seat/intent/pool/direction');
      if (op.amountIn !== p.amountIn || op.expectedOut !== p.amountOut) bad('amounts');
      if (op.pre.mgc !== p.previousReserves.reserveMgc || op.pre.qty !== p.previousReserves.reserveQty ||
          op.post.mgc !== p.newReserves.reserveMgc || op.post.qty !== p.newReserves.reserveQty) bad('reserves');
    } else {
      if (op.kind !== 'SHOCK') return bad('kind');
      if (op.inject !== (p.direction === 'INJECT') || op.realized !== p.realizedQty || op.requested !== p.requestedQty ||
          op.pre.qty !== p.previousReserveQty || op.post.qty !== p.newReserveQty) bad('shock values');
    }
    bySequence.set(event.sequence, { txHash: op.txHash, ordinal: op.ordinal, blockNumber: op.blockNumber, gasUsed: op.gasUsed, kind: op.kind });
  });
  return { mismatches, bySequence };
}
