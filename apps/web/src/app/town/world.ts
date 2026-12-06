import templates from './DISTRICT_REGISTRY.json';
import type { BuildingKind } from './layout.ts';

export interface WorldConfig { width: number; height: number; chunkSize: number; seed: number }
export const defaultWorld: WorldConfig = { width: 144, height: 144, chunkSize: 16, seed: 20261206 };
export function worldFromSearch(search: string): WorldConfig {
  const value = new URLSearchParams(search).get('world');
  return value === null ? defaultWorld : validateWorld({ ...defaultWorld, width: Number(value), height: Number(value) });
}
export interface WorldParcel { id: string; x: number; y: number; size: number; kind: BuildingKind; style: number; districtId: string; decorative: true; tint: number }
export interface WorldPark { id: string; x: number; y: number; size: number; districtId: string }
type DistrictTemplate = { id: string; name: string; kinds: string[]; density: number; size: number; palette: number };
const districtTemplates = templates as DistrictTemplate[];
export function validateWorld(config: WorldConfig) {
  if (![config.width, config.height, config.chunkSize, config.seed].every(Number.isSafeInteger) ||
      config.width < 72 || config.height < 72 || config.chunkSize < 8 || config.chunkSize > 32) throw new Error('Invalid visual world configuration.');
  return config;
}
const hash = (x: number, y: number, seed: number) => {
  let n = Math.imul(x + seed, 374761393) ^ Math.imul(y, 668265263);
  n = Math.imul(n ^ (n >>> 13), 1274126177); return (n ^ (n >>> 16)) >>> 0;
};
export function districtAt(x: number, y: number) {
  // District selection is coordinate-based: enlarging bounds never changes it.
  return districtTemplates[(Math.floor(x / 32) + Math.floor(y / 32) * 3) % districtTemplates.length]!;
}
export function isCore(x: number, y: number) { return x >= 0 && y >= 0 && x < 72 && y < 72; }
const local = (value: number) => ((value % 32) + 32) % 32;
export function roadAt(x: number, y: number) {
  // Every district has a continuous arterial frame. Its secondary hierarchy
  // changes by district while remaining a pure world-coordinate function.
  const lx = local(x), ly = local(y), id = districtAt(x, y).id;
  if (lx <= 1 || lx >= 30 || ly <= 1 || ly >= 30 || x >= 69 && x <= 72 || y >= 69 && y <= 72) return true;
  if (id === 'residential') return lx === 10 || lx === 11 || ly === 20 || ly === 21;
  if (id === 'commercial') return ly === 10 || ly === 11 || lx === 20 || lx === 21;
  if (id === 'corporate') return lx === 14 || lx === 15 || ly === 14 || ly === 15;
  if (id === 'raw' || id === 'manufacturing' || id === 'logistics') return lx === 12 || lx === 13 || ly === 22 || ly === 23;
  if (id === 'civic') return lx === 15 || lx === 16 || ly === 15 || ly === 16;
  return false;
}
export function residentialParkAt(x: number, y: number) {
  const district = districtAt(x, y), lx = local(x), ly = local(y);
  return district.id === 'residential' && lx >= 12 && lx <= 20 && ly >= 12 && ly <= 20;
}
function districtCenters(x0: number, y0: number, district: DistrictTemplate) {
  const positions: [number, number][] = district.id === 'commercial' ? [[5, 5], [13, 5], [21, 5], [26, 5], [5, 13], [13, 13], [21, 13], [26, 13], [5, 25], [13, 25], [21, 25], [26, 25]]
    : district.id === 'raw' || district.id === 'manufacturing' || district.id === 'logistics' ? [[5, 5], [13, 5], [21, 5], [26, 5], [5, 13], [21, 13], [5, 25], [13, 25], [21, 25], [26, 25]]
      : [[5, 5], [13, 5], [21, 5], [26, 5], [5, 13], [13, 13], [21, 13], [26, 13], [5, 25], [13, 25], [21, 25], [26, 25]];
  return positions.map(([x, y]) => ({ x: x0 + x, y: y0 + y }));
}
function clusterOffsets(district: DistrictTemplate): [number, number][] {
  if (district.id === 'raw' || district.id === 'manufacturing' || district.id === 'logistics') return [[0, 0], [4, 0], [-4, 0], [0, 4], [0, -4], [4, 4], [-4, 4]];
  if (district.id === 'corporate' || district.id === 'civic') return [[0, 0], [4, 0], [-4, 0], [0, 4], [0, -4], [4, 4], [-4, -4]];
  if (district.id === 'commercial') return [[0, 0], [4, 0], [-4, 0], [0, 4], [0, -4], [4, 4], [-4, -4], [4, -4], [-4, 4]];
  return [[0, 0], [4, 0], [-4, 0], [0, 4], [0, -4], [4, 4], [-4, -4], [4, -4], [-4, 4]];
}
export function generateChunk(cx: number, cy: number, config: WorldConfig) {
  const { chunkSize: side, seed } = config;
  const tiles: { x: number; y: number; road: boolean; tree: boolean; park: boolean; variant: number }[] = [];
  const parcels: WorldParcel[] = [];
  const parks: WorldPark[] = [];
  for (let y = cy * side; y < Math.min(config.height, (cy + 1) * side); y++) {
    for (let x = cx * side; x < Math.min(config.width, (cx + 1) * side); x++) {
      if (x < 0 || y < 0 || isCore(x, y)) continue;
      const road = roadAt(x, y), district = districtAt(x, y);
      const grove = hash(Math.floor(x / 3), Math.floor(y / 3), seed);
      const park = district.id === 'park' || residentialParkAt(x, y);
      tiles.push({ x, y, road, park, tree: !road && ((park && grove % 5 < 4) ||
        (district.id === 'residential' && grove % 29 === 0)), variant: grove % 5 });
      const regionX = Math.floor(x / 32) * 32, regionY = Math.floor(y / 32) * 32;
      if (park && local(x) === 16 && local(y) === 16 && !parks.some(item => item.x === x && item.y === y)) {
        parks.push({ id: `park:${seed}:${regionX}:${regionY}`, x, y, size: 16, districtId: `residential:${regionX}:${regionY}` });
      }
      // Parcel centers come from the district's block pattern, independent of
      // chunk boundaries. This makes clusters and shopping streets stable.
      const centers = districtCenters(regionX, regionY, district);
      const cluster = clusterOffsets(district).map(([dx, dy], index) => ({ x: x - dx, y: y - dy, index }))
        .find(candidate => centers.some(center => center.x === candidate.x && center.y === candidate.y));
      if (isCore(x, y) || !cluster || residentialParkAt(x, y)) continue;
      const value = hash(x, y, seed), centerValue = hash(cluster.x, cluster.y, seed);
      if (!district.kinds.length || value % 100 >= district.density * 100) continue;
      // A block has a primary building and smaller supporting structures. The
      // offsets keep the same cluster when chunks unload and reload.
      const size = cluster.index === 0 ? district.size : Math.max(2, district.size - 3);
      let fits = true;
      for (let py = y - Math.floor(size / 2); py <= y + Math.floor(size / 2); py++)
        for (let px = x - Math.floor(size / 2); px <= x + Math.floor(size / 2); px++)
          if (isCore(px, py) || roadAt(px, py) || px >= config.width || py >= config.height) fits = false;
      if (fits) parcels.push({ id: `decor:${seed}:${x}:${y}`, x, y, size, kind: district.kinds[(centerValue + cluster.index) % district.kinds.length] as BuildingKind,
        style: value % 32, districtId: `${district.id}:${Math.floor(x / 32)}:${Math.floor(y / 32)}`, decorative: true, tint: district.palette });
    }
  }
  return { id: `${cx},${cy}`, tiles, parcels, parks };
}
export function visibleChunks(bounds: { minX: number; minY: number; maxX: number; maxY: number }, config: WorldConfig) {
  const chunks: [number, number][] = [], side = config.chunkSize;
  for (let y = Math.max(0, Math.floor(bounds.minY / side)); y <= Math.min(Math.ceil(config.height / side) - 1, Math.floor(bounds.maxY / side)); y++)
    for (let x = Math.max(0, Math.floor(bounds.minX / side)); x <= Math.min(Math.ceil(config.width / side) - 1, Math.floor(bounds.maxX / side)); x++) chunks.push([x, y]);
  return chunks;
}
export function expansionDistricts(config: WorldConfig) {
  const result = [];
  for (let y = 16; y < config.height; y += 32) for (let x = 16; x < config.width; x += 32) {
    if (isCore(x, y)) continue;
    const template = districtAt(x, y);
    result.push({ id: `district:${x}:${y}`, name: `${template.name} · ${x}/${y}`, x, y });
  }
  return result;
}
