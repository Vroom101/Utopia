import { evaluateDevelopmentMetrics, evaluateSyntheticDevelopmentMetrics, SYNTHETIC_PLAN } from './development-metrics.mjs';
import { ratio, scenarioDiagnostics } from './development-report-bootstrap.mjs';

const PLAN = '9d690106c34b9f1aec2d513df1e77278b098471c538d3947ea7170f06bc3097c';
const SEAT_FIELDS = ['seatId', 'lineupSlot', 'policyId', 'policyIdentitySha256', 'calibrationRole'];
const PAIRS = [[0, 1], [0, 2], [1, 2]];
const VOID_REASONS = new Set(['HOST_CRASH', 'SHARED_WORKER_FAILURE', 'CORRUPTED_ENGINE_STATE',
  'HOST_RESOURCE_EXHAUSTION', 'EVIDENCE_STORAGE_FAILURE']);
const TITLES = [
  'Marked profits', 'First-place credit', 'Seat deviations', 'Paired Tier comparisons', 'Cash, inventory and terminal salvage',
  'Bankruptcy and inactivity', 'Tool attempts and rejections', 'Physical and online retail sales', 'Direct channel costs',
  'Customer wallets and demand', 'Scenario-cluster diagnostics', 'Expected and observed keys', 'Independent verification',
  'Attempt and failure records', 'Measured performance',
];

const PROPOSALS = [
  ['minStoreSoldShareBps', '>=', '2000'], ['minOnlineSoldShareBps', '>=', '2000'],
  ['minStoreContributionMgc', '>=', '108000'], ['minOnlineContributionMgc', '>=', '80000'],
  ['minReachableResidentShareBps', '>=', '9000'], ['maxTopSiteStoreShareBps', '<=', '4000'],
  ['maxWalletBlockedDemandShareBps', '<=', '2000'], ['minFillRateBps', '>=', '5000'],
];

const digest = (value) => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value);
const integer = (value) => typeof value === 'string' && /^(0|[1-9][0-9]{0,38})$/.test(value);
const signed = (value) => integer(value) || (typeof value === 'string' && /^-[1-9][0-9]{0,38}$/.test(value));
const keyFor = ({ armId, matchIndex }) => `${armId}/${matchIndex}`;
const absent = (fields, reason) => fields.map(field => ({ field, reason, value: null, status: 'UNAVAILABLE' }));
const unavailable = (fields) => absent(fields, 'CURRENT_VERIFIED_PROJECTION_OMITS_FIELD');
const bySeat = (a, b) => Number(a.seatId) - Number(b.seatId);
const bySlot = (a, b) => Number(a.lineupSlot) - Number(b.lineupSlot);
const matchOrder = (a, b) => (a.armId < b.armId ? -1 : a.armId > b.armId ? 1 : Number(a.matchIndex) - Number(b.matchIndex));

function requireValue(valid, field) {
  if (!valid) throw new Error(`REPORT_${field}`);
}

function indexExpected(expected, planSha256) {
  requireValue(Array.isArray(expected) && expected.length > 0 && expected.length <= 432, 'EXPECTED_KEYS');
  if ([PLAN, SYNTHETIC_PLAN].includes(planSha256)) requireValue(expected.length === 432, 'EXPECTED_KEYS');
  const lookup = new Map();
  for (const match of [...expected].sort(matchOrder)) {
    const key = keyFor(match);
    requireValue(match.planSha256 === planSha256 && match.stage === '2' && digest(match.armRootSha256)
      && digest(match.matchEvidenceId) && digest(match.scenarioSeed) && digest(match.matchSeed)
      && match.armId === 'ordinary' && Array.isArray(match.seats) && match.seats.length === 6
      && ['0', '1', '2'].includes(match.tierId) && ['0', '1', '2', '3', '4', '5'].includes(match.rotation)
      && integer(match.scenarioIndex) && integer(match.matchIndex)
      && BigInt(match.matchIndex) === 18n * BigInt(match.scenarioIndex) + 6n * BigInt(match.tierId) + BigInt(match.rotation)
      && ['50', '100', '180'][Number(match.tierId)] === match.toolAttemptBudget && !lookup.has(key), 'EXPECTED_KEY_BINDING');
    const seats = [...match.seats].sort(bySeat);
    for (const [index, row] of seats.entries()) {
      requireValue(row.seatId === String(index) && row.lineupSlot === String((index + 6 - Number(match.rotation)) % 6)
        && digest(row.policyIdentitySha256) && typeof row.policyId === 'string' && typeof row.calibrationRole === 'string',
      'EXPECTED_SEAT_BINDING');
    }
    lookup.set(key, { ...match, seats });
  }
  return lookup;
}

