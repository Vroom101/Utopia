import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { call } from '../_adapters/semantic.mjs';
import { syntheticCalibrationReport } from './fixtures/synthetic-calibration-report.mjs';

function fixture(path) {
  return JSON.parse(readFileSync(new URL(path, import.meta.url), 'utf8'));
}

const rulesetFixture = () => fixture('../schema/fixtures/valid/ruleset--candidate.json');
const viewerReport = () => fixture('../../fixtures/viewer/calibration-report.json');
const schemaReport = (name) => fixture(`../schema/fixtures/valid/calibration-report--${name}.json`);
const committedRulesetSha256 = 'e3f16fb535f17e1e84bc82e6630ce6e2fa9aa8c4223300b557dcdd40362ea2f8';

// Gate texts follow Calibration Specification §4, in order, then its three required checks.
const gateNames = [
  'positive mean return',
  'minimum first-place credit',
  'maximum first-place credit',
  'business roles beat idle',
  'negative controls outside top two',
  'exploit suite',
  'accounting and resource invariants',
  'seat bias',
  'identical inputs give identical results',
  'arithmetic vectors',
  'cross-language hash vectors',
  'replay determinism',
];

function passingReport() {
  return syntheticCalibrationReport(rulesetFixture(), committedRulesetSha256, gateNames);
}

function expectError(op, input, code, reason) {
  const response = call(op, input);
  assert.equal(response.ok, false);
  assert.equal(response.error.code, code);
  assert.equal(typeof response.error.reason, 'string');
  assert.match(response.error.reason, reason);
}

test('the candidate Ruleset has the independently recorded typed digest', () => {
  assert.deepEqual(call('validateRulesetSemantics', { ruleset: rulesetFixture() }), {
    ok: true, output: { rulesetSha256: committedRulesetSha256 },
  });
});

for (const [label, mutate, code, reason] of [
  ['zero initial distribution', r => {
    r.npc.initialRegimeWeights = { LOW: '0', NORMAL: '0', HIGH: '0' };
  }, 'PROBABILITY_SUM', /initialRegimeWeights.*100/],
  ['underweight transition row', r => { r.npc.transitionWeights.HIGH.LOW = '4'; },
    'PROBABILITY_SUM', /transitionWeights\.HIGH.*100/],
  ['out-of-range shock occurrence', r => { r.shock.occurrencePct = '101'; },
    'PROBABILITY_RANGE', /occurrencePct.*100/],
  ['out-of-range drain probability', r => { r.shock.drainPct = '101'; },
    'PROBABILITY_RANGE', /drainPct.*100/],
  ['inverted RAW reserve limits', r => { r.amm.pools.RAW.minReserveQty = '16001'; },
    'PARAMETER_ORDER', /amm\.pools\.RAW.*minReserveQty.*maxReserveQty/],
  ['PART genesis cash above the ceiling', r => { r.genesis.pools.PART.reserveMgc = '216000001'; },
    'RESERVE_BOUNDS', /genesis\.pools\.PART\.reserveMgc/],
  ['RAW genesis quantity below the floor', r => { r.genesis.pools.RAW.reserveQty = '999'; },
    'RESERVE_BOUNDS', /genesis\.pools\.RAW\.reserveQty/],
  ['drain floor below the AMM minimum', r => { r.shock.minDrainReserveQty = '999'; },
    'RESERVE_BOUNDS', /minDrainReserveQty.*RAW/],
  ['drain floor above the AMM maximum', r => { r.shock.minDrainReserveQty = '16001'; },
    'RESERVE_BOUNDS', /minDrainReserveQty.*RAW/],
  ['inverted shock magnitude', r => { r.shock.minMagnitudePct = '11'; },
    'PARAMETER_ORDER', /shock.*minMagnitudePct.*maxMagnitudePct/],
  ['inverted demand caps', r => { r.npc.demand.NORMAL.maxCapMgc = '89999'; },
    'PARAMETER_ORDER', /npc\.demand\.NORMAL.*minCapMgc.*maxCapMgc/],
  ['inverted offer quantities', r => { r.npc.offers.minQty = '31'; },
    'PARAMETER_ORDER', /npc\.offers.*minQty.*maxQty/],
]) {
  test(`rejects ${label}`, () => {
    const ruleset = rulesetFixture();
    mutate(ruleset);
    expectError('validateRulesetSemantics', { ruleset }, code, reason);
  });
}

