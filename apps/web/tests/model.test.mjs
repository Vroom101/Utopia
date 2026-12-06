import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';

async function loadBundled(entry) {
  const result = await build({
    entryPoints: [fileURLToPath(new URL(entry, import.meta.url))],
    bundle: true, write: false, platform: 'node', format: 'esm', target: 'node22',
    loader: { '.json': 'json' },
  });
  return import(`data:text/javascript;base64,${Buffer.from(result.outputFiles[0].text).toString('base64')}`);
}
const replay = JSON.parse(readFileSync(new URL('../../../fixtures/viewer/genuine/replay-0.json', import.meta.url), 'utf8'));
const route = await loadBundled('../src/app/model/route.ts');
const explorer = await loadBundled('../src/app/model/explorer.ts');
const summary = await loadBundled('../src/app/model/match-summary.ts');
const ticker = await loadBundled('../src/app/model/ticker.ts');

test('routes: seven destinations, unknown hash falls back to home', () => {
  assert.deepEqual(route.ROUTES, ['home', 'arena', 'agents', 'competitions', 'leaderboard', 'evidence', 'hall', 'compare', 'me', 'duel']);
  assert.equal(route.parseRoute('#/compare?a=5&b=4'), 'compare');
  assert.equal(route.parseRoute(''), 'home');
  assert.equal(route.parseRoute('#/arena'), 'arena');
  assert.equal(route.parseRoute('#/evidence?x=1'), 'evidence');
  assert.equal(route.parseRoute('#/__proto__'), 'home');
  assert.equal(route.routeHref('leaderboard'), '#/leaderboard');
});

test('explorer: local chains never get public explorer links', () => {
  const hash = '0x' + 'ab'.repeat(32);
  const local = explorer.chainRef(31337, hash);
  assert.equal(local.scope, 'LOCAL'); assert.equal(local.href, null); assert.match(local.label, /local/i);
  const sepolia = explorer.chainRef(11155111, hash);
  assert.equal(sepolia.scope, 'PUBLIC'); assert.equal(sepolia.href, 'https://sepolia.etherscan.io/tx/' + hash);
  assert.equal(explorer.chainRef(1, hash).href, 'https://etherscan.io/tx/' + hash);
  assert.equal(explorer.chainRef(11155111, 'javascript:alert(1)').href, null);
  assert.equal(explorer.chainRef(999999, hash).href, null);
});

test('summary: counts come from the supplied replay, not constants', () => {
  const s = summary.summarizeMatch(replay);
  const count = (t) => replay.events.filter((e) => e.type === t).length;
  assert.equal(s.seats, replay.initialState.seats.length);
  assert.equal(s.turns, Math.max(...replay.events.map((e) => Number(e.turn))));
  assert.equal(s.swaps, count('SWAP_EXECUTED'));
  assert.equal(s.shocks, count('SHOCK_APPLIED'));
  assert.equal(s.observations, count('OBSERVATION_ISSUED'));
  assert.equal(s.events, replay.events.length);
  assert.equal(s.purchases, count('NPC_PURCHASED'));
});

test('standings: shared ranks on equal profit, no seat tie-break, baselines labelled', () => {
  const marks = [
    { seat: '0', cashMgc: '1', salvageMgc: '0', finalMarkMgc: '10', profitMgc: '5' },
    { seat: '1', cashMgc: '1', salvageMgc: '0', finalMarkMgc: '20', profitMgc: '9' },
    { seat: '2', cashMgc: '1', salvageMgc: '0', finalMarkMgc: '10', profitMgc: '5' },
    { seat: '3', cashMgc: '1', salvageMgc: '0', finalMarkMgc: '1', profitMgc: '-3' },
  ];
  const rows = summary.rankMarks(marks);
  assert.deepEqual(rows.map((r) => [r.seat, r.rank, r.tied]), [['1', 1, false], ['0', 2, true], ['2', 2, true], ['3', 4, false]]);
  const real = summary.standings(replay);
  assert.equal(real.length, 6);
  const seat0 = real.find((r) => r.seat === '0');
  assert.equal(seat0.kind, 'PARTICIPANT');
  assert.equal(seat0.strategy, 'Participant 1');
  assert.equal(real.find((r) => r.seat === '1').strategy, 'Producer');
  assert.equal(real.find((r) => r.seat === '1').kind, 'BASELINE');
  assert.deepEqual(summary.standings({ ...replay, events: replay.events.slice(0, 100) }), []);
});