function attemptsOf(match, complete) {
  const attempts = match.attempts ?? [];
  requireValue(Array.isArray(attempts) && attempts.length <= 3
    && (!complete || (attempts.length > 0 && match.acceptedAttempt === String(attempts.length))), 'ATTEMPTS');
  for (const [index, attempt] of attempts.entries()) {
    const last = complete && index + 1 === attempts.length;
    requireValue(attempt?.attempt === String(index + 1) &&
      (last ? attempt.disposition === 'COMPLETED' && attempt.voidReason === null
        : attempt.disposition === 'VOIDED' && VOID_REASONS.has(attempt.voidReason)), 'ATTEMPTS');
  }
  return attempts;
}

function reconcile(report, expected, anchors) {
  requireValue(report?.schemaRevision === 'offline-cal-2'
    && report.evidenceClass === 'OFFLINE_CALIBRATION_NOT_TOURNAMENT' && report.suiteId === 'CAL_DEV_STAGE2_V1'
    && report.execution === 'EXECUTION_NOT_VERIFIED' && report.publicCalibration === 'NOT_CALIBRATED'
    && report.rankedAuthorization === 'NONE' && report.planSha256 === anchors.planSha256
    && report.inventorySha256 === anchors.inventorySha256
    && ['OFFLINE_TRACE_VERIFIED', 'OFFLINE_INCOMPLETE'].includes(report.verdict)
    && ['FULL_MATRIX', 'PARTIAL_FIXTURE'].includes(report.coverage)
    && Array.isArray(report.failedChecks) && !report.failedChecks.length
    && Array.isArray(report.matches) && Array.isArray(report.missing), 'VERIFIER_RESPONSE');
  const complete = report.missing.length === 0;
  requireValue(report.coverageComplete === complete
    && report.verdict === (complete ? 'OFFLINE_TRACE_VERIFIED' : 'OFFLINE_INCOMPLETE')
    && report.matches.length + report.missing.length === expected.size, 'MATCH_COVERAGE');
  const observed = new Map();
  for (const [source, found] of [[report.matches, true], [report.missing, false]]) {
    for (const match of source) {
      const key = keyFor(match);
      const commitment = expected.get(key);
      requireValue(commitment && !observed.has(key), 'MATCH_KEY');
      const attempts = attemptsOf(match, found);
      let rows = [];
      if (found) {
        requireValue(match.matchEvidenceId === commitment.matchEvidenceId && Array.isArray(match.seatRows)
          && match.seatRows.length === 6, 'SEAT_COVERAGE');
        rows = [...match.seatRows].sort(bySeat).map((row, index) => {
          requireValue(SEAT_FIELDS.every(field => row[field] === commitment.seats[index][field]), 'SEAT_BINDING');
          requireValue(signed(row.profitMgc) && integer(row.finalMarkMgc) && integer(row.attemptsUsed)
            && BigInt(row.finalMarkMgc) - 10000000n === BigInt(row.profitMgc)
            && BigInt(row.attemptsUsed) <= BigInt(commitment.toolAttemptBudget), 'TERMINAL_ROW');
          return Object.fromEntries([...SEAT_FIELDS, 'profitMgc', 'finalMarkMgc', 'attemptsUsed'].map(field => [field, row[field]]));
        });
        const winning = rows.reduce((best, row) => BigInt(row.profitMgc) > BigInt(best.profitMgc) ? row : best);
        const ties = rows.filter(row => row.profitMgc === winning.profitMgc).length;
        for (const row of rows) row.firstPlaceCredit = row.profitMgc === winning.profitMgc ? String(60 / ties) : '0';
      } else {
        const reason = ['NOT_EXECUTED', 'RETRIES_PENDING', 'RETRIES_PENDING', 'RETRIES_EXHAUSTED'][attempts.length];
        requireValue(match.reason === reason, 'MISSING_DISPOSITION');
      }
      observed.set(key, { ...commitment, key, rows, attempts, acceptedAttempt: found ? match.acceptedAttempt : null,
        disposition: found ? 'VERIFIED' : match.reason });
    }
  }
  return [...expected.keys()].map(key => observed.get(key));
}

