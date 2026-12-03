import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const workspace = fileURLToPath(new URL('../../', import.meta.url));
const crate = 'canonical-codec';

export class MissingImplementationError extends Error {
  constructor() {
    super('RED_MISSING_IMPLEMENTATION: canonical-codec binary or Cargo package is missing');
    this.name = 'MissingImplementationError';
  }
}

export function call(op, input) {
  const binary = process.env.AGENTCAPITAL_BIN_CODEC;
  const bundledCargo = join(homedir(), '.cargo', 'bin', process.platform === 'win32' ? 'cargo.exe' : 'cargo');
  if (!binary && !existsSync(join(workspace, 'Cargo.toml'))) throw new MissingImplementationError();
  const result = spawnSync(
    binary || (existsSync(bundledCargo) ? bundledCargo : 'cargo'),
    binary ? [] : ['run', '--quiet', '-p', crate, '--'],
    {
      cwd: workspace,
      input: JSON.stringify({ schemaVersion: '0.8', op, input }),
      encoding: 'utf8',
      maxBuffer: 128 * 1024 * 1024,
      timeout: 120_000,
    },
  );
  if (result.error?.code === 'ENOENT' && binary) throw new MissingImplementationError();
  if (result.error?.code === 'ENOENT') throw new Error('BLOCKED_TOOLCHAIN: Cargo was not found');
  // Cargo can close stdin before reading a large request when the package is absent.
  if (!binary && /package.*canonical-codec.*(not found|did not match)/iu.test(result.stderr)) {
    throw new MissingImplementationError();
  }
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`canonical-codec exited with ${result.status ?? result.signal}: ${result.stderr}`);
  }

  const response = JSON.parse(result.stdout);
  if (response?.ok === true && response.output && typeof response.output === 'object') return response;
  if (response?.ok === false && typeof response.error?.code === 'string'
      && typeof response.error.reason === 'string') return response;
  throw new Error('Invalid canonical-codec adapter response');
}
