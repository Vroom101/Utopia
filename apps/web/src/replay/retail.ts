import p20 from '../../../../fixtures/golden/retail/ruleset-0.9.p20.json' with { type: 'json' };
import scenarioVector from '../../../../fixtures/golden/retail/scenario-rng.json' with { type: 'json' };
import { retailReplayShape, retailReportShape } from './retail-schema.ts';
import { ReplayError } from './types.ts';
import type { ReplayDocument, ReplayEvent, Role, Seat, SeatSnapshot } from './types.ts';
import { sameSeat, validateFinancialUpdates } from './validate.ts';

export const p20RulesetDigest = scenarioVector.rulesetSha256;

export interface Cell { x: string; y: string }
export interface TownLayout {
  width: string;
  height: string;
  neighbourhoods: { neighbourhoodId: string; xMin: string; yMin: string; xMaxExclusive: string; yMaxExclusive: string }[];
  homes: (Cell & { homeId: string; neighbourhoodId: string })[];
  retailSites: (Cell & { siteId: string })[];
  onlineHub: Cell;
}
export type OutletKey = { channel: 'STORE'; siteId: string } | { channel: 'ONLINE' };
export interface Outlet {
  outlet: OutletKey;
  activationTurn: string;
  askMgc: string;
  stockTargetQty: string;
  stockQty: string;
}
export interface Customer {
  customerId: string;
  homeId: string;
  walletMgc: string;
  baseWtpMgc: string;
  priceSensitivity: string;
  convenienceSensitivity: string;
  channelPreference: string;
  purchaseSequences: string[];
}
export interface Ownership {
  seatId: Seat;
  kind: '0' | '1';
  participantId: string;
  baselineId?: string;
  slot: string;
}
export interface FinalMark {
  seat: Seat;
  cashMgc: string;
  salvageMgc: string;
  finalMarkMgc: string;
  profitMgc: string;
}
export const verdictDimensions = ['evidence', 'commitment', 'transitions', 'validity', 'mode', 'ruleset', 'execution'] as const;
type Verdict = Record<typeof verdictDimensions[number], string> & {
  failedChecks: string[];
  trustedFacts: string[];
  externalReferences?: { kind: string; availability: string; contentVerification: string }[];
};
export interface Purchase extends ReplayEvent {
  type: 'NPC_PURCHASED';
  payload: {
    seat: Seat; customerId: string; outlet: OutletKey; qty: string; askMgc: string;
    grossTransferSequence: string;
    fulfilment: { origin: Cell; destination: Cell; feeMgc: string; feeTransferSequence: string | null } | null;
  };
}
export interface RetailSeat extends SeatSnapshot {
  warehouseGoodsQty: string;
  outlets: Outlet[];
}
export interface RetailReplay extends ReplayDocument {
  matchManifest: ReplayDocument['matchManifest'] & {
    attempt: string; matchIndex: string; scenarioSeed: string; rulesetSha256: string; runtimeConfigurationSha256: string;
  };
  initialState: Omit<ReplayDocument['initialState'], 'npcTreasuryMgc'> & {
    town: TownLayout; customers: Customer[]; seats: Omit<RetailSeat, 'seatId'>[];
    rulesetSha256: string; scenarioSeed: string; sinks: Record<string, string>; expectedSupplyMgc: string;
    outletReservations: { seat: Seat; outlet: OutletKey; qty: string; askMgc: string }[];
  } & { npcTreasuryMgc: never };
  seatOwnership: Ownership[];
  verification: Verdict;
}

const bad = (reason: string): never => { throw new ReplayError('INVALID_REPLAY', reason); };

export function isPurchase(event: ReplayEvent): event is Purchase {
  return event.type === 'NPC_PURCHASED';
}

function checkPurchase(events: ReplayEvent[], index: number, event: Purchase, state: RetailReplay['initialState']) {
  const p = event.payload;
  const feeSequence = p.fulfilment?.feeTransferSequence;
  const hasFee = feeSequence != null;
  const gross = events[index - (hasFee ? 2 : 1)];
  if (gross?.type !== 'LEDGER_TRANSFER' || gross.turn !== event.turn ||
      gross.sequence !== p.grossTransferSequence || gross.payload.reason !== 'NPC_PURCHASE' ||
      gross.payload.from.kind !== 'NPC_WALLET' || gross.payload.from.customerId !== p.customerId ||
      gross.payload.to.kind !== 'AGENT' || gross.payload.to.seat !== p.seat ||
      BigInt(gross.payload.amountMgc) !== BigInt(p.askMgc) * BigInt(p.qty)) {
    bad(`Purchase ${event.sequence} has an inconsistent gross transfer.`);
  }
  const customer = state.customers.find(({ customerId }) => customerId === p.customerId);
  const home = state.town.homes.find(({ homeId }) => homeId === customer?.homeId);
  if (!home) bad(`Purchase ${event.sequence} refers to an unknown customer home.`);
  if (p.outlet.channel === 'STORE') {
    const { siteId } = p.outlet;
    if (!state.town.retailSites.some((site) => site.siteId === siteId)) bad(`Purchase ${event.sequence} refers to an unknown site.`);
  } else if (!p.fulfilment || !sameCell(p.fulfilment.origin, state.town.onlineHub) || !sameCell(p.fulfilment.destination, home!)) {
    bad(`Purchase ${event.sequence} has inconsistent fulfilment coordinates.`);
  }
  if (hasFee && p.fulfilment) {
    const fee = events[index - 1];
    if (fee?.type !== 'LEDGER_TRANSFER' || fee.turn !== event.turn ||
        fee.sequence !== p.fulfilment.feeTransferSequence || fee.payload.reason !== 'ONLINE_FULFILMENT' ||
        fee.payload.from.kind !== 'AGENT' || fee.payload.from.seat !== p.seat || fee.payload.to.kind !== 'FEE' ||
        fee.payload.amountMgc !== p.fulfilment.feeMgc) bad(`Purchase ${event.sequence} has an inconsistent fulfilment transfer.`);
  }
}

