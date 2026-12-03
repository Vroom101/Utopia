import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const workspace = fileURLToPath(new URL('../../', import.meta.url));
const crate = 'tournament-runner';
const binaryVariable = 'AGENTCAPITAL_BIN_SCHEDULER';

export class MissingImplementationError extends Error {
  name = 'MissingImplementationError';
  code = 'RED_MISSING_IMPLEMENTATION';
}

export function call(op, input) {
  const configured = process.env[binaryVariable];
  const cargoName = process.platform === 'win32' ? 'cargo.exe' : 'cargo';
  const homeCargo = join(homedir(), '.cargo', 'bin', cargoName);
  if (!configured && !existsSync(join(workspace, 'Cargo.toml'))) {
    throw new MissingImplementationError(`No ${crate} workspace or ${binaryVariable} binary`);
  }
  const command = configured ? resolve(configured) : (existsSync(homeCargo) ? homeCargo : cargoName);
  const args = configured ? [] : ['run', '--offline', '--quiet', '-p', crate, '--'];
  const result = spawnSync(command, args, {
    cwd: workspace,
    input: JSON.stringify({ schemaVersion: '0.8', op, input }),
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  });
  if (result.error?.code === 'ENOENT') {
    throw new MissingImplementationError(`Cannot find ${command} for ${crate}`);
  }
  if (result.error) throw result.error;
  if (!configured && /error: package\(s\).* (?:did not match any packages|not found in workspace)/.test(result.stderr)) {
    throw new MissingImplementationError(`No Cargo package named ${crate}`);
  }
  if (result.status !== 0) {
    throw new Error(`${crate} CLI failed (${result.signal ?? result.status}): ${result.stderr}`);
  }
  return JSON.parse(result.stdout);
}
