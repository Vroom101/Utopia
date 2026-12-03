import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { summarize } from './lib/stats.mjs';
import { measure } from './lib/span.mjs';
import { descendants, aggregate } from './lib/tree.mjs';
import { textureBudget } from './lib/texture.mjs';
import { analyzeFrames } from './lib/frames.mjs';
import { PilotRecorder, evaluateParallelStop, authoritativeDigest, runPilotPlan } from './lib/pilot.mjs';
import { validateRun } from './lib/record.mjs';
import { inventory } from './lib/storage.mjs';
import { validateProfiles } from './lib/profiles.mjs';

const MiB = 1024 * 1024;

test('stats: nearest-rank p50/p95 with known samples', () => {
  assert.deepEqual(summarize([50, 10, 40, 20, 30]), { n: 5, min: 10, max: 50, mean: 30, p50: 30, p95: 50, sum: 150 });
  const twenty = Array.from({ length: 20 }, (_, i) => i + 1);
  assert.equal(summarize(twenty).p95, 19);
  assert.equal(summarize(twenty).p50, 10);
});
test('stats: empty is explicit nulls and bad samples are rejected', () => {
  assert.deepEqual(summarize([]), { n: 0, min: null, max: null, mean: null, p50: null, p95: null, sum: null });
  assert.throws(() => summarize([1, NaN]));
  assert.throws(() => summarize([1, -1]));
});

test('span: duration from injected clock, success', async () => {
  let t = 100;
  const clock = () => t;
  const r = await measure(async () => { t += 5; return 'x'; }, { clock });
  assert.deepEqual([r.ok, r.durationMs, r.error, r.timedOut, r.value], [true, 5, null, false, 'x']);
});
test('span: thrown error is a recorded failure with its duration', async () => {
  let t = 0;
  const r = await measure(async () => { t += 7; throw new Error('boom'); }, { clock: () => t });
  assert.equal(r.ok, false);
  assert.equal(r.durationMs, 7);
  assert.match(r.error, /boom/);
});
test('span: timeout is a failure, not a hang', async () => {
  const r = await measure(() => new Promise(() => {}), { timeoutMs: 30 });
  assert.equal(r.ok, false);
  assert.equal(r.timedOut, true);
  assert.ok(r.durationMs >= 25);
});

test('tree: descendants of root only, cycle safe', () => {
  const table = [
    { pid: 1, ppid: 0 }, { pid: 100, ppid: 1 }, { pid: 101, ppid: 100 }, { pid: 102, ppid: 101 },
    { pid: 200, ppid: 1 }, { pid: 1100, ppid: 102 }, { pid: 99, ppid: 102 },
  ];
  assert.deepEqual(descendants(table, 100), [99, 100, 101, 102, 1100]);
  const cyc = [{ pid: 5, ppid: 6 }, { pid: 6, ppid: 5 }];
  assert.deepEqual(descendants(cyc, 5), [5, 6]);
  assert.deepEqual(descendants(table, 4242), []);
});
test('tree: aggregate peaks are per-sample sums, cpu is per-pid max lower bound', () => {
  const samples = [
    { tMs: 0, rows: [{ pid: 1, workingSetBytes: 10, cpuSeconds: 0.1, peakWorkingSetBytes: 12 }] },
    { tMs: 100, rows: [{ pid: 1, workingSetBytes: 20, cpuSeconds: 0.5 }, { pid: 2, workingSetBytes: 30, cpuSeconds: 0.2, peakWorkingSetBytes: 40 }] },
    { tMs: 200, rows: [{ pid: 2, workingSetBytes: 5, cpuSeconds: 0.4 }] },
  ];
  assert.deepEqual(aggregate(samples), { sampleCount: 3, peakTreeWorkingSetBytes: 50, peakProcessCount: 2, maxPerProcessPeakWorkingSetBytes: 40, cpuSecondsObservedLowerBound: 0.9 });
  assert.deepEqual(aggregate([]), { sampleCount: 0, peakTreeWorkingSetBytes: null, peakProcessCount: 0, maxPerProcessPeakWorkingSetBytes: null, cpuSecondsObservedLowerBound: null });
});