function pairedComparisons(matches, telemetry) {
  const indexed = new Map(matches.map(match => [match.matchIndex, match]));
  const pairs = [];
  const summaries = [];
  for (const [lower, upper] of PAIRS) {
    const sums = Array(6).fill(0n);
    const uses = Array(6).fill(0n);
    for (const base of matches.filter(match => Number(match.tierId) === lower)) {
      const high = indexed.get(String(Number(base.matchIndex) + 6 * (upper - lower)));
      requireValue(high && high.scenarioSeed === base.scenarioSeed && high.rotation === base.rotation
        && high.matchEvidenceId !== base.matchEvidenceId && high.matchSeed !== base.matchSeed, 'PAIR_BINDING');
      for (const [slot, row] of [...base.rows].sort(bySlot).entries()) {
        const peer = high.rows[row.seatId];
        requireValue(SEAT_FIELDS.every(field => peer[field] === row[field]), 'PAIR_BINDING');
        const delta = BigInt(peer.profitMgc) - BigInt(row.profitMgc);
        const use = BigInt(peer.attemptsUsed) - BigInt(row.attemptsUsed);
        sums[slot] += delta;
        uses[slot] += use;
        const lowerStatus = telemetry.get(base.key)?.lifecycle.seats.find(seat => seat.seatId === row.seatId)?.terminalStatus;
        const upperStatus = telemetry.get(high.key)?.lifecycle.seats.find(seat => seat.seatId === row.seatId)?.terminalStatus;
        pairs.push({ lowerMatchKey: base.key, upperMatchKey: high.key, policyId: row.policyId,
          policyIdentitySha256: row.policyIdentitySha256, profitDifferenceMgc: String(delta), attemptUseDifference: String(use),
          lowerTerminalStatus: lowerStatus ?? null, upperTerminalStatus: upperStatus ?? null,
          statusChanged: lowerStatus && upperStatus ? lowerStatus !== upperStatus : null });
      }
    }
    for (const [slot, sum] of sums.entries()) summaries.push({
      lowerTierId: String(lower), upperTierId: String(upper), lineupSlot: String(slot),
      n: '144', meanDifferenceMgc: ratio(sum, 144n), meanAttemptUseDifference: ratio(uses[slot], 144n),
    });
  }
  return { pairs, summaries };
}

function metadata(input) {
  const { verification, performance, journals } = input;
  if (verification !== undefined) requireValue(verification?.exitCode === '0' && digest(verification.requestSha256)
    && digest(verification.responseSha256), 'VERIFIER_PROVENANCE');
  if (performance !== undefined) requireValue(integer(performance?.verifierWallNs) && integer(performance.evidenceBytes)
    && typeof performance.scope === 'string' && performance.scope.length > 0, 'PERFORMANCE');
  if (journals !== undefined) requireValue(Array.isArray(journals) && journals.every(row =>
    typeof row?.path === 'string' && row.path.startsWith('host/journal/') && digest(row.sha256)
    && integer(row.bytes)), 'JOURNAL');
}

function traceTelemetry(value, matches) {
  if (value === undefined) return new Map();
  requireValue(value && typeof value === 'object' && !Array.isArray(value), 'TRACE_TELEMETRY');
  const verified = new Map(matches.filter(row => row.rows.length).map(row => [row.key, row]));
  for (const [key, row] of Object.entries(value)) {
    const match = verified.get(key);
    requireValue(match && row && digest(row.traceSha256)
      && [row.terminal, row.attempts, row.lifecycle?.seats, row.costs].every(list =>
        Array.isArray(list) && list.length === 6 && list.every((seat, index) => seat?.seatId === String(index)))
      && Array.isArray(row.lifecycle.lossEvidence) && Array.isArray(row.retail?.sales) && Array.isArray(row.retail.channelTotals)
      && integer(row.demand?.walletCount) && integer(row.demand?.terminalWalletSumMgc)
      && row.terminal.every((seat, index) => integer(seat.cashMgc) && integer(seat.salvageMgc)
        && BigInt(seat.cashMgc) + BigInt(seat.salvageMgc) === BigInt(match.rows[index].finalMarkMgc))
      && row.lifecycle.seats.every(seat => ['ACTIVE', 'INACTIVE', 'BANKRUPT'].includes(seat.terminalStatus)
        && Array.isArray(seat.events)), 'TRACE_TELEMETRY');
  }
  return new Map(Object.entries(value));
}

