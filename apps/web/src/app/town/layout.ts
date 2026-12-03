import type { Point } from '../../replay/purchase-animation.ts';
import type { Cell, RetailReplay } from '../../replay/retail.ts';

export type BuildingKind = 'raw' | 'part' | 'factory' | 'warehouse' | 'store' | 'fulfilment' | 'tower';
type Tile = Point & { terrain: 'water' | 'grass' | 'road' | 'field' | 'park' | 'rail'; variant: number; tree: boolean };
const inset = 3;
export const visualPoint = ({ x, y }: Point): Point => ({ x: x + inset, y: y + inset });
const anchor = ({ x, y }: Cell) => visualPoint({ x: Number(x), y: Number(y) });
export const seatColors = ['#d89b36', '#5295bc', '#62a374', '#df796e', '#a283b5', '#41a89c'] as const;
export const storeKey = (seat: string, site: string) => seat + '/' + site;
const tileKey = ({ x, y }: Point) => x + ',' + y;

export function buildMap({ town, customers }: RetailReplay['initialState']) {
  const width = Number(town.width) + 2 * inset;
  const height = Number(town.height) + 2 * inset;
  const homes = town.homes.map((home) => ({ ...anchor(home), id: home.homeId, style: Number(home.homeId) }));
  const sites = town.retailSites.map((site) => ({ ...anchor(site), id: site.siteId }));
  const hub = anchor(town.onlineHub);
  // A separate, display-only layer extends the recorded town. It has no selectable lots or residents.
  const scenery: (Point & { kind: BuildingKind; style: number })[] = [
    { x: 2, y: 3, kind: 'tower', style: 1 }, { x: 2, y: 5, kind: 'tower', style: 2 },
    { x: 3, y: 2, kind: 'tower', style: 2 }, { x: 5, y: 2, kind: 'tower', style: 0 },
    { x: 6, y: 1, kind: 'tower', style: 1 }, { x: 8, y: 2, kind: 'tower', style: 3 },
    { x: 12, y: 2, kind: 'warehouse', style: 1 }, { x: 15, y: 2, kind: 'factory', style: 0 },
    { x: 16, y: 3, kind: 'part', style: 2 }, { x: 16, y: 5, kind: 'raw', style: 0 },
    { x: 16, y: 7, kind: 'warehouse', style: 1 }, { x: 3, y: 15, kind: 'warehouse', style: 2 },
    { x: 5, y: 15, kind: 'factory', style: 2 }, { x: 6, y: 16, kind: 'part', style: 1 },
    { x: 15, y: 14, kind: 'tower', style: 1 }, { x: 16, y: 13, kind: 'tower', style: 0 },
  ];
  const fixed = new Set([...homes, ...sites, hub, ...scenery].map(tileKey));
  const tiles: Tile[] = [];
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (x + y < 2 || x + y > width + height - 5) continue;
      const variant = (x * 29 + y * 41 + x * y * 7) % 101;
      const point = { x, y };
      const occupied = fixed.has(tileKey(point));
      const border = x === 0 || y === 0 || x === width - 1 || y === height - 1;
      const rail = y === 16 || x === 17 && y > 7;
      const road = x === 1 || y === 1 || x === 10 || y === 7 || y === 14 || x === 15;
      const park = x < 4 && y > 8 || x > 10 && y > 12;
      const terrain = occupied ? 'grass' : rail ? 'rail' : border ? 'water' : road ? 'road'
        : park ? 'park' : x > 12 && y < 5 ? 'field' : 'grass';
      tiles.push({ ...point, variant, terrain, tree: !occupied && (terrain === 'park' && variant % 3 !== 0
        || terrain === 'grass' && variant % 5 === 0) });
    }
  }
  const residents = new Map<string, number>();
  const people = customers.map((customer) => {
    const home = homes.find(({ id }) => id === customer.homeId)!;
    const index = residents.get(home.id) ?? 0;
    residents.set(home.id, index + 1);
    const row = Math.floor(index / 4);
    return {
      id: customer.customerId, outfit: Number(customer.customerId) % 12,
      x: home.x + 0.35 + (index % 4) * 0.13 + row * 0.07,
      y: home.y + 0.83 - (index % 4) * 0.13 + row * 0.07,
    };
  });
  return { width, height, homes, sites, hub, scenery, tiles, people };
}
export type TownMap = ReturnType<typeof buildMap>;
