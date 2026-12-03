// FIXTURE assembled from frozen schema and B05 vectors. It does not attest to a completed engine execution.
import { readFileSync } from 'node:fs';

const read = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), 'utf8'));
const vectors = read('../golden/retail/event-order.json').cases;
export const genesisFixture = () => read('../../tests/schema/fixtures/retail/valid/replay-viewer-input--retail.json');

export function playbackFixture({ completed = false } = {}) {
  const doc = genesisFixture();
  const { events, financialUpdates, initialState } = doc;
  const cash = initialState.seats.map(({ cashMgc }) => BigInt(cashMgc));
  const attempts = initialState.seats.map(({ attemptsUsed }) => attemptsUsed);
  function append(turn, type, payload) {
    const sequence = String(events.length + 1);
    events.push({ schemaVersion: '0.9', sequence, turn, type, payload });
    const touched = new Set();
    if (type === 'LEDGER_TRANSFER') {
      for (const [endpoint, sign] of [[payload.from, -1n], [payload.to, 1n]]) {
        if (endpoint.kind === 'AGENT') {
          cash[+endpoint.seat] += sign * BigInt(payload.amountMgc);
          touched.add(endpoint.seat);
        }
      }
    }
    if (type === 'INTENT_COLLECTED') {
      attempts[+payload.seat] = payload.attemptsUsed;
      touched.add(payload.seat);
    }
    for (const seat of touched) financialUpdates.push({ sequence, seat, cashMgc: String(cash[+seat]), attemptsUsed: attempts[+seat] });
  }
  function fromVector(name, turn, map = (p) => p) {
    const source = vectors.find((row) => row.name === name).events;
    const offset = events.length + 1 - Number(source[0].sequence);
    for (const { type, payload: entry } of source) {
      const payload = map(structuredClone(entry), type);
      if (type === 'NPC_PURCHASED') {
        payload.grossTransferSequence = String(Number(payload.grossTransferSequence) + offset);
        if (payload.fulfilment) payload.fulfilment.feeTransferSequence = String(Number(payload.fulfilment.feeTransferSequence) + offset);
      }
      append(turn, type, payload);
    }
  }

  const seat = '0';
  const store = { channel: 'STORE', siteId: '0' };
  const online = { channel: 'ONLINE' };
  const job = read('replay.json').events.find(({ type }) => type === 'JOB_COMPLETED').payload.job;
  // The joint projection fixture drives only the transitions the viewer consumes.
  append('1', 'FACILITY_BUILT', { role: 'Manufacturer', seat, intentIndex: '0' });
  append('1', 'FACILITY_BUILT', { role: 'Trader', seat, intentIndex: '1' });
  append('2', 'FACILITY_ACTIVATED', { role: 'Trader', seat });
  append('3', 'INTENT_COLLECTED', { seat, intentIndex: '0', attemptsUsed: '1', attemptsRemaining: '49',
    intent: { type: 'open_retail_store', siteId: '0', askMgc: '119000', stockTargetQty: '12' } });
  append('3', 'INTENT_COLLECTED', { seat, intentIndex: '1', attemptsUsed: '2', attemptsRemaining: '48',
    intent: { type: 'configure_sales', outlet: online, askMgc: '120000', stockTargetQty: '10' } });
  fromVector('store construction', '3');
  fromVector('first online setup', '3', (p) => 'intentIndex' in p ? { ...p, intentIndex: '1' } : p);
  append('3', 'RUNTIME_FAILURE', { seat: '5', reason: 'CRASH' });
  fromVector('store activation', '4');
  append('4', 'JOB_COMPLETED', { job });
  const customer = initialState.customers[0];
  const home = initialState.town.homes.find((row) => row.homeId === customer.homeId);
  append('4', 'NPC_DEMAND_DRAWN', { qty: '2', allocations: initialState.customers.map(({ customerId }) =>
    ({ customerId, assignedQty: customerId === customer.customerId ? '2' : '0' })) });
  for (const [outlet, askMgc] of [[store, '119000'], [online, '120000']]) {
    append('4', 'OUTLET_STOCK_MOVED', { seat, outlet, direction: 'TO_OUTLET', qty: '2' });
    append('4', 'OUTLET_STOCK_RESERVED', { seat, outlet, qty: '2', askMgc });
  }
  fromVector('physical sale', '4');
  fromVector('online sale', '4', (p, type) => {
    if (type === 'NPC_PURCHASED') p.fulfilment.destination = { x: home.x, y: home.y };
    return p;
  });
  for (const outlet of [store, online]) append('4', 'OUTLET_RESERVATION_RELEASED', { seat, outlet, qty: '1' });

  const seizedMgc = String(cash[5]);
  append('5', 'LEDGER_TRANSFER', { from: { kind: 'AGENT', seat: '5' }, to: { kind: 'SEIZURE' },
    reason: 'BANKRUPTCY_SEIZURE', amountMgc: seizedMgc });
  append('5', 'BANKRUPTCY', { seat: '5', seizedMgc });
  if (completed) {
    for (const seat of ['0', '1', '2', '5']) {
      const { baselineId, baselineSeed, ...owner } = doc.seatOwnership[+seat];
      doc.seatOwnership[+seat] = { ...owner, kind: '0', submissionSeq: String(+seat + 1), participantId: String(+seat + 1), slot: '0' };
    }
    doc.matchManifest.seats = structuredClone(doc.seatOwnership);
    append('60', 'MATCH_END', { finalMarks: cash.map((amount, i) => {
      const salvage = i === 0 ? 60000n : 0n;
      return { seat: String(i), cashMgc: String(amount), salvageMgc: String(salvage),
        finalMarkMgc: String(amount + salvage), profitMgc: String(amount + salvage - 10000000n) };
    }) });
  }
  return doc;
}
