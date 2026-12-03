import assert from 'node:assert/strict';
import { test } from 'node:test';
import { runRepeated } from './lib/harness.mjs';
import { validateRun } from './lib/record.mjs';

const base = { workload: { id: 'w' }, machine: { os: 'x', arch: 'x', cpuModel: 'x', cpuCount: 1, totalMemBytes: 1 }, tools: {}, buildHashes: {}, browser: null,
  config: { warmup: 1, repetitions: 3, timeoutMs: 100, mode: 'serial', concurrency: 1 } };

test('runRepeated: warmup excluded from summary, failures and timeouts recorded, record validates', async () => {
  let n = 0;
  const run = await runRepeated({ ...base, fn: async () => {
    n++;
    if (n === 3) throw new Error('flaky');
    if (n === 4) await new Promise(() => {});
    return { value: n };
  } });
  assert.equal(n, 4);
  assert.deepEqual(run.samples.map(s => [s.phase, s.ok]), [['warmup', true], ['measured', true], ['measured', false], ['measured', false]]);
  assert.equal(run.failures.length, 2);
  assert.equal(run.failures[1].timedOut, true);
  assert.equal(run.summary.measured.n, 1);
  assert.equal(run.summary.failedMeasured, 2);
  assert.equal(run.status, 'PARTIAL');
  assert.deepEqual(validateRun(run), []);
});
test('runRepeated: all ok is MEASURED and keeps per-sample extras', async () => {
  const run = await runRepeated({ ...base, config: { ...base.config, warmup: 0, repetitions: 2 }, fn: async (i) => ({ extra: { phasesMs: { a: i } } }) });
  assert.equal(run.status, 'MEASURED');
  assert.deepEqual(run.samples.map(s => s.extra.phasesMs.a), [0, 1]);
  assert.equal(run.summary.phasesMs.a.n, 2);
  assert.equal(run.summary.phasesMs.a.max, 1);
  assert.deepEqual(validateRun(run), []);
});
