import assert from 'node:assert/strict';
import { test } from 'node:test';
import { build } from 'esbuild';
import { readFile } from 'node:fs/promises';
async function bundle(path) {
  const b = await build({ entryPoints: [path], bundle: true, write: false, format: 'esm', platform: 'node' });
  return import('data:text/javascript;base64,' + Buffer.from(b.outputFiles[0].text).toString('base64'));
}
const world = await bundle('src/app/town/world.ts'), layout = await bundle('src/app/town/layout.ts');
const replay = JSON.parse(await readFile('../../fixtures/viewer/genuine/replay-0.json', 'utf8'));
test('72, 144, 256 and 512 worlds preserve all economic anchors without dense expansion allocation', () => {
  const original = JSON.stringify(replay), core = layout.buildMap(replay.initialState);
  for (const size of [72,144,256,512]) {
    const map = layout.buildMap(replay.initialState, { width:size,height:size });
    for (const field of ['homes','sites','people','hub','tiles','lots']) assert.deepEqual(map[field],core[field]);
    assert.equal(map.width,size); assert.equal(map.tiles.length,72*72);
  }
  assert.equal(JSON.stringify(replay),original);
});
test('chunk regeneration, changed chunk size and world expansion preserve parcel identity and footprint', () => {
  const config = {...world.defaultWorld,width:512,height:512};
  const a = world.generateChunk(6,6,config);
  assert.deepEqual(a,world.generateChunk(6,6,config));
  assert.deepEqual(a,world.generateChunk(6,6,{...config,width:144,height:144}));
  const larger = world.generateChunk(3,3,{...config,chunkSize:32});
  for (const parcel of a.parcels) {
    assert.deepEqual(larger.parcels.find(p=>p.id===parcel.id),parcel);
    for(let y=parcel.y-Math.floor(parcel.size/2);y<=parcel.y+Math.floor(parcel.size/2);y++)
      for(let x=parcel.x-Math.floor(parcel.size/2);x<=parcel.x+Math.floor(parcel.size/2);x++) {
        assert.equal(world.roadAt(x,y),false); assert.equal(world.isCore(x,y),false);
      }
  }
});
test('visible workload is independent of total world extent and arterial roads cross chunk seams', () => {
  const bounds={minX:90,minY:90,maxX:130,maxY:130};
  assert.deepEqual(world.visibleChunks(bounds,{...world.defaultWorld,width:144,height:144}),
    world.visibleChunks(bounds,{...world.defaultWorld,width:512,height:512}));
  for(let x=72;x<512;x++) assert.equal(world.roadAt(x,96),true);
  assert.throws(()=>world.validateWorld({...world.defaultWorld,width:0}));
});
