import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const crate = 'economy-engine';

export class MissingImplementationError extends Error {
  name = 'MissingImplementationError';
  code = 'RED_MISSING_IMPLEMENTATION';
}

export function call(op, input) {
  const binary = process.env.AGENTCAPITAL_BIN_ENGINE;
  if (!binary && !existsSync(join(root, 'Cargo.toml'))) {
    throw new MissingImplementationError(`No ${crate} workspace or AGENTCAPITAL_BIN_ENGINE.`);
  }

  const cargoName = process.platform === 'win32' ? 'cargo.exe' : 'cargo';
  const installedCargo = join(homedir(), '.cargo', 'bin', cargoName);
  const command = binary || (existsSync(installedCargo) ? installedCargo : cargoName);
  const args = binary ? [] : ['run', '--offline', '--quiet', '-p', crate, '--'];
  const result = spawnSync(command, args, {
    cwd: root,
    input: JSON.stringify({ schemaVersion: '0.8', op, input }),
    encoding: 'utf8',
  });
  if (result.error?.code === 'ENOENT') {
    throw new MissingImplementationError(`Executable unavailable: ${command}`);
  }
  if (result.error) throw result.error;
  if (!binary && result.status !== 0 && /package ID specification .*economy-engine.* did not match any packages|package\(s\) `economy-engine` not found in workspace/.test(result.stderr)) {
    throw new MissingImplementationError(`Workspace has no ${crate} package.`);
  }
  if (result.status !== 0) {
    throw new Error(`${crate} exited with ${result.signal ?? result.status}: ${result.stderr}`);
  }
  return JSON.parse(result.stdout);
}
