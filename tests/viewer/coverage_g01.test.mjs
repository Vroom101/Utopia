import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { ReplayPlayer, matchStandings, toolRows } from '../../apps/web/src/replay/index.ts';

// COVERAGE_G01_DIR lets the same behavioural assertions be pointed at a different recorded Match as a RED control.
const directory = process.env.COVERAGE_G01_DIR ?? '../../fixtures/viewer/genuine_coverage_G01/';
const readText = (file) => readFileSync(new URL(directory + file, import.meta.url));
const replay = JSON.parse(readText('replay-0.json'));
const report = JSON.parse(readText('verifier_output.json'));
const player = () => { const p = new ReplayPlayer(); p.loadRetail(replay, report); return p; };
const seat = (position, id) => position.seats.find(({ seatId }) => seatId === id);

test('coverage_g01_fixture_bytes_match_recorded_sha256', () => {
  const sums = Object.fromEntries(readText('SHA256SUMS').toString().trim().split('\n').map((line) => line.split(/\s+\*?/).reverse()));
  assert.deepEqual(Object.keys(sums).sort(), ['replay-0.json', 'verifier_output.json']);
  for (const [file, digest] of Object.entries(sums)) assert.equal(createHash('sha256').update(readText(file)).digest('hex'), digest);
});

test('coverage_g01_store_is_built_at_turn_1_and_activates_at_the_next_start', () => {
  const p = player();
  const built = replay.events.filter(({ type }) => type === 'RETAIL_STORE_BUILT');
  const activated = replay.events.filter(({ type }) => type === 'RETAIL_STORE_ACTIVATED');
  assert.deepEqual(built.map(({ sequence, turn, payload }) => [sequence, turn, payload.seat, payload.siteId, payload.activationTurn]),
    [['31', '1', '0', '4', '2'], ['51', '1', '2', '11', '2']]);
  assert.deepEqual(activated.map(({ sequence, turn, payload }) => [sequence, turn, payload.seat, payload.siteId]),
    [['65', '2', '0', '4'], ['66', '2', '2', '11']]);
  assert.deepEqual(p.seekRetail('1', '30').seats[0].outlets, []);
  const pending = p.seekRetail('1', '31');
  assert.deepEqual(seat(pending, '0').outlets, [{ outlet: { channel: 'STORE', siteId: '4' }, activationTurn: '2', askMgc: '20000', stockTargetQty: '12', stockQty: '0' }]);
  assert.deepEqual(pending.activatedStores, []);
  assert.deepEqual(p.seekRetail('2', '64').activatedStores, []);
  assert.deepEqual(p.seekRetail('2', '65').activatedStores, ['0/4']);
  assert.deepEqual(p.seekRetail('2', '66').activatedStores, ['0/4', '2/11']);
  assert.equal(BigInt(p.seekRetail('1', '29').seats[0].cashMgc) - BigInt(p.seekRetail('1', '30').seats[0].cashMgc), 210000n);
  assert.deepEqual(toolRows(p.seekRetail('1'), '0').map(({ args }) => args).find(({ type }) => type === 'open_retail_store'),
    { type: 'open_retail_store', siteId: '4', askMgc: '20000', stockTargetQty: '12' });
  // backward seek across the activation Turn removes the activation again
  assert.deepEqual(p.seekRetail('1').activatedStores, []);
  assert.deepEqual(p.seekRetail('2', '66').activatedStores, ['0/4', '2/11']);
});

test('coverage_g01_physical_and_online_npc_purchases_are_projected_exactly', () => {
  const p = player();
  const store = replay.events.filter(({ type, payload }) => type === 'NPC_PURCHASED' && payload.outlet.channel === 'STORE');
  const online = replay.events.filter(({ type, payload }) => type === 'NPC_PURCHASED' && payload.outlet.channel === 'ONLINE');
  assert.deepEqual([store.length, online.length], [56, 56]);
  assert.ok(store.every(({ payload }) => payload.seat === '0' && payload.outlet.siteId === '4' && payload.fulfilment === null));
  assert.ok(online.every(({ payload }) => payload.seat === '1' && payload.fulfilment.feeMgc === '4000'));
  assert.deepEqual([store[0].sequence, store[0].turn], ['186', '4']);

  const before = p.seekRetail('4', '184');
  const gross = p.seekRetail('4', '185');
  const sale = p.seekRetail('4', '186');
  assert.deepEqual(sale.sales, [store[0]]);
  assert.equal(BigInt(before.customers[6].walletMgc) - BigInt(gross.customers[6].walletMgc), 20000n);
  assert.equal(BigInt(gross.seats[0].cashMgc) - BigInt(before.seats[0].cashMgc), 20000n);
  assert.deepEqual(sale.customers[6].purchaseSequences, ['186']);

  const final = p.seekRetail('60');
  assert.equal(final.sales.length, 112);
  assert.deepEqual(final.sales, replay.events.filter(({ type }) => type === 'NPC_PURCHASED'));
});

