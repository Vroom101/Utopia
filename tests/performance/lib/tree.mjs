// Pure process-tree helpers. The live sampler (sampler.mjs) feeds these.
export function descendants(table, rootPid) {
  if (!table.some(r => r.pid === rootPid)) return [];
  const seen = new Set([rootPid]);
  const queue = [rootPid];
  while (queue.length) {
    const parent = queue.shift();
    for (const row of table) {
      if (row.ppid === parent && !seen.has(row.pid)) { seen.add(row.pid); queue.push(row.pid); }
    }
  }
  return [...seen].sort((a, b) => a - b);
}

export function aggregate(samples) {
  if (samples.length === 0) return { sampleCount: 0, peakTreeWorkingSetBytes: null, peakProcessCount: 0, maxPerProcessPeakWorkingSetBytes: null, cpuSecondsObservedLowerBound: null };
  let peak = 0;
  let peakCount = 0;
  let maxPeak = 0;
  const cpuByPid = new Map();
  for (const { rows } of samples) {
    peak = Math.max(peak, rows.reduce((a, r) => a + r.workingSetBytes, 0));
    peakCount = Math.max(peakCount, rows.length);
    for (const r of rows) maxPeak = Math.max(maxPeak, r.peakWorkingSetBytes ?? r.workingSetBytes);
    for (const r of rows) cpuByPid.set(r.pid, Math.max(cpuByPid.get(r.pid) ?? 0, r.cpuSeconds ?? 0));
  }
  const cpu = [...cpuByPid.values()].reduce((a, b) => a + b, 0);
  return { sampleCount: samples.length, peakTreeWorkingSetBytes: peak, peakProcessCount: peakCount, maxPerProcessPeakWorkingSetBytes: maxPeak, cpuSecondsObservedLowerBound: Math.round(cpu * 1e6) / 1e6 };
}
