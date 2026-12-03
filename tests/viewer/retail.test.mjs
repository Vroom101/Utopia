import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { ReplayPlayer } from '../../apps/web/src/replay/index.ts';

const fixture = () => JSON.parse(readFileSync(new URL(
  '../schema/fixtures/retail/valid/replay-viewer-input--retail.json', import.meta.url)));
const vectors = JSON.parse(readFileSync(new URL('../../fixtures/golden/retail/event-order.json', import.meta.url)));
const vector = (name) => vectors.cases.find((row) => row.name === name).events;

test('retail_viewer_plays_only_selected_attempt_purchase_events', () => {
  const doc = fixture();
  const player = new ReplayPlayer();
  player.loadRetail(doc);
  assert.equal(player.seekRetail('2').attempt, doc.matchManifest.attempt);
  assert.deepEqual(player.seekRetail('2').sales, []);
  const otherAttempt = fixture();
  otherAttempt.matchManifest.attempt = '2';
  otherAttempt.events.push({ ...vector('physical sale').at(-1), sequence: '3', type: 'CUSTOMER_PURCHASE_PHYSICAL' });
  assert.throws(() => player.loadRetail(otherAttempt));
  assert.equal(player.seekRetail('2').attempt, '1');
  assert.deepEqual(player.seekRetail('2').sales, []);
});

test('retail_viewer_seek_matches_forward_ledger_wallet_and_stock', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const doc = playbackFixture();
  const player = new ReplayPlayer();
  player.loadRetail(doc);
  const before = player.seekRetail('3');
  const after = player.seekRetail('4');
  assert.equal(before.seats[0].cashMgc, '9708000');
  assert.equal(after.seats[0].cashMgc, '9943000');
  assert.equal(after.customers[0].walletMgc, '507269');
  assert.equal(after.seats[0].inventory.GOODS, '3');
  assert.equal(after.seats[0].warehouseGoodsQty, '1');
  assert.deepEqual(after.seats[0].outlets.map(o => o.stockQty), ['1', '1']);
  assert.deepEqual(after.reservations, []);
  assert.deepEqual(after.sales.map(e => e.payload.outlet.channel), ['STORE', 'ONLINE']);
  const online = doc.events.find(e => e.type === 'NPC_PURCHASED' && e.payload.fulfilment);
  assert.equal(player.seekRetail('4', online.sequence).reservations[1].qty, '1');
  player.seekRetail('0');
  assert.deepEqual(player.seekRetail('3'), before);
  assert.deepEqual(player.seekRetail('4'), after);
});

test('retail_viewer_bankruptcy_projection_requires_recorded_transition', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const doc = playbackFixture();
  const player = new ReplayPlayer();
  player.loadRetail(doc);
  assert.equal(player.seekRetail('2').seats[5].status, 'ACTIVE');
  assert.equal(player.seekRetail('3').seats[5].status, 'INACTIVE');
  const seizure = doc.events.find(e => e.payload.reason === 'BANKRUPTCY_SEIZURE');
  const seized = player.seekRetail('5', seizure.sequence);
  assert.equal(seized.seats[5].cashMgc, '0');
  assert.equal(seized.seats[5].status, 'INACTIVE');
  const bankrupt = player.seekRetail('5');
  assert.equal(bankrupt.seats[5].status, 'BANKRUPT');
  assert.equal(bankrupt.sinks.SEIZURE, '10000000');
});

test('retail_viewer_preserves_shared_rank_and_unranked_baseline', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const { matchStandings } = await import('../../apps/web/src/replay/index.ts');
  const doc = playbackFixture({ completed: true });
  const player = new ReplayPlayer();
  player.loadRetail(doc);
  const ranks = matchStandings(player.seekRetail('60'), doc.seatOwnership);
  assert.deepEqual(ranks.map(row => [row.seat, row.rank, row.shared]), [
    ['0', 1, false], ['1', 2, true], ['2', 2, true], ['5', 4, false],
    ['3', null, false], ['4', null, false],
  ]);
  assert.deepEqual(matchStandings(player.seekRetail('5'), doc.seatOwnership), []);
});

test('retail_viewer_gc_format_keeps_exact_mgc_across_seek', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const { formatGc } = await import('../../apps/web/src/replay/index.ts');
  const player = new ReplayPlayer();
  player.loadRetail(playbackFixture());
  assert.equal(formatGc('9223372036854775807'), '9,223,372,036,854,775.807 GC');
  assert.equal(formatGc('-1'), '-0.001 GC');
  assert.equal(formatGc(player.seekRetail('4').customers[0].walletMgc), '507.269 GC');
  assert.equal(formatGc(player.seekRetail('0').customers[0].walletMgc), '746.269 GC');
  assert.equal(player.seekRetail('4').customers[0].walletMgc, '507269');
});

test('retail_viewer_uses_recorded_resource_enum_for_cosmetics', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const { inventoryRows } = await import('../../apps/web/src/replay/index.ts');
  const player = new ReplayPlayer();
  player.loadRetail(playbackFixture());
  assert.deepEqual(inventoryRows(player.seekRetail('4').seats[0].inventory), [
    ['RAW', '0'], ['PART', '0'], ['GOODS', '3'],
  ]);
});

test('retail_viewer_rejects_prototype_tool_or_trace_status', () => {
  const player = new ReplayPlayer();
  const doc = fixture();
  doc.verification.transitions = 'TRACE_NOT_VERIFIED';
  assert.throws(() => player.loadRetail(doc), {code: 'INVALID_REPLAY'});
  const other = fixture();
  other.events.push({schemaVersion: '0.9', sequence: '3', turn: '2', type: 'INTENT_COLLECTED',
    payload: {seat: '0', intentIndex: '0', intent: {type: 'offer_goods', qty: '1', askMgc: '40000'},
      attemptsUsed: '1', attemptsRemaining: '49'}});
  assert.throws(() => player.loadRetail(other), {code: 'INVALID_REPLAY'});
});

