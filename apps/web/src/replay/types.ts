export type Seat = '0' | '1' | '2' | '3' | '4' | '5';
export const SEATS: readonly Seat[] = ['0', '1', '2', '3', '4', '5'];
export type Resource = 'RAW' | 'PART' | 'GOODS';
export type Role = 'Producer' | 'Manufacturer' | 'Trader';

export interface ReplayEvent {
  schemaVersion: string;
  turn: string;
  sequence: string;
  type: string;
  payload: Record<string, any>;
}

export interface Pool {
  reserveQty: string;
  reserveMgc: string;
}

export interface ReplayDocument {
  schemaVersion: string;
  matchManifest: { seats: unknown[]; genesisStateSha256: string; tierId: string; priorityBaseSeat: Seat };
  initialState: {
    tierId: string;
    priorityBaseSeat: Seat;
    pools: Record<string, Pool>;
    npcTreasuryMgc: string;
    nextJobId: string;
    seats: any[];
  };
  events: ReplayEvent[];
  seatOwnership: unknown[];
  financialUpdates: { sequence: string; seat: Seat; cashMgc: string; attemptsUsed: string }[];
  calibrationReportSha256: string;
  verification: unknown;
}

export interface SeatSnapshot {
  seatId: Seat;
  cashMgc: string;
  attemptsUsed: string;
  status: string;
  activeFacilities: Record<Role, string>;
  pendingFacilities: Record<Role, string>;
  inventory: Record<Resource, string>;
  jobs: any[];
}

export interface Snapshot {
  pools: Record<string, Pool>;
  npcTreasuryMgc: string;
  sinks: Record<string, string>;
  nextJobId: string;
  sales: Record<string, string>[];
  shocks: Record<string, string>[];
  finalMarks: unknown;
  seats: SeatSnapshot[];
  schemaVersion: string;
  seatOwnership: unknown;
  verification: unknown;
  calibrationReportSha256: string;
  turn: string;
}

export type DiagnosticCode = 'UNKNOWN_SEAT' | 'NON_MONOTONIC_TURN' | 'INVALID_REPLAY' | 'INVALID_TURN'
  | 'REPLAY_EVENT_ORDER' | 'REPLAY_GENESIS_MISMATCH' | 'REPLAY_OWNERSHIP_MISMATCH' | 'REPLAY_FINANCIAL_MISMATCH';

export class ReplayError extends Error {
  readonly code: DiagnosticCode;
  constructor(code: DiagnosticCode, reason: string) {
    super(reason);
    this.name = 'ReplayError';
    this.code = code;
  }
}
