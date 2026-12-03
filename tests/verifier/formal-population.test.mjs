import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { evaluateDevelopmentMetrics } from './development-metrics.mjs';

const review = JSON.parse(readFileSync(new URL(
  '../../../reports/owner_review/FORMAL_DEV_SCHEDULE_MANIFEST.json', import.meta.url)));
const bindings = { inventorySha256: 'ae'.repeat(32), verifierSha256: 'ed'.repeat(32) };

// Test the Phase A consumer in isolation. Actual trust comes from the verifier
// subprocess, whose wire admission is exercised by formal_population_test.py.
function syntheticReport() {
  const matches = review.matchesOrdered.map(match => {
    const retry = match.matchIndex === '431';
    return {
      armId: match.armId, matchIndex: match.matchIndex, matchEvidenceId: match.matchEvidenceId,
      acceptedAttempt: retry ? '2' : '1',
      attempts: [
        ...(retry ? [{ attempt: '1', disposition: 'VOIDED', voidReason: 'HOST_CRASH' }] : []),
        { attempt: retry ? '2' : '1', disposition: 'COMPLETED', voidReason: null },
      ],
      seatRows: match.seats.map(({ seatId, lineupSlot, policyId, policyIdentitySha256, calibrationRole }) => {
        const profit = 100 * Number(match.tierId) + 10 * Number(lineupSlot) + Number(seatId);
        return { seatId, lineupSlot, policyId, policyIdentitySha256, calibrationRole, profitMgc: String(profit),
          finalMarkMgc: String(10_000_000 + profit), attemptsUsed: '0' };
      }),
    };
  });
  return {
    matches, evidenceClass: 'OFFLINE_CALIBRATION_NOT_TOURNAMENT', schemaRevision: 'offline-cal-2',
    verdict: 'OFFLINE_TRACE_VERIFIED', coverage: 'FULL_MATRIX', coverageComplete: true,
    planSha256: review.planTypedSha256, suiteId: 'CAL_DEV_STAGE2_V1', inventorySha256: bindings.inventorySha256,
    publicCalibration: 'NOT_CALIBRATED', rankedAuthorization: 'NONE', execution: 'EXECUTION_NOT_VERIFIED',
    missing: [], failedChecks: [],
  };
}

test('432 synthetic admissions reconcile 2,592 Seat rows and each exact policy/Tier/Seat sum', (t) => {
  const report = syntheticReport();
  const start = performance.now();
  const diagnostics = evaluateDevelopmentMetrics(report, bindings);
  t.diagnostic(`synthetic development evaluator aggregation and serialization: ${(performance.now() - start).toFixed(3)} ms`);
  const result = JSON.parse(diagnostics);
  assert.equal(result.matchCount, '432');
  assert.equal(result.seatRowCount, '2592');
  assert.equal(result.tiers.length, 3);
  let seats = 0;
  for (const [tier, tierResult] of result.tiers.entries()) {
    assert.equal(tierResult.policies.length, 6);
    for (const [slot, policy] of tierResult.policies.entries()) {
      assert.equal(policy.n, '144');
      assert.equal(policy.seats.length, 6);
      for (const [seat, summary] of policy.seats.entries()) {
        assert.equal(summary.seatId, String(seat));
        assert.equal(summary.n, '24');
        assert.equal(summary.sumMgc, String(24 * (100 * tier + 10 * slot + seat)));
        seats += Number(summary.n);
      }
    }
  }
  assert.equal(seats, 2592);
});

const mutations = [
  ['missing Match', 'MATCH_COVERAGE', report => report.matches.pop()],
  ['duplicate Match at original population size', 'MATCH_COVERAGE', report => { report.matches[431] = report.matches[0]; }],
  ['extra Match at original population size', 'MATCH_COVERAGE', report => { report.matches[431].matchIndex = '432'; }],
  ['wrong arm', 'MATCH_BINDING', (report, match) => { match.armId = 'other'; }],
  ['wrong Stage/suite', 'VERIFIED_REPORT', report => { report.suiteId = 'ENUMERATION_ONLY_STAGE3_V1'; }],
  ['wrong rotation assignment', 'SEAT_ASSIGNMENT', (report, match) => { match.seatRows[0].lineupSlot = '0'; }],
  ['wrong Seat', 'SEAT_COVERAGE', (report, match) => { match.seatRows[5].seatId = '0'; }],
  ['wrong policy identity', 'POLICY_IDENTITY', (report, match) => { match.seatRows[5].policyIdentitySha256 = '11'.repeat(32); }],
  ['unverified result', 'VERIFIED_REPORT', report => { report.verdict = 'OFFLINE_VERIFICATION_FAILED'; }],
  ['incorrect selected attempt', 'MATCH_ATTEMPT', (report, match) => { match.acceptedAttempt = '1'; }],
  ['retry gap', 'MATCH_ATTEMPT', (report, match) => { match.attempts[1].attempt = '3'; }],
  ['retry exhaustion', 'MATCH_ATTEMPT', (report, match) => {
    match.attempts = [1, 2, 3].map(attempt => ({ attempt: String(attempt), disposition: 'VOIDED', voidReason: 'HOST_CRASH' }));
    match.acceptedAttempt = '3';
  }],
  ['corrupted delivery digest', 'VERIFIED_REPORT', report => { report.inventorySha256 = '00'.repeat(32); }],
];

for (const [name, error, mutate] of mutations) {
  test(`complete-population consumer rejects ${name}`, () => {
    const report = syntheticReport();
    mutate(report, report.matches[431]);
    assert.throws(() => evaluateDevelopmentMetrics(report, bindings), { message: error });
  });
}