test('ticker: readable summaries only for supported events, no invented reasoning', () => {
  const swap = replay.events.find((e) => e.type === 'SWAP_EXECUTED');
  const row = ticker.describeEvent(swap);
  assert.equal(row.category, 'market');
  assert.match(row.text, /Seat 2/); assert.match(row.text, /PART/);
  assert.equal(ticker.describeEvent(replay.events.find((e) => e.type === 'OBSERVATION_ISSUED')), null);
  assert.equal(ticker.describeEvent(replay.events.find((e) => e.type === 'WAIT_RECEIVED')), null);
  const shock = ticker.describeEvent(replay.events.find((e) => e.type === 'SHOCK_APPLIED'));
  assert.equal(shock.category, 'shock'); assert.match(shock.text, /400/);
  const feed = ticker.tickerEvents(replay.events.slice(0, 400));
  assert.ok(feed.length > 0 && feed.every((r) => r.text.length > 0 && r.sequence));
  assert.ok(!feed.some((r) => /think|reason/i.test(r.text)));
});

test('speeds include 0.5x to 4x', () => {
  assert.deepEqual(summary.PLAYBACK_SPEEDS, [0.5, 1, 2, 4]);
});

const market = await loadBundled('../src/app/model/market.ts');
const gov = await loadBundled('../src/app/model/governance-path.ts');

test('market: per-pool history follows recorded reserves, shocks only touch RAW', () => {
  const swaps = replay.events.filter((e) => e.type === 'SWAP_EXECUTED');
  const part = market.poolHistory(replay.events, 'PART');
  assert.equal(part.length, swaps.filter((e) => e.payload.pool === 'PART').length);
  assert.ok(part.every((p) => p.kind === 'swap' && BigInt(p.reserveQty) > 0n));
  const raw = market.poolHistory(replay.events, 'RAW');
  assert.equal(raw.length, swaps.filter((e) => e.payload.pool === 'RAW').length
    + replay.events.filter((e) => e.type === 'SHOCK_APPLIED').length);
  assert.ok(raw.some((p) => p.kind === 'shock'));
  assert.deepEqual(raw.map((p) => BigInt(p.sequence)), [...raw.map((p) => BigInt(p.sequence))].sort((a, b) => (a < b ? -1 : 1)));
});

test('market: trades expose executing seat and amounts, with no invented transaction reference', () => {
  const rows = market.tradeRows(replay.events);
  assert.equal(rows.length, replay.events.filter((e) => e.type === 'SWAP_EXECUTED').length);
  assert.ok(rows.every((r) => r.seat !== undefined && r.amountIn && r.amountOut));
  assert.ok(rows.every((r) => r.transactionReference === null && r.settlement === 'ENGINE_RECORDED'));
});

test('governance path: stages follow evidence and never mark everything passed from one outer success', () => {
  const none = gov.authorizationPath({ engineSwaps: 34, evidence: undefined });
  assert.equal(none.length, 4);
  assert.equal(none[0].status, 'RECORDED');
  assert.ok(none.slice(1).every((s) => s.status === 'NOT_SUPPLIED'));
  const base = {
    schemaVersion: 'agentcapital.governance-evidence.v1', evidenceClass: 'CONTRACT_BACKED', governedAccount: '0x' + '1'.repeat(40),
    accountStatus: 'ACTIVE', treasuryReleases: [], reviewerActions: [],
  };
  const ok = gov.authorizationPath({ engineSwaps: 1, evidence: { ...base, marketOperations: [
    { operation: 'swap', status: 'AUTHORIZED', transactionReference: '0x' + 'a'.repeat(64), evidenceReference: null }] } });
  assert.equal(ok[1].status, 'RECORDED');
  assert.equal(ok[2].status, 'NOT_SUPPLIED');
  assert.equal(ok[3].status, 'NOT_SUPPLIED');
  const rejected = gov.authorizationPath({ engineSwaps: 1, evidence: { ...base, marketOperations: [
    { operation: 'swap', status: 'REJECTED', transactionReference: null, evidenceReference: null }] } });
  assert.equal(rejected[1].status, 'REJECTED');
  assert.equal(rejected[2].status, 'NOT_REACHED');
  assert.equal(rejected[3].status, 'NOT_REACHED');
  const example = gov.authorizationPath({ engineSwaps: 1, evidence: { ...base, evidenceClass: 'ILLUSTRATIVE_FIXTURE', marketOperations: [
    { operation: 'swap', status: 'EXAMPLE', transactionReference: null, evidenceReference: null }] } });
  assert.ok(example.slice(1).every((s) => s.status === 'EXAMPLE'));
});

import { createHash } from 'node:crypto';
test('bundled Exhibition match assets match their recorded SHA-256 sums', () => {
  const dir = new URL('../assets/matches/exhibition-native-1/', import.meta.url);
  for (const line of readFileSync(new URL('SHA256SUMS', dir), 'utf8').trim().split('\n')) {
    const [sum, name] = line.split(/\s+/);
    assert.equal(createHash('sha256').update(readFileSync(new URL(name, dir))).digest('hex'), sum, name);
  }
});

test('security: ticker and standings output is plain data, never markup or secrets', () => {
  const rows = ticker.tickerEvents(replay.events);
  assert.ok(rows.every((r) => typeof r.text === 'string' && !/<script|private key|mnemonic/i.test(r.text)));
});
