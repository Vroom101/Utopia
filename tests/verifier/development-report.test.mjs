import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { assembleDevelopmentReport } from './development-report.mjs';

const review = new URL('../../../reports/owner_review/', import.meta.url);
const schedule = JSON.parse(readFileSync(new URL('FORMAL_DEV_SCHEDULE_MANIFEST.json', review)));
const anchors = {
  planSha256: schedule.planTypedSha256, inventorySha256: 'e'.repeat(64), verifierSha256: 'f'.repeat(64),
  registerSha256: 'd6ee0f79c064394b53826f4badb08f4bec52bf8194d109c72c090a6a517e70d1',
  assemblerSha256: 'd'.repeat(64),
};
const expected = schedule.matchesOrdered;

function fixture() {
  return {
    anchors, expected, verification: {
      exitCode: '0', requestSha256: 'a'.repeat(64), responseSha256: 'b'.repeat(64),
    },
    performance: { verifierWallNs: '314159', evidenceBytes: '271828', scope: 'SYNTHETIC_FIXTURE' },
    report: {
      evidenceClass: 'OFFLINE_CALIBRATION_NOT_TOURNAMENT', schemaRevision: 'offline-cal-2',
      verdict: 'OFFLINE_TRACE_VERIFIED', failedChecks: [], coverage: 'FULL_MATRIX',
      coverageComplete: true, planSha256: anchors.planSha256, suiteId: 'CAL_DEV_STAGE2_V1',
      inventorySha256: anchors.inventorySha256, missing: [], rankedAuthorization: 'NONE',
      publicCalibration: 'NOT_CALIBRATED', execution: 'EXECUTION_NOT_VERIFIED',
      matches: expected.map(({ armId, matchIndex, matchEvidenceId, tierId, seats }) => ({
        armId, matchIndex, matchEvidenceId,
        acceptedAttempt: '1', attempts: [{ attempt: '1', disposition: 'COMPLETED', voidReason: null }],
        seatRows: seats.map(({ seatId, lineupSlot, policyId, calibrationRole, policyIdentitySha256 }) => {
          const profit = BigInt(lineupSlot) + BigInt(tierId) * 10n;
          return { seatId, lineupSlot, policyId, calibrationRole, policyIdentitySha256,
            profitMgc: String(profit), finalMarkMgc: String(10_000_000n + profit), attemptsUsed: '0' };
        }),
      })),
    },
  };
}

test('all 15 sections cover the full anchored synthetic population and expose missing fields', () => {
  const input = fixture();
  const raw = assembleDevelopmentReport(input);
  const output = JSON.parse(raw);
  const sections = output.sections;
  assert.deepEqual(sections.map(({ number }) => number), Array.from({ length: 15 }, (_, i) => String(i + 1)));
  assert.equal(output.evidenceClass, 'DEVELOPMENT_ONLY');
  assert.equal(output.execution, 'EXECUTION_NOT_VERIFIED');
  assert.equal(output.retailProposals.length, 8);
  assert.ok(output.retailProposals.every(p => p.status === 'PROPOSED_POLICY'));
  assert.equal(sections[0].data.seats.length, 2592);
  assert.equal(sections[1].data.matches.length, 432);
  assert.equal(sections[2].data.length, 3);
  assert.equal(sections[3].data.pairs.length, 2592);
  assert.equal(sections[4].data.seats[0].finalMarkMgc, '10000000');
  assert.equal(sections[6].data.seats[0].attemptCap, '50');
  assert.equal(sections[10].data.bootstrapDraws.length, 2000);
  assert.equal(sections[10].data.seatPermutations.length, 2000);
  assert.equal(sections[11].data.keys.length, 432);
  assert.equal(sections[12].data.verdict, 'OFFLINE_TRACE_VERIFIED');
  assert.equal(sections[13].data.keys[0].acceptedAttempt, '1');
  assert.equal(sections[14].data.verifierWallNs, '314159');
  for (const index of [4, 5, 6, 7, 8, 9, 12, 13, 14]) {
    assert.ok(sections[index].unavailable.length, sections[index].title);
    assert.ok(sections[index].unavailable.every(field => field.status === 'UNAVAILABLE' && field.value === null && field.reason));
  }
  input.expected = [...input.expected].reverse();
  input.report.matches.reverse();
  for (const match of input.report.matches) match.seatRows.reverse();
  assert.equal(assembleDevelopmentReport(input), raw);
});

test('one missing key preserves diagnostics and makes full-population statistics unavailable', () => {
  const input = fixture();
  const missing = input.report.matches.pop();
  Object.assign(input.report, { verdict: 'OFFLINE_INCOMPLETE', coverageComplete: false,
    missing: [{ armId: missing.armId, matchIndex: missing.matchIndex, reason: 'NOT_EXECUTED' }] });
  delete input.performance;
  delete input.verification;
  const { sections } = JSON.parse(assembleDevelopmentReport(input));
  for (const index of [0, 1, 2, 3, 5, 7, 8, 9, 10, 14]) assert.equal(sections[index].status, 'UNAVAILABLE');
  assert.equal(sections[4].data.seats.length, 2586);
  assert.equal(sections[11].data.keys.at(-1).disposition, 'NOT_EXECUTED');
  assert.equal(sections[11].data.keys.at(-1).seats.length, 6);
  assert.equal(sections[12].data.verdict, 'OFFLINE_INCOMPLETE');
  assert.equal(sections[13].data.keys.at(-1).acceptedAttempt, null);
});

test('malformed evidence or inconsistent anchors cannot populate any section', () => {
  for (const mut of [
    input => { delete input.report; },
    input => { input.report.matches.pop(); },
    input => { input.report.matches[431].seatRows[0].finalMarkMgc = 'n/a'; },
    input => { input.report.matches[431].acceptedAttempt = '2'; },
    input => { input.expected = input.expected.slice(1); },
    input => { input.report.inventorySha256 = '0'.repeat(64); },
    input => { input.verification.responseSha256 = 'bad'; },
    input => { input.performance.verifierWallNs = -1; },
  ]) {
    const input = fixture();
    mut(input);
    assert.throws(() => assembleDevelopmentReport(input), /^Error: REPORT_/);
  }
});
