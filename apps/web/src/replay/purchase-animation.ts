import { isPurchase } from './retail.ts';
import type { Cell, Customer, TownLayout } from './retail.ts';
import type { ReplayEvent, Seat } from './types.ts';

export interface Point { x: number; y: number }
export interface PurchaseFrame {
  sequence: string;
  kind: 'walk' | 'van';
  seat: Seat;
  customerId: string;
  route: readonly Point[];
  progress: number;
}
interface Clock {
  now(): number;
  request(callback: (time: number) => void): number;
  cancel(handle: number): void;
}

const point = ({ x, y }: Cell) => ({ x: Number(x), y: Number(y) });
const routeBetween = (a: Cell, b: Cell) => [point(a), { x: Number(b.x), y: Number(a.y) }, point(b)];
export const PURCHASE_DURATION_MS = 950;

export class PurchaseAnimation {
  private seen = new Set<string>();
  private generation = 0;
  private handle: number | undefined;

  constructor(
    privateTown: TownLayout, customers: readonly Customer[], clock: Clock,
    publish: (frame: PurchaseFrame | null) => void,
  ) {
    this.town = privateTown;
    this.customers = customers;
    this.clock = clock;
    this.publish = publish;
  }
  private town: TownLayout;
  private customers: readonly Customer[];
  private clock: Clock;
  private publish: (frame: PurchaseFrame | null) => void;

  start(event: ReplayEvent) {
    if (!isPurchase(event) || this.seen.has(event.sequence)) return;
    const { fulfilment, outlet, seat, customerId } = event.payload;
    const customer = this.customers.find((entry) => entry.customerId === customerId);
    const home = this.town.homes.find((entry) => entry.homeId === customer?.homeId);
    const site = outlet.channel === 'STORE' && this.town.retailSites.find((entry) => entry.siteId === outlet.siteId);
    const route = fulfilment ? routeBetween(fulfilment.origin, fulfilment.destination)
      : home && site && routeBetween(home, site);
    if (!route) return;
    this.stop();
    this.seen.add(event.sequence);
    const kind = fulfilment ? 'van' : 'walk';
    const generation = this.generation;
    const began = this.clock.now();
    const frame = { sequence: event.sequence, kind, seat, customerId, route } as const;
    this.publish({ ...frame, progress: 0 });
    const tick = (time: number) => {
      if (generation !== this.generation) return;
      const progress = Math.min(1, Math.max(0, (time - began) / PURCHASE_DURATION_MS));
      this.publish({ ...frame, progress });
      if (progress < 1) this.handle = this.clock.request(tick);
      else {
        this.handle = undefined;
        this.publish(null);
      }
    };
    this.handle = this.clock.request(tick);
  }

  seek() {
    this.stop();
    this.seen.clear();
  }

  private stop() {
    this.generation++;
    if (this.handle !== undefined) this.clock.cancel(this.handle);
    this.handle = undefined;
    this.publish(null);
  }
}
