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
const read = (p) => JSON.parse(readFileSync(new URL(p, import.meta.url), 'utf8'));
const replay = read('../assets/matches/exhibition-native-1/replay.json');
const report = read('../assets/matches/exhibition-native-1/verifier_output.json');
const mini = await loadBundled('../src/app/model/minimap.ts');
const bld = await loadBundled('../src/app/model/building.ts');
const { ReplayPlayer } = await loadBundled('../src/replay/player.ts');
const player = new ReplayPlayer();
const doc = player.loadRetail(replay, report);

test('minimap: layout fits the whole projected world and round-trips points', () => {
  const layout = mini.minimapLayout(38, 38, { w: 180, h: 100 });
  const ext = mini.worldExtent(38, 38);
  for (const p of [{ x: ext.minX, y: ext.minY }, { x: ext.maxX, y: ext.maxY }]) {
    const m = mini.toMinimap(layout, p);
    assert.ok(m.x >= 0 && m.x <= 180 && m.y >= 0 && m.y <= 100, JSON.stringify(m));
  }
  const back = mini.fromMinimap(layout, mini.toMinimap(layout, { x: 100, y: 300 }));
  assert.ok(Math.abs(back.x - 100) < 1e-6 && Math.abs(back.y - 300) < 1e-6);
});

test('minimap: viewport rectangle follows camera pan and zoom', () => {
  const layout = mini.minimapLayout(38, 38, { w: 180, h: 100 });
  const view = { w: 1000, h: 600 };
  const a = mini.viewportRect(layout, { x: 0, y: 0, scale: 1 }, view);
  const zoomed = mini.viewportRect(layout, { x: 0, y: 0, scale: 2 }, view);
  assert.ok(Math.abs(zoomed.w - a.w / 2) < 1e-6, 'zooming in halves the visible area');
  const panned = mini.viewportRect(layout, { x: -200, y: 0, scale: 1 }, view);
  assert.ok(panned.x > a.x, 'moving the camera left moves the indicator right');
});

test('minimap: click-to-focus centres the clicked world point and clamps inside the world', () => {
  const layout = mini.minimapLayout(38, 38, { w: 180, h: 100 });
  const view = { w: 1000, h: 600 };
  const target = mini.fromMinimap(layout, { x: 90, y: 50 });
  const cam = mini.cameraCenteredOn(target, 1.5, view);
  assert.ok(Math.abs((view.w / 2 - cam.x) / 1.5 - target.x) < 1e-6);
  const far = mini.fromMinimap(layout, { x: -999, y: 9999 });
  const ext = mini.worldExtent(38, 38);
  assert.ok(far.x >= ext.minX && far.y <= ext.maxY);
});

const position = (turn) => player.seekRetail(turn);
const strategies = new Map(replay.seatOwnership.map((o) => [o.seatId, o.baselineId ?? 'Participant submission']));

test('building: vacant plots are reported as vacant, with no owner and no invented business', () => {
  const genesis = bld.inspectBuilding({ kind: 'site', id: doc.initialState.town.retailSites[0].siteId }, doc, position('0'), { strategies, ens: {} });
  assert.equal(genesis.status, 'VACANT');
  assert.equal(genesis.economic, true);
  assert.deepEqual(genesis.owners, []);
});

// The bundled native replay has only online outlets, so the physical-store path is exercised on an explicitly
// synthetic clone of a real position (never shown in the product).
function withStore() {
  const clone = structuredClone(position('60'));
  const siteId = doc.initialState.town.retailSites[0].siteId;
  const seat = clone.seats[1];
  seat.outlets.push({ outlet: { channel: 'STORE', siteId }, activationTurn: '1', askMgc: '90000', stockTargetQty: '4', stockQty: '3' });
  clone.activatedStores.push('1/' + siteId);
  return { clone, siteId, seat };
}

test('building: stores expose owner, listing status, ask, stock and seat-level facilities', () => {
  const { clone, siteId } = withStore();
  const info = bld.inspectBuilding({ kind: 'store', id: '1/' + siteId }, doc, clone, { strategies, ens: { 1: 'alpha.utopia.eth' } });
  assert.equal(info.kind, 'STORE');
  assert.equal(info.status, 'ACTIVE');
  assert.deepEqual(info.owners.map((o) => [o.seat, o.strategy, o.ensName]), [['1', 'Producer', 'alpha.utopia.eth']]);
  const text = JSON.stringify(info.rows);
  assert.match(text, /Ask per GOODS/); assert.match(text, /Recorded sales/);
  assert.ok(info.rows.some(([l]) => /facilit/i.test(l)), 'owner facility counts are listed');
  assert.match(info.note, /not placed/i, 'facilities are seat-level, never given map positions');
  const site = bld.inspectBuilding({ kind: 'site', id: siteId }, doc, clone, { strategies, ens: {} });
  assert.equal(site.status, 'OCCUPIED'); assert.equal(site.owners.length, 1);
});

test('building: owners without a supplied ENS association show none; unactivated stores are pending', () => {
  const { clone, siteId } = withStore();
  assert.equal(bld.inspectBuilding({ kind: 'store', id: '1/' + siteId }, doc, clone, { strategies, ens: {} }).owners[0].ensName, null);
  clone.activatedStores.pop();
  assert.equal(bld.inspectBuilding({ kind: 'store', id: '1/' + siteId }, doc, clone, { strategies, ens: {} }).status, 'PENDING');
});

test('building: genuine hub lists the recorded online sellers; a bankrupt owner is never shown active', () => {
  const end = position('60');
  const hub = bld.inspectBuilding({ kind: 'hub', id: 'ONLINE' }, doc, end, { strategies, ens: {} });
  assert.equal(hub.kind, 'HUB');
  const sellers = end.seats.filter((s) => s.outlets.some((o) => o.outlet.channel === 'ONLINE'));
  assert.ok(sellers.length > 0);
  assert.equal(hub.owners.length, sellers.length);
  const { clone, siteId, seat } = withStore();
  seat.status = 'BANKRUPT';
  assert.equal(bld.inspectBuilding({ kind: 'store', id: '1/' + siteId }, doc, clone, { strategies, ens: {} }).status, 'CLOSED');
});

test('building: no selection yields nothing', () => {
  assert.equal(bld.inspectBuilding(null, doc, position('0'), { strategies, ens: {} }), null);
});
