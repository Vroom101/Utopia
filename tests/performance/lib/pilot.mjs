import { sha256Bytes } from './digest.mjs';
import { summarize } from './stats.mjs';

// Pilot instrumentation wrapper. NOT executed in this tranche: runPilotPlan refuses without authorizedPilot.
export const MAX_PILOT_MATCHES = 9;

function canonical(v) {
  if (Array.isArray(v)) return `[${v.map(canonical).join(',')}]`;
  if (v && typeof v === 'object') return `{${Object.keys(v).sort().map(k => `${JSON.stringify(k)}:${canonical(v[k])}`).join(',')}}`;
  return JSON.stringify(v);
}

/** Digest of the authoritative section only; timing and faults are excluded by construction. */
export function authoritativeDigest(record) {
  return sha256Bytes('perf-pilot-authoritative/1\0' + canonical(record.authoritative ?? null));
}

export function evaluateParallelStop(serial, parallel) {
  const reasons = [];
  if (serial.length === 0) return { stop: true, reasons: ['NO_SERIAL_BASELINE'] };
  const par = new Map(parallel.map(r => [r.key, r]));
  for (const s of serial) {
    const p = par.get(s.key);
    if (!p) { reasons.push(`MISSING_PARALLEL_KEY:${s.key}`); continue; }
    if (p.digest !== s.digest) reasons.push(`STATE_DIVERGENCE:${s.key}`);
    if ((p.faults?.length ?? 0) > (s.faults?.length ?? 0)) reasons.push(`FAULT_INFLATION:${s.key}`);
  }
  const known = new Set(serial.map(s => s.key));
  for (const p of parallel) if (!known.has(p.key)) reasons.push(`UNEXPECTED_PARALLEL_KEY:${p.key}`);
  return { stop: reasons.length > 0, reasons };
}

export class PilotRecorder {
  #matches = [];

  constructor({ mode, concurrency } = {}) {
    if (mode === 'serial') {
      if (concurrency != null && concurrency !== 1) throw new RangeError('serial mode has concurrency 1');
      this.concurrency = 1;
    } else if (mode === 'bounded-parallel') {
      if (!Number.isInteger(concurrency) || concurrency < 2 || concurrency > 8) {
        throw new RangeError('bounded-parallel concurrency must be an integer 2..8');
      }
      this.concurrency = concurrency;
    } else throw new RangeError(`unknown mode ${mode}`);
    this.mode = mode;
  }

  addMatch(rec) {
    if (this.#matches.length >= MAX_PILOT_MATCHES) throw new RangeError('pilot is capped at nine Matches');
    this.#matches.push({ ...rec, digest: authoritativeDigest(rec) });
  }

  records() { return this.#matches.map(m => structuredClone(m)); }

  summary() {
    const col = (name) => this.#matches.map(m => m.timing?.[name]).filter(v => typeof v === 'number');
    const wall = summarize(col('wallMs'));
    const verifyMs = col('verifyMs').reduce((a, b) => a + b, 0);
    const verifyBytes = col('verifyBytes').reduce((a, b) => a + b, 0);
    return {
      mode: this.mode, concurrency: this.concurrency, matches: this.#matches.length,
      wallMs: wall, cpuMs: summarize(col('cpuMs')), peakTreeRssBytes: summarize(col('peakTreeRssBytes')),
      storageBytes: summarize(col('storageBytes')),
      startupMs: summarize(this.#matches.flatMap(m => m.timing?.startupMs ?? [])),
      verifyMs: summarize(col('verifyMs')),
      verifyBytesPerSecond: verifyMs > 0 ? verifyBytes / (verifyMs / 1000) : null,
      matchesPerHourSerialWall: wall.sum > 0 ? this.#matches.length / (wall.sum / 3600000) : null,
      faults: this.#matches.reduce((a, m) => a + (m.faults?.length ?? 0), 0),
    };
  }
}

/** executor(match) -> {authoritative, faults, timing}. Never called in dry-run or without authorization. */
export async function runPilotPlan(plan, executor, { dryRun = false, authorizedPilot = false, mode = 'serial', concurrency } = {}) {
  if (plan.matches.length > MAX_PILOT_MATCHES) throw new RangeError('pilot plan exceeds nine Matches');
  const recorder = new PilotRecorder({ mode, concurrency });
  if (dryRun) return { planned: plan.matches.length, executed: 0, mode, concurrency: recorder.concurrency, records: [] };
  if (authorizedPilot !== true) throw new Error('PILOT_NOT_AUTHORIZED: pilot execution requires explicit authorization');
  const results = new Array(plan.matches.length);
  let next = 0;
  const runAttempts = async () => {
    for (;;) {
      const i = next++;
      if (i >= plan.matches.length) return;
      const match = plan.matches[i];
      try {
        const r = await executor(match);
        results[i] = { key: match.key, authoritative: r.authoritative, faults: r.faults ?? [], timing: r.timing ?? {} };
      } catch (error) {
        results[i] = { key: match.key, authoritative: null, faults: [`EXECUTOR_ERROR:${String(error?.message ?? error)}`], timing: {} };
      }
    }
  };
  await Promise.all(Array.from({ length: recorder.concurrency }, runAttempts));
  for (const r of results) recorder.addMatch(r);
  return { planned: plan.matches.length, executed: results.length, mode, concurrency: recorder.concurrency, records: recorder.records(), summary: recorder.summary() };
}
