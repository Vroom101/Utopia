import { readFileSync, readdirSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { isDeepStrictEqual } from 'node:util';
import Ajv2020 from 'ajv/dist/2020.js';
import jsonc from 'jsonc-parser';

const schemaDirectory = new URL('../../schemas/', import.meta.url);
const schemaFiles = readdirSync(schemaDirectory).filter((name) => name.endsWith('.schema.json'));
const ajv = new Ajv2020({ strict: true, allErrors: true, ownProperties: true, verbose: true });
const schemaIds = new Map();
const common = JSON.parse(readFileSync(new URL('common.schema.json', schemaDirectory), 'utf8'));
const byteLimitProperties = common.$defs.runtimeByteLimits.properties;
const candidateByteLimits = Object.fromEntries(
  Object.entries(byteLimitProperties).map(([name, definition]) => [name, definition.default]),
);
for (const name of schemaFiles) {
  const schema = name === 'common.schema.json'
    ? common
    : JSON.parse(readFileSync(new URL(name, schemaDirectory), 'utf8'));
  ajv.addSchema(schema);
  schemaIds.set(name.replace(/\.schema\.json$/, ''), schema.$id);
}
const retailDirectory = new URL('retail/', schemaDirectory);
const retailSchemaIds = new Map();
for (const name of readdirSync(retailDirectory).filter((file) => file.endsWith('.schema.json'))) {
  const schema = JSON.parse(readFileSync(new URL(name, retailDirectory), 'utf8'));
  ajv.addSchema(schema);
  retailSchemaIds.set(name.replace(/\.schema\.json$/, ''), schema.$id);
}
retailSchemaIds.set('observation', retailSchemaIds.get('runtime-message') + '#/$defs/observation');
const validateByteLimits = ajv.getSchema(`${common.$id}#/$defs/runtimeByteLimits`);
const maxTurnMessages = Number(common.$defs.turnCaps.properties.agentMessages.const);
const unsolicitedTypes = ['INIT', 'OBSERVATION', 'SHUTDOWN'];

function reject(code, message, { errors, detail, instancePath } = {}) {
  throw Object.assign(new Error(message), { code, errors, detail, instancePath });
}

function jsonPointer(path) {
  return path.map((part) => `/${String(part).replaceAll('~', '~0').replaceAll('/', '~1')}`).join('');
}

function requireUnicode(value, path) {
  if (typeof value === 'string' && /[\uD800-\uDFFF]/u.test(value)) {
    reject('JSON', 'JSON string contains an unpaired surrogate.', { instancePath: jsonPointer(path()) });
  }
}

export function parseJson(bytes) {
  let source;
  try {
    source = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    reject('UTF8', 'Input must be valid UTF-8.');
  }

  const keys = [];
  jsonc.visit(source, {
    onObjectBegin: () => keys.push(new Set()),
    onObjectEnd: () => keys.pop(),
    onObjectProperty(key, offset, _length, _line, _column, path) {
      const propertyPath = () => [...path(), key];
      requireUnicode(key, propertyPath);
      const current = keys.at(-1);
      if (current.has(key)) {
        reject('DUPLICATE_KEY', `Duplicate property ${JSON.stringify(key)} at offset ${offset}.`, {
          instancePath: jsonPointer(propertyPath()),
        });
      }
      current.add(key);
    },
    onLiteralValue(value, _offset, _length, _line, _column, path) {
      requireUnicode(value, path);
    },
    onError: (code, offset) => reject('JSON', `Invalid JSON at offset ${offset} (parser code ${code}).`),
  }, { disallowComments: true, allowTrailingComma: false });

  try {
    return JSON.parse(source);
  } catch {
    reject('JSON', 'Invalid JSON.');
  }
}

function validateDocument(schema, bytes, registry, expectedVersion) {
  const value = parseJson(bytes);
  const id = registry.get(schema);
  if (!id || schema === 'common') {
    reject('SCHEMA_NAME', `Unknown document schema ${schema}.`);
  }
  if (expectedVersion !== undefined) {
    if (expectedVersion === '0.8') {
      reject('ECONOMY_VERSION_MISMATCH', `${schema}: retail requires a 0.9 anchor, got ${expectedVersion}.`);
    }
    if (expectedVersion !== '0.9') reject('SCHEMA', 'Unknown expected schemaVersion.');
    const version = schema === 'observation' && value?.schemaVersion === undefined ? '0.8' : value?.schemaVersion;
    for (const [field, tag] of [['root', version], ...childVersions(schema, value)]) {
      if (tag !== expectedVersion && ['0.8', '0.9'].includes(tag)) {
        reject('ECONOMY_VERSION_MISMATCH', `${schema}.${field}: expected ${expectedVersion}, got ${tag}.`);
      }
    }
  }
  const validate = ajv.getSchema(id);
  if (!validate(value)) {
    reject('SCHEMA', ajv.errorsText(validate.errors), { errors: validate.errors });
  }
  if (schema === 'replay-viewer-input' && registry === retailSchemaIds) checkRetailReplay(value);
  return value;
}

function childVersions(schema, value) {
  const fields = {
    ruleset: ['runtime'],
    'runtime-message': ['observation'],
    'match-trace': ['event'],
    'season-manifest': ['config'],
    'calibration-report': ['runtimeConfiguration'],
    'replay-viewer-input': ['matchManifest', 'initialState', 'verification'],
  }[schema] ?? [];
  const tags = fields.map((field) => [field, value?.[field]?.schemaVersion]);
  for (const [array, field] of ({
    'replay-viewer-input': [['events', null]],
    'observation-sidecar': [['observations', 'observation']],
    'agent-inputs': [['inputs', 'message']],
  }[schema] ?? [])) {
    if (!Array.isArray(value?.[array])) continue;
    for (const row of value[array]) tags.push([field ?? array, (field ? row?.[field] : row)?.schemaVersion]);
  }
  return tags;
}

function canonicalState(value) {
  if (Array.isArray(value)) return '[' + value.map(canonicalState).join(',') + ']';
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  return '{' + Object.keys(value).sort().map((key) => JSON.stringify(key) + ':' + canonicalState(value[key])).join(',') + '}';
}

function checkRetailReplay(value) {
  const { matchManifest: manifest, initialState: state, events, seatOwnership } = value;
  if (!isDeepStrictEqual(seatOwnership, manifest.seats)) reject('SCHEMA', 'Retail replay ownership differs from the Match manifest.');
  if (['rulesetSha256', 'scenarioSeed', 'tierId'].some((key) => state[key] !== manifest[key])) {
    reject('SCENARIO_BINDING_MISMATCH', 'Retail replay genesis and Match manifest have different bindings.');
  }
  if (state.priorityBaseSeat !== manifest.priorityBaseSeat) {
    reject('PRIORITY_BASE_MISMATCH', 'Retail replay genesis and Match manifest have different priority.');
  }
  const digest = createHash('sha256').update('AGENTCAPITAL_STATE_V1\0').update(canonicalState(state)).digest('hex');
  const first = events[0];
  if (manifest.genesisStateSha256 !== digest || first.type !== 'MATCH_START'
      || first.sequence !== '1' || first.payload.genesisStateSha256 !== digest) {
    reject('SCENARIO_BINDING_MISMATCH', 'Retail replay genesis digest differs from the Match manifest or MATCH_START.');
  }
}

export function validateJson(schema, bytes, options = {}) {
  return validateAtVersion(schema, bytes, options, schemaIds);
}

export function validateJsonRetail(schema, bytes, options = {}) {
  return validateAtVersion(schema, bytes, options, retailSchemaIds, options.expectedVersion);
}

// Schema-test adapter for one framed message and the accepted counters before it.
function validateAtVersion(schema, bytes, {
  runtimeLimits = candidateByteLimits,
  priorTurnMessages = 0,
  priorTurnBytes = 0,
  priorMatchBytes = 0,
  framingBytes = 0,
  origin = 'AGENT',
} = {}, registry, expectedVersion) {
  if (schema !== 'runtime-message') return validateDocument(schema, bytes, registry, expectedVersion);

  const validCount = (count) => Number.isSafeInteger(count) && count >= 0;
  if (!validateByteLimits(runtimeLimits)
      || ![priorTurnMessages, priorTurnBytes, priorMatchBytes, framingBytes].every(validCount)
      || framingBytes > bytes.byteLength || !['AGENT', 'HOST'].includes(origin)) {
    reject('BYTE_CONTEXT', 'Runtime limits, origin, framing size, and prior counters must be valid.');
  }
  const payload = bytes.subarray(0, bytes.byteLength - framingBytes);
  if (origin === 'AGENT') {
    if (priorTurnMessages >= maxTurnMessages) {
      reject('MESSAGE_LIMIT', 'Runtime Turn message limit exceeded.');
    }
    if (payload.byteLength > Number(runtimeLimits.maxTurnBytes) - priorTurnBytes) {
      reject('BYTE_LIMIT', 'Runtime Turn byte limit exceeded.', { detail: 'TURN_BYTES' });
    }
    if (payload.byteLength > Number(runtimeLimits.maxMatchBytes) - priorMatchBytes) {
      reject('BYTE_LIMIT', 'Runtime Match byte limit exceeded.', { detail: 'MATCH_BYTES' });
    }
  }
  if (payload.byteLength > Number(runtimeLimits.maxMessageBytes)) {
    reject('MALFORMED', 'Runtime per-message byte limit exceeded.', { detail: 'MESSAGE_BYTES', instancePath: '' });
  }

  let message;
  try {
    message = validateDocument(schema, payload, registry, expectedVersion);
  } catch (error) {
    if (!['UTF8', 'DUPLICATE_KEY', 'JSON', 'SCHEMA', 'ECONOMY_VERSION_MISMATCH'].includes(error.code)) throw error;
    reject('MALFORMED', error.message, { errors: error.errors, detail: error.code, instancePath: error.instancePath });
  }

  const typeCode = unsolicitedTypes.indexOf(message.type);
  const expectedId = typeCode >= 0 ? String(4 * Number(message.turn) + typeCode) : message.replyTo;
  if (expectedId !== undefined && message.id !== expectedId) {
    const reason = typeCode >= 0 ? 'HOST_ID' : 'REPLY_ID';
    reject('MALFORMED', 'Runtime message id does not match the envelope correlation rule.', {
      detail: reason,
      instancePath: '/id',
    });
  }
  return message;
}
