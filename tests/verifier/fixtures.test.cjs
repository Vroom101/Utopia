const assert = require('node:assert/strict');
const { createHash } = require('node:crypto');
const { basename } = require('node:path/posix');
const { test } = require('node:test');
const { evidenceCase } = require('../../fixtures/verifier/bundle.cjs');
const { cases } = require('../../fixtures/verifier/variants.json');

const read = (bundle, path) => JSON.parse(bundle.get(path));
const sha = (...chunks) => {
  const digest = createHash('sha256');
  for (const chunk of chunks) digest.update(chunk);
  return digest.digest('hex');
};
const typed = (domain, bytes) => sha(`AGENTCAPITAL_${domain}_V1\0`, bytes);
const trace = bytes => bytes.toString('utf8').trimEnd().split('\n').map(line => JSON.parse(line));
const matchDir = (index, stage = 0) => `matches/${stage}-${index}/attempt-1/`;
const matchRows = (name, index, stage) =>
  trace(evidenceCase(name).bundle.get(matchDir(index, stage) + 'trace.jsonl'));
const eventsOf = (name, index, stage) => matchRows(name, index, stage).flatMap(row => row.event ?? []);

test('DRAIN below the floor leaves the reserve unchanged while the legacy formula creates RAW', () => {
  for (const [name, newReserveQty, realizedQty] of [
    ['below-drain-floor', '1981', '0'], ['wrong-shock-drain-floor', '2000', '19'],
  ]) {
    const events = eventsOf(name, 3);
    const swap = events.find(event => event.type === 'SWAP_EXECUTED');
    assert.equal(swap.payload.amountOut, '19');
    assert.equal(swap.payload.newReserves.reserveQty, '1981');
    const shock = events.find(event => event.type === 'SHOCK_APPLIED');
    assert.equal(shock.turn, '20');
    assert.deepEqual(shock.payload, {
      direction: 'DRAIN', previousReserveQty: '1981', requestedQty: '198', newReserveQty, realizedQty,
    });
  }
});

test('submission close uses the same deadline boundary for a synthetic admin caller', () => {
  for (const [boundary, timestamp] of [['before', '199'], ['at', '200'], ['after', '201']]) {
    const { chain, closeReceipt } = evidenceCase(`admin-submission-close-${boundary}-deadline`);
    assert.equal(chain.submissionClose.callerAddress, 'aa'.repeat(20));
    assert.equal(chain.submissionClose.blockTimestamp, timestamp);
    assert.equal(chain.submissionClose.submissionDeadline, '200');
    assert.ok(chain.submissions.every(row => BigInt(row.timestamp) < BigInt(timestamp)));
    assert.equal(closeReceipt.logs[0].topics[2], 'aa'.repeat(20).padStart(64, '0'));
  }
});

test('integrated production consumes intermediate inventory and clears reserved GOODS by cyclic priority', () => {
  const events = eventsOf('integrated-economy', 4);
  const matching = type => events.filter(event => event.type === type);
  const jobs = matching('JOB_COMPLETED').map(({ turn, payload: { job } }) =>
    [turn, job.role, job.quantity, job.inputsConsumed.RAW, job.inputsConsumed.PART]);
  assert.deepEqual(jobs, [
    ['3', 'Producer', '12', '0', '0'], ['3', 'Producer', '12', '0', '0'],
    ['5', 'Manufacturer', '6', '12', '0'], ['5', 'Manufacturer', '6', '12', '0'],
    ['7', 'Trader', '3', '0', '6'], ['7', 'Trader', '3', '0', '6'],
  ]);
  assert.ok(matching('ACTION_REJECTED').some(({ turn, payload }) =>
    turn === '8' && payload.seat === '0' && payload.intentIndex === '1' && payload.code === 'INSUFFICIENT_GOODS'));
  assert.deepEqual(matching('OFFER_RESERVED').map(({ turn, payload }) => [turn, payload.seat, payload.qty]),
    [['8', '1', '3'], ['8', '0', '3'], ['9', '1', '1']]);
  assert.deepEqual(matching('GOODS_FILLED').map(event => event.payload),
    [{ seat: '1', intentIndex: '0', qty: '2', askMgc: '20000', paidMgc: '40000' }]);
  assert.deepEqual(matching('RESERVATION_RELEASED').map(({ turn, payload }) => [turn, payload.seat, payload.qty]),
    [['8', '1', '1'], ['8', '0', '3'], ['9', '1', '1']]);
  assert.equal(matchRows('integrated-economy', 4).at(-1).terminalBalances.npcTreasuryMgc, '0');
});

