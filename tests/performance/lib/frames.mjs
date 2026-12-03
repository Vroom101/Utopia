import { summarize } from './stats.mjs';

// Frame-interval analysis from rAF timestamps. 16.7 / 33.3 ms p95 are PROVISIONAL TARGETS.
export const FRAME_TARGETS = Object.freeze({ desktopP95Ms: 16.7, mobileP95Ms: 33.3 });

export function analyzeFrames(timestamps, { budgetMs = FRAME_TARGETS.desktopP95Ms } = {}) {
  const intervals = [];
  for (let i = 1; i < timestamps.length; i++) {
    const d = timestamps[i] - timestamps[i - 1];
    if (d < 0) throw new RangeError('non-monotonic frame timestamps');
    intervals.push(d);
  }
  const s = summarize(intervals);
  return {
    intervals: s.n, p50: s.p50, p95: s.p95, max: s.max, mean: s.mean, budgetMs,
    droppedFrames: intervals.filter(d => d > 1.5 * budgetMs).length,
    p95WithinProvisionalTarget: s.n === 0 ? null : s.p95 <= budgetMs,
    targetStatus: 'PROVISIONAL_TARGET_NOT_ACHIEVEMENT',
  };
}