test('texture: exact bytes, mip chain, targets labelled provisional', () => {
  const meta = { format: 'RGBA8', pages: [{ id: 'a', width: 2048, height: 2048 }, { id: 'b', width: 1024, height: 512 }] };
  const r = textureBudget(meta);
  assert.equal(r.residentBytes, 2048 * 2048 * 4 + 1024 * 512 * 4);
  assert.equal(r.targetStatus, 'PROVISIONAL_TARGET_NOT_ACHIEVEMENT');
  assert.equal(r.desktop.limitBytes, 64 * MiB);
  assert.equal(r.mobile.limitBytes, 32 * MiB);
  assert.deepEqual([r.desktop.within, r.mobile.within], [true, true]);
  assert.deepEqual(r.pageViolations, []);
  const mip = textureBudget({ ...meta, mipmaps: true });
  let expected = 0;
  for (const [w0, h0] of [[2048, 2048], [1024, 512]]) {
    for (let w = w0, h = h0; ; w = Math.max(1, w >> 1), h = Math.max(1, h >> 1)) {
      expected += w * h * 4;
      if (w === 1 && h === 1) break;
    }
  }
  assert.equal(mip.residentBytes, expected);
});
test('texture: mobile limit and page-size violations are reported', () => {
  const meta = { format: 'RGBA8', pages: [{ id: 'big', width: 4096, height: 2048 }, { id: 'p2', width: 2048, height: 2048 }] };
  const r = textureBudget(meta);
  assert.deepEqual(r.pageViolations, ['big']);
  assert.equal(r.residentBytes, 48 * MiB);
  assert.deepEqual([r.desktop.within, r.mobile.within], [true, false]);
});
test('texture: DPR cap and render target bytes are separate from textures', () => {
  const r = textureBudget({ format: 'RGBA8', pages: [] }, { renderTarget: { cssWidth: 100, cssHeight: 50, dpr: 3 } });
  assert.equal(r.effectiveDpr, 2);
  assert.equal(r.renderTargetBytes, 200 * 100 * 4);
  assert.equal(r.residentBytes, 0);
  assert.throws(() => textureBudget({ format: 'XYZ', pages: [] }));
});

test('frames: intervals, p95, dropped frames, targets provisional', () => {
  const ts = [0];
  for (let i = 0; i < 99; i++) ts.push(ts.at(-1) + 16);
  ts.push(ts.at(-1) + 50);
  const r = analyzeFrames(ts, { budgetMs: 16.7 });
  assert.equal(r.intervals, 100);
  assert.equal(r.p50, 16);
  assert.equal(r.p95, 16);
  assert.equal(r.max, 50);
  assert.equal(r.droppedFrames, 1);
  assert.equal(r.p95WithinProvisionalTarget, true);
  assert.equal(analyzeFrames([5]).intervals, 0);
  assert.throws(() => analyzeFrames([0, 10, 5]));
});

