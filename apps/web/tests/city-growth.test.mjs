import assert from 'node:assert/strict';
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
const read = (n) => JSON.parse(readFileSync(new URL(n, dir), 'utf8'));
const replay = read('replay-viewer-input.json');
const viewerReport = read('viewer-report.json');
const { ReplayPlayer } = await loadBundled('../src/replay/player.ts');
const { facilityPlotStates } = await loadBundled('../src/app/town/facility-plots.ts');
const { cubicBezier, easeOut, easeInOut } = await loadBundled('../src/app/town/easing.ts');

const count = (states, kind) => Object.fromEntries(Object.entries(states).map(([role, list]) => [role, list.filter((s) => s === kind).length]));

test('city growth: industrial plots follow the recorded FACILITY_BUILT / FACILITY_ACTIVATED events turn by turn', () => {
  const player = new ReplayPlayer();
  player.loadRetail(replay, viewerReport);
  const at = (turn) => facilityPlotStates(player.seekRetail(String(turn)).seats, 4);
  // Turn 0: nothing built yet.
  assert.deepEqual(count(at(0), 'active'), { Producer: 0, Manufacturer: 0, Trader: 0 });
  assert.deepEqual(count(at(0), 'pending'), { Producer: 0, Manufacturer: 0, Trader: 0 });
  // Turn 1: seat 2 Producer, seats 4 and 5 Trader are under construction.
  assert.deepEqual(count(at(1), 'pending'), { Producer: 1, Manufacturer: 0, Trader: 2 });
  assert.deepEqual(count(at(1), 'active'), { Producer: 0, Manufacturer: 0, Trader: 0 });
  // Turn 3: those activated, plus seat 5 Producer and Manufacturer.
  assert.deepEqual(count(at(3), 'active'), { Producer: 2, Manufacturer: 1, Trader: 2 });
  // Turn 33 builds and turn 34 activates seat 3's Manufacturer; the city never shows more than was recorded.
  assert.deepEqual(count(at(33), 'pending'), { Producer: 0, Manufacturer: 1, Trader: 0 });
  assert.deepEqual(count(at(60), 'active'), { Producer: 2, Manufacturer: 2, Trader: 2 });
  const recorded = replay.events.filter((e) => e.type === 'FACILITY_ACTIVATED').length;
  const shown = Object.values(count(at(60), 'active')).reduce((a, b) => a + b, 0);
  assert.equal(shown, recorded);
});

test('city growth: plots fill active first, then under construction, and cap at the plots available', () => {
  const seat = (active, pending) => ({ activeFacilities: { Producer: String(active), Manufacturer: '0', Trader: '0' },
    pendingFacilities: { Producer: String(pending), Manufacturer: '0', Trader: '0' } });
  assert.deepEqual(facilityPlotStates([seat(1, 1), seat(1, 0)], 4).Producer, ['active', 'active', 'pending', 'empty']);
  assert.deepEqual(facilityPlotStates([seat(3, 3)], 4).Producer, ['active', 'active', 'active', 'pending']);
  assert.deepEqual(facilityPlotStates([], 2).Trader, ['empty', 'empty']);
});

test('motion curves: JS cubic-bezier matches the stylesheet tokens at the endpoints and stays monotonic', () => {
  for (const curve of [easeOut, easeInOut, cubicBezier(0.25, 0.1, 0.25, 1)]) {
    assert.equal(curve(0), 0); assert.equal(curve(1), 1);
    let last = 0;
    for (let x = 0.05; x < 1; x += 0.05) { const y = curve(x); assert.ok(y >= last - 1e-9, `monotonic at ${x}`); last = y; }
  }
  // The Newton solver agrees with an independent bisection of the same curve definition.
  const bz = (a, b, t) => 3 * a * (1 - t) ** 2 * t + 3 * b * (1 - t) * t ** 2 + t ** 3;
  const bisect = (x1, y1, x2, y2, x) => { let lo = 0, hi = 1; for (let i = 0; i < 60; i++) { const m = (lo + hi) / 2; if (bz(x1, x2, m) < x) lo = m; else hi = m; } return bz(y1, y2, (lo + hi) / 2); };
  for (const x of [0.1, 0.2, 0.3, 0.5, 0.7, 0.9]) {
    assert.ok(Math.abs(easeOut(x) - bisect(0.23, 1, 0.32, 1, x)) < 1e-4, `easeOut ${x}`);
    assert.ok(Math.abs(easeInOut(x) - bisect(0.77, 0, 0.175, 1, x)) < 1e-4, `easeInOut ${x}`);
  }
  assert.ok(easeOut(0.2) > 0.6, 'strong ease-out front-loads movement');
});
