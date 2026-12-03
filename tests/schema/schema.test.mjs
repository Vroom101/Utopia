import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import { validateJson } from './validate.mjs';

function diagnosticTuple({ instancePath, keyword, params, parentSchema }) {
  const forbiddenProperty = keyword === 'not' && parentSchema.not.required?.length === 1
    ? parentSchema.not.required[0]
    : undefined;
  const property = params.missingProperty ?? params.additionalProperty ?? forbiddenProperty ?? instancePath;
  return [instancePath, keyword, property];
}

function assertInvalidFixture(schema, input, reason) {
  // The header names the rejection code and optional detail. Each following line is
  // an exact Ajv tuple [instancePath, keyword, property], or a single JSON pointer
  // for a rejection outside Ajv. The empty pointer identifies the whole document.
  // Ajv can emit the same tuple from several union branches. Compare distinct tuples.
  const [header, ...entries] = reason.split(/\r?\n/);
  const [code, detail] = header.split(' ')[0].split('/');
  const expected = entries.map((entry) => JSON.parse(entry));
  const isSchemaError = code === 'SCHEMA' || detail === 'SCHEMA';
  assert.throws(() => validateJson(schema, input), (error) => {
    assert.equal(error.code, code, error.message);
    assert.equal(error.detail, detail, error.message);
    if (isSchemaError) {
      const actual = new Set(error.errors.map((issue) => JSON.stringify(diagnosticTuple(issue))));
      assert.deepEqual([...actual].sort(), expected.map((tuple) => JSON.stringify(tuple)).sort());
    } else {
      assert.deepEqual([error.instancePath], expected);
      assert.equal(error.errors, undefined);
    }
    return true;
  }, header);
}

for (const directory of ['valid', 'invalid']) {
  const fixtures = new URL(`./fixtures/${directory}/`, import.meta.url);
  for (const name of readdirSync(fixtures).filter((file) => file.endsWith('.json'))) {
    const [schema] = name.split('--');
    const input = readFileSync(new URL(name, fixtures));
    test(`${directory}/${name}`, () => {
      if (directory === 'valid') {
        assert.deepEqual(validateJson(schema, input), JSON.parse(input));
      } else {
        const reason = readFileSync(new URL(name.replace(/\.json$/, '.reason.txt'), fixtures), 'utf8').trim();
        assertInvalidFixture(schema, input, reason);
      }
    });
  }
}

const ruleFixtures = new URL('./fixtures/rule-violations/', import.meta.url);
for (const name of readdirSync(ruleFixtures).filter((file) => file.endsWith('.json'))) {
  const [schema] = name.split('--');
  test(`rule-violations/${name} is schema-valid with a documented rejection code`, () => {
    const input = readFileSync(new URL(name, ruleFixtures));
    const reason = readFileSync(new URL(name.replace(/\.json$/, '.reason.txt'), ruleFixtures), 'utf8').trim();
    assert.match(reason, /^[A-Z][A-Z0-9_]+$/);
    assert.deepEqual(validateJson(schema, input), JSON.parse(input));
    const definition = JSON.parse(readFileSync(new URL(`../../schemas/${schema}.schema.json`, import.meta.url)));
    assert.ok(definition.$comment.includes(reason), `Undocumented codec or verifier diagnostic: ${reason}`);
  });
}

test('Published SHA-256 vectors match their exact preimages', () => {
  const vectors = JSON.parse(readFileSync(new URL('./fixtures/schema-hash-vectors.json', import.meta.url)));
  for (const vector of vectors) {
    const hash = createHash('sha256');
    if (vector.rawHex) {
      hash.update(Buffer.from(vector.rawHex, 'hex'));
    } else {
      const bytes = Buffer.from(vector.canonicalHex, 'hex');
      const schema = vector.fixture.split('--')[0];
      const fixture = new URL(`./fixtures/valid/${vector.fixture}`, import.meta.url);
      const value = validateJson(schema, bytes);
      assert.deepEqual(value, JSON.parse(readFileSync(fixture)));
      // These fixture keys are ASCII and all integers are strings.
      const canonical = JSON.stringify(value, (_, field) => {
        if (field === null || typeof field !== 'object' || Array.isArray(field)) return field;
        return Object.fromEntries(Object.keys(field).sort().map((key) => [key, field[key]]));
      });
      assert.equal(bytes.toString('utf8'), canonical);
      hash.update(vector.domain).update(Buffer.of(0)).update(bytes);
    }
    assert.equal(hash.digest('hex'), vector.sha256, vector.fixture ?? 'raw file');
  }
});

test('Evidence Manifest binds the Native Build Provenance fixture by raw file SHA-256', () => {
  const valid = new URL('./fixtures/valid/', import.meta.url);
  const manifest = validateJson('evidence-manifest',
    readFileSync(new URL('evidence-manifest--external-references-and-provenance.json', valid)));
  const provenance = readFileSync(new URL('native-build-provenance--declared.json', valid));
  validateJson('native-build-provenance', provenance);
  const entry = manifest.files.find(({ path }) => path === 'native/artifact/native-build-provenance.json');
  assert.equal(createHash('sha256').update(provenance).digest('hex'), entry.sha256);
});

