import type { ReplayEvent } from '../../replay/types.ts';
import type { TxInfo } from './qual2.ts';

export type PoolName = 'RAW' | 'PART';
export interface PoolPoint { sequence: string; turn: string; kind: 'swap' | 'shock'; reserveMgc: string | null; reserveQty: string }

/** Reserve history exactly as recorded. A recorded shock changes RAW quantity only; its cash reserve is not restated. */
export function poolHistory(events: ReplayEvent[], pool: PoolName): PoolPoint[] {
  const points: PoolPoint[] = [];
  for (const event of events) {
    const p = event.payload as Record<string, any>;
    if (event.type === 'SWAP_EXECUTED' && p.pool === pool) {
      points.push({ sequence: event.sequence, turn: event.turn, kind: 'swap',
        reserveMgc: p.newReserves.reserveMgc, reserveQty: p.newReserves.reserveQty });
    } else if (event.type === 'SHOCK_APPLIED' && pool === 'RAW') {
      points.push({ sequence: event.sequence, turn: event.turn, kind: 'shock',
        reserveMgc: points.at(-1)?.reserveMgc ?? null, reserveQty: p.newReserveQty });
    }
  }
  return points;
}

export interface TradeRow {
  sequence: string; turn: string; seat: string; pool: PoolName; direction: string;
  amountIn: string; amountOut: string;
  /** Recorded Engine settlement. No chain reference exists in a native replay, so none is invented. */
  transactionReference: string | null;
  settlement: 'ENGINE_RECORDED' | 'CHAIN_RECORDED_LOCAL';
  ordinal: string | null;
}
export function tradeRows(events: ReplayEvent[], tx?: Map<string, TxInfo>): TradeRow[] {
  return events.filter((event) => event.type === 'SWAP_EXECUTED').map((event) => {
    const p = event.payload as Record<string, any>;
    return { sequence: event.sequence, turn: event.turn, seat: p.seat, pool: p.pool, direction: p.direction,
      amountIn: p.amountIn, amountOut: p.amountOut, transactionReference: tx?.get(event.sequence)?.txHash ?? null,
      settlement: tx?.has(event.sequence) ? 'CHAIN_RECORDED_LOCAL' as const : 'ENGINE_RECORDED' as const,
      ordinal: tx?.get(event.sequence)?.ordinal ?? null };
  });
}

export interface ShockRow { sequence: string; turn: string; direction: string; realizedQty: string; previousQty: string; newQty: string; transactionReference: string | null }
export function shockRows(events: ReplayEvent[], tx?: Map<string, TxInfo>): ShockRow[] {
  return events.filter((event) => event.type === 'SHOCK_APPLIED').map((event) => {
    const p = event.payload as Record<string, any>;
    return { sequence: event.sequence, turn: event.turn, direction: p.direction, realizedQty: p.realizedQty,
      previousQty: p.previousReserveQty, newQty: p.newReserveQty, transactionReference: tx?.get(event.sequence)?.txHash ?? null };
  });
}
