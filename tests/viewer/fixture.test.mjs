import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { validateJson } from '../schema/validate.mjs';

const fixtures = new URL('../../fixtures/viewer/', import.meta.url);
const read = (name) => readFileSync(new URL(name, fixtures));
const validate = (bytes) => validateJson('replay-viewer-input', bytes);
const candidates = new URL('../schema/fixtures/valid/', import.meta.url);
const jsonBytes = (value) => Buffer.from(JSON.stringify(value));
const candidate = (schema, name) =>
  validateJson(schema, readFileSync(new URL(`${schema}--${name}.json`, candidates)));

function canonical(value) {
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${canonical(value[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

function digest(label, value) {
  return createHash('sha256').update(`AGENTCAPITAL_${label}_V1\0`).update(canonical(value)).digest('hex');
}

test('replay input conforms to Schema Revision 3 and binds the genesis counter', () => {
  const replay = validate(read('replay.json'));
  assert.equal(replay.initialState.nextJobId, '1');
  assert.deepEqual(replay.seatOwnership, replay.matchManifest.seats);
  assert.equal(digest('STATE', replay.initialState), replay.matchManifest.genesisStateSha256);
  assert.equal(digest('RULESET', candidate('ruleset', 'candidate')), replay.matchManifest.rulesetSha256);
  assert.equal(replay.events[0].payload.genesisStateSha256, replay.matchManifest.genesisStateSha256);
  assert.equal(replay.events.at(-1).turn, '60');
  assert.equal(replay.events.at(-1).type, 'MATCH_END');
});

test('calibration report is valid and agrees with replay metadata', () => {
  const replay = validate(read('replay.json'));
  const report = validateJson('calibration-report', read('calibration-report.json'));
  assert.equal(digest('CALIBRATION_REPORT', report), replay.calibrationReportSha256);
  assert.equal(report.schemaVersion, replay.schemaVersion);
  assert.equal(report.rulesetSha256, replay.matchManifest.rulesetSha256);
  assert.deepEqual(report.runtimeConfiguration, candidate('runtime-configuration', 'versioned'));
  assert.equal(digest('RUNTIME_CONFIGURATION', report.runtimeConfiguration), replay.matchManifest.runtimeConfigurationSha256);
  assert.equal(report.overallResult, replay.verification.ruleset);
  assert.deepEqual(report.baselineArtifactSha256, replay.seatOwnership.slice(1).map((seat) => seat.artifactSha256));
  assert.deepEqual(report.calibrationBaselines, [{
    baselineId: 'IDLE',
    artifactSha256: createHash('sha256').update('viewer-fixture:artifact-IDLE').digest('hex'),
  }]);
  assert(!report.baselineArtifactSha256.includes(report.calibrationBaselines[0].artifactSha256));
  const suites = [
    ['numeric-order', 'devEpoch', 'devSeedSetSha256'],
    ['held-out', 'heldoutEpoch', 'heldoutSeedSetSha256'],
  ];
  assert.deepEqual(report.seedSetSha256, suites.map(([name, epoch, legacyDigest]) => {
    const seedSet = candidate('calibration-seed-set', name);
    const seedSetSha256 = digest('CALIBRATION_SEED_SET', seedSet);
    assert.equal(report[epoch], seedSet.calibrationEpoch);
    assert.equal(report[legacyDigest], seedSetSha256);
    return { calibrationSuiteId: seedSet.calibrationSuiteId, calibrationEpoch: seedSet.calibrationEpoch, seedSetSha256 };
  }));
});

test('production rejection preserves job id 1 and only job creation advances the counter', () => {
  const replay = validate(read('replay.json'));
  const { snapshots } = JSON.parse(read('snapshots.json'));
  const collected = replay.events.find(({ turn, type, payload }) =>
    turn === '1' && type === 'INTENT_COLLECTED' && payload.intent.type === 'produce');
  assert.deepEqual(collected?.payload.intent, { type: 'produce', role: 'Trader', qty: '5' });
  const rejected = replay.events.find(({ type }) => type === 'ACTION_REJECTED');
  assert.equal(rejected.turn, '1');
  assert.deepEqual(rejected.payload, { seat: '0', intentIndex: collected.payload.intentIndex, code: 'NO_FACILITY' });
  const starts = replay.events.filter(({ type }) => type === 'JOB_STARTED');
  assert.deepEqual(starts.map(({ turn, payload }) => [turn, payload.job.id]), [['2', '1']]);
  assert.deepEqual(['0', '1', '2', '4', '5', '60'].map((turn) => snapshots[turn].nextJobId),
    ['1', '1', '2', '2', '2', '2']);
  assert.deepEqual(snapshots['1'].seats[0].jobs, []);
  assert.equal(snapshots['1'].seats[0].attemptsUsed, '3');
  assert.equal(snapshots['1'].sinks.FEE, '17800');
  assert.equal(snapshots['2'].seats[0].jobs[0].id, '1');
  assert.deepEqual(snapshots['4'].seats[0].jobs, []);
});

test('clamped DRAIN and unclamped INJECT expose recorded quantities and leave RAW cash unchanged', () => {
  const replay = validate(read('replay.json'));
  const { snapshots } = JSON.parse(read('snapshots.json'));
  const shocks = replay.events.filter(({ type }) => type === 'SHOCK_APPLIED');
  const expected = [
    { direction: 'DRAIN', requestedQty: '212', realizedQty: '127', previousReserveQty: '2127', newReserveQty: '2000' },
    { direction: 'INJECT', requestedQty: '200', realizedQty: '200', previousReserveQty: '2000', newReserveQty: '2200' },
  ];
  assert.deepEqual(shocks.slice(-2).map(({ turn, payload }) => [turn, payload]),
    [['11', expected[0]], ['12', expected[1]]]);
  for (const [index, turn] of ['11', '12'].entries()) {
    assert.deepEqual(snapshots[turn].pools.RAW, { reserveQty: expected[index].newReserveQty, reserveMgc: '40000000' });
    assert.deepEqual(snapshots[turn].shocks.at(-1), {
      sequence: shocks.at(index - 2).sequence, turn, ...expected[index],
    });
    const wrong = structuredClone(shocks.at(index - 2));
    wrong.payload.direction = wrong.payload.direction.toLowerCase();
    assert.throws(() => validateJson('event', jsonBytes(wrong)), (error) =>
      error.code === 'SCHEMA' && error.errors.some(({ instancePath, keyword }) =>
        instancePath === '/payload/direction' && keyword === 'enum'));
  }
});

test('negative viewer variants target the Seat enum and Turn ordering', () => {
  const bytes = read('replay.json');
  const variants = JSON.parse(read('negative-cases.json'));
  const [unknown, nonMonotonic] = variants.cases;
  const seatReplay = validate(bytes);
  Object.assign(seatReplay.events[Number(unknown.sequence) - 1].payload, unknown.payload);
  assert.throws(() => validate(Buffer.from(JSON.stringify(seatReplay))), (error) =>
    error.code === 'SCHEMA' && error.errors.some(({ instancePath, keyword }) =>
      instancePath === `/events/${Number(unknown.sequence) - 1}/payload/seat` && keyword === 'enum'));

  const turnReplay = validate(bytes);
  const index = Number(nonMonotonic.sequence) - 1;
  assert(BigInt(nonMonotonic.turn) < BigInt(turnReplay.events[index - 1].turn));
  turnReplay.events[index].turn = nonMonotonic.turn;
  validate(Buffer.from(JSON.stringify(turnReplay)));
});

test('independent Node audit reproduces every snapshot byte', () => {
  const replay = validate(read('replay.json'));
  const genesis = replay.initialState;
  const firstJobId = BigInt(genesis.nextJobId);
  const roleOutputs = { Producer: 'RAW', Manufacturer: 'PART', Trader: 'GOODS' };
  const seatFields = ['cashMgc', 'attemptsUsed', 'status', 'activeFacilities', 'pendingFacilities', 'inventory', 'jobs'];
  const turns = ['0', '1', '2', '3', '4', '5', '10', '11', '12', '60'];
  const snapshots = Object.fromEntries(turns.map((turn) => {
    const through = replay.events.filter((event) => BigInt(event.turn) <= BigInt(turn));
    const eventsOf = (type) => through.filter((event) => event.type === type);
    const ledger = eventsOf('LEDGER_TRANSFER');
    const starts = eventsOf('JOB_STARTED');
    const sales = eventsOf('GOODS_FILLED').map(({ sequence, turn, payload }) => ({ sequence, turn, ...payload }));
    const shocks = eventsOf('SHOCK_APPLIED').map(({ sequence, turn, payload }) => ({ sequence, turn, ...payload }));
    const pools = structuredClone(genesis.pools);
    const pooledCash = (kind, initial) => ledger.reduce((balance, { payload: { from, to, amountMgc } }) =>
      balance + BigInt(amountMgc) * (BigInt(to.kind === kind) - BigInt(from.kind === kind)), BigInt(initial)).toString();
    const npcTreasuryMgc = pooledCash('NPC', genesis.npcTreasuryMgc);
    const sinks = Object.fromEntries(Object.entries(genesis.sinks).map(([kind, initial]) => [kind, pooledCash(kind, initial)]));
    starts.forEach(({ payload: { job } }, index) => assert.equal(job.id, String(firstJobId + BigInt(index))));
    const nextJobId = String(firstJobId + BigInt(starts.length));

    for (const { payload: { pool, newReserves } } of eventsOf('SWAP_EXECUTED')) {
      pools[pool] = structuredClone(newReserves);
    }
    if (shocks.length) pools.RAW.reserveQty = shocks.at(-1).newReserveQty;

    const seats = genesis.seats.map((initial, index) => {
      const seatId = String(index);
      const seat = { seatId, ...structuredClone(Object.fromEntries(seatFields.map((field) => [field, initial[field]]))) };
      const owned = (type) => eventsOf(type).map(({ payload }) => payload)
        .filter((payload) => (payload.seat ?? payload.job?.owner) === seatId);
      const update = replay.financialUpdates.findLast((row) =>
        row.seat === seatId && BigInt(row.sequence) <= BigInt(through.at(-1)?.sequence ?? '0'));
      if (update) {
        seat.cashMgc = update.cashMgc;
        seat.attemptsUsed = update.attemptsUsed;
      }
      const add = (object, key, value) => { object[key] = String(BigInt(object[key]) + BigInt(value)); };
      for (const { role } of owned('FACILITY_BUILT')) add(seat.pendingFacilities, role, 1);
      for (const { role } of owned('FACILITY_ACTIVATED')) {
        add(seat.pendingFacilities, role, -1);
        add(seat.activeFacilities, role, 1);
      }
      for (const { job } of owned('JOB_STARTED')) {
        seat.jobs.push(job);
        for (const [resource, qty] of Object.entries(job.inputsConsumed)) add(seat.inventory, resource, -BigInt(qty));
      }
      for (const { job } of owned('JOB_COMPLETED')) {
        seat.jobs = seat.jobs.filter(({ id }) => id !== job.id);
        add(seat.inventory, roleOutputs[job.role], job.quantity);
      }
      for (const { pool, direction, amountIn, amountOut } of owned('SWAP_EXECUTED')) {
        add(seat.inventory, pool, direction === 'buy' ? BigInt(amountOut) : -BigInt(amountIn));
      }
      for (const { qty } of owned('GOODS_FILLED')) add(seat.inventory, 'GOODS', -BigInt(qty));
      for (const { resource, qty } of owned('RESOURCE_DESTROYED')) add(seat.inventory, resource, -BigInt(qty));
      if (owned('BANKRUPTCY').length) {
        seat.status = 'BANKRUPT';
        seat.jobs = [];
        for (const role of Object.keys(roleOutputs)) {
          seat.activeFacilities[role] = '0';
          seat.pendingFacilities[role] = '0';
        }
      }
      return seat;
    });
    const finalMarks = eventsOf('MATCH_END').at(-1)?.payload.finalMarks ?? null;
    const { schemaVersion, seatOwnership, verification, calibrationReportSha256 } = replay;
    return [turn, { pools, npcTreasuryMgc, sinks, nextJobId, sales, shocks, finalMarks, seats,
      schemaVersion, seatOwnership, verification, calibrationReportSha256, turn }];
  }));
  const document = { schemaVersion: replay.schemaVersion, rulesetVersion: replay.schemaVersion, snapshots };
  assert.deepEqual(Buffer.from(JSON.stringify(document, null, 2) + '\n'), read('snapshots.json'));
});