test('coverage_g01_online_fulfilment_charges_the_recorded_4000_mgc_fee', () => {
  const p = player();
  const first = replay.events.find(({ type, payload }) => type === 'NPC_PURCHASED' && payload.outlet.channel === 'ONLINE');
  assert.deepEqual([first.sequence, first.turn, first.payload.seat], ['299', '6', '1']);
  assert.deepEqual(first.payload.fulfilment, { origin: { x: '1', y: '1' }, destination: { x: '1', y: '8' }, feeMgc: '4000', feeTransferSequence: '298' });
  const before = p.seekRetail('6', '296');
  const gross = p.seekRetail('6', '297');
  const fee = p.seekRetail('6', '298');
  const sale = p.seekRetail('6', '299');
  assert.equal(BigInt(gross.seats[1].cashMgc) - BigInt(before.seats[1].cashMgc), 100000n);
  assert.equal(BigInt(gross.seats[1].cashMgc) - BigInt(fee.seats[1].cashMgc), 4000n);
  // the sale is only recorded by the NPC_PURCHASED event that follows the gross and fee transfers
  assert.equal(sale.sales.length - fee.sales.length, 1);
  assert.deepEqual(sale.sales.at(-1), first);
  assert.ok(fee.sales.every(({ payload }) => payload.outlet.channel === 'STORE'));
  assert.equal(BigInt(fee.sinks.FEE) - BigInt(gross.sinks.FEE), 4000n);
  const fees = replay.events.filter(({ type, payload }) => type === 'LEDGER_TRANSFER' && payload.reason === 'ONLINE_FULFILMENT');
  assert.equal(fees.length, 56);
  assert.ok(fees.every(({ payload }) => payload.amountMgc === '4000' && payload.from.seat === '1' && payload.to.kind === 'FEE'));
});

test('coverage_g01_unpayable_charges_end_in_bankruptcy_at_turn_18', () => {
  const p = player();
  const events = replay.events.filter(({ turn }) => turn === '18');
  const seizure = events.find(({ payload }) => payload.reason === 'BANKRUPTCY_SEIZURE');
  const destroyed = events.find(({ type }) => type === 'RESOURCE_DESTROYED');
  const bankruptcy = events.find(({ type }) => type === 'BANKRUPTCY');
  assert.deepEqual([seizure.sequence, destroyed.sequence, bankruptcy.sequence], ['1037', '1038', '1039']);
  assert.deepEqual(destroyed.payload, { qty: '636', reason: 'BANKRUPTCY_INVENTORY', resource: 'RAW', seat: '2' });
  assert.deepEqual(bankruptcy.payload, { seat: '2', seizedMgc: '27300' });
  // Seats 0 and 1 pay their mandatory charges at Turn 18; Seat 2 has no charge transfer and is seized instead.
  assert.deepEqual(events.filter(({ payload }) => payload.reason === 'MANDATORY_CHARGES').map(({ payload }) => payload.from.seat), ['0', '1']);
  assert.equal(replay.events.filter(({ type }) => type === 'BANKRUPTCY').length, 1);

  const prior = seat(p.seekRetail('17'), '2');
  assert.deepEqual([prior.status, prior.cashMgc, prior.inventory.RAW, prior.outlets.length, prior.activeFacilities.Producer], ['ACTIVE', '528300', '606', 2, '1']);
  const poised = p.seekRetail('18', '1036');
  assert.deepEqual([seat(poised, '2').status, seat(poised, '2').outlets.length], ['ACTIVE', 2]);
  const seized = p.seekRetail('18', '1037');
  assert.equal(seat(seized, '2').cashMgc, '0');
  assert.equal(BigInt(seized.sinks.SEIZURE), 27300n);
  const razed = p.seekRetail('18', '1038');
  assert.equal(seat(razed, '2').inventory.RAW, '0');
  assert.equal(seat(razed, '2').status, 'ACTIVE');
  const bankrupt = p.seekRetail('18', '1039');
  const lost = seat(bankrupt, '2');
  assert.deepEqual([lost.status, lost.cashMgc, lost.outlets, lost.inventory, lost.activeFacilities.Producer], ['BANKRUPT', '0', [], { GOODS: '0', PART: '0', RAW: '0' }, '0']);
  assert.ok(seat(bankrupt, '0').outlets.length === 1 && seat(bankrupt, '1').outlets.length === 1);
  const later = replay.events.filter(({ turn, payload }) => Number(turn) > 18 && payload.seat === '2');
  assert.deepEqual(later.map(({ type }) => type), []);
  assert.deepEqual(seat(p.seekRetail('60'), '2').outlets, []);
  // backward seek across the Turn 18 boundary restores the earlier Seat exactly
  assert.deepEqual(p.seekRetail('18', '1036'), poised);
  assert.deepEqual(p.seekRetail('18', '1039'), bankrupt);
});

