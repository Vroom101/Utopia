
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import test from 'node:test';
import { validateJson, validateJsonRetail } from './validate.mjs';

const golden = (name) => readFileSync(new URL('../../fixtures/golden/retail/' + name + '.json', import.meta.url));
const baseline = (name) => readFileSync(new URL('./fixtures/valid/' + name + '.json', import.meta.url));

test('legacy_ajv_validation_rejects_retail_wait_with_legacy_cap', () => {
  const legacyWait = baseline('runtime-message--wait').toString('utf8').trimEnd();
  const legacyAtCap = Buffer.from(legacyWait.padEnd(4096));
  assert.equal(validateJson('runtime-message', legacyAtCap).schemaVersion, '0.8');
  assert.throws(() => validateJson('runtime-message', Buffer.concat([legacyAtCap, Buffer.from(' ')])), {
    code: 'MALFORMED', detail: 'MESSAGE_BYTES',
  });
  const wait = Buffer.from(JSON.stringify({ ...JSON.parse(legacyWait), schemaVersion: '0.9' }));
  assert.throws(() => validateJson('runtime-message', wait, { expectedVersion: '0.9' }), {
    code: 'MALFORMED', detail: 'SCHEMA',
  });
  assert.throws(() => validateJson('observation', Buffer.from('{}')), { code: 'SCHEMA_NAME' });
});

test('retail_full_observation_fits_only_amended_p20_frame_capacity', () => {
  const limits = JSON.parse(golden('ruleset-0.9.p20')).runtime.byteLimits;
  const legacyLimits = JSON.parse(baseline('ruleset--candidate')).runtime.byteLimits;
  const bound = golden('observation-p20-byte-bound');
  const measured = JSON.parse(golden('frame-measurements'));
  const framingBytes = 1;
  const host = { origin: 'HOST', framingBytes, runtimeLimits: limits };

  assert.equal(legacyLimits.maxMessageBytes, '4096');
  assert.equal(bound.byteLength - framingBytes, 4678);
  assert.equal(measured.observationConservativeBoundBytes, 4678);
  assert.equal(limits.maxMessageBytes, '4678');
  assert.equal(validateJsonRetail('runtime-message', bound, host).observation.schemaVersion, '0.9');
  assert.throws(() => validateJson('runtime-message', bound, { ...host, runtimeLimits: legacyLimits }), {
    code: 'MALFORMED', detail: 'MESSAGE_BYTES',
  });
  assert.throws(() => validateJson('runtime-message', bound, host), {
    code: 'MALFORMED', detail: 'SCHEMA',
  });
  const plusOne = Buffer.concat([bound.subarray(0, -1), Buffer.from(' '), bound.subarray(-1)]);
  assert.equal(plusOne.byteLength - framingBytes, 4679);
  assert.throws(() => validateJsonRetail('runtime-message', plusOne, host), {
    code: 'MALFORMED', detail: 'MESSAGE_BYTES',
  });
  for (const [file, size, type] of [
    ['init-p20-byte-bound', 784, 'INIT'],
    ['observation-p20-projection', 4554, 'OBSERVATION'],
  ]) {
    const frame = golden(file);
    assert.equal(frame.byteLength - framingBytes, size);
    assert.equal(validateJsonRetail('runtime-message', frame, host).type, type);
  }
});

test('retail_trace_rejects_legacy_inner_event_with_valid_retail_wrapper', () => {
  const legacy = JSON.parse(baseline('match-trace--event'));
  const event = { schemaVersion: '0.9', type: 'RETAIL_STORE_ACTIVATED', sequence: '2', turn: '4',
    payload: { seat: '0', siteId: '0' } };
  const wrapper = { ...legacy, schemaVersion: '0.9', event };
  const bytes = (value) => Buffer.from(JSON.stringify(value));

  assert.deepEqual(validateJsonRetail('match-trace', bytes(wrapper)).event, event);
  assert.throws(() => validateJsonRetail('match-trace', bytes({ ...wrapper, event: legacy.event })), { code: 'SCHEMA' });
  assert.throws(() => validateJsonRetail('match-trace', bytes({ ...legacy, event })), { code: 'SCHEMA' });
});

test('retail_replay_rejects_legacy_state_under_anchored_retail_manifest', () => {
  const replay = JSON.parse(baseline('replay-viewer-input--authoritative'));
  replay.schemaVersion = '0.9';
  replay.matchManifest.schemaVersion = '0.9';
  assert.throws(() => validateJsonRetail('replay-viewer-input', Buffer.from(JSON.stringify(replay)), {
    expectedVersion: '0.9',
  }), { code: 'ECONOMY_VERSION_MISMATCH' });
});

test('retail_dispatch_preserves_frozen_revision4_schema_bytes_and_vectors', () => {
  const lock = readFileSync(new URL('../../interfaces/SCHEMA_REVISION_4.sha256', import.meta.url));
  const hash = (bytes) => createHash('sha256').update(bytes).digest('hex');
  assert.equal(hash(lock), '91d7512f4efe3902c09a491130d1e46f7e1163f56ecf05a2747843d1326f4193');
  for (const line of lock.toString('ascii').trim().split(/\r?\n/)) {
    const [digest, schema] = line.split(' *');
    assert.equal(hash(readFileSync(new URL('../../schemas/' + schema, import.meta.url))), digest, schema);
  }

  const bytes = readFileSync(new URL('./fixtures/schema-hash-vectors.json', import.meta.url));
  assert.equal(hash(bytes), 'c066c854ab52476312634bb9404166de1d2da505fa5e5496192bbc336d63da46');
  for (const vector of JSON.parse(bytes)) {
    if (vector.rawHex) {
      assert.equal(hash(Buffer.from(vector.rawHex, 'hex')), vector.sha256);
    } else {
      const canonical = Buffer.from(vector.canonicalHex, 'hex');
      const schema = vector.fixture.split('--')[0];
      const parsed = validateJson(schema, canonical);
      // The isolated regression suite excludes the standalone held-out-labelled
      // fixture. Its frozen synthetic preimage is already in the lock-checked vectors.
      if (vector.fixture !== 'calibration-seed-set--held-out.json') {
        assert.deepEqual(parsed, JSON.parse(baseline(vector.fixture.slice(0, -5))));
      }
      assert.equal(hash(Buffer.concat([Buffer.from(vector.domain), Buffer.of(0), canonical])), vector.sha256);
    }
  }
});

