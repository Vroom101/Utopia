import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';

async function loadBundled(entry) {
  const result = await build({
    entryPoints: [fileURLToPath(new URL(entry, import.meta.url))],
    bundle: true, write: false, platform: 'node', format: 'esm', target: 'node22', loader: { '.json': 'json' },
  });
  return import(`data:text/javascript;base64,${Buffer.from(result.outputFiles[0].text).toString('base64')}`);
}
const dir = new URL('../assets/matches/qual2/', import.meta.url);
const raw = (n) => readFileSync(new URL(n, dir));
const read = (n) => JSON.parse(raw(n).toString('utf8'));
const sha = (b) => createHash('sha256').update(b).digest('hex');
const replay = read('replay-viewer-input.json');
const viewerReport = read('viewer-report.json');
const bundle = { ref: read('contract-evidence-ref.json'), report: read('report.json'), operations: read('operations.json') };
const q2 = await loadBundled('../src/app/model/qual2.ts');
const market = await loadBundled('../src/app/model/market.ts');
const summary = await loadBundled('../src/app/model/match-summary.ts');
const bld = await loadBundled('../src/app/model/building.ts');
const { ReplayPlayer } = await loadBundled('../src/replay/player.ts');

test('publication: bundled files are byte-identical to the manifest rows and the manifest hash is the published one', () => {
  assert.equal(sha(raw('publication-manifest.json')), '8e3a0fa8204d0ea5447b00132fb2423e07cbaac6e0a1c6116c6146a3f6ee1143');
  const manifest = read('publication-manifest.json');
  const source = { 'replay-viewer-input.json': 'replay/replay-viewer-input.json', 'viewer-report.json': 'viewer-report.json',
    'contract-evidence-ref.json': 'replay/contract-evidence-ref.json', 'report.json': 'report.json',
    'operations.json': 'contract-match-v1/settlement/operations.json' };
  for (const [name, path] of Object.entries(source)) {
    const row = manifest.files.find((f) => f.path === path);
    assert.ok(row, path);
    assert.equal(sha(raw(name)), row.sha256, name);
  }
});

test('qual2: genuine replay loads with its viewer report and matches the acceptance expectations', () => {
  const player = new ReplayPlayer();
  const doc = player.loadRetail(replay, viewerReport);
  const s = summary.summarizeMatch(doc);
  assert.deepEqual([s.seats, s.turns, s.events, s.swaps, s.shocks], [6, 60, 2805, 41, 4]);
  assert.equal(doc.verification.transitions, 'TRACE_VERIFIED');
  assert.equal(doc.verification.execution, 'EXECUTION_NOT_VERIFIED');
  const rows = summary.standings(doc);
  assert.equal(rows.length, 6);
  assert.deepEqual([...new Set(rows.map((r) => r.strategy))].length, 6, 'six distinct participant labels');
  assert.match(rows[0].strategy, /^Participant \d$/);
});

test('qual2: evidence adapter reads the genuine formats and keeps the chain labelled local', () => {
  const ev = q2.readQual2Evidence(bundle);
  assert.equal(ev.chainId, '31337');
  assert.equal(ev.chain.scope, 'LOCAL');
  assert.equal(ev.chain.href, null);
  assert.equal(ev.verification.overall, 'CONTRACT_BACKED_VERIFIED');
  assert.deepEqual([ev.verification.A_nativeReplay, ev.verification.B_contractReconciliation, ev.verification.C_chainEvidence], ['PASS', 'PASS', 'PASS']);
  assert.equal(ev.verification.profile, 'TRUSTED_LOCAL_RPC');
  assert.equal(ev.completionTx, '0x914adc9bb46339d04eb9d0a07a16d9eec16e78ef569aff71117c7ea00ac41ce9');
  assert.equal(ev.counts.settlementTxs, '45');
  assert.equal(ev.operations.length, 45);
});

test('qual2: adapter rejects evidence whose parts disagree', () => {
  const a = structuredClone(bundle); a.report.output.anchors.attemptId = '0x' + '1'.repeat(64);
  assert.throws(() => q2.readQual2Evidence(a), /attempt/i);
  const b = structuredClone(bundle); b.operations.operations[3].txHash = '0x' + '2'.repeat(64);
  assert.throws(() => q2.readQual2Evidence(b), /transaction/i);
  const c = structuredClone(bundle); c.report.output.overall = 'REJECTED';
  assert.throws(() => q2.readQual2Evidence(c), /overall/i);
  const d = structuredClone(bundle); d.ref.format = 'other';
  assert.throws(() => q2.readQual2Evidence(d), /format/i);
});