test('semantic economy variants exercise distinct violations', () => {
  const events = name => eventsOf(name, 4);
  const fills = name => events(name).filter(event => event.type === 'GOODS_FILLED').map(event => event.payload);
  const [validFill] = fills('integrated-economy');
  assert.deepEqual(fills('duplicate-sale'), [validFill, validFill]);
  assert.deepEqual(fills('wrong-clearing-priority'), [{ ...validFill, seat: '0' }]);
  assert.deepEqual(fills('treasury-overpayment'), [{ ...validFill, paidMgc: '60000' }]);
  assert.ok(events('tool-budget-violation').some(({ type, payload }) =>
    type === 'INTENT_COLLECTED' && payload.seat === '0' && payload.attemptsUsed === '9'));
  const missing = events('missing-required-phase').filter(event => event.turn === '8');
  assert.ok(missing.some(event => event.type === 'GOODS_FILLED'));
  assert.ok(!missing.some(event => event.type === 'TURN_STATE_DIGEST'));
  const { bundle } = evidenceCase('incorrect-artifact-reference');
  const match = read(bundle, matchDir(4) + 'match-manifest.json');
  const planned = read(bundle, 'schedule-manifest.json').matches.find(row => row.stage === '0' && row.matchIndex === '4');
  assert.notEqual(match.seats[0].artifactSha256, planned.seats[0].artifactSha256);
  assert.ok(bundle.has(`artifacts/${match.seats[0].artifactSha256}.acar1`));
});

test('profit subtracts committed non-default capital and an idle Seat has zero profit', () => {
  const { bundle } = evidenceCase('integrated-economy');
  assert.equal(read(bundle, 'ruleset.json').match.startingCashMgc, '11000000');
  const marks = name => eventsOf(name, 4).at(-1).payload.finalMarks;
  const correct = marks('integrated-economy');
  assert.deepEqual(correct.slice(0, 2).map(mark => mark.profitMgc), ['-2691800', '-2596400']);
  assert.deepEqual(correct[2], { seat: '2', cashMgc: '11000000', salvageMgc: '0',
    finalMarkMgc: '11000000', profitMgc: '0' });
  for (const mark of correct) assert.equal(BigInt(mark.profitMgc), BigInt(mark.finalMarkMgc) - 11000000n);
  assert.deepEqual(marks('hardcoded-starting-capital')[2], { ...correct[2], profitMgc: '1000000' });
});

test('prohibited external Evidence Manifest path resolves to exact bytes outside the stage snapshot', () => {
  const { bundle, chain } = evidenceCase('external-evidence-path-predecessor');
  const path = 'evidence-manifest.json';
  const snapshot = 'stages/qualification-evidence-manifest.json';
  const manifest = read(bundle, snapshot);
  assert.ok(manifest.files.every(row => row.path !== path));
  assert.deepEqual(manifest.externalReferences.at(-1), {
    kind: 'REVIEW_EVIDENCE', algorithm: 'SHA-256', sha256: sha(bundle.get(path)), path,
    availability: 'SUPPLIED', contentVerification: 'NOT_VERIFIED',
  });
  assert.equal(typed('EVIDENCE_MANIFEST', bundle.get(snapshot)), chain.qualificationCommitment.evidenceManifestSha256);
});

