import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { evaluateDevelopmentMetrics } from './development-metrics.mjs';

const review = new URL('../../../reports/owner_review/', import.meta.url);
const schedule = JSON.parse(readFileSync(new URL('FORMAL_DEV_SCHEDULE_MANIFEST.json', review)));
const { policies } = JSON.parse(readFileSync(new URL('FORMAL_DEV_POLICY_IDENTITY_REGISTER.json', review)));
const bindings = { inventorySha256: 'e'.repeat(64), verifierSha256: 'f'.repeat(64) };
const planSha256 = schedule.matchesOrdered[0].planSha256;
const starts = 10_000_000n;
const ratio = (numerator, denominator = 1) => ({ numerator: String(numerator), denominator: String(denominator) });

// Only the key and identity metadata are drawn from the reviewed schedule.
// Every outcome, completion and verifier status here is synthetic.
function report(profitFor = () => 0n) {
  const matches = schedule.matchesOrdered.map((match, index) => ({
    armId: 'ordinary',
    matchIndex: String(index),
    matchEvidenceId: match.matchEvidenceId,
    acceptedAttempt: '1',
    attempts: [{ attempt: '1', disposition: 'COMPLETED', voidReason: null }],
    seatRows: policies.map(({ policy, policyIdentitySha256 }, slot) => {
      const seat = (slot + index % 6) % 6;
      const tier = Math.floor(index / 6) % 3;
      const scenario = Math.floor(index / 18);
      const profit = BigInt(profitFor(slot, tier, seat, scenario, scenario * 6 + index % 6));
      return {
        seatId: String(seat), lineupSlot: String(slot), policyId: policy.policyId,
        calibrationRole: policy.calibrationRole, policyIdentitySha256, attemptsUsed: '0',
        finalMarkMgc: String(starts + profit), profitMgc: String(profit),
      };
    }).sort((a, b) => Number(a.seatId) - Number(b.seatId)),
  }));
  return {
    evidenceClass: 'OFFLINE_CALIBRATION_NOT_TOURNAMENT', schemaRevision: 'offline-cal-2',
    verdict: 'OFFLINE_TRACE_VERIFIED', failedChecks: [], coverage: 'FULL_MATRIX',
    coverageComplete: true, planSha256, suiteId: 'CAL_DEV_STAGE2_V1', inventorySha256: bindings.inventorySha256,
    matches, missing: [], rankedAuthorization: 'NONE', publicCalibration: 'NOT_CALIBRATED',
    execution: 'EXECUTION_NOT_VERIFIED', attemptHistory: 'TRUSTED_PUBLISHER_CLAIM', trustedFacts: [],
  };
}

function evaluate(rows) {
  const diagnostic = JSON.parse(evaluateDevelopmentMetrics(rows, bindings));
  assert.equal(diagnostic.status, 'COMPLETE_DEVELOPMENT_DIAGNOSTICS');
  return diagnostic;
}

test('A1 exact signed Seat boundaries, fractional overshoot and no pooling', () => {
  for (const magnitude of [150_000, 150_001]) {
    const result = evaluate(report((slot, tier, seat) => {
      if (![2, 3].includes(slot) || tier === 2 || seat > 1) return 0;
      return (slot === 2 ? 1 : -1) * (tier === 0 ? 1 : -1) * (seat === 0 ? 1 : -1) * magnitude;
    }));
    const pass = magnitude === 150_000;
    assert.equal(result.seatTolerancePass, pass);
    for (const [tier, slot, sign] of [[0, 2, 1], [1, 2, -1], [0, 3, -1], [1, 3, 1]]) {
      const cells = result.tiers[tier].policies[slot].seats;
      assert.deepEqual(cells[0].deviationMgc, ratio(sign * magnitude));
      assert.deepEqual(cells[1].deviationMgc, ratio(-sign * magnitude));
      assert.equal(cells[0].tolerancePass, pass);
      assert.equal(cells[1].tolerancePass, pass);
    }
  }
  for (const sign of [1, -1]) {
    const result = evaluate(report((slot, tier, seat) =>
      slot === 4 && tier === 0 ? sign * (seat === 0 ? 150_001 : seat === 1 ? -150_000 : 0) : 0));
    assert.deepEqual(result.tiers[0].policies[4].seats[0].deviationMgc, ratio(sign * 900_005, 6));
    assert.equal(result.seatTolerancePass, false);
  }
});

