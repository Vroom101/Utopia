import { matchingVerifierReport, validateRetailReplay } from './retail.ts';
import { retailPosition } from './retail-position.ts';
import type { RetailPosition } from './retail-position.ts';
import type { RetailReplay } from './retail.ts';
import { ReplayError } from './types.ts';
import type { ReplayDocument, ReplayEvent, Resource, Role, SeatSnapshot, Snapshot } from './types.ts';
import { validateReplay } from './validate.ts';

// The viewer applies recorded payloads only. Additions and subtractions below mirror recorded
// quantities; no price, fee, swap or settlement is ever computed here.
const OUTPUT: Record<Role, Resource> = { Producer: 'RAW', Manufacturer: 'PART', Trader: 'GOODS' };
const SINKS = ['FEE', 'FACILITY', 'RECIPE', 'SEIZURE'];
const MAX_CACHED_POSITIONS = 48;
const add = (a: string, b: string) => (BigInt(a) + BigInt(b)).toString();
const sub = (a: string, b: string) => (BigInt(a) - BigInt(b)).toString();
const clone = <T>(v: T): T => structuredClone(v);
const zeroFacilities = (): Record<Role, string> => ({ Producer: '0', Manufacturer: '0', Trader: '0' });

function applyEvent(state: Snapshot, event: ReplayEvent): void {
  const p = event.payload;
  const seat = (id: string): SeatSnapshot => state.seats[Number(id)]!;
  switch (event.type) {
    case 'LEDGER_TRANSFER': {
      // Agent endpoints are already in the financial rows; only NPC and sink endpoints apply.
      if (p.from.kind === 'NPC') state.npcTreasuryMgc = sub(state.npcTreasuryMgc, p.amountMgc);
      if (p.to.kind === 'NPC') state.npcTreasuryMgc = add(state.npcTreasuryMgc, p.amountMgc);
      if (SINKS.includes(p.to.kind)) state.sinks[p.to.kind] = add(state.sinks[p.to.kind] ?? '0', p.amountMgc);
      break;
    }
    case 'SWAP_EXECUTED': {
      state.pools[p.pool] = clone(p.newReserves);
      const inv = seat(p.seat).inventory;
      const r = p.pool as Resource;
      inv[r] = p.direction === 'buy' ? add(inv[r], p.amountOut) : sub(inv[r], p.amountIn);
      break;
    }
    case 'FACILITY_BUILT': {
      const f = seat(p.seat).pendingFacilities;
      f[p.role as Role] = add(f[p.role as Role], '1');
      break;
    }
    case 'FACILITY_ACTIVATED': {
      const s = seat(p.seat);
      s.pendingFacilities[p.role as Role] = sub(s.pendingFacilities[p.role as Role], '1');
      s.activeFacilities[p.role as Role] = add(s.activeFacilities[p.role as Role], '1');
      break;
    }
    case 'JOB_STARTED': {
      const s = seat(p.seat);
      s.jobs.push(clone(p.job));
      for (const r of Object.keys(p.job.inputsConsumed) as Resource[]) s.inventory[r] = sub(s.inventory[r], p.job.inputsConsumed[r]);
      state.nextJobId = add(p.job.id, '1');
      break;
    }
    case 'JOB_COMPLETED': {
      const s = seat(p.job.owner);
      s.jobs = s.jobs.filter((j) => j.id !== p.job.id);
      const out = OUTPUT[p.job.role as Role];
      s.inventory[out] = add(s.inventory[out], p.job.quantity);
      break;
    }
    case 'SHOCK_APPLIED': {
      state.pools.RAW = { reserveQty: p.newReserveQty, reserveMgc: state.pools.RAW!.reserveMgc };
      state.shocks.push({ sequence: event.sequence, turn: event.turn, ...p });
      break;
    }
    case 'GOODS_FILLED': {
      const s = seat(p.seat);
      s.inventory.GOODS = sub(s.inventory.GOODS, p.qty);
      state.sales.push({ sequence: event.sequence, turn: event.turn, ...p });
      break;
    }
    case 'BANKRUPTCY': {
      const s = seat(p.seat);
      s.status = 'BANKRUPT';
      s.activeFacilities = zeroFacilities();
      s.pendingFacilities = zeroFacilities();
      s.jobs = [];
      break;
    }
    case 'RESOURCE_DESTROYED': {
      const s = seat(p.seat);
      s.inventory[p.resource as Resource] = sub(s.inventory[p.resource as Resource], p.qty);
      break;
    }
    case 'MATCH_END':
      state.finalMarks = clone(p.finalMarks);
      break;
    default:
      break; // observational events carry no projected state
  }
}