test('production tamper keeps the valid inputs and completion Turn and doubles the recorded output', () => {
  const directory = 'matches/0-4/attempt-1/';
  const valid = evidenceCase('valid').bundle;
  const { bundle } = evidenceCase('wrong-production');
  assert.deepEqual(bundle.get(`${directory}agent-inputs.json`), valid.get(`${directory}agent-inputs.json`));
  const validEvents = trace(valid.get(`${directory}trace.jsonl`)).map(line => line.event).filter(Boolean);
  const events = trace(bundle.get(`${directory}trace.jsonl`)).map(line => line.event).filter(Boolean);
  const started = events.find(event => event.type === 'JOB_STARTED');
  const completed = events.find(event => event.type === 'JOB_COMPLETED');
  assert.equal(started.payload.job.quantity, '1');
  assert.equal(started.payload.job.completionTurn, '3');
  assert.equal(completed.turn, '3');
  assert.deepEqual(validEvents.find(event => event.type === 'JOB_COMPLETED').payload.job, started.payload.job);
  assert.deepEqual(completed.payload.job, { ...started.payload.job, quantity: '2' });
  assert.equal(validEvents.find(event => event.type === 'MATCH_END').payload.finalMarks[0].profitMgc, '-806800');
  assert.equal(events.find(event => event.type === 'MATCH_END').payload.finalMarks[0].profitMgc, '-808600');
});

test('invalid transfer moves the action fee from the wrong funded Seat and records the resulting balances', () => {
  const directory = 'matches/0-3/attempt-1/';
  const valid = evidenceCase('valid').bundle;
  const { bundle } = evidenceCase('invalid-transfer');
  assert.deepEqual(bundle.get(`${directory}agent-inputs.json`), valid.get(`${directory}agent-inputs.json`));
  const rows = trace(bundle.get(`${directory}trace.jsonl`));
  const events = rows.map(line => line.event).filter(Boolean);
  const fee = events.find(event => event.type === 'LEDGER_TRANSFER' && event.payload.reason === 'ACTION_FEE');
  assert.deepEqual(fee.payload, { from: { kind: 'AGENT', seat: '1' }, to: { kind: 'FEE' },
    amountMgc: '1000', reason: 'ACTION_FEE' });
  assert.deepEqual(rows.at(-1).terminalBalances.agents.slice(0, 2), ['9845600', '9999000']);
  const rankings = read(bundle, 'stages/qualification-result.json').rankings;
  assert.equal(rankings[1].tierScores.Constrained, '-118400');
});

test('bankruptcy tamper forfeits the cash and output even though the holding charge is affordable', () => {
  const directory = 'matches/0-3/attempt-1/';
  const { bundle } = evidenceCase('wrong-bankruptcy');
  const rows = trace(bundle.get(`${directory}trace.jsonl`));
  const events = rows.map(line => line.event).filter(Boolean);
  assert.ok(events.some(event => event.type === 'BANKRUPTCY' && event.turn === '1' &&
    event.payload.seat === '0' && event.payload.seizedMgc === '9898600'));
  assert.ok(events.some(event => event.type === 'RESOURCE_DESTROYED' && event.turn === '1' &&
    event.payload.seat === '0' && event.payload.resource === 'RAW' && event.payload.qty === '9'));
  assert.equal(rows.at(-1).terminalBalances.SEIZURE, '9898600');
  assert.equal(read(bundle, 'stages/qualification-result.json').rankings[1].tierScores.Constrained, '-10000000');
});

test('retry tamper leaves Match 0 planned and records attempt 2 without attempt 1', () => {
  const { bundle } = evidenceCase('unaccounted-retry');
  const { matches } = read(bundle, 'schedule-manifest.json');
  assert.equal(matches.filter(match => match.stage === '0' && match.matchIndex === '0').length, 1);
  assert.equal(bundle.has('matches/0-0/attempt-1/trace.jsonl'), false);
  assert.equal(read(bundle, 'matches/0-0/attempt-2/match-manifest.json').attempt, '2');
});

