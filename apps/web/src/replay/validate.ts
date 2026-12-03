import { ReplayError, SEATS } from './types.ts';
import type { ReplayDocument } from './types.ts';
import { replayShape } from './schema.ts';

const isSeat = (v: unknown) => typeof v === 'string' && (SEATS as readonly string[]).includes(v);
const DECIMAL = /^(0|[1-9][0-9]*)$/;

/** Every Seat reference an event payload can carry. */
function seatRefs(payload: Record<string, any>): unknown[] {
  const refs: unknown[] = [];
  if ('seat' in payload) refs.push(payload.seat);
  if (payload.job && typeof payload.job === 'object' && 'owner' in payload.job) refs.push(payload.job.owner);
  for (const end of [payload.from, payload.to]) if (end && end.kind === 'AGENT') refs.push(end.seat);
  if (Array.isArray(payload.finalMarks)) for (const mark of payload.finalMarks) refs.push(mark?.seat);
  return refs;
}

/** Validate the frozen shape and cross-check the data the viewer uses to project each Turn. */
export function validateReplay(input: unknown): asserts input is ReplayDocument {
  const doc = input as Partial<ReplayDocument> | null;
  if (
    !doc || typeof doc !== 'object' || !Array.isArray(doc.events) || !doc.initialState ||
    !Array.isArray(doc.initialState.seats) || !Array.isArray(doc.financialUpdates)
  ) {
    throw new ReplayError('INVALID_REPLAY', 'Replay must carry initialState, events and financialUpdates.');
  }
  let previousTurn = 0;
  for (const event of doc.events) {
    if (!event || typeof event.payload !== 'object' || event.payload === null
      || typeof event.turn !== 'string' || !DECIMAL.test(event.turn)
      || typeof event.sequence !== 'string' || !DECIMAL.test(event.sequence)) {
      throw new ReplayError('INVALID_REPLAY', 'Event needs decimal-string turn and sequence and an object payload.');
    }
    for (const ref of seatRefs(event.payload)) {
      if (!isSeat(ref)) {
        throw new ReplayError('UNKNOWN_SEAT', `Event ${event.sequence} names Seat ${JSON.stringify(ref)}, outside the Seat enum 0..5.`);
      }
    }
    const turn = Number(event.turn);
    if (turn < previousTurn) {
      throw new ReplayError('NON_MONOTONIC_TURN', `Event ${event.sequence} has Turn ${turn}, lower than the preceding Turn ${previousTurn}.`);
    }
    previousTurn = turn;
  }
  if (!replayShape(input)) {
    const issue = replayShape.errors?.[0];
    throw new ReplayError('INVALID_REPLAY', `${issue?.instancePath || 'Replay'} ${issue?.message ?? 'fails the schema'}.`);
  }
  const replay = input as ReplayDocument;
  const { initialState, matchManifest, seatOwnership, events } = replay;
  for (let index = 0; index < events.length; index++) {
    if (events[index]!.sequence !== String(index + 1)) {
      throw new ReplayError('REPLAY_EVENT_ORDER', `Expected event sequence ${index + 1}.`);
    }
  }
  if (events[0]!.type !== 'MATCH_START' || events[0]!.payload.genesisStateSha256 !== matchManifest.genesisStateSha256
    || initialState.tierId !== matchManifest.tierId || initialState.priorityBaseSeat !== matchManifest.priorityBaseSeat) {
    throw new ReplayError('REPLAY_GENESIS_MISMATCH', 'Genesis, the Match manifest and MATCH_START disagree.');
  }
  if (seatOwnership.some((row, index) => !sameSeat(row, matchManifest.seats[index], index))) {
    throw new ReplayError('REPLAY_OWNERSHIP_MISMATCH', 'Seat ownership differs from the Match manifest.');
  }
  validateFinancialUpdates(replay);
}

export function sameSeat(row: unknown, expected: unknown, index: number): boolean {
  // The schema gives both arguments the same closed, flat seatMapping shape.
  const actual = row as Record<string, string>;
  const mapping = expected as Record<string, string>;
  const keys = Object.keys(actual);
  return actual.seatId === String(index) && keys.length === Object.keys(mapping).length
    && keys.every(key => actual[key] === mapping[key]);
}

export function validateFinancialUpdates(replay: ReplayDocument): void {
  const cash = replay.initialState.seats.map(seat => BigInt(seat.cashMgc));
  const attempts = replay.initialState.seats.map(seat => seat.attemptsUsed);
  const updates = new Map<string, ReplayDocument['financialUpdates'][number]>();
  const mismatch = (sequence: string, seat: string): never => {
    throw new ReplayError('REPLAY_FINANCIAL_MISMATCH', `Financial update at event ${sequence}, Seat ${seat} disagrees with the trace.`);
  };
  let lastSequence = 0n;
  for (const row of replay.financialUpdates) {
    const key = `${row.sequence}/${row.seat}`;
    const sequence = BigInt(row.sequence);
    if (sequence < lastSequence || updates.has(key)) mismatch(row.sequence, row.seat);
    lastSequence = sequence;
    updates.set(key, row);
  }
  for (const { sequence, type, payload } of replay.events) {
    const touched = new Set<string>();
    if (type === 'LEDGER_TRANSFER') {
      for (const [endpoint, sign] of [[payload.from, -1n], [payload.to, 1n]] as const) {
        if (endpoint.kind !== 'AGENT') continue;
        const seat = Number(endpoint.seat);
        cash[seat] = cash[seat]! + sign * BigInt(payload.amountMgc);
        touched.add(endpoint.seat);
      }
    }
    if (type === 'INTENT_COLLECTED' || type === 'INFO_RESPONDED') {
      attempts[Number(payload.seat)] = payload.attemptsUsed;
      touched.add(payload.seat);
    }
    for (const seat of touched) {
      const key = `${sequence}/${seat}`;
      const row = updates.get(key);
      if (row?.cashMgc !== cash[Number(seat)]!.toString() || row.attemptsUsed !== attempts[Number(seat)]) {
        mismatch(sequence, seat);
      }
      updates.delete(key);
    }
  }
  for (const row of updates.values()) mismatch(row.sequence, row.seat);
}
