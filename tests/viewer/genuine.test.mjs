import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { ReplayPlayer, matchStandings, toolRows } from '../../apps/web/src/replay/index.ts';

const read = (file) => JSON.parse(readFileSync(new URL('../../fixtures/viewer/genuine/' + file, import.meta.url)));
const replay = read('replay-0.json');
const report = read('verifier_output.json');

test('genuine retail import binds the standalone verifier output to the replay', () => {
  const player = new ReplayPlayer();
  assert.deepEqual(player.loadRetail(replay, report).verification, report.output);
  const divergent = structuredClone(report);
  divergent.output.commitment = 'COMMITMENT_UNVERIFIED';
  assert.throws(() => player.loadRetail(replay, divergent), /differs from the replay/);
  const malformed = structuredClone(report);
  malformed.output.execution = 'EXECUTION_VERIFIED';
  assert.throws(() => player.loadRetail(replay, malformed), /verifier report/i);
  assert.throws(() => player.loadRetail(replay, { ok: false, output: report.output }), /verifier report/i);
  assert.equal(player.seekRetail('60').attempt, '1');
});

test('genuine retail projection follows recorded town, production, purchase and marks', () => {
  const player = new ReplayPlayer();
  const doc = player.loadRetail(replay);
  const genesis = player.seekRetail('0');
  const { town } = doc.initialState;
  assert.deepEqual([town.width, town.height, town.homes.length, town.retailSites.length], ['12', '12', 24, 12]);
  assert.deepEqual(town.onlineHub, { x: '5', y: '6' });
  assert.equal(genesis.customers.length, 96);
  assert.equal(genesis.customers[11].homeId, '1');
  assert.equal(genesis.customers[11].walletMgc, '971503');
  assert.deepEqual(genesis.seats.map(({ outlets }) => outlets), [[], [], [], [], [], []]);

  assert.equal(player.seekRetail('1').seats[0].pendingFacilities.Trader, '1');
  assert.equal(player.seekRetail('2', '78').seats[0].activeFacilities.Trader, '1');
  assert.equal(player.seekRetail('2', '115').seats[2].inventory.PART, '12');
  const started = player.seekRetail('2', '116').seats[2];
  assert.equal(started.jobs[0].id, '1');
  assert.equal(started.inventory.PART, '0');
  const completed = player.seekRetail('4', '215').seats[2];
  assert.equal(completed.jobs.length, 0);
  assert.equal(completed.inventory.GOODS, '6');
  assert.equal(completed.warehouseGoodsQty, '6');
  const reserved = player.seekRetail('4', '252');
  assert.equal(reserved.seats[2].warehouseGoodsQty, '0');
  assert.equal(reserved.seats[2].outlets[0].stockQty, '6');
  assert.deepEqual(reserved.reservations.find(({ seat }) => seat === '2'),
    { seat: '2', outlet: { channel: 'ONLINE' }, qty: '6', askMgc: '115000' });
  const beforeGross = player.seekRetail('4', '254');
  const gross = player.seekRetail('4', '255');
  const fee = player.seekRetail('4', '256');
  const sale = player.seekRetail('4', '257');
  assert.equal(beforeGross.customers[11].walletMgc, '971503');
  assert.equal(gross.customers[11].walletMgc, '856503');
  assert.equal(BigInt(gross.seats[2].cashMgc) - BigInt(beforeGross.seats[2].cashMgc), 115000n);
  assert.equal(BigInt(gross.seats[2].cashMgc) - BigInt(fee.seats[2].cashMgc), 4000n);
  assert.deepEqual(fee.sales, []);
  assert.deepEqual(sale.sales, [doc.events[256]]);
  assert.deepEqual(sale.sales[0].payload.fulfilment, {
    origin: { x: '5', y: '6' }, destination: { x: '9', y: '0' }, feeMgc: '4000', feeTransferSequence: '256',
  });
  assert.equal(sale.seats[2].inventory.GOODS, '5');
  assert.equal(sale.seats[2].outlets[0].stockQty, '5');
  assert.deepEqual(sale.customers[11].purchaseSequences, ['257']);
  assert.deepEqual(player.seekRetail('4', '254'), beforeGross);
  assert.deepEqual(player.seekRetail('0'), genesis);
  assert.deepEqual(player.seekRetail('4', '257'), sale);

  const firstAction = toolRows(player.seekRetail('1'), '0')[0];
  assert.equal(firstAction.event.sequence, '11');
  assert.deepEqual(firstAction.args, { type: 'configure_sales', outlet: { channel: 'ONLINE' }, askMgc: '115000', stockTargetQty: '6' });
  assert.equal(firstAction.outcome, 'ACTION_ACCEPTED');
  assert.deepEqual(matchStandings(sale, doc.seatOwnership), []);
  const final = player.seekRetail('60');
  assert.deepEqual(final.sales, doc.events.filter(({ type }) => type === 'NPC_PURCHASED'));
  assert.equal(final.sales.length, 186);
  assert.ok(final.sales.every(({ payload }) => payload.outlet.channel === 'ONLINE'));
  assert.ok(final.events.every(({ type }) => !['RETAIL_STORE_BUILT', 'RETAIL_STORE_ACTIVATED', 'BANKRUPTCY'].includes(type)));
  assert.deepEqual(final.activatedStores, []);
  assert.ok(final.seats.every(({ status }) => status === 'ACTIVE'));
  assert.equal(final.finalMarks.length, 6);
  assert.deepEqual(final.finalMarks, doc.events.at(-1).payload.finalMarks);
  assert.deepEqual(final.finalMarks.map(({ cashMgc }) => cashMgc), final.seats.map(({ cashMgc }) => cashMgc));
  assert.deepEqual(matchStandings(final, doc.seatOwnership).map(({ seat, rank, profitMgc }) => [seat, rank, profitMgc]), [
    ['0', 1, '-118941'], ['1', null, '-297254'], ['2', null, '44691'],
    ['3', null, '32824'], ['4', null, '-37398'], ['5', null, '-129303'],
  ]);
});