const schemaFixture = (directory, name) => readFileSync(new URL('./fixtures/retail/' + directory + '/' + name, import.meta.url));
const retailLimits = JSON.parse(golden('ruleset-0.9.p20')).runtime.byteLimits;

for (const directory of ['valid', 'invalid']) {
  const fixtures = new URL('./fixtures/retail/' + directory + '/', import.meta.url);
  for (const name of readdirSync(fixtures).filter((entry) => entry.endsWith('.json')).sort()) {
    test('retail ' + directory + '/' + name, () => {
      const schema = name.split('--')[0];
      const bytes = schemaFixture(directory, name);
      const options = { runtimeLimits: retailLimits };
      if (directory === 'valid') {
        assert.deepEqual(validateJsonRetail(schema, bytes, options), JSON.parse(bytes));
      } else {
        assert.throws(() => validateJsonRetail(schema, bytes, options), {
          code: schema === 'runtime-message' ? 'MALFORMED' : 'SCHEMA',
        });
      }
    });
  }
}

test('retail replay checks ownership, digest and priority independently of tag pinning', () => {
  const replay = JSON.parse(schemaFixture('valid', 'replay-viewer-input--retail.json'));
  const expectedVersion = '0.9';
  const validate = (value) => validateJsonRetail('replay-viewer-input', Buffer.from(JSON.stringify(value)), { expectedVersion });
  assert.deepEqual(validate(replay), replay);
  const wrong = structuredClone(replay);
  wrong.seatOwnership.reverse();
  assert.throws(() => validate(wrong), { code: 'SCHEMA' });
  wrong.seatOwnership.reverse();
  wrong.initialState.priorityBaseSeat = '1';
  assert.throws(() => validate(wrong), { code: 'PRIORITY_BASE_MISMATCH' });
  wrong.initialState.priorityBaseSeat = replay.initialState.priorityBaseSeat;
  wrong.initialState.seats[0].cashMgc = '10000001';
  assert.throws(() => validate(wrong), { code: 'SCENARIO_BINDING_MISMATCH' });
});

test('retail Runtime checks byte precedence before pinned versions', () => {
  const wait = baseline('runtime-message--wait');
  const options = { expectedVersion: '0.9', runtimeLimits: retailLimits };
  assert.throws(() => validateJsonRetail('runtime-message', wait, options),
    { code: 'MALFORMED', detail: 'ECONOMY_VERSION_MISMATCH' });
  const retailWait = schemaFixture('valid', 'runtime-message--wait.json');
  assert.throws(() => validateJsonRetail('runtime-message', retailWait, { ...options, expectedVersion: '0.8' }),
    { code: 'MALFORMED', detail: 'ECONOMY_VERSION_MISMATCH' });
  assert.throws(() => validateJsonRetail('runtime-message', wait, { ...options, priorTurnMessages: 8 }),
    { code: 'MESSAGE_LIMIT' });
  assert.throws(() => validateJsonRetail('runtime-message', wait, { ...options, priorTurnBytes: 16384 }),
    { code: 'BYTE_LIMIT', detail: 'TURN_BYTES' });
});

test('retail visibility mutations distinguish shape errors from projection disagreements', () => {
  const { cases, negatives } = JSON.parse(golden('observation-visibility'));
  const validate = (value) => validateJsonRetail('observation', Buffer.from(JSON.stringify(value)));
  const byName = new Map(cases.map(({ name, frame }) => [name, frame.observation]));
  for (const payload of byName.values()) assert.deepEqual(validate(payload), payload);
  for (const negative of negatives) {
    const expected = byName.get(negative.case);
    const altered = structuredClone(expected);
    for (const { op, path, value } of negative.patch) {
      const components = path.slice(1).split('/');
      const key = components.pop();
      const parent = components.reduce((row, property) => row[property], altered);
      if (Array.isArray(parent) && op === 'add') parent.splice(key === '-' ? parent.length : Number(key), 0, value);
      else if (Array.isArray(parent) && op === 'remove') parent.splice(Number(key), 1);
      else if (op === 'remove') delete parent[key];
      else parent[key] = value;
    }
    if (negative.expected === 'SCHEMA') {
      assert.throws(() => validate(altered), { code: 'SCHEMA' }, negative.name);
    } else {
      assert.notDeepEqual(validate(altered), expected, negative.name);
    }
  }
});

test('retail ordered windows are fully typed with contiguous sequence values', () => {
  const { cases } = JSON.parse(golden('event-order'));
  for (const { name, turn, events } of cases) {
    const first = BigInt(events[0].sequence);
    for (const [index, event] of events.entries()) {
      assert.equal(event.turn, turn, name);
      assert.equal(BigInt(event.sequence), first + BigInt(index), name);
      assert.deepEqual(validateJsonRetail('event', Buffer.from(JSON.stringify(event))), event, name);
    }
  }
});
