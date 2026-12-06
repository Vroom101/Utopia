import { planCity } from './masterplan.ts';
import { defaultWorld, validateWorld, expansionDistricts } from './world.ts';
import type { WorldConfig } from './world.ts';
import type { Point } from '../../replay/purchase-animation.ts';
import type { Cell, RetailReplay } from '../../replay/retail.ts';
export type BuildingKind = 'raw' | 'part' | 'factory' | 'warehouse' | 'store' | 'fulfilment' | 'tower' | 'office' | 'apartment' | 'civic' | 'townhouse' | 'hospital' | 'school' | 'museum' | 'campus' | 'parking' | 'mixeduse' | 'skyscraper' | 'rowhouse' | 'university';
export const CITY_SIZE = 72;
// Continuous display mapping reserves a central civic belt between economic rows 5 and 6.
const axis = (n: number, offset: number, gap: number) => offset + n * 3 + Math.max(0, Math.min(1, n - 5)) * gap;
const inverse = (n: number, offset: number, gap: number) => {
  const start = offset + 15;
  return n <= start ? (n - offset) / 3 : n < start + 3 + gap ? 5 + (n - start) / (3 + gap) : (n - offset - gap) / 3;
};
export const visualPoint = ({ x, y }: Point): Point => ({ x: axis(x, 12, 12), y: axis(y, 8, 24) });
export const economicPoint = ({ x, y }: Point): Point => ({ x: inverse(x, 12, 12), y: inverse(y, 8, 24) });
const anchor = ({ x, y }: Cell) => visualPoint({ x: Number(x), y: Number(y) });
export const seatColors = ['#d89b36', '#5295bc', '#62a374', '#df796e', '#a283b5', '#41a89c'] as const;
export const storeKey = (seat: string, site: string) => seat + '/' + site;
export const districts = [
  { id: 'northwest', name: 'Northwest', x: 20, y: 16 },
  { id: 'northeast', name: 'Northeast', x: 50, y: 16 },
  { id: 'industrial', name: 'Industrial', x: 17, y: 36 },
  { id: 'financial', name: 'Exchange plaza', x: 35, y: 36 },
  { id: 'logistics', name: 'Logistics', x: 54, y: 36 },
  { id: 'southwest', name: 'Southwest', x: 20, y: 57 },
  { id: 'southeast', name: 'Southeast', x: 50, y: 57 },
] as const;
export function buildMap({ town, customers }: RetailReplay['initialState'], options: Partial<WorldConfig> = {}) {
  const worldConfig = validateWorld({ ...defaultWorld, width: CITY_SIZE, height: CITY_SIZE, ...options });
  const { width, height } = worldConfig;
  const homes = town.homes.map((home) => ({ ...anchor(home), id: home.homeId, style: Number(home.homeId) }));
  const sites = town.retailSites.map((site) => ({ ...anchor(site), id: site.siteId }));
  const hub = anchor(town.onlineHub);
  const plan = planCity(homes, sites, hub);
  const scenery = plan.lots.filter(lot => !lot.economic);
  const tiles = plan.tiles;
  const residents = new Map<string, number>();
  const people = customers.map((customer) => {
    const home = homes.find(({ id }) => id === customer.homeId)!;
    const index = residents.get(home.id) ?? 0;
    residents.set(home.id, index + 1);
    return { id: customer.customerId, outfit: Number(customer.customerId) % 12,
      x: home.x + 0.35 + (index % 4) * 0.13 + Math.floor(index / 4) * 0.07,
      y: home.y + 0.83 - (index % 4) * 0.13 + Math.floor(index / 4) * 0.07 };
  });
  return { width, height, worldConfig, homes, sites, hub, scenery, tiles, people,
    districts: [...districts, ...expansionDistricts(worldConfig)], lots: plan.lots, landUse: plan.landUse };
}
export type TownMap = ReturnType<typeof buildMap>;