function telemetrySections(matches, telemetry) {
  const represented = matches.filter(match => telemetry.has(match.key));
  const collect = (field) => represented.map(match => {
    const trace = telemetry.get(match.key);
    return { matchKey: match.key, traceSha256: trace.traceSha256, data: trace[field] };
  });
  const missing = represented.length === matches.length ? [] : unavailable(['selectedMatchTraceTelemetry']);
  const lifecycleMatches = collect('lifecycle');
  const lifecycleSeats = lifecycleMatches.flatMap(({ data }) => data.seats);
  const exposed = BigInt(lifecycleSeats.length);
  const affected = (event) => BigInt(lifecycleSeats.filter(seat => seat.events.some(item => item.event === event)).length);
  const bankrupt = affected('BANKRUPTCY');
  const inactive = affected('RUNTIME_FAILURE');
  const lifecycle = exposed ? {
    matches: lifecycleMatches, measuredSeats: String(exposed), distinctBankruptSeats: String(bankrupt), distinctInactiveSeats: String(inactive),
    bankruptcySeatRate: ratio(bankrupt, exposed), inactivitySeatRate: ratio(inactive, exposed),
  } : null;
  return { collect, missing, lifecycle, hasTelemetry: represented.length > 0 };
}

function section(number, data, missing = []) {
  return { number: String(number), title: TITLES[number - 1], status: data === null ? 'UNAVAILABLE' : missing.length ? 'PARTIAL' : 'AVAILABLE',
    data, unavailable: missing };
}

