import type { RetailPosition } from './retail-position.ts';
import type { Purchase } from './retail.ts';
import type { ReplayEvent } from './types.ts';

export interface PositionIndex {
  channelGrossBySeat: Record<string, bigint>;
  receiptsBySeat: Map<string, bigint>;
  expensesBySeat: Map<string, bigint>;
  swapsBySeat: Map<string, number>;
  salesByCustomer: Map<string, Purchase[]>;
  marketEvents: ReplayEvent[];
  swapCount: number;
  shockCount: number;
}
const indexCache = new WeakMap<RetailPosition, PositionIndex>();

export function getPositionIndex(position: RetailPosition): PositionIndex {
  const cached = indexCache.get(position);
  if (cached) return cached;

  const channelGrossBySeat: Record<string, bigint> = {};
  const receiptsBySeat = new Map<string, bigint>();
  const expensesBySeat = new Map<string, bigint>();
  const swapsBySeat = new Map<string, number>();
  const salesByCustomer = new Map<string, Purchase[]>();
  const marketEvents: ReplayEvent[] = [];
  let swapCount = 0;
  let shockCount = 0;

  for (const sale of position.sales) {
    const grossTransfer = position.events[Number(sale.payload.grossTransferSequence) - 1];
    if (grossTransfer) {
      const seat = sale.payload.seat;
      channelGrossBySeat[seat] = (channelGrossBySeat[seat] ?? 0n) + BigInt(grossTransfer.payload.amountMgc);
    }
    const list = salesByCustomer.get(sale.payload.customerId);
    if (list) list.push(sale);
    else salesByCustomer.set(sale.payload.customerId, [sale]);
  }

  for (const event of position.events) {
    const p = event.payload;
    if (event.type === 'LEDGER_TRANSFER') {
      const amount = BigInt(p.amountMgc);
      if (p.to.kind === 'AGENT' && p.to.seat !== undefined) {
        receiptsBySeat.set(p.to.seat, (receiptsBySeat.get(p.to.seat) ?? 0n) + amount);
      }
      if (p.from.kind === 'AGENT' && p.from.seat !== undefined) {
        expensesBySeat.set(p.from.seat, (expensesBySeat.get(p.from.seat) ?? 0n) + amount);
      }
    } else if (event.type === 'SWAP_EXECUTED') {
      swapCount++;
      swapsBySeat.set(p.seat, (swapsBySeat.get(p.seat) ?? 0) + 1);
      marketEvents.push(event);
    } else if (event.type === 'SHOCK_APPLIED') {
      shockCount++;
      marketEvents.push(event);
    }
  }

  const index: PositionIndex = {
    channelGrossBySeat,
    receiptsBySeat,
    expensesBySeat,
    swapsBySeat,
    salesByCustomer,
    marketEvents,
    swapCount,
    shockCount,
  };
  indexCache.set(position, index);
  return index;
}
