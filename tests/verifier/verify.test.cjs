const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { test } = require('node:test');
const { evidenceCase } = require('../../fixtures/verifier/bundle.cjs');
const variants = require('../../fixtures/verifier/variants.json');

const expectedCases = [
  'valid', 'missing-match', 'missing-turn', 'duplicate-event', 'reordered-event',
  'invalid-transfer', 'wrong-amm', 'wrong-production', 'wrong-bankruptcy',
  'unaccounted-retry', 'wrong-score', 'wrong-finalist', 'incorrect-final-roster',
  'wrong-commitment', 'wrong-event-hash', 'registration-at-deadline',
  'submission-at-deadline', 'qualification-timeout-at-expiry', 'final-timeout-at-expiry',
  'challenge-before-expiry', 'seed-at-target', 'seed-at-window-end',
  'seed-after-window', 'seed-confirmation-below-depth', 'confirmation-below-depth',
  'submission-close-before-deadline', 'submission-close-at-deadline', 'submission-close-after-deadline',
  'submission-close-lifecycle-mismatch', 'failed-build-submission', 'external-path-predecessor',
  'provenance-wrong-executable', 'provenance-wrong-artifact', 'missing-provenance',
  'duplicate-baseline-artifact', 'seed-set-order', 'wrong-job-id', 'wrong-shock-direction',
  'below-drain-floor', 'wrong-shock-drain-floor', 'admin-submission-close-before-deadline',
  'admin-submission-close-at-deadline', 'admin-submission-close-after-deadline', 'integrated-economy',
  'duplicate-sale', 'wrong-clearing-priority', 'treasury-overpayment', 'tool-budget-violation',
  'missing-required-phase', 'incorrect-artifact-reference', 'external-evidence-path-predecessor',
  'hardcoded-starting-capital',
];
const exactDiagnostics = {
  'submission-close-before-deadline': 'SUBMISSION_CLOSE_EARLY',
  'failed-build-submission': 'FAILED_BUILD_SUBMISSION',
  'external-path-predecessor': 'EXTERNAL_PATH_PREDECESSOR',
  'submission-close-lifecycle-mismatch': 'SUBMISSION_CLOSE_LIFECYCLE_MISMATCH',
  'provenance-wrong-executable': 'PROVENANCE_EXECUTABLE_MISMATCH',
  'provenance-wrong-artifact': 'PROVENANCE_ARTIFACT_MISMATCH',
  'missing-provenance': 'MISSING_BUILD_PROVENANCE',
  'duplicate-baseline-artifact': 'DUPLICATE_BASELINE_ARTIFACT',
  'seed-set-order': 'SEED_SET_ORDER',
  'wrong-job-id': 'WRONG_JOB_ID_PROGRESSION',
  'wrong-shock-direction': 'WRONG_SHOCK_DIRECTION',
  'wrong-shock-drain-floor': 'WRONG_SHOCK_DRAIN_FLOOR',
  'admin-submission-close-before-deadline': 'SUBMISSION_CLOSE_EARLY',
  'duplicate-sale': 'DUPLICATE_SALE',
  'wrong-clearing-priority': 'WRONG_CLEARING_PRIORITY',
  'treasury-overpayment': 'TREASURY_OVERPAYMENT',
  'tool-budget-violation': 'TOOL_BUDGET_VIOLATION',
  'missing-required-phase': 'MISSING_REQUIRED_PHASE',
  'incorrect-artifact-reference': 'INCORRECT_ARTIFACT_REFERENCE',
  'external-evidence-path-predecessor': 'EXTERNAL_PATH_PREDECESSOR',
  'hardcoded-starting-capital': 'WRONG_PROFIT',
};

test('fixture catalog records one diagnostic for each rejection', () => {
  assert.equal(variants.schemaVersion, '0.8');
  assert.deepEqual(Object.keys(variants.cases).sort(), [...expectedCases].sort());
  for (const [name, variant] of Object.entries(variants.cases)) {
    if (variant.expectedTransition) assert.equal(variant.expectedCode, null, name);
    else assert.match(variant.expectedCode, /^[A-Z][A-Z_]+$/, name);
  }
  for (const [name, code] of Object.entries(exactDiagnostics)) {
    assert.equal(variants.cases[name].expectedCode, code, name);
  }
  for (const name of ['submission-close-at-deadline', 'submission-close-after-deadline',
    'admin-submission-close-at-deadline', 'admin-submission-close-after-deadline']) {
    assert.deepEqual(variants.cases[name], {
      kind: 'valid', expectedCode: null, expectedTransition: 'TRACE_VERIFIED',
    });
  }
});

