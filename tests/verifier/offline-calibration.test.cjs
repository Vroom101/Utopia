const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const { readFileSync, readdirSync } = require('node:fs');
const { join } = require('node:path');
const { test } = require('node:test');
const { evidenceCase } = require('../../fixtures/verifier/bundle.cjs');

const root = join(__dirname, '../../fixtures/offline-calibration/agent-failure-case');
const prefix = 'offline-calibration/';
const planPath = prefix + 'plan.json';
const inventoryPath = prefix + 'evidence-inventory.json';
const planAnchor = readFileSync(join(root, 'plan-anchor.txt'), 'utf8').trim();
const producerRows = JSON.parse(readFileSync(join(root, 'producer-seat-rows.json')));
const raw = (...parts) => {
  const hash = createHash('sha256');
  for (const part of parts) hash.update(part);
  return hash.digest('hex');
};
const typed = (domain, ...parts) => raw(`AGENTCAPITAL_${domain}_V1\0`, ...parts);
const canonical = value => Buffer.from(JSON.stringify(value, (_, node) => {
  if (node === null || typeof node !== 'object' || Array.isArray(node)) return node;
  return Object.fromEntries(Object.keys(node).sort().map(key => [key, node[key]]));
}));

function archived() {
  const bundle = new Map();
  function walk(path) {
    for (const entry of readdirSync(join(root, 'bundle', path), { withFileTypes: true })) {
      const key = path + entry.name;
      if (entry.isDirectory()) walk(key + '/');
      else bundle.set(key, readFileSync(join(root, 'bundle', key)));
    }
  }
  walk('');
  return bundle;
}

function call(schemaVersion, op, bundle, input) {
  const binary = process.env.AGENTCAPITAL_BIN_VERIFIER;
  assert.ok(binary, 'set AGENTCAPITAL_BIN_VERIFIER to the release verifier');
  const result = spawnSync(binary, [], {
    input: JSON.stringify({
      schemaVersion, op, input: { ...input, bundle: Object.fromEntries(
        [...bundle].map(([path, bytes]) => [path, bytes.toString('base64')]),
      ) },
    }),
    timeout: 90_000, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024,
  });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr);
  const response = JSON.parse(result.stdout);
  assert.equal(response.ok, true, result.stdout);
  return response.output;
}

function offline(bundle, extra = {}) {
  return call('0.9', 'verifyOfflineCalibration', bundle, { planSha256: planAnchor, ...extra });
}

function tournament(bundle, chain) {
  return call('0.8', 'verifyEvidence', bundle, { chain });
}

function evidencePath(bundle, name) {
  const paths = [...bundle.keys()].filter(path => path.endsWith('/' + name));
  assert.equal(paths.length, 1, name);
  return paths[0];
}

function inventory(bundle, anchor = planAnchor) {
  const changed = {
    schemaRevision: 'offline-cal-2', planSha256: anchor,
    files: [...bundle.keys()].filter(path => path !== inventoryPath).sort()
      .map(path => ({ path, sha256: raw(bundle.get(path)) })),
  };
  bundle.set(inventoryPath, canonical(changed));
  return typed('OFFLINE_CAL_INVENTORY', bundle.get(inventoryPath));
}

function editTrace(bundle, edit) {
  const tracePath = evidencePath(bundle, 'trace.jsonl');
  const ledgerPath = evidencePath(bundle, 'attempt-ledger.json');
  const records = bundle.get(tracePath).toString('utf8').trimEnd().split('\n').map(JSON.parse);
  edit(records);
  let previous = typed('EVENT_GENESIS', Buffer.from(records[0].matchManifestSha256, 'hex'));
  for (const record of records.filter(row => row.type === 'EVENT')) {
    previous = typed('EVENT', Buffer.from(previous, 'hex'), canonical(record.event));
    record.eventSha256 = previous;
  }
  const bytes = Buffer.from(records.map(row => canonical(row).toString()).join('\n') + '\n');
  bundle.set(tracePath, bytes);
  const ledger = JSON.parse(bundle.get(ledgerPath));
  ledger.rows[0].attempts[0].traceRawSha256 = raw(bytes);
  bundle.set(ledgerPath, canonical(ledger));
  return inventory(bundle);
}

