import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { call, MissingImplementationError } from '../_adapters/viewer.mjs';

const fixtures = new URL('../../fixtures/viewer/', import.meta.url);
const read = (name) => JSON.parse(readFileSync(new URL(name, fixtures), 'utf8'));

function checkViewer(check) {
  try {
    check();
  } catch (error) {
    if (error instanceof MissingImplementationError) throw error;
    throw new Error(`RED_BEHAVIOURAL: ${error.message}`, { cause: error });
  }
}

test('load accepts the canonical replay fixture', () => {
  const replay = read('replay.json');
  checkViewer(() => assert.deepEqual(call('load', replay), { ok: true, output: {} }));
});

test('load rejects replay input outside the frozen shape', () => {
  const replay = read('replay.json');
  replay.metadata = {};
  checkViewer(() => assert.equal(call('load', replay).error?.code, 'INVALID_REPLAY'));
});

test('load rejects a schema-valid financial update inconsistent with the event', () => {
  const replay = read('replay.json');
  replay.financialUpdates[0].cashMgc = '1';
  checkViewer(() => assert.equal(call('load', replay).error?.code, 'REPLAY_FINANCIAL_MISMATCH'));
});

test('seek matches event-derived snapshots through bankruptcy and Match end', () => {
  const replay = read('replay.json');
  const { snapshots } = read('snapshots.json');
  for (const turn of ['0', '1', '2', '3', '4', '5', '60', '2', '0']) {
    checkViewer(() => assert.deepEqual(call('seek', { replay, turn }), { ok: true, output: snapshots[turn] }, `Turn ${turn}`));
  }
});

test('seek preserves the counter after rejection, job completion and a backward seek', () => {
  const replay = read('replay.json');
  const { snapshots } = read('snapshots.json');
  for (const turn of ['1', '2', '4', '1']) {
    checkViewer(() => assert.deepEqual(call('seek', { replay, turn }), { ok: true, output: snapshots[turn] }, `Turn ${turn}`));
  }
});

test('seek projects recorded DRAIN and INJECT quantities without changing RAW cash', () => {
  const replay = read('replay.json');
  const { snapshots } = read('snapshots.json');
  for (const turn of ['10', '11', '12', '10']) {
    checkViewer(() => assert.deepEqual(call('seek', { replay, turn }), { ok: true, output: snapshots[turn] }, `Turn ${turn}`));
  }
});

for (const expectedCode of ['UNKNOWN_SEAT', 'NON_MONOTONIC_TURN']) {
  test(`load rejects ${expectedCode}`, () => {
    const replay = read('replay.json');
    const variant = read('negative-cases.json').cases.find((item) => item.expectedCode === expectedCode);
    const event = replay.events[Number(variant.sequence) - 1];
    if (variant.payload) Object.assign(event.payload, variant.payload);
    if (variant.turn !== undefined) event.turn = variant.turn;

    checkViewer(() => {
      const response = call('load', replay);
      assert.equal(response.ok, false);
      assert.equal(response.error.code, expectedCode);
      assert.equal(typeof response.error.reason, 'string');
      assert(response.error.reason.length > 0);
    });
  });
}
