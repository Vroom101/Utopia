// Development-only diagnostics over trusted, independently replayed offline-cal-2 reports.
import { createHash } from 'node:crypto';

const PLAN = '9d690106c34b9f1aec2d513df1e77278b098471c538d3947ea7170f06bc3097c';
const ARM_ROOT = Buffer.from('43c2456f181a0c080a58dd87de92c4a5fab4852f3f563bf4d77f37a6ecdb0558', 'hex');
export const SYNTHETIC_PLAN = 'bce59f268a4f5aaecfb7463aa5e6f4e61fc1bb8da6169e29a27cc71f3bad2a53';
const SYNTHETIC_ARM = Buffer.from('640ee30c3ccc2705b7b9e80850606258e5ff165b805ea85d45fec243244c3a2e', 'hex');
const REGISTER = 'd6ee0f79c064394b53826f4badb08f4bec52bf8194d109c72c090a6a517e70d1';
const POLICIES = [
  ['idle', 'IDLE', '707bf57114b917ce236c182b2abf859a52bc03972778b532f4aad497b14d02b1'],
  ['buy_and_hold', 'BUY_AND_HOLD', '640216707499870f069031577d2d518828eef38f7e900b0707a4b60de6189066'],
  ['producer', 'PRODUCER', '579f1007aa9951b58f9ddf6d7bd6270a35232bf164bb3badcceca4c64d97c39e'],
  ['manufacturer', 'MANUFACTURER', '5880b10114467680720a1d0a160a698e711843eef0b083fedc656624b0e8fac3'],
  ['trader', 'TRADER', '1033224f834a7923fd251461091aaf0b4913940758b0367731700101be4d992e'],
  ['adaptive', 'ADAPTIVE', 'be6eed835825c475d24a1192d2a9b4db04abc1490be073e2ac24776cbc1625d6'],
].map(([policyId, calibrationRole, policyIdentitySha256]) => ({ policyId, calibrationRole, policyIdentitySha256 }));
const ACTIVE = new Set(['PRODUCER', 'MANUFACTURER', 'TRADER', 'ADAPTIVE']);
const BUSINESS = new Set(['PRODUCER', 'MANUFACTURER', 'TRADER']);
const VOID_REASONS = new Set([
  'HOST_CRASH', 'SHARED_WORKER_FAILURE', 'CORRUPTED_ENGINE_STATE', 'HOST_RESOURCE_EXHAUSTION',
  'EVIDENCE_STORAGE_FAILURE',
]);
const BUDGETS = [50n, 100n, 180n];
const SEATS = POLICIES.length;
const SCENARIOS = 24n;
const TIER_MATCHES = SCENARIOS * 6n;
const MATCHES = TIER_MATCHES * 3n;
const STARTING_CASH = 10_000_000n;
const MAX_MARK = (1n << 128n) - 1n;
const MAX_PROFIT = (1n << 127n) - 1n;
const CREDIT_PER_MATCH = 60n;
const CREDIT_DENOMINATOR = TIER_MATCHES * CREDIT_PER_MATCH;
const SEAT_TOLERANCE = 150_000n;

function check(condition, code) {
  if (!condition) throw new Error(code);
}

function digest(text) {
  return typeof text === 'string' && text.length === 64 && /^[a-f0-9]+$/.test(text);
}

function integer(text, min, max, code) {
  check(typeof text === 'string' && text.length <= 40 && /^-?(0|[1-9][0-9]*)$/.test(text), code);
  const value = BigInt(text);
  check(String(value) === text && value >= min && value <= max, code);
  return value;
}

function evidenceId(index, armRoot) {
  const key = Buffer.alloc(5);
  key[0] = 2; // Stage 2
  key.writeUInt32BE(index, 1);
  return createHash('sha256').update('AGENTCAPITAL_OFFLINE_CAL_MATCH_ID_V1\0').update(armRoot).update(key).digest('hex');
}

function validateAttempts(match) {
  const attempts = match.attempts;
  check(Array.isArray(attempts) && attempts.length >= 1 && attempts.length <= 3
    && match.acceptedAttempt === String(attempts.length), 'MATCH_ATTEMPT');
  for (const [index, attempt] of attempts.entries()) {
    const completed = index + 1 === attempts.length;
    check(attempt?.attempt === String(index + 1)
      && (completed ? attempt.disposition === 'COMPLETED' && attempt.voidReason === null
        : attempt.disposition === 'VOIDED' && VOID_REASONS.has(attempt.voidReason)), 'MATCH_ATTEMPT');
  }
}

