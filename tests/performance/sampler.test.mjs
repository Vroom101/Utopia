import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { test } from 'node:test';
import { parseSampleLine, startSampler } from './lib/sampler.mjs';

test('sampler line parser keeps only the root tree and converts 100ns CPU units', () => {
  const line = '12.5|10,1,1000,10000000,1500;11,10,2000,5000000,2500;12,1,9999,1,9999';
  const s = parseSampleLine(line, 10);
  assert.equal(s.tMs, 12.5);
  assert.deepEqual(s.rows, [
    { pid: 10, ppid: 1, workingSetBytes: 1000, cpuSeconds: 1, peakWorkingSetBytes: 1500 },
    { pid: 11, ppid: 10, workingSetBytes: 2000, cpuSeconds: 0.5, peakWorkingSetBytes: 2500 },
  ]);
  assert.equal(parseSampleLine('garbage', 10), null);
});

// Live integration (Windows only): a parent holding ~120 MiB with a child process; bounded to ~6 s.
test('live sampler sees a two-process tree and its working set', { skip: process.platform !== 'win32', timeout: 30000 }, async () => {
  const childSrc = 'setTimeout(()=>{},3500)';
  const parentSrc = `const b=Buffer.alloc(120*1024*1024,1);require('child_process').spawn(process.execPath,['-e','${childSrc}'],{stdio:'ignore'});setTimeout(()=>{},3500);`;
  const proc = spawn(process.execPath, ['-e', parentSrc], { stdio: 'ignore' });
  const sampler = startSampler(proc.pid, { intervalMs: 150 });
  await new Promise((r) => setTimeout(r, 4500));
  const agg = await sampler.stop();
  proc.kill();
  assert.ok(agg.sampleCount >= 3, `samples ${agg.sampleCount}`);
  assert.ok(agg.maxPerProcessPeakWorkingSetBytes >= agg.peakTreeWorkingSetBytes * 0.5);
  assert.ok(agg.peakProcessCount >= 2, `processes ${agg.peakProcessCount}`);
  assert.ok(agg.peakTreeWorkingSetBytes > 100 * 1024 * 1024, `peak ${agg.peakTreeWorkingSetBytes}`);
});