test('clock fixtures distinguish deadline equality and confirmation by block count', () => {
  const chain = name => evidenceCase(name).chain;
  const valid = chain('valid');
  assert.equal(valid.registrations[0].timestamp, '99');
  assert.deepEqual(valid.submissions.map(row => row.timestamp), ['199', '199']);
  assert.equal(chain('registration-at-deadline').registrations[0].timestamp, '100');
  assert.equal(chain('submission-at-deadline').submissions[1].timestamp, '200');

  assert.equal(valid.qualificationCommitment.committedAt, '410');
  assert.equal(valid.resultsCommitment.committedAt, '620');
  assert.equal(chain('qualification-timeout-at-expiry').cancellation.timestamp, '410');
  assert.equal(chain('final-timeout-at-expiry').cancellation.timestamp, '620');
  assert.equal(valid.finalizedAt, '680');
  assert.equal(chain('challenge-before-expiry').finalizedAt, '679');

  assert.equal(valid.seedFinalizedBlock, '31');
  assert.equal(chain('seed-at-target').seedFinalizedBlock, '30');
  const lastSeed = chain('seed-at-window-end');
  assert.equal(lastSeed.seedFinalizedBlock, '286');
  assert.equal(lastSeed.qualificationStartedBlock, '287');
  assert.equal(lastSeed.qualificationStartedAt, '465');
  assert.equal(lastSeed.qualificationCommitment.committedAt, '665');
  assert.equal(lastSeed.finalStartedAt, '675');
  assert.equal(lastSeed.resultsCommitment.committedAt, '875');
  assert.equal(lastSeed.finalizedAt, '935');
  assert.equal(chain('seed-after-window').seedFinalizedBlock, '287');
  assert.equal(valid.qualificationStartedBlock, '32');
  assert.equal(chain('seed-confirmation-below-depth').qualificationStartedBlock, '31');
  assert.equal(valid.finalStartedBlock, '34');
  const unconfirmed = chain('confirmation-below-depth');
  assert.equal(unconfirmed.finalStartedBlock, '33');
  assert.equal(unconfirmed.finalStartedAt, unconfirmed.qualificationCommitment.committedAt);
});

test('shared-core label is retained as a distinct report status', async () => {
  const dimensions = require('../schema/fixtures/valid/verification-report--status-dimensions.json');
  const { validateJson } = await import('../schema/validate.mjs');
  const transitions = 'TRACE_VERIFIED_SHARED_CORE';
  const bytes = Buffer.from(JSON.stringify({ ...dimensions, transitions }));
  assert.equal(validateJson('verification-report', bytes).transitions, transitions);
});

test('permissionless submission-close fixtures isolate Unix deadline and lifecycle faults', () => {
  const close = name => evidenceCase(name).chain.submissionClose;
  const valid = close('valid');
  assert.equal(valid.blockTimestamp, '200');
  assert.equal(valid.submissionDeadline, '200');
  assert.equal(valid.callerAddress, 'ff'.repeat(20));
  assert.equal(valid.previousState, 'REGISTRATION_OPEN');
  assert.equal(valid.resultingState, 'SUBMISSIONS_CLOSED');
  assert.equal(valid.receiptReference.transactionHash, valid.transactionHash);
  assert.equal(valid.receiptReference.logIndex, '7');
  const { chain: validChain, closeReceipt } = evidenceCase('valid');
  assert.equal(closeReceipt.status, '1');
  assert.equal(closeReceipt.transactionHash, valid.transactionHash);
  assert.equal(closeReceipt.blockHash, valid.blockHash);
  const log = closeReceipt.logs.find(row => row.logIndex === valid.receiptReference.logIndex);
  assert.equal(log.address, validChain.season.registryAddress);
  assert.deepEqual(log.topics, [
    '73671bf78c6f2ca2fb8b7e0880c76b81c899d53a47f8b355dfd1f18666522f73',
    '1'.padStart(64, '0'), 'ff'.repeat(20).padStart(64, '0'),
  ]);
  assert.equal(log.data, '1'.padStart(64, '0') + '2'.padStart(64, '0'));
  assert.deepEqual(close('submission-close-before-deadline'), { ...valid, blockTimestamp: '199' });
  assert.deepEqual(close('submission-close-at-deadline'), valid);
  assert.deepEqual(close('submission-close-after-deadline'), { ...valid, blockTimestamp: '201' });
  for (const name of ['submission-close-before-deadline', 'submission-close-at-deadline',
    'submission-close-after-deadline']) {
    const { chain } = evidenceCase(name);
    assert.ok(chain.submissions.every(row => BigInt(row.timestamp) < BigInt(chain.submissionClose.blockTimestamp)));
    assert.ok(chain.submissions.every(row => BigInt(row.timestamp) < BigInt(chain.submissionClose.submissionDeadline)));
  }
  const { chain } = evidenceCase('submission-close-lifecycle-mismatch');
  assert.ok(BigInt(chain.submissionClose.blockHeight) > BigInt(chain.frozenBlock));
});

