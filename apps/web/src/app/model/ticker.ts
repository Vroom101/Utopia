import { formatGc } from '../../replay/presentation.ts';
import type { ReplayEvent } from '../../replay/types.ts';

export type TickerCategory = 'market' | 'production' | 'retail' | 'charge' | 'shock' | 'bankruptcy' | 'build' | 'match';
export interface TickerRow { sequence: string; turn: string; type: string; category: TickerCategory; text: string; seat?: string }

/** Readable one-line summary generated only from recorded event fields. Noise events return null. */
export function describeEvent(event: ReplayEvent, seatLabel: (seat: string) => string = (s) => `Seat ${s}`): Omit<TickerRow, 'sequence' | 'turn' | 'type'> | null {
  const p = event.payload as Record<string, any>;
  const seat = p.seat as string | undefined;
  const who = seat !== undefined ? seatLabel(seat) : '';
  switch (event.type) {
    case 'SWAP_EXECUTED':
      return { category: 'market', seat, text: `${who} ${p.direction === 'buy' ? 'bought' : 'sold'} ${p.pool}: ${p.amountIn} in → ${p.amountOut} out` };
    case 'SHOCK_APPLIED':
      return { category: 'shock', text: `Supply shock ${p.direction}: ${p.realizedQty} RAW (reserve ${p.previousReserveQty} → ${p.newReserveQty})` };
    case 'JOB_STARTED':
      return { category: 'production', seat, text: `${who} started ${p.job.role} job: ${p.job.quantity} units, due Turn ${p.job.completionTurn}` };
    case 'JOB_COMPLETED':
      return { category: 'production', seat: p.job.owner, text: `${seatLabel(p.job.owner)} completed ${p.job.role} job #${p.job.id}: ${p.job.quantity} units` };
    case 'FACILITY_BUILT':
      return { category: 'build', seat, text: `${who} began building a ${p.role} facility` };
    case 'FACILITY_ACTIVATED':
      return { category: 'build', seat, text: `${who} ${p.role} facility is now active` };
    case 'SALES_CONFIGURED':
      return { category: 'retail', seat, text: `${who} opened ${p.outlet.channel === 'STORE' ? 'a physical store' : 'an online store'} at ${formatGc(p.askMgc)}` };
    case 'NPC_PURCHASED':
      return { category: 'retail', seat, text: `${who} sold ${p.qty} GOODS ${p.outlet.channel === 'STORE' ? 'in store' : 'online'} at ${formatGc(p.askMgc)}` };
    case 'CHARGES_APPLIED':
      return { category: 'charge', seat, text: `${who} charged upkeep ${formatGc(p.upkeepMgc)}` };
    case 'ACTION_REJECTED':
      return { category: 'market', seat, text: `${who} action rejected: ${p.code}` };
    case 'BANKRUPTCY':
      return { category: 'bankruptcy', seat, text: `${who} went bankrupt` };
    case 'MATCH_END':
      return { category: 'match', text: 'Match complete — final marks published' };
    default:
      return null;
  }
}

export function tickerEvents(events: ReplayEvent[], seatLabel?: (seat: string) => string): TickerRow[] {
  const rows: TickerRow[] = [];
  for (const event of events) {
    const d = describeEvent(event, seatLabel);
    if (d) rows.push({ sequence: event.sequence, turn: event.turn, type: event.type, ...d });
  }
  return rows;
}