test('qual2: every settlement reconciles to the recorded replay events; tampering or a different Match is rejected', () => {
  const ev = q2.readQual2Evidence(bundle);
  const ok = q2.reconcileOperations(ev.operations, replay.events);
  assert.deepEqual(ok.mismatches, []);
  assert.equal(ok.bySequence.size, 45);
  const tampered = structuredClone(ev.operations); tampered[0].amountIn = '1';
  assert.ok(q2.reconcileOperations(tampered, replay.events).mismatches.length > 0);
  const native = JSON.parse(readFileSync(new URL('../assets/matches/exhibition-native-1/replay.json', import.meta.url), 'utf8'));
  assert.ok(q2.reconcileOperations(ev.operations, native.events).mismatches.length > 0, 'wrong Match association');
});

test('qual2: trades carry the genuine local transaction hash and no explorer link', () => {
  const ev = q2.readQual2Evidence(bundle);
  const { bySequence } = q2.reconcileOperations(ev.operations, replay.events);
  const rows = market.tradeRows(replay.events, bySequence);
  assert.equal(rows.length, 41);
  assert.ok(rows.every((r) => /^0x[0-9a-f]{64}$/.test(r.transactionReference) && r.settlement === 'CHAIN_RECORDED_LOCAL'));
  const shocks = market.shockRows(replay.events, bySequence);
  assert.equal(shocks.length, 4);
  assert.ok(shocks.every((r) => /^0x[0-9a-f]{64}$/.test(r.transactionReference)));
});

test('qual2: genuine physical store is inspectable with owner, status and recorded sales', () => {
  const player = new ReplayPlayer();
  const doc = player.loadRetail(replay, viewerReport);
  const end = player.seekRetail('60');
  const strategies = new Map(summary.standings(doc).map((r) => [r.seat, r.strategy]));
  const info = bld.inspectBuilding({ kind: 'store', id: '5/8' }, doc, end, { strategies, ens: {} });
  assert.equal(info.kind, 'STORE'); assert.equal(info.status, 'ACTIVE');
  assert.equal(info.owners[0].seat, '5');
  const sold = Number(info.rows.find(([l]) => l === 'Recorded sales')[1]);
  assert.equal(sold, end.sales.filter((s) => s.payload.seat === '5' && s.payload.outlet.channel === 'STORE').reduce((n, s) => n + Number(s.payload.qty), 0));
  assert.ok(sold > 0);
  const before = bld.inspectBuilding({ kind: 'site', id: '8' }, doc, player.seekRetail('3'), { strategies, ens: {} });
  assert.equal(before.status, 'VACANT');
});

test('both evidence adapters read the genuine publication identically (no conflicting interpretation)', async () => {
  const team = await loadBundled('../src/replay/team-evidence.ts');
  const { ReplayPlayer: P } = await loadBundled('../src/replay/player.ts');
  const player = new P();
  const retail = player.loadRetail(replay, viewerReport);
  const overlay = team.readContractOverlay(bundle.ref, bundle.report);
  const teamReport = team.readContractReport(bundle.report, overlay, retail);
  const teamOps = team.readMarketOperations(bundle.operations, overlay, retail);
  const mine = q2.readQual2Evidence(bundle);
  assert.equal(overlay.chainId, '31337');
  assert.equal(String(mine.chainId ?? mine.verification?.chainId ?? overlay.chainId), overlay.chainId);
  assert.equal(overlay.attemptId, bundle.ref.attemptId);
  assert.equal(teamReport.overall, 'CONTRACT_BACKED_VERIFIED');
  assert.equal(mine.operations.length, teamOps.length);
  assert.deepEqual(mine.operations.map((o) => o.txHash), teamOps.map((o) => o.txHash));
  assert.deepEqual(mine.operations.map((o) => o.ordinal), teamOps.map((o) => o.ordinal));
  assert.equal(q2.reconcileOperations(mine.operations, replay.events).mismatches.length, 0);
});