test('rejected production consumes an attempt and Action fee, and the next two created jobs use IDs 1 and 2', () => {
  const folder = 'matches/0-5/attempt-1/';
  const valid = evidenceCase('valid').bundle;
  const wrong = evidenceCase('wrong-job-id').bundle;
  assert.deepEqual(wrong.get(`${folder}agent-inputs.json`), valid.get(`${folder}agent-inputs.json`));
  assert.deepEqual(wrong.get(`${folder}match-manifest.json`), valid.get(`${folder}match-manifest.json`));
  const firstStateDigest = bundle => trace(bundle.get(`${folder}trace.jsonl`))
    .find(row => row.event?.type === 'TURN_STATE_DIGEST').event.payload.stateSha256;
  assert.notEqual(firstStateDigest(wrong), firstStateDigest(valid));
  for (const [bundle, ids] of [[valid, ['1', '2']], [wrong, ['2', '3']]]) {
    const events = trace(bundle.get(`${folder}trace.jsonl`)).map(row => row.event).filter(Boolean);
    const rejected = events.find(event => event.type === 'ACTION_REJECTED');
    assert.equal(rejected.turn, '1');
    assert.deepEqual(rejected.payload, { seat: '0', intentIndex: '0', code: 'NO_FACILITY' });
    const firstIntent = events.find(event => event.type === 'INTENT_COLLECTED');
    assert.equal(firstIntent.payload.intent.type, 'produce');
    assert.equal(firstIntent.payload.attemptsUsed, '1');
    const fee = events[events.indexOf(rejected) - 1];
    assert.equal(fee.type, 'LEDGER_TRANSFER');
    assert.equal(fee.payload.reason, 'ACTION_FEE');
    assert.equal(fee.payload.amountMgc, '1000');
    assert.deepEqual(events.filter(event => event.type === 'JOB_STARTED').map(event => event.payload.job.id), ids);
    assert.deepEqual(events.filter(event => event.type === 'JOB_COMPLETED').map(event => event.payload.job.id), ids);
  }
});

test('shock replay has both uppercase directions and the tamper reverses the first draw outcome', () => {
  const path = 'matches/0-0/attempt-1/trace.jsonl';
  const shocks = name => trace(evidenceCase(name).bundle.get(path)).map(row => row.event)
    .filter(event => event?.type === 'SHOCK_APPLIED');
  const valid = shocks('valid');
  const wrong = shocks('wrong-shock-direction');
  assert.deepEqual([...new Set(valid.map(event => event.payload.direction))].sort(), ['DRAIN', 'INJECT']);
  assert.equal(valid.length, wrong.length);
  const correct = valid[0].payload;
  const tampered = wrong[0].payload;
  assert.equal(wrong[0].turn, valid[0].turn);
  assert.equal(tampered.direction, correct.direction === 'DRAIN' ? 'INJECT' : 'DRAIN');
  assert.equal(tampered.previousReserveQty, correct.previousReserveQty);
  assert.equal(tampered.requestedQty, correct.requestedQty);
  for (const row of [correct, tampered]) {
    const delta = BigInt(row.newReserveQty) - BigInt(row.previousReserveQty);
    assert.equal(delta, BigInt(row.realizedQty) * (row.direction === 'DRAIN' ? -1n : 1n));
  }
});

