import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const cli = fileURLToPath(new URL('./run.mjs', import.meta.url));
const run = (...args) => spawnSync(process.execPath, [cli, ...args], { encoding: 'utf8', timeout: 30000 });

test('cli dry-run prints the plan, executes nothing and writes nothing', () => {
  const out = mkdtempSync(join(tmpdir(), 'perfcli-'));
  try {
    const r = run('--dry-run', '--workload', 'all', '--out', join(out, 'x'), '--reps', '5');
    assert.equal(r.status, 0, r.stderr);
    const plan = JSON.parse(r.stdout);
    assert.equal(plan.dryRun, true);
    assert.equal(plan.executed, 0);
    assert.ok(plan.workloads.some(w => w.id === 'native_startup' && w.repetitions === 5));
    assert.ok(plan.workloads.find(w => w.id === 'pilot').gated);
    assert.equal(existsSync(join(out, 'x')), false);
  } finally { rmSync(out, { recursive: true, force: true }); }
});
test('cli enforces bounds and rejects unknown or unauthorized workloads', () => {
  for (const args of [['--reps', '999'], ['--warmup', '50'], ['--timeout-ms', '99999999'], ['--workload', 'calibration'], ['--workload', 'tournament'], ['--parallel', '4']]) {
    const r = run('--dry-run', ...args);
    assert.notEqual(r.status, 0, args.join(' '));
    assert.match(r.stderr, /refused|unknown|limit/i);
  }
});
