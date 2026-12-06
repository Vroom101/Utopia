import type { Point } from '../../replay/purchase-animation.ts';
import type { BuildingKind } from './layout.ts';

export type LandUse = 'lots' | 'access' | 'landscape' | 'yards';
export type UrbanTile = Point & {
  terrain: 'grass' | 'road' | 'pavement' | 'plaza' | 'yard' | 'parking';
  landUse: LandUse; variant: number; tree: boolean; boulevard: boolean;
};
export type UrbanLot = Point & { id: string; kind: BuildingKind; style: number; size: number; economic: boolean };
export const cityKey = ({ x, y }: Point) => `${x},${y}`;
const neighbours = ({ x, y }: Point) => [{ x: x + 1, y }, { x: x - 1, y }, { x, y: y + 1 }, { x, y: y - 1 }];

/** A presentation-only parcel plan; it never allocates economic entities. */
export function planCity(homes: (Point & { id: string })[], sites: (Point & { id: string })[], hub: Point) {
  const size = 72;
  const lots: UrbanLot[] = [];
  const occupied = new Set<string>();
  const roads = new Set<string>();
  const boulevards = new Set<string>();
  function cells(p: Point, side: number) {
    const result: Point[] = [];
    const lowX = p.x - Math.floor(side / 2), lowY = p.y - Math.floor(side / 2);
    for (let y = lowY; y < lowY + side; y++) for (let x = lowX; x < lowX + side; x++) result.push({ x, y });
    return result;
  }
  function addLot(lot: UrbanLot) {
    lots.push(lot); cells(lot, lot.size).forEach(p => occupied.add(cityKey(p)));
  }
  homes.forEach((p, i) => addLot({ ...p, id: `home:${p.id}`, kind: 'apartment', style: i, size: 3, economic: true }));
  sites.forEach((p, i) => addLot({ ...p, id: `site:${p.id}`, kind: 'store', style: i, size: 3, economic: true }));
  addLot({ ...hub, id: 'hub', kind: 'fulfilment', style: 0, size: 3, economic: true });
  // A larger civic parcel anchors downtown. There are no economic cells in this belt.
  addLot({ x: 39, y: 36, id: 'exchange', kind: 'civic', style: 0, size: 5, economic: false });
  function street(start: Point, end: Point, boulevard = false) {
    const queue = [start], previous = new Map<string, Point | null>([[cityKey(start), null]]);
    for (let head = 0; head < queue.length; head++) {
      const p = queue[head]!;
      if (cityKey(p) === cityKey(end)) {
        let cursor: Point | null = p;
        while (cursor) {
          roads.add(cityKey(cursor)); if (boulevard) boulevards.add(cityKey(cursor));
          cursor = previous.get(cityKey(cursor)) ?? null;
        }
        return;
      }
      const ordered = neighbours(p).sort((a, b) => Math.abs(a.x - end.x) + Math.abs(a.y - end.y) - Math.abs(b.x - end.x) - Math.abs(b.y - end.y));
      for (const n of ordered) if (n.x >= 2 && n.y >= 2 && n.x <= 69 && n.y <= 69 && !occupied.has(cityKey(n)) && !previous.has(cityKey(n))) {
        previous.set(cityKey(n), p); queue.push(n);
      }
    }
    throw new Error('Cannot connect presentation street');
  }
  // A perimeter, two civic boulevards and distinct local block lengths. Short
  // streets join the boulevards rather than repeating a full-map lattice.
  for (const y of [2, 27, 28, 44, 69]) street({ x: 2, y }, { x: 69, y }, y === 27 || y === 28);
  for (const x of [2, 33, 34, 69]) street({ x, y: 2 }, { x, y: 69 }, x === 33 || x === 34);
  for (const y of [14, 57]) street({ x: 2, y }, { x: 69, y });
  for (const x of [10, 23, 47, 61]) {
    street({ x, y: 2 }, { x, y: 27 });
    street({ x, y: 44 }, { x, y: 69 });
  }
  street({ x: 17, y: 28 }, { x: 17, y: 44 });
  street({ x: 54, y: 28 }, { x: 54, y: 44 });
  const access = new Set(roads);
  // Curbs and sidewalks are part of each street's tile cross-section. A full
  // extra tile on both sides would turn most of the city into oversized roads.
  function park({ x, y }: Point) {
    return x < 2 || y < 2 || x > 69 || y > 69 ||
      x >= 25 && x <= 31 && y >= 16 && y <= 24 ||
      x >= 36 && x <= 44 && y >= 47 && y <= 55 ||
      x >= 5 && x <= 8 && y >= 17 && y <= 25 ||
      x >= 63 && x <= 67 && y >= 47 && y <= 55;
  }
  function serviceYard({ x, y }: Point) {
    return y >= 31 && y <= 41 && (x >= 5 && x <= 11 || x >= 58 && x <= 66) ||
      x >= 5 && x <= 8 && y >= 47 && y <= 54 || x >= 63 && x <= 67 && y >= 17 && y <= 24;
  }
  function kindFor(p: Point): BuildingKind {
    if (p.y > 29 && p.y < 43) return p.x < 24 ? (p.y < 36 ? 'factory' : 'warehouse')
      : p.x > 46 ? (p.y < 36 ? 'fulfilment' : 'warehouse') : 'tower';
    if (p.x > 24 && p.x < 45 && (p.y > 22 && p.y < 47)) return 'office';
    // Lower commercial frontages face the two neighbourhood avenues.
    if (Math.abs(p.y - 14) < 5 || Math.abs(p.y - 57) < 5) return 'store';
    return 'apartment';
  }
  // Parcel subdivision fills blocks with contiguous lots and defined courtyards.
  // Large lots are allocated first, followed by smaller frontage infill.
  for (const side of [5, 4, 3]) for (let y = 4; y <= 67; y++) for (let x = 4; x <= 67; x++) {
    const p = { x, y }, footprint = cells(p, side);
    const kind = kindFor(p);
    if (kind === 'tower' && side < 4 || kind === 'apartment' && side > 4 || kind === 'store' && side > 3) continue;
    if (footprint.some(c => c.x < 3 || c.y < 3 || c.x > 68 || c.y > 68 || occupied.has(cityKey(c)) || access.has(cityKey(c)) || park(c) || serviceYard(c))) continue;
    // Preserve a pedestrian connection to a road; larger rear plots form courtyards.
    const style = Math.floor(x / 3) + Math.floor(y / 3) * 7;
    addLot({ ...p, id: `scenery:${x}:${y}`, kind, style, size: side, economic: false });
  }
  const tiles: UrbanTile[] = [];
  const counts: Record<LandUse, number> = { lots: 0, access: 0, landscape: 0, yards: 0 };
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
    const p = { x, y }, id = cityKey(p);
    const isLot = occupied.has(id), isPark = park(p);
    const isAccess = access.has(id) || !isLot && !isPark && neighbours(p).some(n => roads.has(cityKey(n)));
    const industrial = y > 29 && y < 43 && (x < 24 || x > 46) || serviceYard(p);
    const landUse: LandUse = isLot ? 'lots' : isAccess ? 'access' : isPark ? 'landscape' : 'yards';
    const terrain = roads.has(id) ? 'road' : isLot || isAccess ? 'pavement' : isPark ? 'grass'
      : industrial ? (y % 5 < 2 ? 'parking' : 'yard') : 'plaza';
    // Trees follow park paths and avenue edges, rather than random grass tiles.
    const tree = !isLot && !roads.has(id) && !industrial &&
      (isPark && x % 3 === 0 && y % 3 === 0 || isAccess && (x + y) % 6 === 0);
    counts[landUse]++;
    tiles.push({ ...p, terrain, landUse, variant: (x * 17 + y * 31) % 101, tree, boulevard: boulevards.has(id) });
  }
  return { lots, tiles, landUse: Object.fromEntries(Object.entries(counts).map(([name, count]) => [name, { tiles: count, percent: Number((count / (size * size) * 100).toFixed(1)) }])) as Record<LandUse, { tiles: number; percent: number }> };
}