test('Runtime limits accept exactly 4096 bytes and reject 4097', () => {
  const source = '{"schemaVersion":"0.8","id":"0","type":"WAIT","turn":"1"}';
  const atLimit = Buffer.from(source.padEnd(4096));
  assert.equal(validateJson('runtime-message', atLimit).type, 'WAIT');
  assert.throws(() => validateJson('runtime-message', Buffer.from(source.padEnd(4097))), {
    code: 'MALFORMED', detail: 'MESSAGE_BYTES',
  });
});

test('Runtime cumulative byte limits are inclusive per Turn and Match', () => {
  const padded = Buffer.from('{"schemaVersion":"0.8","id":"0","type":"WAIT","turn":"1"}'.padEnd(64));
  const exact = { priorTurnBytes: 16320, priorMatchBytes: 1048512 };
  assert.equal(validateJson('runtime-message', padded, exact).type, 'WAIT');
  assert.throws(() => validateJson('runtime-message', padded, { ...exact, priorTurnBytes: 16321 }), {
    code: 'BYTE_LIMIT', detail: 'TURN_BYTES',
  });
  assert.throws(() => validateJson('runtime-message', padded, { ...exact, priorMatchBytes: 1048513 }), {
    code: 'BYTE_LIMIT', detail: 'MATCH_BYTES',
  });
});

test('Runtime accepts the eighth Agent frame and rejects the ninth', () => {
  const message = Buffer.from('{"schemaVersion":"0.8","id":"0","type":"WAIT","turn":"1"}');
  assert.equal(validateJson('runtime-message', message, { priorTurnMessages: 7 }).type, 'WAIT');
  assert.throws(() => validateJson('runtime-message', message, { priorTurnMessages: 8 }), {
    code: 'MESSAGE_LIMIT',
  });
});

test('Host frames do not consume Agent cumulative quotas', () => {
  const frame = Buffer.from('{"schemaVersion":"0.8","id":"242","type":"SHUTDOWN","turn":"60"}');
  const counters = { origin: 'HOST', priorTurnMessages: 8, priorTurnBytes: 16384, priorMatchBytes: 1048576 };
  assert.equal(validateJson('runtime-message', frame, counters).type, 'SHUTDOWN');
});

test('Runtime reports one fatal reason in collection precedence order', () => {
  const invalidUtf8 = Buffer.alloc(4097, 0xff);
  const atByteLimit = { priorTurnBytes: 16384, priorMatchBytes: 1048576 };
  assert.throws(() => validateJson('runtime-message', invalidUtf8, {
    ...atByteLimit, priorTurnMessages: 8,
  }), { code: 'MESSAGE_LIMIT' });
  assert.throws(() => validateJson('runtime-message', invalidUtf8, atByteLimit), {
    code: 'BYTE_LIMIT', detail: 'TURN_BYTES',
  });
  assert.throws(() => validateJson('runtime-message', invalidUtf8), {
    code: 'MALFORMED', detail: 'MESSAGE_BYTES',
  });
});

test('Runtime counts raw UTF-8 payload with whitespace and excludes transport separators', () => {
  const payload = '{"schemaVersion":"0.8","id":"0","type":"ERROR","turn":"1","message":"é"} ';
  const frame = Buffer.from(payload + '\r\n');
  const limits = { maxMessageBytes: '74', maxTurnBytes: '74', maxMatchBytes: '74' };
  assert.equal(validateJson('runtime-message', frame, {
    runtimeLimits: limits, framingBytes: 2,
  }).message, 'é');
  assert.throws(() => validateJson('runtime-message', frame, {
    runtimeLimits: limits, framingBytes: 1,
  }), { code: 'BYTE_LIMIT', detail: 'TURN_BYTES' });
});

test('Runtime can use the frozen Ruleset byte limits', () => {
  const padded = Buffer.from('{"schemaVersion":"0.8","id":"0","type":"WAIT","turn":"1"}'.padEnd(64));
  const runtimeLimits = { maxMessageBytes: '64', maxTurnBytes: '128', maxMatchBytes: '256' };
  assert.equal(validateJson('runtime-message', padded, { runtimeLimits }).type, 'WAIT');
  assert.throws(() => validateJson('runtime-message', padded, { runtimeLimits, priorMatchBytes: 193 }), {
    code: 'BYTE_LIMIT', detail: 'MATCH_BYTES',
  });
});

test('Runtime byte accounting rejects incomplete limits and invalid prior totals', () => {
  const message = Buffer.from('{"schemaVersion":"0.8","id":"0","type":"WAIT","turn":"1"}');
  assert.throws(() => validateJson('runtime-message', message, { runtimeLimits: { maxMessageBytes: '64' } }), { code: 'BYTE_CONTEXT' });
  assert.throws(() => validateJson('runtime-message', message, { priorMatchBytes: -1 }), { code: 'BYTE_CONTEXT' });
});

test('invalid UTF-8 fails before schema validation', () => {
  const source = Buffer.from('{"schemaVersion":"0.8","id":"0","type":"ERROR","turn":"1","message":"');
  const invalid = Buffer.concat([source, Buffer.from([0xc3, 0x28]), Buffer.from('"}')]);
  assert.throws(() => validateJson('runtime-message', invalid), { code: 'MALFORMED', detail: 'UTF8' });
});