export class ReplayPlayer {
  private replay: ReplayDocument | null = null;

  private retail: RetailReplay | null = null;

  private retailCache = new Map<string, RetailPosition>();

  loadRetail(input: unknown, verifierResponse?: unknown): RetailReplay {
    validateRetailReplay(input);
    const replay = verifierResponse === undefined ? input
      : { ...input, verification: matchingVerifierReport(verifierResponse, input.verification) };
    const finalPosition = retailPosition(replay, '60');
    this.retail = clone(replay);
    this.retailCache.clear();
    this.retailCache.set('60:', finalPosition);
    return this.retail;
  }

  seekRetail(turn: string, through?: string): RetailPosition {
    if (!this.retail) throw new ReplayError('INVALID_REPLAY', 'No retail replay loaded.');
    if (!/^(0|[1-9][0-9]?)$/.test(turn) || Number(turn) > 60) {
      throw new ReplayError('INVALID_TURN', 'Turn must be a decimal string from 0 to 60.');
    }
    const key = `${turn}:${through ?? ''}`;
    const cached = this.retailCache.get(key);
    if (cached) {
      // Refresh LRU recency.
      this.retailCache.delete(key);
      this.retailCache.set(key, cached);
      return cached;
    }
    const position = retailPosition(this.retail, turn, through);
    if (this.retailCache.size >= MAX_CACHED_POSITIONS) {
      const oldest = this.retailCache.keys().next().value;
      if (oldest !== undefined) this.retailCache.delete(oldest);
    }
    this.retailCache.set(key, position);
    return position;
  }

  /** Validates and replaces the loaded Match; the previous Match survives a failed load. */
  load(input: unknown): void {
    validateReplay(input);
    this.replay = clone(input);
  }

  /** Pure function of the loaded replay and `turn`; independent of earlier seeks. */
  seek(turn: string): Snapshot {
    const replay = this.replay;
    if (!replay) throw new ReplayError('INVALID_REPLAY', 'No replay loaded.');
    if (!/^(0|[1-9][0-9]?)$/.test(turn) || Number(turn) > 60) {
      throw new ReplayError('INVALID_TURN', `Turn must be a decimal string from "0" to "60", got ${JSON.stringify(turn)}.`);
    }
    const limit = Number(turn);
    const init = replay.initialState;
    const state: Snapshot = {
      pools: clone(init.pools),
      npcTreasuryMgc: init.npcTreasuryMgc,
      sinks: { FEE: '0', FACILITY: '0', RECIPE: '0', SEIZURE: '0' },
      nextJobId: init.nextJobId,
      sales: [],
      shocks: [],
      finalMarks: null,
      seats: init.seats.map((s, i): SeatSnapshot => ({
        seatId: String(i) as SeatSnapshot['seatId'],
        cashMgc: s.cashMgc,
        attemptsUsed: s.attemptsUsed,
        status: s.status,
        activeFacilities: clone(s.activeFacilities),
        pendingFacilities: clone(s.pendingFacilities),
        inventory: clone(s.inventory),
        jobs: clone(s.jobs),
      })),
      schemaVersion: replay.schemaVersion,
      seatOwnership: clone(replay.seatOwnership),
      verification: clone(replay.verification),
      calibrationReportSha256: replay.calibrationReportSha256,
      turn,
    };
    const applied = new Set<string>();
    for (const event of replay.events) {
      if (Number(event.turn) > limit) break;
      applyEvent(state, event);
      applied.add(event.sequence);
    }
    for (const row of replay.financialUpdates) {
      if (!applied.has(row.sequence)) continue;
      const seat = state.seats[Number(row.seat)]!;
      seat.cashMgc = row.cashMgc;
      seat.attemptsUsed = row.attemptsUsed;
    }
    return state;
  }
}
