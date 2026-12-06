import type { FinalMark, RetailReplay } from '../../replay/retail.ts';

export const PLAYBACK_SPEEDS = [0.5, 1, 2, 4] as const;

export interface MatchSummary {
  seats: number; turns: number; events: number; swaps: number; shocks: number;
  observations: number; purchases: number; bankruptcies: number;
}
export function summarizeMatch(doc: Pick<RetailReplay, 'events' | 'initialState'>): MatchSummary {
  const count = (type: string) => doc.events.filter((event) => event.type === type).length;
  return {
    seats: doc.initialState.seats.length,
    turns: doc.events.reduce((max, event) => Math.max(max, Number(event.turn)), 0),
    events: doc.events.length,
    swaps: count('SWAP_EXECUTED'),
    shocks: count('SHOCK_APPLIED'),
    observations: count('OBSERVATION_ISSUED'),
    purchases: count('NPC_PURCHASED'),
    bankruptcies: count('BANKRUPTCY'),
  };
}

export interface RankedMark extends FinalMark { rank: number; tied: boolean }
/** Competition ranking by recorded profit: equal profit shares a rank; Seat order never breaks a tie. */
export function rankMarks(marks: FinalMark[]): RankedMark[] {
  const sorted = [...marks].sort((a, b) => {
    const d = BigInt(b.profitMgc) - BigInt(a.profitMgc);
    return d > 0n ? 1 : d < 0n ? -1 : Number(a.seat) - Number(b.seat);
  });
  return sorted.map((mark) => {
    const first = sorted.findIndex((other) => BigInt(other.profitMgc) === BigInt(mark.profitMgc));
    const tied = sorted.filter((other) => BigInt(other.profitMgc) === BigInt(mark.profitMgc)).length > 1;
    return { ...mark, rank: first + 1, tied };
  });
}

export interface StandingRow extends RankedMark {
  kind: 'PARTICIPANT' | 'BASELINE';
  strategy: string;
  participantId: string;
  artifactSha256: string | null;
}
export function standings(doc: Pick<RetailReplay, 'events' | 'seatOwnership'>, names?: ReadonlyMap<string, string>): StandingRow[] {
  const end = doc.events.at(-1);
  if (end?.type !== 'MATCH_END') return [];
  return rankMarks(end.payload.finalMarks as FinalMark[]).map((row) => {
    const owner = doc.seatOwnership[Number(row.seat)] as
      { kind: string; baselineId?: string; participantId: string; artifactSha256?: string } | undefined;
    const baseline = owner?.kind === '1';
    return {
      ...row,
      kind: baseline ? 'BASELINE' : 'PARTICIPANT',
      strategy: names?.get(row.seat) ?? (baseline ? owner?.baselineId ?? 'Baseline' : `Participant ${owner?.participantId ?? '?'}`),
      participantId: owner?.participantId ?? 'unknown',
      artifactSha256: owner?.artifactSha256 ?? null,
    };
  });
}
