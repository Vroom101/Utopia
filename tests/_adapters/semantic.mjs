import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const crate = 'shared-schema';

export class MissingImplementationError extends Error {
  name = 'MissingImplementationError';
  code = 'RED_MISSING_IMPLEMENTATION';
}

export function call(op, input) {
  const binary = process.env.AGENTCAPITAL_BIN_SHARED_SCHEMA;
  if (!binary && !existsSync(join(root, 'crates', crate, 'Cargo.toml'))) {
    throw new MissingImplementationError(`RED_MISSING_IMPLEMENTATION: no ${crate} package or binary override`);
  }

  const cargoName = process.platform === 'win32' ? 'cargo.exe' : 'cargo';
  const installedCargo = join(homedir(), '.cargo', 'bin', cargoName);
  const command = binary || (existsSync(installedCargo) ? installedCargo : cargoName);
  const result = spawnSync(command, binary ? [] : ['run', '--quiet', '-p', crate, '--'], {
    cwd: root,
    input: JSON.stringify({ schemaVersion: '0.8', op, input }),
    encoding: 'utf8',
  });
  if (result.error?.code === 'ENOENT' && binary) {
    throw new MissingImplementationError(`RED_MISSING_IMPLEMENTATION: executable unavailable: ${command}`);
  }
  if (result.error?.code === 'ENOENT') throw new Error('BLOCKED_TOOLCHAIN: Cargo is unavailable');
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`${crate} exited with ${result.signal ?? result.status}: ${result.stderr}`);
  }
  return JSON.parse(result.stdout);
}
