import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// The replay viewer is a React, TypeScript and PixiJS application (apps/web), not a Rust crate.
// Its playback-state module is exercised through a thin Node harness that speaks the same
// JSON envelope as the Rust adapters: one request on stdin, one response on stdout.
const workspace = fileURLToPath(new URL('../../', import.meta.url));
const defaultHarness = resolve(workspace, 'apps/web/replay-harness.mjs');

export class MissingImplementationError extends Error {
  constructor(reason) {
    super(`RED_MISSING_IMPLEMENTATION: ${reason}`);
    this.name = 'MissingImplementationError';
  }
}

export function call(op, input) {
  const harness = process.env.AGENTCAPITAL_VIEWER_HARNESS || defaultHarness;
  if (!existsSync(harness)) {
    throw new MissingImplementationError('Set AGENTCAPITAL_VIEWER_HARNESS or provide apps/web/replay-harness.mjs.');
  }
  const result = spawnSync(process.execPath, [harness], {
    cwd: workspace,
    input: JSON.stringify({ schemaVersion: '0.8', op, input }),
    encoding: 'utf8',
    windowsHide: true,
    timeout: 120_000,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`Viewer harness exited with ${result.status ?? result.signal}: ${result.stderr}`);
  return JSON.parse(result.stdout);
}