test('accepts the committed incomplete viewer report', () => {
  assert.deepEqual(call('validateCalibrationReport', {
    ruleset: rulesetFixture(), report: viewerReport(),
  }), { ok: true, output: { overallResult: 'CALIBRATION_INCOMPLETE' } });
});

test('accepts the schema not-run report once its placeholder digest is bound', () => {
  const report = schemaReport('not-run');
  report.rulesetSha256 = committedRulesetSha256;
  assert.deepEqual(call('validateCalibrationReport', { ruleset: rulesetFixture(), report }),
    { ok: true, output: { overallResult: 'CALIBRATION_INCOMPLETE' } });
});

test('the original schema-only completed fixture cannot authorize ranking', () => {
  expectError('authorizeRankedSeason', {
    ruleset: rulesetFixture(), report: schemaReport('completed'), committedRulesetSha256,
  }, 'RULESET_BINDING', /report\.rulesetSha256/);
});

test('rejects an unknown gate even on an incomplete report', () => {
  const report = viewerReport();
  report.gates.push({ name: 'unapproved gate', status: 'NOT_RUN' });
  expectError('validateCalibrationReport', { ruleset: rulesetFixture(), report },
    'CALIBRATION_GATES', /unknown.*unapproved gate/);
});

for (const [label, mutate, code, reason] of [
  ['PASSED with empty gates', r => { r.gates = []; }, 'CALIBRATION_GATES', /gates.*empty/],
  ['PASSED with no Match returns', r => { r.perMatchReturns = []; },
    'CALIBRATION_RETURNS', /perMatchReturns/],
  ['PASSED with no held-out run count', r => { r.heldoutRunCount = '0'; },
    'CALIBRATION_HELDOUT', /heldoutRunCount/],
  ['PASSED with only development returns', r => {
    r.perMatchReturns = r.perMatchReturns.filter(row => row.stage === '2');
  }, 'CALIBRATION_HELDOUT', /held-out.*return/],
  ['PASSED with a held-out return outside its suite', r => { r.perMatchReturns[0].scenarioIndex = '60'; },
    'CALIBRATION_HELDOUT', /held-out.*return/],
  ['PASSED with no held-out suite', r => { r.suites.pop(); },
    'CALIBRATION_HELDOUT', /held-out suite/],
  ['PASSED with a missing rotation row', r => { r.perMatchReturns.shift(); },
    'CALIBRATION_RETURNS', /rotation|coverage/],
  ['PASSED with a duplicate rotation row', r => { r.perMatchReturns[1] = r.perMatchReturns[0]; },
    'CALIBRATION_RETURNS', /duplicate/],
  ['PASSED with incomplete tier mean evidence', r => { r.meanReturnByTier.pop(); },
    'CALIBRATION_EVIDENCE', /meanReturnByTier.*coverage/],
  ['PASSED with first-place credit contradicted by marked profit', r => {
    r.firstPlaceCredit[1].credit = '10799';
  }, 'CALIBRATION_EVIDENCE', /firstPlaceCredit.*Match returns/],
  ['PASSED with Seat bias contradicted by marked profit', r => {
    r.seatBiasMeasurements[0].deviationMgc.numerator = '1';
  }, 'CALIBRATION_EVIDENCE', /seatBiasMeasurements.*Match returns/],
  ['PASSED when every Baseline has zero mean return', r => {
    for (const row of r.perMatchReturns) {
      row.profitMgc = '0';
      row.return.numerator = '0';
    }
    for (const row of r.meanReturnByTier) row.meanReturn.numerator = '0';
    for (const row of r.firstPlaceCredit) row.credit = row.stage === '3' ? '3600' : '1440';
  }, 'CALIBRATION_STATUS', /positive mean return/],
  ['PASSED with a switched Runtime Configuration', r => { r.runtimeConfiguration.turnTimeoutMs = '2001'; },
    'RULESET_BINDING', /report\.runtimeConfiguration/],
  ['PASSED with incomplete treasury evidence', r => { r.treasuryDepletion.pop(); },
    'CALIBRATION_EVIDENCE', /treasuryDepletion.*coverage/],
  ['PASSED with a missing hard gate', r => { r.gates.shift(); },
    'CALIBRATION_GATES', /positive mean return/],
  ['PASSED with a duplicate gate', r => { r.gates.push(r.gates[0]); },
    'CALIBRATION_GATES', /duplicate.*positive mean return/],
  ['PASSED with a failing hard gate', r => { r.gates[0].status = 'FAILED'; },
    'CALIBRATION_STATUS', /CALIBRATION_FAILED.*CALIBRATION_PASSED/],
  ['PASSED with a not-run hard gate', r => { r.gates[0].status = 'NOT_RUN'; },
    'CALIBRATION_STATUS', /CALIBRATION_INCOMPLETE.*CALIBRATION_PASSED/],
  ['INCOMPLETE with all hard gates passed', r => { r.overallResult = 'CALIBRATION_INCOMPLETE'; },
    'CALIBRATION_STATUS', /CALIBRATION_PASSED.*CALIBRATION_INCOMPLETE/],
  ['PASSED with reported invariant violations', r => {
    r.invariantViolations.push({ stage: '3', matchIndex: '0', turn: '1', check: 'GC conservation' });
  }, 'CALIBRATION_STATUS', /invariantViolations/],
  ['PASSED with an inconsistent held-out seed binding', r => { r.seedSetSha256[1].calibrationEpoch = '2'; },
    'CALIBRATION_SEED_BINDING', /heldoutEpoch/],
]) {
  test(`rejects ${label}`, () => {
    const report = passingReport();
    mutate(report);
    expectError('validateCalibrationReport', { ruleset: rulesetFixture(), report }, code, reason);
  });
}