const rec = (key, auth, faults = [], timing = {}) => ({ key, authoritative: auth, faults, timing });
test('pilot digest: timing never enters the authoritative digest', () => {
  const a = authoritativeDigest(rec('m1', { z: 1, a: [1, 2] }, [], { wallMs: 1 }));
  const b = authoritativeDigest(rec('m1', { a: [1, 2], z: 1 }, [], { wallMs: 99999 }));
  assert.match(a, /^[0-9a-f]{64}$/);
  assert.equal(a, b);
  assert.notEqual(a, authoritativeDigest(rec('m1', { a: [1, 3], z: 1 })));
});
const side = (specs) => specs.map(([key, v, faults = []]) => ({ key, digest: authoritativeDigest(rec(key, v)), faults }));
test('pilot stop: identical serial and parallel passes continue', () => {
  const s = side([['m1', { x: 1 }], ['m2', { x: 2 }]]);
  assert.deepEqual(evaluateParallelStop(s, structuredClone(s)), { stop: false, reasons: [] });
});
test('pilot stop: divergence, fault inflation, missing and unexpected keys all stop', () => {
  const serial = side([['m1', { x: 1 }], ['m2', { x: 2 }, ['E1']]]);
  const diverge = side([['m1', { x: 9 }], ['m2', { x: 2 }, ['E1']]]);
  assert.deepEqual(evaluateParallelStop(serial, diverge).reasons, ['STATE_DIVERGENCE:m1']);
  const inflate = side([['m1', { x: 1 }, ['TIMEOUT']], ['m2', { x: 2 }, ['E1', 'E1']]]);
  assert.deepEqual(evaluateParallelStop(serial, inflate).reasons, ['FAULT_INFLATION:m1', 'FAULT_INFLATION:m2']);
  assert.deepEqual(evaluateParallelStop(serial, side([['m1', { x: 1 }]])).reasons, ['MISSING_PARALLEL_KEY:m2']);
  const extra = [...side([['m1', { x: 1 }], ['m2', { x: 2 }, ['E1']]]), ...side([['m3', {}]])];
  assert.deepEqual(evaluateParallelStop(serial, extra).reasons, ['UNEXPECTED_PARALLEL_KEY:m3']);
  assert.deepEqual(evaluateParallelStop([], []).reasons, ['NO_SERIAL_BASELINE']);
  assert.equal(evaluateParallelStop(serial, inflate).stop, true);
});
test('pilot stop: fewer parallel faults than serial is not inflation', () => {
  const serial = side([['m1', { x: 1 }, ['E1']]]);
  assert.equal(evaluateParallelStop(serial, side([['m1', { x: 1 }]])).stop, false);
});

test('pilot recorder: spans, mode validation, nine-match cap, throughput', () => {
  assert.throws(() => new PilotRecorder({ mode: 'bounded-parallel', concurrency: 1 }));
  assert.throws(() => new PilotRecorder({ mode: 'serial', concurrency: 2 }));
  assert.throws(() => new PilotRecorder({ mode: 'weird' }));
  const r = new PilotRecorder({ mode: 'serial' });
  for (let i = 0; i < 9; i++) {
    r.addMatch({ key: `m${i}`, authoritative: { i }, faults: [], timing: {
      wallMs: 1000, cpuMs: 800, peakTreeRssBytes: 1000 + i, storageBytes: 100, startupMs: [10, 20], verifyMs: 500, verifyBytes: 1000 } });
  }
  assert.throws(() => r.addMatch({ key: 'm9', authoritative: {}, faults: [], timing: {} }), /nine/i);
  const s = r.summary();
  assert.equal(s.matches, 9);
  assert.equal(s.wallMs.sum, 9000);
  assert.equal(s.peakTreeRssBytes.max, 1008);
  assert.equal(s.verifyBytesPerSecond, 2000);
  assert.equal(s.matchesPerHourSerialWall, 9 / (9000 / 3600000));
  assert.equal(s.startupMs.n, 18);
  assert.equal(s.mode, 'serial');
  assert.equal(r.records().length, 9);
});

test('pilot plan: dry-run never executes; pilot needs explicit authorization', async () => {
  let calls = 0;
  const executor = async () => { calls++; return { authoritative: {}, faults: [], timing: {} }; };
  const plan = { matches: [{ key: 'a' }, { key: 'b' }] };
  const dry = await runPilotPlan(plan, executor, { dryRun: true, mode: 'serial' });
  assert.equal(calls, 0);
  assert.equal(dry.executed, 0);
  assert.equal(dry.planned, 2);
  await assert.rejects(runPilotPlan(plan, executor, { mode: 'serial' }), /PILOT_NOT_AUTHORIZED/);
  assert.equal(calls, 0);
});
test('pilot plan: bounded pool respects concurrency and captures executor failures', async () => {
  let active = 0, peak = 0;
  const executor = async (m) => {
    active++; peak = Math.max(peak, active);
    await new Promise(r => setTimeout(r, 15));
    active--;
    if (m.key === 'bad') throw new Error('fail');
    return { authoritative: { k: m.key }, faults: [], timing: { wallMs: 1 } };
  };
  const plan = { matches: ['a', 'b', 'bad', 'd', 'e'].map(key => ({ key })) };
  const out = await runPilotPlan(plan, executor, { authorizedPilot: true, mode: 'bounded-parallel', concurrency: 2 });
  assert.equal(peak, 2);
  assert.equal(out.executed, 5);
  assert.equal(out.records.find(r => r.key === 'bad').faults[0].startsWith('EXECUTOR_ERROR'), true);
  const serial = await runPilotPlan(plan, executor, { authorizedPilot: true, mode: 'serial' });
  assert.equal(serial.records.map(r => r.key).join(), 'a,b,bad,d,e');
});

