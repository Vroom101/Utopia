// Run-record schema (perf-run/1). See ../SCHEMA.md. Validation returns a list of error strings.
export const SCHEMA_VERSION = 'perf-run/1';
const STATUSES = new Set(['MEASURED', 'PARTIAL', 'NOT_RUN']);

export function validateRun(run) {
  const e = [];
  if (run?.schemaVersion !== SCHEMA_VERSION) e.push(`schemaVersion must be ${SCHEMA_VERSION}`);
  if (!STATUSES.has(run?.status)) e.push('status must be MEASURED, PARTIAL or NOT_RUN');
  if (!run?.workload?.id) e.push('workload.id missing');
  for (const k of ['machine', 'tools', 'buildHashes']) if (!run?.[k] || typeof run[k] !== 'object') e.push(`${k} missing`);
  if (run?.machine) {
    for (const k of ['os', 'arch', 'cpuModel', 'cpuCount', 'totalMemBytes']) if (run.machine[k] == null) e.push(`machine.${k} missing`);
  }
  if (run?.status === 'NOT_RUN') {
    if (!run.reason) e.push('NOT_RUN requires a reason');
    return e;
  }
  const c = run?.config;
  if (!c || typeof c !== 'object') e.push('config missing');
  else for (const k of ['warmup', 'repetitions', 'timeoutMs', 'mode', 'concurrency']) if (c[k] == null) e.push(`config.${k} missing`);
  if (!Array.isArray(run?.samples)) { e.push('samples missing'); return e; }
  const measured = run.samples.filter(s => s.phase === 'measured');
  const warm = run.samples.filter(s => s.phase === 'warmup');
  if (c && run.status === 'MEASURED') {
    if (measured.length !== c.repetitions) e.push(`measured samples (${measured.length}) != config.repetitions (${c.repetitions})`);
    if (warm.length !== c.warmup) e.push(`warmup samples (${warm.length}) != config.warmup (${c.warmup})`);
  }
  for (const s of run.samples) {
    if (typeof s.ms !== 'number' || !Number.isFinite(s.ms) || s.ms < 0) e.push(`sample ${s.index}: ms invalid`);
    if (typeof s.ok !== 'boolean') e.push(`sample ${s.index}: ok missing`);
  }
  const failed = run.samples.filter(s => s.ok === false).length;
  if (!Array.isArray(run.failures) || run.failures.length !== failed) {
    e.push(`failures list (${run.failures?.length}) must match failed samples (${failed})`);
  }
  if (run.authoritative != null && /"(?:wallMs|cpuMs|ms|durationMs|timing)"/.test(JSON.stringify(run.authoritative))) {
    e.push('authoritative section must not contain timing fields');
  }
  return e;
}