test('A2 exact equal Tier weights with distinct means', () => {
  const result = evaluate(report((slot, tier, seat, scenario) =>
    slot === 2 ? [-11, 4, 21][tier] + Number(seat === 0 && scenario === 0 && tier === 2) : 0));
  const cells = result.tiers.map(({ policies: tierPolicies }) => tierPolicies[2]);
  assert.deepEqual(cells.map((cell) => cell.meanProfitMgc), [ratio(-11), ratio(4), ratio(3025, 144)]);
  assert.deepEqual(cells.map((cell) => cell.n), ['144', '144', '144']);
  assert.deepEqual(result.aggregate[2].meanProfitMgc, ratio(2017, 432));
  assert.deepEqual(result.aggregate[2].meanReturn, ratio(2017, 4_320_000_000n));
});

test('A2 rejects missing Tier, duplicate row and misassigned Seat', () => {
  const absentTier = report();
  absentTier.matches = absentTier.matches.filter((row) => Math.floor(Number(row.matchIndex) / 6) % 3 !== 2);
  assert.throws(() => evaluateDevelopmentMetrics(absentTier, bindings), /MATCH_COVERAGE/);

  const duplicate = report();
  duplicate.matches[0].seatRows[1] = duplicate.matches[0].seatRows[0];
  assert.throws(() => evaluateDevelopmentMetrics(duplicate, bindings), /SEAT_COVERAGE/);

  const misassigned = report();
  const [a, b] = misassigned.matches[0].seatRows;
  [a.seatId, b.seatId] = [b.seatId, a.seatId];
  assert.throws(() => evaluateDevelopmentMetrics(misassigned, bindings), /SEAT_ASSIGNMENT/);
});

test('A3 signed all-negative first-place ties k=1 through 6 allocate exactly 60 per Match', () => {
  const expected = [60, 30, 20, 15, 12, 10];
  for (const [index, perWinner] of expected.entries()) {
    const k = index + 1;
    const result = evaluate(report((slot, tier, _seat, _scenario, tierMatch) =>
      tier === 0 && tierMatch === 0 && slot >= k ? -8 : -7));
    const credits = result.tiers[0].policies.map((policy) => Number(policy.firstPlaceCredit) - 143 * 10);
    assert.deepEqual(credits, Array.from({ length: 6 }, (_, slot) => slot < k ? perWinner : 0));
    assert.equal(credits.reduce((sum, credit) => sum + credit, 0), 60);
    assert.equal(result.tiers[0].creditDenominator, '8640');
  }
  const missing = report();
  missing.matches.pop();
  assert.throws(() => evaluateDevelopmentMetrics(missing, bindings), /MATCH_COVERAGE/);
});

test('A3 exact winner and rank at the upper signed profit boundary', () => {
  const highest = (1n << 127n) - 1n;
  const result = evaluate(report((slot) => slot === 2 ? highest : slot === 3 ? highest - 1n : 0n));
  assert.equal(result.tiers[0].policies[2].firstPlaceCredit, '8640');
  assert.equal(result.tiers[0].policies[3].firstPlaceCredit, '0');
  assert.equal(result.aggregate[2].rank, '1');
  assert.equal(result.aggregate[3].rank, '2');
  assert.throws(() => evaluateDevelopmentMetrics(report(() => highest + 1n), bindings), /TERMINAL_ROW/);
});

function creditReport(winners) {
  assert.equal(winners.length, 144);
  return report((slot, _tier, _seat, _scenario, tierMatch) => winners[tierMatch].includes(slot) ? 10 : 0);
}

const solo = (slot, n) => Array.from({ length: n }, () => [slot]);

function preciseWinners(slot, wins, ties, fixed = []) {
  const others = [0, 1, 2, 3, 4, 5].filter((other) => other !== slot);
  const winners = [...solo(slot, wins), ...ties.map((k) => [slot, ...others.slice(0, k - 1)]), ...fixed];
  const filler = others.filter((other) => !fixed.some((winner) => winner[0] === other));
  while (winners.length < 144) winners.push([filler[winners.length % filler.length]]);
  return winners;
}

test('A4 credit 2159 below, 2160 inclusive, 2161 above at denominator 8640', () => {
  // 35*60 + (15+12+12+20), 36*60, 35*60 + (15+12+12+12+10).
  // Slot 5 gets exactly 2160 credit in the below/equal cases, and 2170 above.
  for (const [credit, wins, ties] of [[2159, 35, [4, 5, 5, 3]], [2160, 36, []], [2161, 35, [4, 5, 5, 5, 6]]]) {
    const result = evaluate(creditReport(preciseWinners(2, wins, ties, solo(5, 36))));
    for (const tier of result.tiers) {
      assert.equal(tier.creditDenominator, '8640');
      assert.equal(tier.policies[2].firstPlaceCredit, String(credit));
      assert.equal(tier.minimumActiveCreditCount, credit < 2160 ? '1' : '2');
      assert.equal(tier.minimumCreditPass, credit >= 2160);
    }
  }
});