test('rejects a report bound to a different Ruleset digest', () => {
  const report = viewerReport();
  report.rulesetSha256 = '0'.repeat(64);
  expectError('validateCalibrationReport', { ruleset: rulesetFixture(), report },
    'RULESET_BINDING', /report\.rulesetSha256/);
});

test('rejects a valid changed Ruleset against the original report', () => {
  const ruleset = rulesetFixture();
  ruleset.genesis.npcTreasuryMgc = '75000001';
  expectError('validateCalibrationReport', { ruleset, report: viewerReport() },
    'RULESET_BINDING', /report\.rulesetSha256/);
});

test('ranking rejects an incomplete viewer report even with a matching commitment', () => {
  expectError('authorizeRankedSeason', {
    ruleset: rulesetFixture(), report: viewerReport(), committedRulesetSha256,
  }, 'RANKED_NOT_AUTHORIZED', /CALIBRATION_INCOMPLETE/);
});

test('ranking rejects an overallResult string without complete gate evidence', () => {
  const report = viewerReport();
  report.overallResult = 'CALIBRATION_PASSED';
  expectError('authorizeRankedSeason', { ruleset: rulesetFixture(), report, committedRulesetSha256 },
    'CALIBRATION_RETURNS', /perMatchReturns/);
});

test('ranking rejects a passing report with no Seat-bias evidence', () => {
  const report = passingReport();
  report.seatBiasMeasurements = [];
  expectError('authorizeRankedSeason', {
    ruleset: rulesetFixture(), report, committedRulesetSha256,
  }, 'CALIBRATION_EVIDENCE', /seatBiasMeasurements.*coverage/);
});

test('accepts the complete synthetic report at the validation seam', () => {
  assert.deepEqual(call('validateCalibrationReport', {
    ruleset: rulesetFixture(), report: passingReport(),
  }), { ok: true, output: { overallResult: 'CALIBRATION_PASSED' } });
});

test('ranking rejects a different Ruleset commitment even when the report binding matches', () => {
  expectError('authorizeRankedSeason', {
    ruleset: rulesetFixture(), report: passingReport(), committedRulesetSha256: '0'.repeat(64),
  }, 'RULESET_BINDING', /committedRulesetSha256/);
});

test('ranking authorizes a matching Ruleset after deriving PASSED from the gate evidence', () => {
  assert.deepEqual(call('authorizeRankedSeason', {
    ruleset: rulesetFixture(), report: passingReport(), committedRulesetSha256,
  }), { ok: true, output: { authorized: true, overallResult: 'CALIBRATION_PASSED' } });
});

test('a consistent failed report is valid but cannot authorize ranking', () => {
  const report = passingReport();
  report.gates[0].status = 'FAILED';
  report.overallResult = 'CALIBRATION_FAILED';
  const input = { ruleset: rulesetFixture(), report };
  assert.deepEqual(call('validateCalibrationReport', input),
    { ok: true, output: { overallResult: 'CALIBRATION_FAILED' } });
  expectError('authorizeRankedSeason', { ...input, committedRulesetSha256 },
    'RANKED_NOT_AUTHORIZED', /CALIBRATION_FAILED/);
});