test('genuine retail cash, wallets, pools and sinks reconcile in exact mGC', () => {
  const player = new ReplayPlayer();
  player.loadRetail(replay, report);
  const accountKey = ({ kind, seat, customerId, pool }) => [kind, seat ?? customerId ?? pool].filter(Boolean).join('/');
  const initial = replay.initialState;
  const balances = new Map([
    ...initial.seats.map(({ cashMgc }, seat) => ['AGENT/' + seat, BigInt(cashMgc)]),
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
      const debit = accountKey(from);
      const credit = accountKey(to);
      balances.set(debit, balances.get(debit) - BigInt(amountMgc));
      balances.set(credit, balances.get(credit) + BigInt(amountMgc));
      assert.ok(balances.get(debit) >= 0n, 'overdraw at #' + event.sequence);
      transfers++;
    }
    while (replay.financialUpdates[update]?.sequence === event.sequence) {
      const { seat, cashMgc } = replay.financialUpdates[update++];
      assert.equal(String(balances.get('AGENT/' + seat)), cashMgc, 'cash row at #' + event.sequence);
    }
    if (replay.events[index + 1]?.turn === event.turn) continue;
    const position = player.seekRetail(event.turn);
    for (const { seatId, cashMgc } of position.seats) assert.equal(BigInt(cashMgc), balances.get('AGENT/' + seatId));
    for (const { customerId, walletMgc } of position.customers) assert.equal(BigInt(walletMgc), balances.get('NPC_WALLET/' + customerId));
    for (const [pool, { reserveMgc }] of Object.entries(position.pools)) assert.equal(BigInt(reserveMgc), balances.get('POOL/' + pool));
    for (const [sink, amount] of Object.entries(position.sinks)) assert.equal(BigInt(amount), balances.get(sink));
    assert.equal(total(), 229000000n);
    assert.equal(balances.get('GENESIS_PART'), 10800000n);
  }
  assert.equal(update, 1114);
  assert.equal(transfers, 960);
});
