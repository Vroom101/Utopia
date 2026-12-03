import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { call } from '../_adapters/viewer.mjs';

const fixtures = new URL('../../fixtures/viewer/', import.meta.url);
const read = (name) => JSON.parse(readFileSync(new URL(name, fixtures), 'utf8'));
const replay = read('replay.json');
const { snapshots } = read('snapshots.json');
const seek = (turn, doc = replay) => call('seek', { replay: doc, turn });

test('every snapshot in snapshots.json is reproduced', () => {
  for (const [turn, expected] of Object.entries(snapshots)) {
    assert.deepEqual(seek(turn), { ok: true, output: expected }, `Turn ${turn}`);
  }
});

test('seek 60 then 4 equals a fresh seek 4, and repeated seeks are identical', () => {
  seek('60');
  const afterFull = seek('4');
  assert.deepEqual(afterFull, seek('4'));
  assert.deepEqual(afterFull, { ok: true, output: snapshots['4'] });
  assert.deepEqual(seek('60'), seek('60'));
});

test('sampled Turns across 0 to 60 seek, and forward and backward orders agree', () => {
  const turns = Array.from({ length: 13 }, (_, i) => String(i * 5));
  const forward = turns.map((t) => seek(t));
  const backward = [...turns].reverse().map((t) => seek(t)).reverse();
  assert.deepEqual(forward, backward);
  for (const response of forward) assert.equal(response.ok, true);
});

test('seek does not mutate its input and rejects out-of-range Turns', () => {
  const copy = structuredClone(replay);
  seek('60', copy);
  assert.deepEqual(copy, replay);
  for (const turn of ['61', '-1', '04', 'x']) {
    const response = seek(turn);
    assert.equal(response.ok, false, turn);
    assert.equal(response.error.code, 'INVALID_TURN');
  }
});
