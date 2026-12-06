import { isPurchase, OUTPUT } from './retail.ts';
import type { Outlet, OutletKey, Purchase, RetailReplay, RetailSeat, FinalMark } from './retail.ts';
import { ReplayError } from './types.ts';
import type { ReplayEvent, Resource, Role } from './types.ts';

export const outletId = (outlet: OutletKey) => outlet.channel === 'STORE' ? outlet.siteId : 'ONLINE';
const clone = structuredClone;
const add = (a: string, b: string | bigint) => String(BigInt(a) + BigInt(b));
const subtract = (a: string, b: string) => {
  const value = BigInt(a) - BigInt(b);
  if (value < 0n) throw new ReplayError('INVALID_REPLAY', 'An event overdraws its recorded balance or stock.');
  return String(value);
};

function need<T>(value: T | undefined, description: string): T {
  if (value === undefined) throw new ReplayError('INVALID_REPLAY', `Unknown ${description} in replay.`);
  return value;
}

export function retailPosition(replay: RetailReplay, turn: string, through?: string) {
  const events = replay.events.filter((event) => Number(event.turn) <= Number(turn));
  if (through !== undefined) {
    const index = events.findIndex((event) => event.sequence === through && event.turn === turn);
    if (index < 0) throw new ReplayError('INVALID_TURN', 'Position is outside the selected Turn.');
    events.length = index + 1;
  }
  const initial = replay.initialState;
  const seats: RetailSeat[] = initial.seats.map((s, index) => ({
    ...clone(s), seatId: replay.seatOwnership[index]!.seatId,
  }));
  const customers = clone(initial.customers);
  const activatedStores = new Set<string>();
  const wallets = new Map(customers.map((c) => [c.customerId, c]));
  const reservations = clone(initial.outletReservations);
  const pools = clone(initial.pools);
  const sinks = clone(initial.sinks);
  let nextJobId = initial.nextJobId;
  let finalMarks: FinalMark[] | null = null;
  const sales: Purchase[] = [];
  const recordedTools: ReplayEvent[] = [];
  let demand = new Map<string, string>();
  let regime: string | null = null;
  const seat = (id: string) => need(seats[Number(id)], 'Seat');
  const listing = (merchant: RetailSeat, key: OutletKey) =>
    need(merchant.outlets.find((row) => outletId(row.outlet) === outletId(key)), 'outlet');
  const reservationIndex = (seat: string, outlet: OutletKey) =>
    reservations.findIndex((row) => row.seat === seat && outletId(row.outlet) === outletId(outlet));
  const consumeReservation = (seat: string, outlet: OutletKey, qty: string) => {
    const index = reservationIndex(seat, outlet);
    const reserved = need(reservations[index], 'reservation');
    reserved.qty = subtract(reserved.qty, qty);
    if (reserved.qty === '0') reservations.splice(index, 1);
  };
  const moveCash = (endpoint: Record<string, any>, delta: bigint) => {
    const change = (amount: string) => delta < 0n ? subtract(amount, String(-delta)) : add(amount, delta);
    switch (endpoint.kind) {
      case 'NPC_WALLET': {
        const customer = need(wallets.get(endpoint.customerId), 'customer');
        customer.walletMgc = change(customer.walletMgc);
        break;
      }
      case 'POOL': {
        const pool = need(pools[endpoint.pool], 'pool');
        pool.reserveMgc = change(pool.reserveMgc);
        break;
      }
      default:
        if (Object.hasOwn(sinks, endpoint.kind)) sinks[endpoint.kind] = change(sinks[endpoint.kind]!);
    }
  };

  for (const event of events) {
    const p = event.payload;
    switch (event.type) {
      case 'LEDGER_TRANSFER':
        moveCash(p.from, -BigInt(p.amountMgc));
        moveCash(p.to, BigInt(p.amountMgc));
        break;
      case 'SWAP_EXECUTED': {
        pools[p.pool] = clone(p.newReserves);
        const inventory = seat(p.seat).inventory;
        const resource = p.pool as Resource;
        inventory[resource] = p.direction === 'buy'
          ? add(inventory[resource], p.amountOut) : subtract(inventory[resource], p.amountIn);
        break;
      }
      case 'SHOCK_APPLIED':
        need(pools.RAW, 'RAW pool').reserveQty = p.newReserveQty;
        break;
      case 'FACILITY_BUILT': {
        const counts = seat(p.seat).pendingFacilities;
        const role = p.role as Role;
        counts[role] = add(counts[role], 1n);
        break;
      }
      case 'FACILITY_ACTIVATED': {
        const s = seat(p.seat);
        const role = p.role as Role;
        s.pendingFacilities[role] = subtract(s.pendingFacilities[role], '1');
        s.activeFacilities[role] = add(s.activeFacilities[role], 1n);
        break;
      }
      case 'JOB_STARTED': {
        const s = seat(p.seat);
        s.jobs.push(clone(p.job));
        for (const [resource, qty] of Object.entries<string>(p.job.inputsConsumed)) {
          const r = resource as Resource;
          s.inventory[r] = subtract(s.inventory[r], qty);
        }
        nextJobId = add(p.job.id, 1n);
        break;
      }
      case 'JOB_COMPLETED': {
        const s = seat(p.job.owner);
        s.jobs = s.jobs.filter((job) => job.id !== p.job.id);
        const out = OUTPUT[p.job.role as Role];
        s.inventory[out] = add(s.inventory[out], p.job.quantity);
        if (out === 'GOODS') s.warehouseGoodsQty = add(s.warehouseGoodsQty, p.job.quantity);
        break;
      }
      case 'RETAIL_STORE_BUILT':
        seat(p.seat).outlets.push({
          outlet: { channel: 'STORE', siteId: p.siteId }, activationTurn: p.activationTurn,
          askMgc: p.askMgc, stockTargetQty: p.stockTargetQty, stockQty: '0',
        });
        break;
      case 'RETAIL_STORE_ACTIVATED':
        listing(seat(p.seat), { channel: 'STORE', siteId: p.siteId });
        activatedStores.add(p.seat + '/' + p.siteId);
        break;
      case 'SALES_CONFIGURED': {
        const s = seat(p.seat);
        let o: Outlet | undefined = s.outlets.find((row) => outletId(row.outlet) === outletId(p.outlet));
        if (!o && p.outlet.channel === 'ONLINE') {
          o = { outlet: { channel: 'ONLINE' }, activationTurn: event.turn, askMgc: p.askMgc,
            stockTargetQty: p.stockTargetQty, stockQty: '0' };
          s.outlets.push(o);
        }
        const target = need(o, 'configured outlet');
        target.askMgc = p.askMgc;
        target.stockTargetQty = p.stockTargetQty;
        break;
      }
      case 'OUTLET_STOCK_MOVED': {
        const s = seat(p.seat);
        const o = listing(s, p.outlet);
        const toWarehouse = p.direction === 'TO_WAREHOUSE';
        o.stockQty = toWarehouse ? subtract(o.stockQty, p.qty) : add(o.stockQty, p.qty);
        s.warehouseGoodsQty = toWarehouse ? add(s.warehouseGoodsQty, p.qty) : subtract(s.warehouseGoodsQty, p.qty);
        break;
      }
      case 'OUTLET_STOCK_RESERVED': {
        const o = listing(seat(p.seat), p.outlet);
        if (reservationIndex(p.seat, p.outlet) !== -1 || BigInt(p.qty) > BigInt(o.stockQty)) {
          throw new ReplayError('INVALID_REPLAY', 'Reservation exceeds available outlet stock.');
        }
        reservations.push(clone({ seat: p.seat, outlet: p.outlet, qty: p.qty, askMgc: p.askMgc }));
        break;
      }
      case 'OUTLET_RESERVATION_RELEASED':
        consumeReservation(p.seat, p.outlet, p.qty);
        break;
      case 'NPC_PURCHASED': {
        if (!isPurchase(event)) break;
        const sale = event.payload;
        const s = seat(sale.seat);
        const o = listing(s, sale.outlet);
        consumeReservation(sale.seat, sale.outlet, sale.qty);
        o.stockQty = subtract(o.stockQty, sale.qty);
        s.inventory.GOODS = subtract(s.inventory.GOODS, sale.qty);
        const customer = need(wallets.get(sale.customerId), 'customer');
        customer.purchaseSequences.push(event.sequence);
        const assigned = need(demand.get(sale.customerId), 'demand allocation');
        demand.set(sale.customerId, subtract(assigned, sale.qty));
        sales.push(event);
        break;
      }
      case 'REGIME_UPDATED':
        regime = p.regime;
        break;
      case 'NPC_DEMAND_DRAWN':
        demand = new Map(p.allocations.map((row: { customerId: string; assignedQty: string }) => [row.customerId, row.assignedQty]));
        break;
      case 'INTENT_COLLECTED':
      case 'INTENT_DISCARDED':
      case 'ACTION_ACCEPTED':
      case 'ACTION_REJECTED':
      case 'INFO_REQUESTED':
      case 'INFO_RESPONDED':
        recordedTools.push(event);
        break;
      case 'RESOURCE_DESTROYED': {
        const s = seat(p.seat);
        const resource = p.resource as Resource;
        if (p.reason === 'BANKRUPTCY_INVENTORY') {
          s.inventory[resource] = subtract(s.inventory[resource], p.qty);
          if (resource === 'GOODS') {
            s.warehouseGoodsQty = '0';
            for (const o of s.outlets) o.stockQty = '0';
          }
        } else {
          const index = s.jobs.findIndex((job) => OUTPUT[job.role as Role] === resource && job.quantity === p.qty);
          if (index >= 0) s.jobs.splice(index, 1);
        }
        break;
      }
      case 'RUNTIME_FAILURE': {
        const s = seat(p.seat);
        if (s.status === 'ACTIVE') s.status = 'INACTIVE';
        break;
      }
      case 'BANKRUPTCY': {
        const s = seat(p.seat);
        s.activeFacilities = { Producer: '0', Manufacturer: '0', Trader: '0' };
        s.pendingFacilities = { Producer: '0', Manufacturer: '0', Trader: '0' };
        s.jobs = [];
        s.outlets = [];
        s.status = 'BANKRUPT';
        break;
      }
      case 'MATCH_END':
        finalMarks = clone(p.finalMarks);
        break;
    }
  }

  const last = Number(events.at(-1)?.sequence ?? '0');
  for (const row of replay.financialUpdates) {
    if (Number(row.sequence) > last) break;
    const s = seat(row.seat);
    s.cashMgc = row.cashMgc;
    s.attemptsUsed = row.attemptsUsed;
  }
  return {
    turn, attempt: replay.matchManifest.attempt, events: events.slice(), sales: sales.slice(), seats,
    customers, reservations, pools, sinks, nextJobId, finalMarks, demand: Object.fromEntries(demand), regime, recordedTools: recordedTools.slice(), activatedStores: [...activatedStores],
  };
}
export type RetailPosition = ReturnType<typeof retailPosition>;