test('calibration suites and provenance carry raw and domain-separated digest bindings', () => {
  const { bundle } = evidenceCase('valid');
  const calibration = read(bundle, 'calibration-report.json');
  const baselines = read(bundle, 'baseline-set.json').baselines;
  assert.deepEqual(calibration.calibrationBaselines.map(row => row.baselineId), ['IDLE']);
  assert.ok(bundle.has(`artifacts/${calibration.calibrationBaselines[0].artifactSha256}.acar1`));
  assert.equal(baselines.length, 5);
  assert.equal(new Set(baselines.map(entry => entry.artifactSha256)).size, 5);
  assert.ok(baselines.every(entry => entry.participantId === '0' && entry.slot === '0'));
  const duplicate = evidenceCase('duplicate-baseline-artifact').bundle;
  assert.deepEqual(read(duplicate, 'baseline-set.json').baselines,
    baselines.map((entry, index) => index === 1 ? { ...entry, artifactSha256: baselines[0].artifactSha256 } : entry));
  for (const name of ['valid', 'seed-set-order']) {
    const evidence = evidenceCase(name).bundle;
    const report = read(evidence, 'calibration-report.json');
    assert.deepEqual(report.seedSetSha256.map(entry => entry.calibrationSuiteId), ['2', '3']);
    for (const { calibrationSuiteId, calibrationEpoch, seedSetSha256 } of report.seedSetSha256) {
      const bytes = evidence.get(`calibration/${calibrationSuiteId}/calibration-seed-set.json`);
      assert.equal(typed('CALIBRATION_SEED_SET', bytes), seedSetSha256);
      const seedSet = JSON.parse(bytes);
      assert.equal(seedSet.calibrationEpoch, calibrationEpoch);
      assert.equal(seedSet.calibrationSuiteId, calibrationSuiteId);
      const expected = calibrationSuiteId === '3' ? ['0'] : name === 'valid' ? ['2', '10'] : ['10', '2'];
      assert.deepEqual(seedSet.scenarios.map(row => row.scenarioIndex), expected);
    }
  }
  const refs = read(bundle, 'evidence-manifest.json').externalReferences;
  const roster = read(bundle, 'roster.json').entries;
  for (const entry of roster) {
    const directory = `builds/${entry.artifactSha256}/`;
    const provenance = read(bundle, `${directory}native-build-provenance.json`);
    assert.equal(provenance.sourceArtifactSha256, entry.artifactSha256);
    assert.equal(provenance.sourceManifestSha256, entry.sourceManifestSha256);
    assert.equal(provenance.runtimeConfigurationSha256, typed('RUNTIME_CONFIGURATION',
      bundle.get('runtime-configuration.json')));
    assert.equal(provenance.cargoLockSha256, sha('version = 4\n'));
    const path = directory + provenance.entrypoint;
    assert.equal(provenance.executableSha256, sha(bundle.get(path)));
    assert.deepEqual(refs.find(row => row.path === path), {
      kind: 'NATIVE_EXECUTABLE', algorithm: 'SHA-256', sha256: provenance.executableSha256,
      path, availability: 'SUPPLIED', contentVerification: 'NOT_VERIFIED',
    });
  }
  const firstSidecar = `builds/${roster[0].artifactSha256}/native-build-provenance.json`;
  const secondSidecar = `builds/${roster[1].artifactSha256}/native-build-provenance.json`;
  const other = read(bundle, secondSidecar);
  for (const [name, key] of [['provenance-wrong-executable', 'executableSha256'],
    ['provenance-wrong-artifact', 'sourceArtifactSha256']]) {
    assert.deepEqual(read(evidenceCase(name).bundle, firstSidecar),
      { ...read(bundle, firstSidecar), [key]: other[key] });
  }
  assert.equal(evidenceCase('missing-provenance').bundle.has(firstSidecar), false);
});

test('failed build retains the approved Submission and binds its attempted configuration and exact build log', () => {
  const valid = evidenceCase('valid');
  const failed = evidenceCase('failed-build-submission');
  assert.deepEqual(failed.chain.roster, valid.chain.roster);
  assert.deepEqual(failed.chain.submissions, valid.chain.submissions);
  assert.deepEqual(failed.chain.season, valid.chain.season);
  const [submission] = failed.chain.roster;
  const directory = `builds/${submission.artifactSha256}/`;
  const path = `${directory}native-build-provenance.json`;
  const { executableSha256, ...attempt } = read(valid.bundle, path);
  const log = 'error: synthetic compilation failed\n';
  assert.deepEqual(failed.bundle.get(`${directory}build.log`), Buffer.from(log));
  assert.deepEqual(read(failed.bundle, path), {
    ...attempt, buildOutcome: 'FAILED', failureReason: { code: 'COMPILE_ERROR', detail: 'Synthetic compilation failed' },
    buildLogSha256: sha(log),
  });
  assert.equal(failed.bundle.has(directory + attempt.entrypoint), false);
  for (const manifestPath of ['stages/qualification-evidence-manifest.json', 'evidence-manifest.json']) {
    const manifest = read(failed.bundle, manifestPath);
    assert.equal(manifest.files.find(row => row.path === path).sha256, sha(failed.bundle.get(path)));
    assert.equal(manifest.files.find(row => row.path === `${directory}build.log`).sha256, sha(log));
    assert.ok(manifest.externalReferences.every(ref => ref.sha256 !== executableSha256));
  }
  assert.notEqual(failed.chain.qualificationCommitment.evidenceManifestSha256,
    valid.chain.qualificationCommitment.evidenceManifestSha256);
  assert.notEqual(failed.chain.resultsCommitment.evidenceManifestSha256,
    valid.chain.resultsCommitment.evidenceManifestSha256);
});