function admit(report, bindings, plan, armRoot) {
  check(digest(bindings?.inventorySha256) && digest(bindings.verifierSha256), 'EVIDENCE_BINDINGS');
  check(report?.evidenceClass === 'OFFLINE_CALIBRATION_NOT_TOURNAMENT'
    && report.schemaRevision === 'offline-cal-2' && report.verdict === 'OFFLINE_TRACE_VERIFIED'
    && report.coverage === 'FULL_MATRIX' && report.coverageComplete === true
    && report.planSha256 === plan && report.suiteId === 'CAL_DEV_STAGE2_V1'
    && report.inventorySha256 === bindings.inventorySha256
    && report.publicCalibration === 'NOT_CALIBRATED' && report.rankedAuthorization === 'NONE'
    && report.execution === 'EXECUTION_NOT_VERIFIED'
    && Array.isArray(report.missing) && report.missing.length === 0
    && Array.isArray(report.failedChecks) && report.failedChecks.length === 0, 'VERIFIED_REPORT');
  check(Array.isArray(report.matches) && report.matches.length === Number(MATCHES), 'MATCH_COVERAGE');

  const tiers = BUDGETS.map(() => POLICIES.map(() => ({ seatSums: Array(SEATS).fill(0n), credit: 0n })));
  const seenMatches = new Set();
  for (const match of report.matches) {
    const key = integer(match?.matchIndex, 0n, MATCHES - 1n, 'MATCH_COVERAGE');
    check(!seenMatches.has(key), 'MATCH_COVERAGE');
    seenMatches.add(key);
    check(match.armId === 'ordinary' && match.matchEvidenceId === evidenceId(Number(key), armRoot), 'MATCH_BINDING');
    validateAttempts(match);
    const tier = Number((key / 6n) % 3n);
    const rotation = Number(key % 6n);
    check(Array.isArray(match.seatRows) && match.seatRows.length === SEATS, 'SEAT_COVERAGE');
    const seenSeats = new Set();
    const profits = Array(SEATS);
    for (const row of match.seatRows) {
      const seat = Number(integer(row?.seatId, 0n, 5n, 'SEAT_COVERAGE'));
      check(!seenSeats.has(seat), 'SEAT_COVERAGE');
      seenSeats.add(seat);
      const slot = (seat + SEATS - rotation) % SEATS;
      check(row.lineupSlot === String(slot), 'SEAT_ASSIGNMENT');
      check(Object.entries(POLICIES[slot]).every(([field, value]) => row[field] === value), 'POLICY_IDENTITY');
      const profit = integer(row.profitMgc, -STARTING_CASH, MAX_PROFIT, 'TERMINAL_ROW');
      const mark = integer(row.finalMarkMgc, 0n, MAX_MARK, 'TERMINAL_ROW');
      integer(row.attemptsUsed, 0n, BUDGETS[tier], 'TERMINAL_ROW');
      check(mark - STARTING_CASH === profit, 'TERMINAL_ROW');
      profits[slot] = profit;
      tiers[tier][slot].seatSums[seat] += profit;
    }
    const highest = profits.reduce((best, profit) => profit > best ? profit : best);
    const winners = profits.flatMap((profit, slot) => profit === highest ? [slot] : []);
    const share = CREDIT_PER_MATCH / BigInt(winners.length);
    for (const slot of winners) tiers[tier][slot].credit += share;
  }
  return tiers;
}

const abs = (n) => n < 0n ? -n : n;
const sum = (values) => values.reduce((total, value) => total + value, 0n);

function ratio(numerator, denominator) {
  let a = abs(numerator);
  let b = denominator;
  while (b !== 0n) [a, b] = [b, a % b];
  return { numerator: String(numerator / a), denominator: String(denominator / a) };
}

function tierDiagnostics(cells, tierId) {
  const denominator = 6n * SCENARIOS;
  const policies = cells.map(({ seatSums, credit }, slot) => {
    const total = sum(seatSums);
    const deviations = seatSums.map((seatSum) => 6n * seatSum - total);
    const seats = seatSums.map((seatSum, seatId) => ({
      seatId: String(seatId), n: String(SCENARIOS), sumMgc: String(seatSum),
      meanProfitMgc: ratio(seatSum, SCENARIOS), meanReturn: ratio(seatSum, SCENARIOS * STARTING_CASH),
      deviationMgc: ratio(deviations[seatId], denominator),
      absoluteDeviationMgc: ratio(abs(deviations[seatId]), denominator),
      tolerancePass: abs(deviations[seatId]) <= SEAT_TOLERANCE * denominator,
    }));
    const maximum = deviations.reduce((best, deviation) => abs(deviation) > best ? abs(deviation) : best, 0n);
    return {
      ...POLICIES[slot], n: String(TIER_MATCHES), sumMgc: String(total),
      meanProfitMgc: ratio(total, TIER_MATCHES), meanReturn: ratio(total, TIER_MATCHES * STARTING_CASH),
      firstPlaceCredit: String(credit), firstPlaceShare: ratio(credit, CREDIT_DENOMINATOR),
      maximumCreditPass: 5n * credit <= 3n * CREDIT_DENOMINATOR,
      maxAbsoluteSeatDeviationMgc: ratio(maximum, denominator), seats,
    };
  });
  const active = policies.filter((policy) => ACTIVE.has(policy.calibrationRole));
  const minimumCount = active.filter((policy) => 4n * BigInt(policy.firstPlaceCredit) >= CREDIT_DENOMINATOR).length;
  const positiveCount = active.filter((policy) => BigInt(policy.sumMgc) > 0n).length;
  return {
    tierId: String(tierId), creditDenominator: String(CREDIT_DENOMINATOR), policies,
    minimumActiveCreditCount: String(minimumCount), minimumCreditPass: minimumCount >= 2,
    maximumCreditPass: policies.every((policy) => policy.maximumCreditPass),
    activePositiveCount: String(positiveCount), positiveReturnPass: positiveCount >= 2,
    seatTolerancePass: policies.every((policy) => policy.seats.every((seat) => seat.tolerancePass)),
  };
}