test('PLAN-2 09 independently replays one complete archived P20 Match against producer terminal rows', () => {
  const bundle = archived();
  const report = offline(bundle, { inventorySha256: typed('OFFLINE_CAL_INVENTORY', bundle.get(inventoryPath)) });
  assert.equal(report.verdict, 'OFFLINE_TRACE_VERIFIED', JSON.stringify(report));
  assert.equal(report.coverage, 'PARTIAL_FIXTURE');
  assert.equal(report.execution, 'EXECUTION_NOT_VERIFIED');
  assert.equal(report.attemptHistory, 'TRUSTED_PUBLISHER_CLAIM');
  assert.equal(report.matches.length, 1);
  assert.equal(report.matches[0].acceptedAttempt, '1');
  assert.equal(producerRows.filter(row => row.status === 'INACTIVE').length, 1);
  assert.deepEqual(report.matches[0].seatRows.map(({ seatId, profitMgc, finalMarkMgc, attemptsUsed }) =>
    ({ seatId, profitMgc, finalMarkMgc, attemptsUsed })), producerRows.map(
    ({ seatId, profitMgc, finalMarkMgc, attemptsUsed }) => ({ seatId, profitMgc, finalMarkMgc, attemptsUsed })));
});

test('PLAN-2 09 rejects a terminal mutation after rehashing trace, ledger, inventory and delivery anchor', () => {
  const bundle = archived();
  const delivery = editTrace(bundle, records => {
    const mark = records.find(row => row.event?.type === 'MATCH_END').event.payload.finalMarks[0];
    mark.finalMarkMgc = String(BigInt(mark.finalMarkMgc) + 1n);
    mark.profitMgc = String(BigInt(mark.profitMgc) + 1n);
  });
  const report = offline(bundle, { inventorySha256: delivery });
  assert.equal(report.verdict, 'OFFLINE_VERIFICATION_FAILED');
  assert.deepEqual(report.failedChecks, ['FINAL_MARK_MISMATCH']);
});

test('PLAN-2 09 rejects a rehashed Observation sidecar mutation', () => {
  const bundle = archived();
  const path = evidencePath(bundle, 'observation-sidecar.json');
  const document = JSON.parse(bundle.get(path));
  const observation = document.observations[0].observation;
  observation.cashMgc = String(BigInt(observation.cashMgc) + 1n);
  const bytes = canonical(document);
  bundle.set(path, bytes);
  const ledgerPath = evidencePath(bundle, 'attempt-ledger.json');
  const ledger = JSON.parse(bundle.get(ledgerPath));
  ledger.rows[0].attempts[0].observationSidecarRawSha256 = raw(bytes);
  bundle.set(ledgerPath, canonical(ledger));
  assert.deepEqual(offline(bundle, { inventorySha256: inventory(bundle) }).failedChecks, ['OBSERVATION_MISMATCH']);
});

test('an anchored raw Ruleset hash or changed nested runtime cannot substitute for typed bindings', () => {
  for (const [field, digest] of [
    ['rulesetSha256', raw(archived().get(prefix + 'ruleset.json'))],
    ['runtimeConfigurationSha256', '11'.repeat(32)],
  ]) {
    const bundle = archived();
    const plan = JSON.parse(bundle.get(planPath));
    plan[field] = digest;
    bundle.set(planPath, canonical(plan));
    const anchor = typed('OFFLINE_CAL_PLAN', bundle.get(planPath));
    assert.deepEqual(offline(bundle, { planSha256: anchor }).failedChecks, ['OFFLINE_PLAN_MISMATCH']);
  }
});

test('a rehashed gap in attempts prevents coverage', () => {
  const bundle = archived();
  for (const [path, bytes] of bundle) {
    if (!path.includes('/attempt-1/')) continue;
    bundle.delete(path);
    bundle.set(path.replace('/attempt-1/', '/attempt-2/'), bytes);
  }
  assert.deepEqual(offline(bundle, { inventorySha256: inventory(bundle) }).failedChecks, ['OFFLINE_ATTEMPT_ORDER']);
});

function voidAttempts(bundle, count, { keepEvent = false, manifestOverrides = {} } = {}) {
  const manifestPath = evidencePath(bundle, 'offline-match-manifest.json');
  const original = JSON.parse(bundle.get(manifestPath));
  const ledgerPath = evidencePath(bundle, 'attempt-ledger.json');
  const ledger = JSON.parse(bundle.get(ledgerPath));
  const firstEvent = JSON.parse(bundle.get(evidencePath(bundle, 'trace.jsonl')).toString().split('\n')[1]).event;
  for (const path of bundle.keys()) if (path.includes('/attempt-1/')) bundle.delete(path);
  const attempts = [];
  for (let attempt = 1; attempt <= count; attempt++) {
    const path = manifestPath.replace('/attempt-1/', `/attempt-${attempt}/`);
    const manifest = canonical({ ...original, attempt: String(attempt), ...manifestOverrides });
    const matchManifestSha256 = typed('OFFLINE_CAL_MATCH_MANIFEST', manifest);
    const records = [{ schemaVersion: '0.9', type: 'TRACE_HEADER', matchManifestSha256 }];
    if (keepEvent) {
      const previous = typed('EVENT_GENESIS', Buffer.from(matchManifestSha256, 'hex'));
      records.push({ schemaVersion: '0.9', type: 'EVENT', event: firstEvent,
        eventSha256: typed('EVENT', Buffer.from(previous, 'hex'), canonical(firstEvent)) });
    }
    records.push({ schemaVersion: '0.9', type: 'TRACE_END', status: 'VOIDED', reason: 'HOST_CRASH' });
    const trace = Buffer.from(records.map(row => canonical(row).toString()).join('\n') + '\n');
    bundle.set(path, manifest);
    bundle.set(path.replace('/offline-match-manifest.json', '/trace.jsonl'), trace);
    attempts.push({ attempt: String(attempt), disposition: 'VOIDED', voidReason: 'HOST_CRASH',
      manifestRawSha256: raw(manifest), traceRawSha256: raw(trace), agentInputsRawSha256: null,
      observationSidecarRawSha256: null, byteCounterRawSha256: null, terminalRows: null });
  }
  Object.assign(ledger.rows[0], { attempts, acceptedAttempt: null });
  bundle.set(ledgerPath, canonical(ledger));
  return inventory(bundle);
}

