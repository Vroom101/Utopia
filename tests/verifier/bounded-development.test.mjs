import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';

const runner = fileURLToPath(new URL('./run-bounded-development.mjs', import.meta.url));

test('wrong verifier image is rejected before any evidence access or process launch', () => {
  const result = spawnSync(process.execPath, [
    runner, process.execPath, '0'.repeat(64), 'missing-evidence-directory', '1'.repeat(64),
  ], { encoding: 'utf8', timeout: 15000 });
  assert.ifError(result.error);
  assert.equal(result.status, 1);
  assert.equal(result.stdout, '');
  assert.equal(result.stderr.trim(), 'VERIFIER_IMAGE_MISMATCH');
});