test('prohibited external publication path resolves to authenticated bytes outside the evidence snapshots', () => {
  const valid = evidenceCase('valid');
  const { bundle, chain } = evidenceCase('external-path-predecessor');
  const path = 'publication-manifest.json';
  const bytes = bundle.get(path);
  assert.ok(bytes);
  assert.equal(JSON.parse(bytes).seasonId, '2');
  assert.deepEqual(chain.qualificationCommitment, valid.chain.qualificationCommitment);
  assert.notEqual(chain.resultsCommitment.evidenceManifestSha256, valid.chain.resultsCommitment.evidenceManifestSha256);
  const finalManifest = read(bundle, 'evidence-manifest.json');
  const validManifest = read(valid.bundle, 'evidence-manifest.json');
  assert.deepEqual(finalManifest.files, validManifest.files);
  assert.deepEqual(finalManifest.externalReferences, [...validManifest.externalReferences, {
    kind: 'REVIEW_EVIDENCE', algorithm: 'SHA-256', sha256: sha(bytes), path,
    availability: 'SUPPLIED', contentVerification: 'NOT_VERIFIED',
  }]);
});

test('all variant documents validate and evidence digests authenticate the intended mutations', async () => {
  const { validateJson } = await import('../schema/validate.mjs');
  const checked = new Set();
  const aliases = {
    'qualification-matrix': 'schedule-manifest',
    'qualification-result': 'stage-result',
    'final-result': 'stage-result',
    'qualification-evidence-manifest': 'evidence-manifest',
  };
  const check = (schema, bytes, digest = sha(bytes)) => {
    const key = `${schema} ${digest}`;
    if (checked.has(key)) return;
    validateJson(schema, bytes);
    checked.add(key);
  };

  for (const name of Object.keys(cases)) {
    const { bundle, chain, expectation } = evidenceCase(name);
    assert.deepEqual(chain.season, read(bundle, 'season-manifest.json'), name);
    assert.deepEqual(chain.roster, read(bundle, 'roster.json').entries, name);
    for (const [field, domain, path] of [
      ['baselineSetSha256', 'BASELINE_SET', 'baseline-set.json'],
      ['calibrationReportSha256', 'CALIBRATION_REPORT', 'calibration-report.json'],
      ['rulesetSha256', 'RULESET', 'ruleset.json'],
      ['schedulePolicySha256', 'SCHEDULE_POLICY', 'schedule-policy.json'],
    ]) {
      assert.equal(chain.season[field], typed(domain, bundle.get(path)), name);
    }
    for (const [key, value] of Object.entries(read(bundle, 'chain/receipts.json'))) {
      assert.deepEqual(value, chain[key], `${name}: receipt ${key}`);
    }
    check('chain-evidence', Buffer.from(JSON.stringify(chain)));
    const { qualificationCommitment, resultsCommitment } = chain;
    check('publication-manifest', Buffer.from(JSON.stringify({
      schemaVersion: chain.schemaVersion, seasonId: chain.season.seasonId,
      qualificationCommitment, resultsCommitment,
    })));
    for (const [path, bytes] of bundle) {
      if (path.endsWith('.json')) {
        const schema = basename(path, '.json');
        check(aliases[schema] ?? schema, bytes);
      } else if (path.endsWith('.acar1')) {
        assert.equal(sha(bytes), basename(path, '.acar1'), name);
      } else if (path.endsWith('/trace.jsonl')) {
        const directory = path.slice(0, -'trace.jsonl'.length);
        for (const sidecar of ['agent-inputs', 'observation-sidecar', 'byte-counter-sidecar']) {
          assert.ok(bundle.has(`${directory}${sidecar}.json`), `${name}: ${directory}${sidecar}`);
        }
        const rows = trace(bytes);
        const manifestHash = typed('MATCH_MANIFEST', bundle.get(`${directory}match-manifest.json`));
        assert.equal(rows[0].matchManifestSha256, manifestHash);
        let previous = typed('EVENT_GENESIS', Buffer.from(manifestHash, 'hex'));
        for (const [index, row] of rows.entries()) {
          check('match-trace', Buffer.from(JSON.stringify(row)));
          if (row.type !== 'EVENT') continue;
          assert.equal(row.event.sequence, String(index));
          const expected = sha('AGENTCAPITAL_EVENT_V1\0', Buffer.from(previous, 'hex'), JSON.stringify(row.event));
          const corrupt = name === 'wrong-event-hash' && index === rows.length - 2 &&
            directory === 'matches/0-0/attempt-1/';
          if (corrupt) {
            assert.equal(row.eventSha256, '00'.repeat(32));
            assert.notEqual(row.eventSha256, expected);
          } else {
            assert.equal(row.eventSha256, expected, `${name}: ${path} event ${index}`);
          }
          previous = row.eventSha256;
        }
        const observations = read(bundle, `${directory}observation-sidecar.json`).observations;
        const observationBySeatTurn = new Map(observations.map(({ turn, seatId, observation }) =>
          [`${turn}:${seatId}`, observation]));
        assert.equal(observationBySeatTurn.size, observations.length);
        for (const { event } of rows.filter(row => row.event?.type === 'OBSERVATION_ISSUED')) {
          const observation = observationBySeatTurn.get(`${event.turn}:${event.payload.seat}`);
          assert.ok(observation, `${name}: ${path} missing observation preimage`);
          assert.equal(event.payload.observationSha256, typed('OBSERVATION', JSON.stringify(observation)));
        }
      }
    }

    const checkSnapshot = (path, commitment) => {
      const files = read(bundle, path).files;
      assert.deepEqual(files.map(file => file.path), [...new Set(files.map(file => file.path))].sort());
      for (const entry of files) {
        assert.notEqual(entry.path, path);
        assert.equal(entry.sha256, sha(bundle.get(entry.path)), `${name}: ${entry.path}`);
      }
      assert.equal(typed('EVIDENCE_MANIFEST', bundle.get(path)), commitment, name);
    };
    if (qualificationCommitment) {
      checkSnapshot('stages/qualification-evidence-manifest.json', qualificationCommitment.evidenceManifestSha256);
      assert.equal(typed('STAGE_RESULT', bundle.get('stages/qualification-result.json')),
        qualificationCommitment.qualificationResultSha256, name);
      assert.equal(typed('SCHEDULE_MANIFEST', bundle.get('stages/final-matrix.json')),
        qualificationCommitment.finalMatrixSha256, name);
    }
    if (resultsCommitment) {
      checkSnapshot('evidence-manifest.json', resultsCommitment.evidenceManifestSha256);
      assert.deepEqual(read(bundle, 'evidence-manifest.json').files.map(file => file.path),
        [...bundle.keys()].filter(path => !['evidence-manifest.json', 'publication-manifest.json'].includes(path)).sort(), name);
      const result = read(bundle, 'stages/result-manifest.json');
      assert.equal(result.finalResultSha256, typed('STAGE_RESULT', bundle.get('stages/final-result.json')), name);
      assert.equal(result.finalRosterKeccak256, qualificationCommitment.finalRosterKeccak256, name);
      const expected = typed('RESULT_MANIFEST', bundle.get('stages/result-manifest.json'));
      if (name === 'wrong-commitment') {
        assert.equal(expectation.kind, 'hash-only');
        assert.equal(resultsCommitment.resultManifestSha256, '00'.repeat(32));
        assert.notEqual(resultsCommitment.resultManifestSha256, expected);
      } else {
        assert.equal(resultsCommitment.resultManifestSha256, expected, name);
      }
    }
  }
});