test('a void admits only the header and disposition even if an event is correctly hashed', () => {
  const bundle = archived();
  const report = offline(bundle, { inventorySha256: voidAttempts(bundle, 1, { keepEvent: true }) });
  assert.equal(report.verdict, 'OFFLINE_VERIFICATION_FAILED');
  assert.deepEqual(report.failedChecks, ['OFFLINE_VOID_TRACE']);
});

test('a void still has to bind the independent genesis', () => {
  const bundle = archived();
  const delivery = voidAttempts(bundle, 1, { manifestOverrides: { genesisStateSha256: '00'.repeat(32) } });
  assert.deepEqual(offline(bundle, { inventorySha256: delivery }).failedChecks, ['WRONG_GENESIS']);
});

test('one reported void leaves retries pending and three voids exhaust coverage', () => {
  for (const [count, reason] of [[1, 'RETRIES_PENDING'], [3, 'RETRIES_EXHAUSTED']]) {
    const bundle = archived();
    const report = offline(bundle, { inventorySha256: voidAttempts(bundle, count) });
    assert.equal(report.verdict, 'OFFLINE_INCOMPLETE', JSON.stringify(report));
    assert.deepEqual(report.matches, []);
    assert.equal(report.missing[0].reason, reason);
    assert.equal(report.missing[0].attempts.length, count);
  }
});

test('PLAN-2 10 rejects an unlisted offline root in a valid tournament bundle and requires tournament files for offline-only input', async () => {
  const { bundle, chain } = evidenceCase('valid');
  assert.equal(tournament(bundle, chain).transitions, 'TRACE_VERIFIED');
  bundle.set(planPath, archived().get(planPath));
  assert.deepEqual(tournament(bundle, chain).failedChecks, ['OFFLINE_EVIDENCE_IN_TOURNAMENT_BUNDLE']);
  assert.deepEqual(tournament(archived(), chain).failedChecks, ['MISSING_EVIDENCE_FILE']);
});

test('PLAN-2 11 rejects a schema-valid fail-closed report at the actual Ranked authorization check', () => {
  const { bundle, chain } = evidenceCase('ranked-passed-missing-gate');
  const binary = process.env.AGENTCAPITAL_BIN_CODEC;
  assert.ok(binary, 'set AGENTCAPITAL_BIN_CODEC to the release canonical-codec');
  function validateJson(schema, bytes) {
    const result = spawnSync(binary, [], { input: JSON.stringify({
      schemaVersion: '0.8', op: 'validateJson', input: { schema, inputHex: bytes.toString('hex') },
    }), timeout: 10_000, encoding: 'utf8' });
    assert.ifError(result.error);
    assert.equal(result.status, 0, result.stderr);
    assert.equal(JSON.parse(result.stdout).ok, true, result.stdout);
  }
  validateJson('calibration-report', bundle.get('calibration-report.json'));
  const report = tournament(bundle, chain);
  validateJson('verification-report', canonical(report));
  assert.equal(report.mode, 'RANKED');
  assert.equal(report.commitment, 'COMMITMENT_VERIFIED');
  assert.equal(report.ruleset, 'NOT_CALIBRATED');
  assert.deepEqual(report.failedChecks, ['RANKED_SEASON_INELIGIBLE']);
});

test('PLAN-2 13 preserves full tournament reports and diagnostic codes from the V7 verifier', () => {
  const snapshots = require('../../fixtures/offline-calibration/v7-tournament-reports.json');
  for (const [name, expected] of Object.entries(snapshots)) {
    const { bundle, chain } = evidenceCase(name);
    assert.equal(raw(canonical(tournament(bundle, chain))), expected, name);
  }
});