const validRun = () => ({
  schemaVersion: 'perf-run/1', status: 'MEASURED', workload: { id: 'w', fixtureSha256: { f: 'ab' } },
  machine: { os: 'win32', osRelease: '10', arch: 'x64', cpuModel: 'x', cpuCount: 8, totalMemBytes: 1 },
  tools: { node: 'v23' }, buildHashes: { exe: 'ab' }, browser: null,
  config: { warmup: 1, repetitions: 2, timeoutMs: 1000, mode: 'serial', concurrency: 1 },
  samples: [{ index: 0, phase: 'warmup', ok: true, ms: 1 }, { index: 1, phase: 'measured', ok: true, ms: 2 }, { index: 2, phase: 'measured', ok: false, ms: 3, error: 'e' }],
  failures: [{ index: 2, error: 'e' }], summary: { measured: {} }, authoritative: null,
});
test('record: valid run passes; each missing identity field is reported', () => {
  assert.deepEqual(validateRun(validRun()), []);
  for (const k of ['machine', 'tools', 'buildHashes', 'workload', 'config', 'samples']) {
    const r = validRun(); delete r[k];
    assert.ok(validateRun(r).some(e => e.includes(k)), k);
  }
});
test('record: sample counts, failures reconciliation, NOT_RUN reason, bad ms', () => {
  let r = validRun(); r.config.repetitions = 3;
  assert.ok(validateRun(r).some(e => /repetitions/.test(e)));
  r = validRun(); r.failures = [];
  assert.ok(validateRun(r).some(e => /failures/.test(e)));
  r = validRun(); r.samples[1].ms = NaN;
  assert.ok(validateRun(r).some(e => /ms/.test(e)));
  r = { schemaVersion: 'perf-run/1', status: 'NOT_RUN', workload: { id: 'w' } };
  assert.ok(validateRun(r).some(e => /reason/.test(e)));
  r.reason = 'no browser'; r.machine = validRun().machine; r.tools = {}; r.buildHashes = {};
  assert.deepEqual(validateRun(r), []);
  r = validRun(); r.authoritative = { wallMs: 5 };
  assert.ok(validateRun(r).some(e => /authoritative/.test(e)));
});

test('storage inventory: exact bytes, file count, dedup by content, read-only', () => {
  const d = mkdtempSync(join(tmpdir(), 'perfinv-'));
  try {
    mkdirSync(join(d, 'sub'));
    writeFileSync(join(d, 'a.bin'), Buffer.alloc(10, 1));
    writeFileSync(join(d, 'sub', 'b.bin'), Buffer.alloc(10, 1));
    writeFileSync(join(d, 'sub', 'c.txt'), 'xyz');
    assert.deepEqual(inventory(d), { files: 3, bytes: 23, uniqueContentFiles: 2, dedupedBytes: 13 });
  } finally { rmSync(d, { recursive: true, force: true }); }
});

test('mobile profiles: every profile has device, viewport, dpr, tasks, and is NOT_RUN until measured', () => {
  const ok = { schemaVersion: 'mobile-profiles/1', profiles: [{ id: 'p', device: 'phone-class A', viewport: { w: 390, h: 844 }, dpr: 3, orientations: ['portrait'], tasks: ['pan'], status: 'NOT_RUN' }] };
  assert.deepEqual(validateProfiles(ok), []);
  const bad = structuredClone(ok); bad.profiles[0].status = 'MEASURED';
  assert.ok(validateProfiles(bad).some(e => /NOT_RUN/.test(e)));
  const none = structuredClone(ok); none.profiles[0].tasks = [];
  assert.ok(validateProfiles(none).some(e => /tasks/.test(e)));
});
