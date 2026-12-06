import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { build } from 'esbuild';
const bundle = await build({ entryPoints: ['src/app/town/layout.ts'], bundle: true, write: false, format: 'esm', platform: 'node' });
const api = await import('data:text/javascript;base64,' + Buffer.from(bundle.outputFiles[0].text).toString('base64'));
const replay = JSON.parse(await readFile('../../fixtures/viewer/genuine/replay-0.json', 'utf8'));
const key = ({ x, y }) => `${x},${y}`;
test('visual city preserves economic identities, positions and replay input', () => {
  const before = JSON.stringify(replay.initialState);
  const map = api.buildMap(replay.initialState);
  assert.equal(map.width, 72); assert.equal(map.height, 72);
  assert.equal(map.homes.length, 24); assert.equal(map.sites.length, 12); assert.equal(map.people.length, 96);
  for (const [index, home] of map.homes.entries()) {
    const source = replay.initialState.town.homes[index];
    assert.equal(home.id, source.homeId);
    assert.deepEqual(api.economicPoint(home), { x: Number(source.x), y: Number(source.y) });
  }
  for (const n of [0, 4.5, 5, 5.25, 5.75, 6, 11]) {
    const point = { x: n, y: n };
    assert.deepEqual(api.economicPoint(api.visualPoint(point)), point);
  }
  assert.equal(JSON.stringify(replay.initialState), before);
  assert.deepEqual(api.buildMap(replay.initialState), map);
});
test('streets form one connected network and avoid economic building footprints', () => {
  const map = api.buildMap(replay.initialState);
  const roads = new Set(map.tiles.filter(t => t.terrain === 'road').map(key));
  const queue = [map.tiles.find(t => t.terrain === 'road')];
  const seen = new Set([key(queue[0])]);
  for (let head = 0; head < queue.length; head++) {
    const { x, y } = queue[head];
    for (const n of [{ x: x + 1, y }, { x: x - 1, y }, { x, y: y + 1 }, { x, y: y - 1 }]) {
      if (roads.has(key(n)) && !seen.has(key(n))) { seen.add(key(n)); queue.push(n); }
    }
  }
  assert.equal(seen.size, roads.size);
  for (const entity of [...map.homes, ...map.sites, map.hub, ...map.scenery]) {
    assert.ok(!roads.has(key(entity)), `road under building ${key(entity)}`);
  }
});

test('masterplan parcels never overlap and land-use accounting covers the entire visual map', () => {
  const map = api.buildMap(replay.initialState);
  const occupied = new Set();
  const roads = new Set(map.tiles.filter(t => t.terrain === 'road').map(key));
  for (const lot of map.lots) {
    for (let y = lot.y - Math.floor(lot.size/2); y < lot.y - Math.floor(lot.size/2) + lot.size; y++) {
      for (let x = lot.x - Math.floor(lot.size/2); x < lot.x - Math.floor(lot.size/2) + lot.size; x++) {
        const id = key({ x, y });
        assert.ok(!occupied.has(id), `overlapping parcels at ${id}`);
        assert.ok(!roads.has(id), `street inside parcel at ${id}`);
        occupied.add(id);
      }
    }
    if (lot.kind === 'tower') assert.ok(lot.x >= 24 && lot.x <= 46 && lot.y >= 29 && lot.y <= 43, 'skyscrapers belong downtown');
  }
  assert.equal(map.lots.filter(lot => lot.economic).length, 37);
  assert.equal(Object.values(map.landUse).reduce((n, use) => n + use.tiles, 0), 72 * 72);
  assert.equal(map.landUse.lots.tiles, occupied.size);
  assert.ok(map.landUse.lots.percent >= 40 && map.landUse.lots.percent <= 55);
  assert.ok(map.landUse.landscape.percent < 20, 'empty green space must not dominate the city');
});

test('native coverage replay retains all economic anchors and road clearance', async () => {
  const coverage = JSON.parse(await readFile('../../fixtures/viewer/genuine_coverage_G01/replay-0.json', 'utf8'));
  const map = api.buildMap(coverage.initialState);
  for (const site of coverage.initialState.town.retailSites) {
    const displayed = map.sites.find(p => p.id === site.siteId);
    assert.deepEqual(api.economicPoint(displayed), { x: Number(site.x), y: Number(site.y) });
  }
  assert.equal(map.homes.length, 24); assert.equal(map.people.length, 96);
  const roads = new Set(map.tiles.filter(t => t.terrain === 'road').map(key));
  for (const lot of map.lots) assert.ok(!roads.has(key(lot)));
});
