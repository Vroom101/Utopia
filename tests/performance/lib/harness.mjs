import { measure } from './span.mjs';
import { summarize } from './stats.mjs';
import { SCHEMA_VERSION } from './record.mjs';

/**
 * Run fn(index, phase, signal) for `warmup` + `repetitions` iterations, serially, each bounded by timeoutMs.
 * fn may return { ms, extra, value }; ms overrides the outer wall time (use for inner spans), extra is kept per sample.
 * On timeout the AbortSignal is aborted so the workload can kill any child process.
 * Warmup samples are retained in the record but excluded from the measured summary.
 */
export async function runRepeated({ workload, machine, tools, buildHashes, browser = null, config, fn, notes = null, authoritative = null }) {
  const samples = [];
  const failures = [];
  const total = config.warmup + config.repetitions;
  for (let index = 0; index < total; index++) {
    const phase = index < config.warmup ? 'warmup' : 'measured';
    const ac = new AbortController();
    const r = await measure(() => fn(index, phase, ac.signal), { timeoutMs: config.timeoutMs });
    if (!r.ok) ac.abort();
    const out = r.ok ? (r.value ?? {}) : {};
    const sample = { index, phase, ok: r.ok, ms: r.ok && typeof out.ms === 'number' ? out.ms : r.durationMs };
    if (out.extra !== undefined) sample.extra = out.extra;
    if (!r.ok) {
      sample.error = r.error;
      sample.timedOut = r.timedOut;
      failures.push({ index, phase, error: r.error, timedOut: r.timedOut });
    }
    samples.push(sample);
  }
  const measured = samples.filter(s => s.phase === 'measured');
  const okMs = measured.filter(s => s.ok).map(s => s.ms);
  const failedMeasured = measured.length - okMs.length;
  const phaseKeys = new Set(measured.filter(s => s.ok).flatMap(s => Object.keys(s.extra?.phasesMs ?? {})));
  const phasesMs = Object.fromEntries([...phaseKeys].map(k => [k,
    summarize(measured.filter(s => s.ok && typeof s.extra?.phasesMs?.[k] === 'number').map(s => s.extra.phasesMs[k]))]));
  return {
    schemaVersion: SCHEMA_VERSION,
    status: failedMeasured === 0 ? 'MEASURED' : 'PARTIAL',
    workload, machine, tools, buildHashes, browser, config, samples, failures,
    summary: {
      measured: summarize(okMs), phasesMs, failedMeasured,
      firstSampleMs: samples[0]?.ms ?? null, firstSamplePhase: samples[0]?.phase ?? null,
      note: 'summary covers successful measured samples only; warmup excluded; raw samples above',
    },
    authoritative, notes,
  };
}
