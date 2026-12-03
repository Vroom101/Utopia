import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { homedir } from 'node:os';

const root = fileURLToPath(new URL('../../', import.meta.url));

export class MissingImplementationError extends Error {
  constructor() {
    super('RED_MISSING_IMPLEMENTATION: verifier crate or AGENTCAPITAL_BIN_VERIFIER is required');
    this.name = 'MissingImplementationError';
  }
}

export async function call(op, { bundle, chain }) {
  const binary = process.env.AGENTCAPITAL_BIN_VERIFIER;
  if (!binary && !existsSync(join(root, 'Cargo.toml'))) {
    throw new MissingImplementationError();
  }
  const cargoPath = join(homedir(), '.cargo', 'bin', process.platform === 'win32' ? 'cargo.exe' : 'cargo');
  const cargo = existsSync(cargoPath) ? cargoPath : 'cargo';
  // INTERFACE_FREEZE.md transports exact bytes as base64 keyed by bundle-relative path.
  const result = spawnSync(binary || cargo, binary ? [] : ['run', '--quiet', '-p', 'verifier', '--'], {
    cwd: root,
    input: JSON.stringify({
      schemaVersion: '0.8',
      op,
      input: { bundle: Object.fromEntries([...bundle].map(([path, bytes]) => [path, bytes.toString('base64')])), chain },
    }),
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error?.code === 'ENOENT') throw new MissingImplementationError();
  if (!binary && /package\(s\) `verifier` not found/.test(result.stderr ?? '')) {
    throw new MissingImplementationError();
  }
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`Verifier exited with ${result.status ?? result.signal}: ${result.stderr}`);
  return JSON.parse(result.stdout);
}