test('A4 counts zero, one, two, three and four distinct active qualifiers', () => {
  for (const active of [0, 1, 2, 3, 4]) {
    const winners = Array.from({ length: active }, (_, i) => solo(i + 2, 36)).flat();
    const remainder = 144 - winners.length;
    winners.push(...solo(0, remainder / 2), ...solo(1, remainder / 2));
    const { tiers: [tier] } = evaluate(creditReport(winners));
    assert.equal(tier.minimumActiveCreditCount, String(active));
    assert.equal(tier.minimumCreditPass, active >= 2);
  }
});

test('A5 credits 5183 and 5184 pass, 5185 fails for each of six policies', () => {
  for (let slot = 0; slot < 6; slot++) {
    // 85*60 + (20+15+12+12+12+12), 86*60 + (12+12), 86*60 + (15+10).
    for (const [credit, wins, ties] of [[5183, 85, [3, 4, 5, 5, 5, 5]], [5184, 86, [5, 5]], [5185, 86, [4, 6]]]) {
      const { tiers: [tier] } = evaluate(creditReport(preciseWinners(slot, wins, ties)));
      assert.equal(tier.policies[slot].firstPlaceCredit, String(credit));
      assert.equal(tier.policies[slot].maximumCreditPass, credit <= 5184);
      assert.equal(tier.maximumCreditPass, credit <= 5184);
    }
  }
});

test('A6 exact controls earn credit and rank but never qualify as active', () => {
  const result = evaluate(creditReport([...solo(0, 36), ...solo(1, 36), ...solo(2, 36), ...solo(3, 12),
    ...solo(4, 12), ...solo(5, 12)]));
  const tier = result.tiers[0];
  assert.equal(tier.creditDenominator, '8640');
  assert.equal(tier.minimumActiveCreditCount, '1');
  assert.equal(tier.minimumCreditPass, false);
  for (const slot of [0, 1]) {
    assert.equal(tier.policies[slot].firstPlaceCredit, '2160');
    assert.deepEqual(tier.policies[slot].firstPlaceShare, ratio(1, 4));
    assert.equal(result.aggregate[slot].rank, '1');
  }
  for (const active of [0, 1, 2, 3, 4]) {
    const { tiers: [positive] } = evaluate(report((slot) => slot < 2 || slot < active + 2 ? 100 : 0));
    assert.equal(positive.activePositiveCount, String(active));
    assert.equal(positive.positiveReturnPass, active >= 2);
  }
});

test('A6 either control at rank 1, rank 2, shared 1 or shared 2 fails', () => {
  for (const control of [0, 1]) {
    for (const [rank, shared, values] of [
      [1, false, [6, 5, 4, 3, 2]], [2, false, [5, 6, 4, 3, 2]],
      [1, true, [6, 6, 4, 3, 2]], [2, true, [5, 6, 5, 3, 2]],
    ]) {
      const result = evaluate(report((slot) => slot === control ? values[0] : slot < 2 ? 0 : values[slot - 1]));
      assert.equal(result.aggregate[control].rank, String(rank));
      assert.equal(result.aggregate.filter((row) => row.rank === String(rank)).length, shared ? 2 : 1);
      assert.equal(result.negativeControlsPass, false);
    }
  }
  const pass = evaluate(report((slot) => [0, 0, 2, 2, 1, 0][slot]));
  assert.equal(pass.negativeControlsPass, true);
  assert.equal(pass.businessRolesBeatIdlePass, true);
  assert.deepEqual(pass.aggregate.map((row) => row.rank), ['4', '4', '1', '1', '3', '4']);
  assert.deepEqual(pass.aggregate[2].meanReturnDifferenceFromIdle, ratio(1, 5_000_000));
  assert.equal(evaluate(report((slot) => [0, 0, 2, 2, 0, 3][slot])).businessRolesBeatIdlePass, false);
});

test('A6 rejects unknown, substituted and mismatched policy identities', () => {
  for (const [slot, edit] of [
    [0, { calibrationRole: 'RAW_PRODUCER' }],
    [1, { calibrationRole: 'PRODUCER' }],
    [0, { policyId: 'buy_and_hold' }],
    [1, { policyIdentitySha256: policies[0].policyIdentitySha256 }],
    [2, { policyIdentitySha256: '0'.repeat(64) }],
  ]) {
    const rows = report();
    Object.assign(rows.matches[0].seatRows[slot], edit);
    assert.throws(() => evaluateDevelopmentMetrics(rows, bindings), /POLICY_IDENTITY/);
  }
});