/**
 * Evaluate a parsed report received from the independent verifier at a trusted boundary.
 * The caller supplies the anchored inventory digest and the digest of the verifier it ran.
 * Return canonical JSON diagnostics or throw on admission failure.
 */
export function evaluateDevelopmentMetrics(report, bindings) {
  check(bindings?.executionMode !== 'SYNTHETIC_FORMAL_TEST_ONLY', 'FORMAL_SYNTHETIC_EVIDENCE_FORBIDDEN');
  return evaluate(report, bindings, PLAN, ARM_ROOT);
}

export function evaluateSyntheticDevelopmentMetrics(report, bindings) {
  check(bindings?.executionMode === 'SYNTHETIC_FORMAL_TEST_ONLY', 'SYNTHETIC_EXECUTION_MODE_REQUIRED');
  return evaluate(report, bindings, SYNTHETIC_PLAN, SYNTHETIC_ARM);
}

function evaluate(report, bindings, plan, armRoot) {
  const tiers = admit(report, bindings, plan, armRoot).map(tierDiagnostics);
  // Each admitted Tier has its own complete population of 144 per policy. Using their
  // common denominator, the equal-weight Tier mean has numerator sum(Tier sums).
  const totals = POLICIES.map((_, slot) => sum(tiers.map((tier) => BigInt(tier.policies[slot].sumMgc))));
  const aggregate = POLICIES.map((policy, slot) => ({
    ...policy,
    meanProfitMgc: ratio(totals[slot], 3n * TIER_MATCHES),
    meanReturn: ratio(totals[slot], 3n * TIER_MATCHES * STARTING_CASH),
    meanReturnDifferenceFromIdle: ratio(totals[slot] - totals[0], 3n * TIER_MATCHES * STARTING_CASH),
    rank: String(1 + totals.filter((other) => other > totals[slot]).length),
  }));
  const seatTolerancePass = tiers.every((tier) => tier.seatTolerancePass);
  const negativeControlsPass = aggregate.filter((policy) => !ACTIVE.has(policy.calibrationRole))
    .every((policy) => BigInt(policy.rank) > 2n);
  const businessRolesBeatIdlePass = POLICIES.every((policy, slot) =>
    !BUSINESS.has(policy.calibrationRole) || totals[slot] > totals[0]);
  const diagnostics = {
    status: 'COMPLETE_DEVELOPMENT_DIAGNOSTICS', evidenceClass: 'DEVELOPMENT_ONLY_METRICS',
    publicCalibration: 'NOT_CALIBRATED', rankedAuthorization: 'NONE', execution: 'EXECUTION_NOT_VERIFIED',
    bindings: {
      planSha256: plan, inventorySha256: bindings.inventorySha256, verifierSha256: bindings.verifierSha256,
      ...(plan === SYNTHETIC_PLAN ? { executionMode: bindings.executionMode } : {}),
      registerSha256: REGISTER, extractorVersion: 'phase-a-dev-metrics-1',
    },
    matchCount: String(MATCHES), seatRowCount: String(MATCHES * 6n),
    aggregate, tiers, seatTolerancePass, negativeControlsPass, businessRolesBeatIdlePass,
    developmentCriteriaPass: seatTolerancePass && negativeControlsPass && businessRolesBeatIdlePass
      && tiers.every((tier) => tier.minimumCreditPass && tier.maximumCreditPass && tier.positiveReturnPass),
  };
  // Keys are ASCII names and numeric outputs are decimal strings. Default key
  // sorting plus ECMAScript JSON string encoding gives RFC 8785 for this shape.
  return JSON.stringify(diagnostics, (_, value) => value && typeof value === 'object' && !Array.isArray(value)
    ? Object.fromEntries(Object.keys(value).sort().map((key) => [key, value[key]]))
    : value);
}
