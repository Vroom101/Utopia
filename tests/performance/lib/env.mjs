import { readFileSync, statSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import os from 'node:os';

import { sha256File } from './digest.mjs';
export { sha256File };

function version(cmd, args) {
  const r = spawnSync(cmd, args, { encoding: 'utf8', timeout: 10000 });
  return r.error || r.status !== 0 ? null : r.stdout.trim().split('\n')[0];
}

function powerScheme() {
  if (process.platform !== 'win32') return null;
  const r = spawnSync('powercfg', ['/getactivescheme'], { encoding: 'utf8', timeout: 10000 });
  return r.status === 0 ? r.stdout.trim() : null;
}

/** Machine identity. Hostname and user names are deliberately not recorded. */
export function machineIdentity() {
  const cpus = os.cpus();
  return {
    os: process.platform, osRelease: os.release(), osVersion: os.version(), arch: os.arch(),
    cpuModel: cpus[0]?.model ?? 'unknown', cpuCount: cpus.length, totalMemBytes: os.totalmem(),
    freeMemBytesAtStart: os.freemem(), powerScheme: powerScheme(),
  };
}

export function toolVersions() {
  return {
    node: process.version,
    cargo: version('cargo', ['--version']),
    rustc: version('rustc', ['--version']),
    python: version('python', ['--version']),
  };
}

export function hashFiles(map) {
  const out = {};
  for (const [name, path] of Object.entries(map)) {
    out[name] = { path, bytes: statSync(path).size, sha256: sha256File(path) };
  }
  return out;
}
