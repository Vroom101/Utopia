#!/usr/bin/env node
// Measures archived fixtures with bounded runs.
//   node run.mjs [--workload a,b|all] [--reps N<=20] [--warmup N<=3] [--timeout-ms N<=300000] [--out DIR] [--scratch DIR] [--frames N] [--dry-run]
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { WORKLOADS, engineCli, frameIntervals, mobileProfiles, nativeStartup, pilotNotRun, replayLoadSeek, storageInventory, textureMemory, verifierBundle } from './lib/workloads.mjs';
import { validateRun } from './lib/record.mjs';

const LIMITS = { reps: 20, warmup: 3, timeoutMs: 300000, frames: 600 };
const GATED = new Set(['pilot']);
const NOT_MEASURABLE_HERE = new Set(['texture_memory', 'mobile_profiles', 'pilot']);

function fail(msg) { process.stderr.write(`refused: ${msg}\n`); process.exit(2); }

function parse(argv) {
  const o = { workload: 'all', reps: 5, warmup: 1, timeoutMs: 120000, frames: 120, dryRun: false,
    out: resolve('.scratch', 'performance'), scratch: process.env.W3_PERF_SCRATCH ?? join(tmpdir(), 'agentcapital-performance') };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const val = () => argv[++i] ?? fail(`missing value for ${a}`);
    if (a === '--dry-run') o.dryRun = true;
    else if (a === '--workload') o.workload = val();
    else if (a === '--reps') o.reps = Number(val());
    else if (a === '--warmup') o.warmup = Number(val());
    else if (a === '--timeout-ms') o.timeoutMs = Number(val());
    else if (a === '--frames') o.frames = Number(val());
    else if (a === '--out') o.out = resolve(val());
    else if (a === '--scratch') o.scratch = resolve(val());
    else if (a === '--serial') { /* measurement runs are always serial */ }
    else fail(`unknown option ${a} (parallel measurement runs are not authorized; the pilot is gated)`);
  }
  for (const [k, lim] of [['reps', LIMITS.reps], ['warmup', LIMITS.warmup], ['timeoutMs', LIMITS.timeoutMs], ['frames', LIMITS.frames]]) {
    if (!Number.isInteger(o[k]) || o[k] < 0 || o[k] > lim || (k === 'reps' && o[k] < 1)) fail(`${k} outside limit 0..${lim}`);
  }
  o.ids = o.workload === 'all' ? WORKLOADS : o.workload.split(',');
  for (const id of o.ids) if (!WORKLOADS.includes(id)) fail(`unknown workload ${id}; authorized: ${WORKLOADS.join(', ')}`);
  return o;
}

const o = parse(process.argv.slice(2));
if (o.dryRun) {
  process.stdout.write(JSON.stringify({
    dryRun: true, executed: 0, out: o.out, scratch: o.scratch,
    limits: LIMITS, serial: true,
    workloads: o.ids.map(id => ({ id, repetitions: o.reps, warmup: o.warmup, timeoutMs: o.timeoutMs, gated: GATED.has(id), reportsNotRun: NOT_MEASURABLE_HERE.has(id) })),
  }, null, 2) + '\n');
  process.exit(0);
}

const runners = {
  native_startup: () => nativeStartup(o),
  engine_cli: () => engineCli(o),
  verifier_genuine_match_1: () => verifierBundle(o, 'genuine_match_1'),
  verifier_coverage_G01: () => verifierBundle(o, 'coverage_G01'),
  storage_inventory: async () => storageInventory(),
  replay_genuine: () => replayLoadSeek(o, 'genuine'),
  replay_coverage_G01: () => replayLoadSeek(o, 'coverage_G01'),
  texture_memory: async () => textureMemory(),
  frame_intervals: () => frameIntervals(o),
  mobile_profiles: async () => mobileProfiles(),
  pilot: async () => pilotNotRun(),
};

mkdirSync(o.out, { recursive: true });
mkdirSync(o.scratch, { recursive: true });
let bad = 0;
for (const id of o.ids) {
  let rec;
  try { rec = await runners[id](); } catch (error) {
    rec = { schemaVersion: 'perf-run/1', status: 'NOT_RUN', workload: { id }, reason: `runner error: ${String(error?.stack ?? error)}`, machine: {}, tools: {}, buildHashes: {} };
    bad++;
  }
  rec.startedAtIso = new Date().toISOString();
  const errors = validateRun(rec);
  if (errors.length) { rec.schemaErrors = errors; bad++; }
  writeFileSync(join(o.out, `${id}.json`), JSON.stringify(rec, null, 2));
  process.stdout.write(`${id}: ${rec.status}${errors.length ? ` (schema errors: ${errors.join('; ')})` : ''}\n`);
}
process.exit(bad ? 1 : 0);
