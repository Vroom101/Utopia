// Descriptive statistics over raw timing samples. Nearest-rank percentiles (no interpolation).
export function percentile(sorted, p) {
  if (sorted.length === 0) return null;
  const rank = Math.max(1, Math.ceil((p / 100) * sorted.length));
  return sorted[Math.min(rank, sorted.length) - 1];
}

export function summarize(samples) {
  for (const s of samples) {
    if (typeof s !== 'number' || !Number.isFinite(s) || s < 0) throw new RangeError(`invalid sample ${s}`);
  }
  if (samples.length === 0) return { n: 0, min: null, max: null, mean: null, p50: null, p95: null, sum: null };
  const sorted = [...samples].sort((a, b) => a - b);
  const sum = sorted.reduce((a, b) => a + b, 0);
  return { n: sorted.length, min: sorted[0], max: sorted.at(-1), mean: sum / sorted.length, p50: percentile(sorted, 50), p95: percentile(sorted, 95), sum };
}