function sameCell(a: Cell, b: Cell): boolean {
  return a.x === b.x && a.y === b.y;
}

function sameRecorded(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (a === null || b === null || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(a) !== Array.isArray(b)) return false;
  const left = Object.entries(a);
  return left.length === Object.keys(b).length && left.every(([key, value]) =>
    Object.hasOwn(b, key) && sameRecorded(value, (b as Record<string, unknown>)[key]));
}

export function matchingVerifierReport(response: unknown, embedded: Verdict): Verdict {
  const envelope = response as { ok?: unknown; output?: unknown } | null;
  if (envelope?.ok !== true || !retailReportShape(envelope.output)) {
    return bad('Expected a successful retail verifier report.');
  }
  if (!sameRecorded(envelope.output, embedded)) {
    return bad('The standalone verifier report differs from the replay report.');
  }
  return envelope.output as Verdict;
}

function checkTown({ town, customers }: RetailReplay['initialState'], isP20: boolean) {
  const { width, height, homes, retailSites, onlineHub } = town;
  const bounds = (p: Cell) => Number(p.x) < Number(width) && Number(p.y) < Number(height);
  const homeIds = new Set(homes.map((home) => home.homeId));
  if (![...homes, ...retailSites, onlineHub].every(bounds) || homeIds.size !== homes.length ||
      new Set(retailSites.map((site) => site.siteId)).size !== retailSites.length ||
      new Set(customers.map((c) => c.customerId)).size !== customers.length ||
      !customers.every((customer) => homeIds.has(customer.homeId))) {
    bad('Invalid recorded town or customer-home binding.');
  }
  if (isP20) {
    const contract = p20.npc.retail;
    const homeCount = contract.town.neighbourhoods.reduce((sum, n) => sum + Number(n.homeCount), 0);
    const siteCount = contract.town.neighbourhoods.reduce((sum, n) => sum + Number(n.siteCount), 0);
    if (width !== contract.town.width || height !== contract.town.height || homes.length !== homeCount ||
        retailSites.length !== siteCount || String(customers.length) !== contract.customers.count) {
      bad('P20 recorded town dimensions or counts differ from its Ruleset.');
    }
  }
}

export function validateRetailReplay(input: unknown): asserts input is RetailReplay {
  if (!retailReplayShape(input)) {
    const issue = retailReplayShape.errors?.[0];
    bad(`${issue?.instancePath || 'Replay'} ${issue?.message ?? 'fails the retail schema'}.`);
  }
  const replay = input as RetailReplay;
  const { initialState: state, matchManifest: manifest, seatOwnership, events } = replay;
  if (state.rulesetSha256 !== manifest.rulesetSha256 || state.scenarioSeed !== manifest.scenarioSeed ||
      state.tierId !== manifest.tierId || state.priorityBaseSeat !== manifest.priorityBaseSeat ||
      events[0]?.type !== 'MATCH_START' || events[0].payload.genesisStateSha256 !== manifest.genesisStateSha256) {
    throw new ReplayError('REPLAY_GENESIS_MISMATCH', 'Genesis, the Match manifest and MATCH_START disagree.');
  }
  if (seatOwnership.some((row, index) => !sameSeat(row, manifest.seats[index], index))) {
    throw new ReplayError('REPLAY_OWNERSHIP_MISMATCH', 'Seat ownership differs from the Match manifest.');
  }
  const isP20 = manifest.rulesetSha256 === p20RulesetDigest;
  checkTown(state, isP20);
  if (isP20 && replay.verification.ruleset === 'CALIBRATION_PASSED') {
    bad('P20 is uncalibrated.');
  }
  const purchaseTransfers = new Set<string>();
  const customerHomes = state.customers.map(({ customerId, homeId }) => ({ customerId, homeId }));
  let previousTurn = 0;
  events.forEach((event, index) => {
    const turn = Number(event.turn);
    if (event.sequence !== String(index + 1) || turn < previousTurn ||
        (event.type === 'MATCH_START' && index !== 0) ||
        (event.type === 'MATCH_END' && (turn !== 60 || index !== events.length - 1))) {
      throw new ReplayError('REPLAY_EVENT_ORDER', `Unexpected event order at sequence ${event.sequence}.`);
    }
    previousTurn = turn;
    if (event.type === 'TOWN_GENERATED' && (!sameRecorded(state.town, event.payload.town) ||
        !sameRecorded(customerHomes, event.payload.customerHomes))) {
      bad('The recorded town and customer homes differ from genesis.');
    }
    if (isPurchase(event)) {
      checkPurchase(events, index, event, state);
      purchaseTransfers.add(event.payload.grossTransferSequence);
      const fee = event.payload.fulfilment?.feeTransferSequence;
      if (fee !== null && fee !== undefined) purchaseTransfers.add(fee);
    }
  });
  for (const event of events) {
    if (event.type === 'LEDGER_TRANSFER' && ['NPC_PURCHASE', 'ONLINE_FULFILMENT'].includes(event.payload.reason) &&
        !purchaseTransfers.has(event.sequence)) bad(`Unmatched purchase transfer at sequence ${event.sequence}.`);
  }
  validateFinancialUpdates(replay);
}

export const OUTPUT: Record<Role, 'RAW' | 'PART' | 'GOODS'> = {
  Producer: 'RAW', Manufacturer: 'PART', Trader: 'GOODS',
};

