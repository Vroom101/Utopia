import { build } from 'esbuild';
import { readFile } from 'node:fs/promises';
const bundle = await build({ entryPoints: ['src/app/town/layout.ts'], bundle: true, write: false, format: 'esm', platform: 'node' });
const { buildMap } = await import('data:text/javascript;base64,' + Buffer.from(bundle.outputFiles[0].text).toString('base64'));
const source = process.argv[2] ?? '../../fixtures/viewer/genuine/replay-0.json';
const doc = JSON.parse(await readFile(source, 'utf8'));
const map = buildMap(doc.initialState);
const visibleLots = map.lots.filter(lot => !lot.id.startsWith('site:'));
const initialFootprintTiles = visibleLots.reduce((sum, lot) => sum + ((lot.economic ? 2.7 : lot.size - 0.2) * 0.94) ** 2, 0);
console.log(JSON.stringify({ source, landUse: map.landUse, lotCount: map.lots.length,
  initialBuildingGroundFootprint: { tiles: Number(initialFootprintTiles.toFixed(1)), percent: Number((initialFootprintTiles / 5184 * 100).toFixed(1)), method: 'Declared ground footprints at genesis; excludes empty commercial sites. Not opaque-pixel coverage.' },
  sceneryByType: Object.fromEntries([...new Set(map.scenery.map(p=>p.kind))].map(k=>[k,map.scenery.filter(p=>p.kind===k).length])) }, null, 2));