for (const name of expectedCases) {
  // Revision 3 requires this negative test in Wave 1.
  const title = name === 'external-path-predecessor'
    ? 'mandatory verifier requirement: reject a resolved external publication manifest path'
    : `independent verifier: ${name}`;
  test(title, async () => {
    const { call } = await import('../_adapters/verifier.mjs');
    const { bundle, chain, expectation } = evidenceCase(name);
    const response = await call('verifyEvidence', { bundle, chain });
    assert.equal(response.ok, true, JSON.stringify(response.error));
    const report = response.output;
    const { validateJson } = await import('../schema/validate.mjs');
    validateJson('verification-report', Buffer.from(JSON.stringify(report)));
    assert.equal(report.schemaVersion, '0.8');
    assert.equal(report.mode, 'EXHIBITION');
    assert.equal(report.execution, 'EXECUTION_NOT_VERIFIED');
    for (const reference of report.externalReferences ?? []) {
      if (reference.contentVerification !== 'VERIFIED') continue;
      assert.equal(reference.availability, 'SUPPLIED');
      const bytes = bundle.get(reference.path);
      assert.ok(bytes, reference.path);
      assert.equal(createHash('sha256').update(bytes).digest('hex'), reference.sha256);
    }

    if (expectation.expectedTransition) {
      assert.equal(report.ruleset, 'NOT_CALIBRATED');
      assert.equal(report.evidence, 'COMPLETE');
      assert.equal(report.commitment, 'COMMITMENT_VERIFIED');
      assert.equal(report.transitions, expectation.expectedTransition);
      assert.equal(report.validity, 'NOT_INVALIDATED');
      assert.deepEqual(report.failedChecks, []);
      assert.ok(report.trustedFacts.length > 0);
      const roster = JSON.parse(bundle.get('roster.json')).entries;
      for (const entry of roster) {
        assert.deepEqual(report.externalReferences?.find(reference =>
          reference.kind === 'SOURCE_MANIFEST' && reference.sha256 === entry.sourceManifestSha256), {
          kind: 'SOURCE_MANIFEST', algorithm: 'SHA-256', sha256: entry.sourceManifestSha256,
          availability: 'NOT_SUPPLIED', contentVerification: 'NOT_VERIFIED',
        });
      }
      const supplied = JSON.parse(bundle.get('evidence-manifest.json')).externalReferences
        .filter(reference => reference.kind === 'NATIVE_EXECUTABLE');
      assert.ok(supplied.length > 0);
      for (const reference of supplied) {
        assert.deepEqual(report.externalReferences?.find(row => row.sha256 === reference.sha256),
          { ...reference, contentVerification: 'VERIFIED' });
      }
    } else {
      // SPEC-GAP: failedChecks uses free-form strings. Freeze one literal code per fault.
      assert.deepEqual(report.failedChecks, [exactDiagnostics[name] ?? expectation.expectedCode]);
      if (expectation.kind === 'semantic') {
        assert.equal(report.transitions, 'VERIFICATION_FAILED');
        assert.equal(report.commitment, 'COMMITMENT_VERIFIED');
      }
      if (name === 'wrong-commitment') assert.equal(report.commitment, 'COMMITMENT_FAILED');
    }
  });
}

// Ranked eligibility is derived from calibration gates and evidence, never from the overallResult string.
// The synthetic report is test data and does not represent an executed calibration.
for (const [name, variant] of Object.entries(variants.rankedCalibrationCases)) {
  test(`independent verifier (Ranked calibration): ${name}`, async () => {
    const { call } = await import('../_adapters/verifier.mjs');
    const { bundle, chain } = evidenceCase(name);
    assert.equal(chain.season.mode, '0');
    assert.equal(JSON.parse(bundle.get('calibration-report.json')).overallResult === 'CALIBRATION_PASSED', true);
    const response = await call('verifyEvidence', { bundle, chain });
    assert.equal(response.ok, true, JSON.stringify(response.error));
    const report = response.output;
    const { validateJson } = await import('../schema/validate.mjs');
    validateJson('verification-report', Buffer.from(JSON.stringify(report)));
    assert.equal(report.mode, 'RANKED');
    if (variant.expectedTransition) {
      assert.deepEqual(report.failedChecks, []);
      assert.equal(report.ruleset, 'CALIBRATION_PASSED');
      assert.equal(report.evidence, 'COMPLETE');
      assert.equal(report.commitment, 'COMMITMENT_VERIFIED');
      assert.equal(report.transitions, variant.expectedTransition);
    } else {
      assert.deepEqual(report.failedChecks, [variant.expectedCode]);
      assert.notEqual(report.ruleset, 'CALIBRATION_PASSED');
      assert.equal(report.transitions, 'VERIFICATION_FAILED');
    }
  });
}