test('coverage_g01_seat_3_stops_acting_after_its_turn_4_runtime_failure', () => {
  const p = player();
  const failure = replay.events.find(({ type }) => type === 'RUNTIME_FAILURE');
  assert.deepEqual([failure.sequence, failure.turn, failure.payload], ['168', '4', { reason: 'PROTOCOL_VIOLATION', seat: '3' }]);
  assert.equal(seat(p.seekRetail('4', '167'), '3').status, 'ACTIVE');
  assert.equal(seat(p.seekRetail('4', '168'), '3').status, 'INACTIVE');
  assert.equal(seat(p.seekRetail('60'), '3').status, 'INACTIVE');
  assert.equal(seat(p.seekRetail('60'), '3').cashMgc, '10000000');
  const observed = (turn) => replay.events.filter((event) => event.type === 'OBSERVATION_ISSUED' && event.turn === String(turn) && event.payload.seat === '3').length;
  assert.equal(observed(3), 1);
  assert.equal(observed(4), 1);
  for (let turn = 5; turn <= 60; turn++) assert.equal(observed(turn), 0, 'Observation for inactive Seat 3 at Turn ' + turn);
  assert.equal(seat(p.seekRetail('18', '1039'), '3').status, 'INACTIVE');
  assert.equal(seat(p.seekRetail('3'), '3').status, 'ACTIVE');
});

test('coverage_g01_cash_wallets_pools_and_sinks_reconcile_to_229000000_mgc', () => {
  const p = player();
  const accountKey = ({ kind, seat: s, customerId, pool }) => [kind, s ?? customerId ?? pool].filter(Boolean).join('/');
  const initial = replay.initialState;
  const balances = new Map([
    ...initial.seats.map(({ cashMgc }, id) => ['AGENT/' + id, BigInt(cashMgc)]),
    ...initial.customers.map(({ customerId, walletMgc }) => ['NPC_WALLET/' + customerId, BigInt(walletMgc)]),
    ...Object.entries(initial.pools).map(([pool, { reserveMgc }]) => ['POOL/' + pool, BigInt(reserveMgc)]),
    ...Object.entries(initial.sinks).map(([sink, amount]) => [sink, BigInt(amount)]),
  ]);
  const total = () => [...balances.values()].reduce((sum, value) => sum + value, 0n);
  assert.equal(total(), 229000000n);
  let update = 0;
  let transfers = 0;
  for (const [index, event] of replay.events.entries()) {
    if (event.type === 'LEDGER_TRANSFER') {
      const { from, to, amountMgc } = event.payload;
      balances.set(accountKey(from), balances.get(accountKey(from)) - BigInt(amountMgc));
      balances.set(accountKey(to), balances.get(accountKey(to)) + BigInt(amountMgc));
      assert.ok(balances.get(accountKey(from)) >= 0n, 'overdraw at #' + event.sequence);
      transfers++;
    }
    while (replay.financialUpdates[update]?.sequence === event.sequence) {
      const { seat: s, cashMgc } = replay.financialUpdates[update++];
      assert.equal(String(balances.get('AGENT/' + s)), cashMgc, 'cash row at #' + event.sequence);
    }
    if (replay.events[index + 1]?.turn === event.turn) continue;
    const position = p.seekRetail(event.turn);
    for (const { seatId, cashMgc } of position.seats) assert.equal(BigInt(cashMgc), balances.get('AGENT/' + seatId));
    for (const { customerId, walletMgc } of position.customers) assert.equal(BigInt(walletMgc), balances.get('NPC_WALLET/' + customerId));
    for (const [pool, { reserveMgc }] of Object.entries(position.pools)) assert.equal(BigInt(reserveMgc), balances.get('POOL/' + pool));
    for (const [sink, amount] of Object.entries(position.sinks)) assert.equal(BigInt(amount), balances.get(sink));
    assert.equal(total(), 229000000n);
    assert.equal(balances.get('GENESIS_PART'), 10800000n);
  }
  assert.equal(transfers, 427);
  assert.equal(update, replay.financialUpdates.length);
  assert.equal(update, 489);
  assert.deepEqual(p.seekRetail('60').sinks, { FACILITY: '2080000', FEE: '1829750', GENESIS_PART: '10800000', RECIPE: '728000', SEIZURE: '27300' });
});

test('coverage_g01_final_marks_and_standings_come_from_match_end', () => {
  const p = new ReplayPlayer();
  const doc = p.loadRetail(replay, report);
  const final = p.seekRetail('60');
  assert.deepEqual(final.finalMarks, doc.events.at(-1).payload.finalMarks);
  assert.deepEqual(final.finalMarks.map(({ cashMgc }) => cashMgc), ['5520500', '10034450', '0', '10000000', '10000000', '10000000']);
  assert.deepEqual(matchStandings(final, doc.seatOwnership).map(({ seat: s, rank, profitMgc }) => [s, rank, profitMgc]), [
    ['0', 1, '-4429500'], ['1', null, '44450'], ['2', null, '-10000000'],
    ['3', null, '0'], ['4', null, '0'], ['5', null, '0'],
  ]);
});

test('coverage_g01_standalone_report_binds_and_keeps_unverified_labels', () => {
  const p = new ReplayPlayer();
  assert.deepEqual(p.loadRetail(replay, report).verification, report.output);
  assert.equal(report.output.execution, 'EXECUTION_NOT_VERIFIED');
  const divergent = structuredClone(report);
  divergent.output.commitment = 'COMMITMENT_UNVERIFIED';
  assert.throws(() => p.loadRetail(replay, divergent), /differs from the replay/);
});