test('retail_viewer_displays_recorded_tool_and_action_outcome', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const { toolRows } = await import('../../apps/web/src/replay/index.ts');
  const player = new ReplayPlayer();
  player.loadRetail(playbackFixture());
  assert.deepEqual(toolRows(player.seekRetail('3'), '0').map(row => [row.tool, row.outcome, row.attemptsUsed]), [
    ['open_retail_store', 'ACTION_ACCEPTED', '1'],
    ['configure_sales', 'ACTION_ACCEPTED', '2'],
  ]);
  assert.deepEqual(toolRows(player.seekRetail('3'), '1'), []);
});

test('retail_viewer_purchase_animation_delivered_once_per_event', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const { PurchaseAnimation } = await import('../../apps/web/src/replay/index.ts');
  const doc = playbackFixture();
  const player = new ReplayPlayer();
  player.loadRetail(doc);
  const sales = player.seekRetail('4').sales;
  const starts = [];
  const clock = { now: () => 0, request: () => 1, cancel: () => {} };
  const controller = new PurchaseAnimation(doc.initialState.town, doc.initialState.customers, clock, frame => {
    if (frame?.progress === 0) starts.push([frame.sequence, frame.kind, frame.route]);
  });
  for (const event of sales) {
    controller.start(event);
    controller.start(event);
  }
  assert.deepEqual(starts, [
    [sales[0].sequence, 'walk', [{x: 3, y: 6}, {x: 1, y: 6}, {x: 1, y: 0}]],
    [sales[1].sequence, 'van', [{x: 11, y: 9}, {x: 3, y: 9}, {x: 3, y: 6}]],
  ]);
  controller.start(doc.events[0]);
  assert.equal(starts.length, 2);
});

test('retail_viewer_seek_cancels_inflight_delivery_callback', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const { PurchaseAnimation } = await import('../../apps/web/src/replay/index.ts');
  const doc = playbackFixture();
  const player = new ReplayPlayer();
  player.loadRetail(doc);
  const [walk, van] = player.seekRetail('4').sales;
  const callbacks = new Map();
  let nextHandle = 0;
  const cancelled = [];
  const frames = [];
  const controller = new PurchaseAnimation(doc.initialState.town, doc.initialState.customers, {
    now: () => 0,
    request: (fn) => { callbacks.set(++nextHandle, fn); return nextHandle; },
    cancel: (handle) => cancelled.push(handle),
  }, (frame) => frames.push(frame));
  controller.start(van);
  callbacks.get(1)(250);
  assert.equal(frames.at(-1).kind, 'van');
  assert(frames.at(-1).progress > 0);
  controller.seek();
  const genesis = player.seekRetail('0');
  controller.start(walk);
  const active = frames.at(-1);
  callbacks.get(2)(1200);
  assert.equal(frames.at(-1), active);
  assert.deepEqual(cancelled, [2]);
  controller.seek();
  callbacks.get(3)(1200);
  assert.equal(frames.at(-1), null);
  assert.deepEqual(player.seekRetail('0'), genesis);
  assert.equal(player.seekRetail('4').customers[0].walletMgc, '507269');
});

test('retail_viewer_rejects_unmatched_purchase_ledger_and_wrong_delivery_coordinates', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const player = new ReplayPlayer();
  const wrong = playbackFixture();
  wrong.events.find(e => e.type === 'NPC_PURCHASED' && e.payload.fulfilment).payload.fulfilment.destination.x = '2';
  assert.throws(() => player.loadRetail(wrong), /fulfilment coordinates/);
  const orphan = playbackFixture();
  const transfer = orphan.events.find(e => e.payload.reason === 'NPC_PURCHASE');
  orphan.events.length = Number(transfer.sequence);
  orphan.financialUpdates = orphan.financialUpdates.filter(u => Number(u.sequence) <= Number(transfer.sequence));
  assert.throws(() => player.loadRetail(orphan), /unmatched purchase transfer/i);
});

test('retail_viewer_rejects_p20_calibrated_status_and_unreconciled_stock', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const player = new ReplayPlayer();
  const doc = fixture();
  doc.verification.ruleset = 'CALIBRATION_PASSED';
  assert.throws(() => player.loadRetail(doc), /uncalibrated/);
  const wrong = playbackFixture();
  const moved = wrong.events.find(e => e.type === 'OUTLET_STOCK_MOVED');
  moved.payload.qty = '100';
  assert.throws(() => player.loadRetail(wrong), /overdraws/);
});

test('retail_viewer_checks_town_projection_and_financial_rows_before_replacing_attempt', async () => {
  const { playbackFixture } = await import('../../fixtures/viewer/retail-fixture.mjs');
  const player = new ReplayPlayer();
  player.loadRetail(playbackFixture());
  const original = player.seekRetail('4');
  const tampered = playbackFixture();
  tampered.events.find(e => e.type === 'TOWN_GENERATED').payload.town.retailSites[0].x = '2';
  assert.throws(() => player.loadRetail(tampered), /recorded town/);
  const financial = playbackFixture();
  financial.financialUpdates[0].attemptsUsed = '3';
  assert.throws(() => player.loadRetail(financial), { code: 'REPLAY_FINANCIAL_MISMATCH' });
  assert.deepEqual(player.seekRetail('4'), original);
});
