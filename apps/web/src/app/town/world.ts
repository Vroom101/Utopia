import templates from './DISTRICT_REGISTRY.json';
import type { BuildingKind } from './layout.ts';

export interface WorldConfig { width: number; height: number; chunkSize: number; seed: number }
export const defaultWorld: WorldConfig = { width: 144, height: 144, chunkSize: 16, seed: 20261206 };
export function worldFromSearch(search: string): WorldConfig {
  const value = new URLSearchParams(search).get('world');
  return value === null ? defaultWorld : validateWorld({ ...defaultWorld, width: Number(value), height: Number(value) });
}
export interface WorldParcel { id: string; x: number; y: number; size: number; kind: BuildingKind; style: number; districtId: string; decorative: true; tint: number }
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
  return templates[(Math.floor(x / 32) + Math.floor(y / 32) * 3) % templates.length]!;
}
export function isCore(x: number, y: number) { return x >= 0 && y >= 0 && x < 72 && y < 72; }
export function roadAt(x: number, y: number) {
  // Continuous arterial lattice, plus connectors into the core's perimeter.
  return x % 16 < 2 || y % 16 < 2 || (x >= 69 && x <= 72) || (y >= 69 && y <= 72);
}
export function generateChunk(cx: number, cy: number, config: WorldConfig) {
  const { chunkSize: side, seed } = config;
  const tiles: { x: number; y: number; road: boolean; tree: boolean }[] = [];
  const parcels: WorldParcel[] = [];
  for (let y = cy * side; y < Math.min(config.height, (cy + 1) * side); y++) {
    for (let x = cx * side; x < Math.min(config.width, (cx + 1) * side); x++) {
      if (x < 0 || y < 0 || isCore(x, y)) continue;
      const road = roadAt(x, y), district = districtAt(x, y);
      tiles.push({ x, y, road, tree: !road && district.id === 'park' && hash(x, y, seed) % 7 === 0 });
      // Parcel ownership follows a global 8-tile lattice, independent of chunks.
      if (x % 6 !== 3 || y % 6 !== 3 || x < 76 && y < 76) continue;
      const value = hash(x, y, seed);
      if (!district.kinds.length || value % 100 >= district.density * 100) continue;
      const size = district.size;
      let fits = true;
      for (let py = y - Math.floor(size / 2); py <= y + Math.floor(size / 2); py++)
        for (let px = x - Math.floor(size / 2); px <= x + Math.floor(size / 2); px++)
          if (isCore(px, py) || roadAt(px, py) || px >= config.width || py >= config.height) fits = false;
      if (fits) parcels.push({ id: `decor:${seed}:${x}:${y}`, x, y, size, kind: district.kinds[value % district.kinds.length] as BuildingKind,
        style: value % 32, districtId: `${district.id}:${Math.floor(x / 32)}:${Math.floor(y / 32)}`, decorative: true, tint: district.palette });
    }
  }
  return { id: `${cx},${cy}`, tiles, parcels };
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