/** Trusted entry point. The caller supplies the actual independent report and its external anchors. */
export function assembleDevelopmentReport(input) {
  const { report, anchors, expected, verification, performance, journals } = input ?? {};
  requireValue(anchors && ['planSha256', 'inventorySha256', 'verifierSha256', 'registerSha256', 'assemblerSha256']
    .every(field => digest(anchors[field])), 'ANCHORS');
  const synthetic = anchors.executionMode === 'SYNTHETIC_FORMAL_TEST_ONLY';
  requireValue(synthetic === (anchors.planSha256 === SYNTHETIC_PLAN), 'SYNTHETIC_EXECUTION_SCOPE');
  metadata(input);
  const matches = reconcile(report, indexExpected(expected, anchors.planSha256), anchors);
  const full = (anchors.planSha256 === PLAN || synthetic) && report.coverageComplete;
  const evaluate = synthetic ? evaluateSyntheticDevelopmentMetrics : evaluateDevelopmentMetrics;
  const metrics = full ? JSON.parse(evaluate(report, anchors)) : null;
  const rows = matches.flatMap(match => match.rows.map(row => ({ matchKey: match.key, tierId: match.tierId,
    attemptCap: match.toolAttemptBudget, ...row })));
  const incomplete = absent(['fullPopulationStatistics'], 'COMPLETE_APPROVED_DEVELOPMENT_POPULATION_REQUIRED');
  const fullSection = (number, data, missing = []) => section(number, data, full ? missing : incomplete);
  const seats = rows.map(({ matchKey, seatId, policyId, finalMarkMgc, profitMgc }) => ({ matchKey, seatId, policyId, finalMarkMgc, profitMgc }));
  const keys = matches.map(({ key, matchEvidenceId, seats: expectedSeats, rows: observed, disposition }) => ({
    key, matchEvidenceId, disposition, seats: expectedSeats.map(row => ({
      ...Object.fromEntries(SEAT_FIELDS.map(field => [field, row[field]])),
      disposition: observed.length ? 'VERIFIED' : disposition,
    })),
  }));
  const matched = matches.filter(match => match.rows.length);
  const telemetry = traceTelemetry(input.telemetry, matches);
  const details = telemetrySections(matched, telemetry);
  const optionalDetails = (field) => details.hasTelemetry ? details.collect(field) : null;
  const sections = [
    fullSection(1, metrics && { seats, tiers: metrics.tiers.map(({ tierId, activePositiveCount, positiveReturnPass, policies }) => ({
      tierId, activePositiveCount, positiveReturnPass, policies: policies.map(({ policyId, policyIdentitySha256, n, sumMgc, meanProfitMgc, meanReturn }) =>
        ({ policyId, policyIdentitySha256, n, sumMgc, meanProfitMgc, meanReturn })),
    })), aggregate: metrics.aggregate, businessRolesBeatIdlePass: metrics.businessRolesBeatIdlePass,
    negativeControlsPass: metrics.negativeControlsPass }),
    fullSection(2, metrics && {
      matches: matched.map(match => ({ matchKey: match.key, totalCredit: '60',
        credits: match.rows.map(({ seatId, policyId, firstPlaceCredit }) => ({ seatId, policyId, firstPlaceCredit })) })),
      tiers: metrics.tiers.map(({ tierId, creditDenominator, minimumActiveCreditCount, minimumCreditPass, maximumCreditPass, policies }) => ({
        tierId, creditDenominator, minimumActiveCreditCount, minimumCreditPass, maximumCreditPass,
        policies: policies.map(({ policyId, policyIdentitySha256, firstPlaceCredit, firstPlaceShare, maximumCreditPass }) =>
          ({ policyId, policyIdentitySha256, firstPlaceCredit, firstPlaceShare, maximumCreditPass })),
      })),
    }),
    fullSection(3, metrics && metrics.tiers.map(({ tierId, seatTolerancePass, policies }) => ({ tierId, seatTolerancePass,
      policies: policies.map(({ policyId, policyIdentitySha256, maxAbsoluteSeatDeviationMgc, seats }) =>
        ({ policyId, policyIdentitySha256, maxAbsoluteSeatDeviationMgc, seats })) }))),
    fullSection(4, full ? pairedComparisons(matches, telemetry) : null, details.missing),
    section(5, seats.length ? { seats, cashAndSalvage: optionalDetails('terminal') } : null,
      [...details.missing, ...unavailable(['rawPartGoodsInventory', 'resourceSalvageMgc'])]),
    section(6, details.lifecycle, [...details.missing, ...unavailable(['unpaidChargesMgc'])]),
    section(7, rows.length ? { seats: rows.map(({ matchKey, seatId, policyId, attemptCap, attemptsUsed }) => ({
      matchKey, seatId, policyId, attemptCap, attemptsUsed })), classification: optionalDetails('attempts') } : null, details.missing),
    section(8, optionalDetails('retail'), details.hasTelemetry ? details.missing
      : unavailable(['physicalAndOnlineUnits', 'paidGrossMgc', 'canonicalSites', 'channelShares'])),
    section(9, optionalDetails('costs'), [...details.missing, ...unavailable(['channelCogsMgc', 'channelAttributionOfPaidActionFees']),
      ...absent(['fullContributionMgc'], 'NOT_EVALUABLE_WITHOUT_CHANNEL_COGS_AND_DIRECT_COSTS')]),
    section(10, optionalDetails('demand'), [...details.missing,
      ...unavailable(['exclusivelyWalletBlockedUnits', 'finalClearingReachability'])]),
    fullSection(11, full ? scenarioDiagnostics(matches) : null),
    section(12, { expectedMatches: String(expected.length), verifiedMatches: String(matched.length),
      expectedSeats: String(expected.length * 6), verifiedSeats: String(rows.length), coverageComplete: report.coverageComplete, keys }),
    section(13, { verdict: report.verdict, coverageComplete: report.coverageComplete, failedChecks: report.failedChecks,
      verifierSha256: anchors.verifierSha256, inventorySha256: anchors.inventorySha256,
      provenance: verification ?? null, findings: keys.map(({ key, disposition }) => ({ key, disposition })) },
    [...(verification ? [] : absent(['externalVerifierRequestAndResponseDigests', 'exitCode'], 'INVOCATION_PROVENANCE_MISSING')),
      ...unavailable(['independentStateEventObservationTerminalComparisonBreakdown'])]),
    section(14, { keys: matches.map(({ key, acceptedAttempt, attempts, disposition }) => ({ key, acceptedAttempt, attempts, disposition })),
      journals: journals ?? null },
    journals ? [] : absent(['hostAttemptJournalsAndEvidenceHashes'], 'SEALED_HOST_JOURNAL_NOT_SUPPLIED')),
    section(15, performance ?? null, [...(performance ? [] : absent(['wallTime', 'evidenceBytes'], 'PERFORMANCE_SAMPLE_MISSING')),
      ...absent(['unmeasuredCpuSpans', 'engineOnlyTime', 'nativeStartup', 'firstValidResponse'], 'CURRENT_REPORT_HAS_NO_BOUND_SAMPLE')]),
  ];
  return JSON.stringify({
    evidenceClass: 'DEVELOPMENT_ONLY', execution: 'EXECUTION_NOT_VERIFIED', format: 'phase-e-section7-v1',
    ...(synthetic ? { executionMode: anchors.executionMode } : {}),
    bindings: { ...anchors, extractorVersion: 'phase-e-section7-v1' }, sections,
    retailProposals: PROPOSALS.map(([field, comparison, threshold]) => ({ field, comparison, threshold, status: 'PROPOSED_POLICY' })),
  }, (_, value) => value && typeof value === 'object' && !Array.isArray(value)
    ? Object.fromEntries(Object.keys(value).sort().map(key => [key, value[key]])) : value);
}