test('A8 fail-closed admission of malformed or unverified reports, Matches and rows', () => {
  for (const [mutate, reason] of [
    [(x) => { x.coverageComplete = false; }, /VERIFIED_REPORT/],
    [(x) => { x.verdict = 'OFFLINE_INCOMPLETE'; }, /VERIFIED_REPORT/],
    [(x) => { x.missing = [{ matchIndex: '17' }]; }, /VERIFIED_REPORT/],
    [(x) => { x.failedChecks = ['ERROR']; }, /VERIFIED_REPORT/],
    [(x) => { x.planSha256 = 'b'.repeat(64); }, /VERIFIED_REPORT/],
    [(x) => { x.inventorySha256 = 'a'.repeat(64); }, /VERIFIED_REPORT/],
    [(x) => { x.matches[1] = x.matches[0]; }, /MATCH_COVERAGE/],
    [(x) => { x.matches.push(x.matches[0]); }, /MATCH_COVERAGE/],
    [(x) => { x.matches[0].matchIndex = '432'; }, /MATCH_COVERAGE/],
    [(x) => { x.matches[0].armId = 'other'; }, /MATCH_BINDING/],
    [(x) => { x.matches[0].matchEvidenceId = x.matches[1].matchEvidenceId; }, /MATCH_BINDING/],
    [(x) => { x.matches[0].acceptedAttempt = '2'; }, /MATCH_ATTEMPT/],
    [(x) => { x.matches[0].attempts[0].disposition = 'VOIDED'; }, /MATCH_ATTEMPT/],
    [(x) => { x.matches[0].attempts[0].voidReason = 'HOST_CRASH'; }, /MATCH_ATTEMPT/],
    [(x) => { x.matches[0].seatRows.pop(); }, /SEAT_COVERAGE/],
    [(x) => { x.matches[0].seatRows[0] = null; }, /SEAT_COVERAGE/],
    [(x) => { x.matches[0].seatRows[0].lineupSlot = '6'; }, /SEAT_ASSIGNMENT/],
    [(x) => { x.matches[0].seatRows[0].profitMgc = 0; }, /TERMINAL_ROW/],
    [(x) => { x.matches[0].seatRows[0].profitMgc = '-0'; }, /TERMINAL_ROW/],
    [(x) => { x.matches[0].seatRows[0].finalMarkMgc = '9999999'; }, /TERMINAL_ROW/],
    [(x) => { x.matches[0].seatRows[0].attemptsUsed = '51'; }, /TERMINAL_ROW/],
  ]) {
    const rows = report();
    mutate(rows);
    assert.throws(() => evaluateDevelopmentMetrics(rows, bindings), reason);
  }
  assert.throws(() => evaluateDevelopmentMetrics(null, bindings), /VERIFIED_REPORT/);
  assert.throws(() => evaluateDevelopmentMetrics(report(), {}), /EVIDENCE_BINDINGS/);
});

test('A8 only complete diagnostics bind input provenance and deny public and Ranked use', () => {
  const rows = report();
  rows.matches[0].attempts = [
    { attempt: '1', disposition: 'VOIDED', voidReason: 'HOST_CRASH' },
    { attempt: '2', disposition: 'COMPLETED', voidReason: null },
  ];
  rows.matches[0].acceptedAttempt = '2';
  const result = evaluate(rows);
  assert.equal(result.evidenceClass, 'DEVELOPMENT_ONLY_METRICS');
  assert.equal(result.publicCalibration, 'NOT_CALIBRATED');
  assert.equal(result.rankedAuthorization, 'NONE');
  assert.equal(result.execution, 'EXECUTION_NOT_VERIFIED');
  assert.equal(result.bindings.planSha256, planSha256);
  assert.equal(result.bindings.inventorySha256, bindings.inventorySha256);
  assert.equal(result.bindings.verifierSha256, bindings.verifierSha256);
  assert.match(result.bindings.registerSha256, /^[0-9a-f]{64}$/);
  assert.equal(typeof result.bindings.extractorVersion, 'string');
  assert.equal(result.matchCount, '432');
  assert.equal(result.seatRowCount, '2592');
  assert.equal(result.developmentCriteriaPass, false);
  const passing = evaluate(report((slot, _tier, _seat, _scenario, tierMatch) =>
    slot === (tierMatch < 72 ? 2 : 3) ? 10 : slot === 4 ? 1 : 0));
  assert.equal(passing.developmentCriteriaPass, true);
  assert.equal(passing.publicCalibration, 'NOT_CALIBRATED');
  assert.equal(passing.rankedAuthorization, 'NONE');
  const first = evaluateDevelopmentMetrics(rows, bindings);
  rows.matches.reverse();
  for (const match of rows.matches) match.seatRows.reverse();
  assert.equal(evaluateDevelopmentMetrics(rows, bindings), first);
  assert.equal(first, JSON.stringify(result, (_, value) => Array.isArray(value) || !value || typeof value !== 'object'
    ? value : Object.fromEntries(Object.keys(value).sort().map((key) => [key, value[key]]))));
});
