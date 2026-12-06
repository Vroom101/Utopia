import type { RetailReplay } from '../../replay/retail.ts';
import { standings } from './match-summary.ts';

/**
 * Head-to-head comparison of two Seats inside ONE recorded six-Seat Match. Every figure is read from that Match's events.
 * It is not a separately executed duel: both Agents played the same shared economy alongside four other Seats.
 */
export interface SeatRecord {
  seat: string; strategy: string; kind: 'PARTICIPANT' | 'BASELINE'; rank: number; tied: boolean;
  profitMgc: bigint; finalMarkMgc: bigint; cashMgc: bigint; salvageMgc: bigint;
  revenueMgc: bigint; unitsSold: bigint; swaps: number; facilities: number; stores: number; jobs: number; actions: number; chargesMgc: bigint;
}
export interface Metric { key: keyof SeatRecord; label: string; unit: 'gc' | 'count' | 'rank'; better: 'higher' | 'lower' | 'none' }
export const METRICS: readonly Metric[] = [
  { key: 'rank', label: 'Final rank', unit: 'rank', better: 'lower' },
  { key: 'profitMgc', label: 'Marked profit', unit: 'gc', better: 'higher' },
  { key: 'finalMarkMgc', label: 'Final mark', unit: 'gc', better: 'higher' },
  { key: 'revenueMgc', label: 'Customer revenue', unit: 'gc', better: 'higher' },
  { key: 'unitsSold', label: 'Units sold', unit: 'count', better: 'higher' },
  { key: 'chargesMgc', label: 'Holding and upkeep charges', unit: 'gc', better: 'lower' },
  { key: 'swaps', label: 'Market swaps', unit: 'count', better: 'none' },
  { key: 'facilities', label: 'Facilities activated', unit: 'count', better: 'none' },
  { key: 'stores', label: 'Stores activated', unit: 'count', better: 'none' },
  { key: 'jobs', label: 'Production jobs', unit: 'count', better: 'none' },
  { key: 'actions', label: 'Accepted actions', unit: 'count', better: 'none' },
];

const big = (value: unknown) => { try { return BigInt(String(value ?? '0')); } catch { return 0n; } };

export function seatRecords(doc: Pick<RetailReplay, 'events' | 'seatOwnership'>, names?: ReadonlyMap<string, string>): Map<string, SeatRecord> {
  const rows = standings(doc, names);
  const records = new Map<string, SeatRecord>(rows.map((row) => [row.seat, {
    seat: row.seat, strategy: row.strategy, kind: row.kind, rank: row.rank, tied: row.tied,
    profitMgc: big(row.profitMgc), finalMarkMgc: big(row.finalMarkMgc), cashMgc: big(row.cashMgc), salvageMgc: big(row.salvageMgc),
    revenueMgc: 0n, unitsSold: 0n, swaps: 0, facilities: 0, stores: 0, jobs: 0, actions: 0, chargesMgc: 0n,
  }]));
  for (const event of doc.events) {
    const p = event.payload as Record<string, unknown> & { seat?: string };
    const record = p.seat === undefined ? undefined : records.get(String(p.seat));
    if (!record) continue;
    switch (event.type) {
      case 'NPC_PURCHASED': record.revenueMgc += big(p.askMgc) * big(p.qty); record.unitsSold += big(p.qty); break;
      case 'SWAP_EXECUTED': record.swaps++; break;
      case 'FACILITY_ACTIVATED': record.facilities++; break;
      case 'RETAIL_STORE_ACTIVATED': record.stores++; break;
      case 'JOB_STARTED': record.jobs++; break;
      case 'ACTION_ACCEPTED': record.actions++; break;
      case 'CHARGES_APPLIED': record.chargesMgc += big(p.holdingMgc) + big(p.storeUpkeepMgc) + big(p.upkeepMgc); break;
    }
  }
  return records;
}

export type Edge = 'A' | 'B' | 'EVEN' | 'NONE';
export interface Comparison {
  a: SeatRecord; b: SeatRecord;
  /** Who finished ahead in the Match's own ranking (equal marked profit shares a rank). */
  ahead: Edge;
  rows: { metric: Metric; a: SeatRecord[keyof SeatRecord]; b: SeatRecord[keyof SeatRecord]; edge: Edge }[];
}

export function compareSeats(records: ReadonlyMap<string, SeatRecord>, seatA: string, seatB: string): Comparison | null {
  const a = records.get(seatA), b = records.get(seatB);
  if (!a || !b || seatA === seatB) return null;
  const rows = METRICS.map((metric) => {
    const x = a[metric.key], y = b[metric.key];
    let edge: Edge = 'NONE';
    if (metric.better !== 'none' && (typeof x === 'number' || typeof x === 'bigint') && (typeof y === 'number' || typeof y === 'bigint')) {
      edge = x === y ? 'EVEN' : (x > y) === (metric.better === 'higher') ? 'A' : 'B';
    }
    return { metric, a: x, b: y, edge };
  });
  return { a, b, ahead: a.rank === b.rank ? 'EVEN' : a.rank < b.rank ? 'A' : 'B', rows };
}
