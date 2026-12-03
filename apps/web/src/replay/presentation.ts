import type { RetailPosition } from './retail-position.ts';
import type { Ownership } from './retail.ts';

export function matchStandings(position: RetailPosition, ownership: Ownership[]) {
  const marks = position.finalMarks;
  if (marks === null) return [];
  const ranked = marks.filter((mark) => ownership[Number(mark.seat)]?.kind === '0')
    .sort((a, b) => {
      const diff = BigInt(b.profitMgc) - BigInt(a.profitMgc);
      return diff > 0n ? 1 : diff < 0n ? -1 : Number(a.seat) - Number(b.seat);
    });
  let rank = 0;
  const rows = ranked.map((mark, index) => {
    const tiedWithPrevious = ranked[index - 1]?.profitMgc === mark.profitMgc;
    if (!tiedWithPrevious) rank = index + 1;
    return { ...mark, rank, shared: tiedWithPrevious || ranked[index + 1]?.profitMgc === mark.profitMgc };
  });
  const references = marks.filter((mark) => ownership[Number(mark.seat)]?.kind === '1');
  return [...rows, ...references.map((mark) => ({ ...mark, rank: null, shared: false }))];
}

const wholeGc = new Intl.NumberFormat('en-US');

export function formatGc(mgc: string): string {
  const signed = BigInt(mgc);
  const absolute = signed < 0n ? -signed : signed;
  const fraction = String(absolute % 1000n).padStart(3, '0').replace(/0+$/, '');
  return (signed < 0n ? '-' : '') + wholeGc.format(absolute / 1000n) + (fraction ? '.' + fraction : '') + ' GC';
}

export function inventoryRows(inventory: Record<import('./types.ts').Resource, string>) {
  return (['RAW', 'PART', 'GOODS'] as const).map((resource) => [resource, inventory[resource]] as const);
}

interface ToolRow {
  event: import('./types.ts').ReplayEvent;
  tool: string;
  args: unknown;
  outcome?: string;
  detail?: string;
  attemptsUsed?: string;
}

export function toolRows(position: RetailPosition, seat: string) {
  const rows = position.recordedTools.filter((event) => event.payload.seat === seat);
  const outcomes = new Map(rows.filter(({ type }) =>
    type === 'ACTION_ACCEPTED' || type === 'ACTION_REJECTED' || type === 'INTENT_DISCARDED')
    .map((event) => [event.turn + '/' + event.payload.intentIndex, event]));
  return rows.flatMap<ToolRow>((event) => {
    const p = event.payload;
    switch (event.type) {
      case 'INTENT_COLLECTED': {
        const outcome = outcomes.get(event.turn + '/' + p.intentIndex);
        return [{ event, tool: p.intent.type as string, args: p.intent as unknown, outcome: outcome?.type,
          detail: outcome?.payload.code ?? outcome?.payload.reason, attemptsUsed: p.attemptsUsed as string }];
      }
      case 'INFO_REQUESTED':
      case 'INFO_RESPONDED':
        return [{ event, tool: p.tool as string, args: p.result as unknown, outcome: event.type,
          detail: undefined, attemptsUsed: p.attemptsUsed as string | undefined }];
      default:
        return [];
    }
  });
}
