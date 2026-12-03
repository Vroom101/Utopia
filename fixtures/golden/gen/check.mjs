// Independently recompute the checked-in vectors without loading the codec.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { validateJson } from '../../../tests/schema/validate.mjs';

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const load = (name) => JSON.parse(read('../' + name + '.json'));
const interfaces = read('../../../docs/SCHEMAS_AND_INTERFACES.md');
const ruleset = read('../../../docs/RULESET.md');
const changeLog = read('../../../interfaces/SCHEMA_CHANGELOG.md');
const version = JSON.parse(read('../../../schemas/common.schema.json')).$defs.version.const;
const utf8 = (text) => Buffer.from(text, 'utf8');
const hex = (text) => {
  assert.match(text, /^(?:[0-9a-f]{2})*$/u);
  return Buffer.from(text, 'hex');
};
const digest = (data) => createHash('sha256').update(data).digest('hex');
const textDecoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
const expand = ({ hex: text, zeroBytes = 0 }) => Buffer.concat([hex(text), Buffer.alloc(zeroBytes)]);

function require(condition, code) {
  if (!condition) throw Object.assign(new Error(code), { code });
}

function reject(vector, operation) {
  assert.match(vector.expectedErrorCode, /^[A-Z][A-Z_0-9]+$/u);
  assert.throws(operation, { code: vector.expectedErrorCode });
}

function parseJson(input) {
  let text;
  try {
    text = textDecoder.decode(input);
  } catch {
    require(false, 'UTF8');
  }
  let value;
  try {
    value = JSON.parse(text);
  } catch {
    require(false, 'JSON');
  }
  // JSON.parse validates syntax. Scan the original tokens to detect duplicate
  // names before the parser's last-value-wins behavior can hide them.
  const objects = [];
  const tokens = [...text.matchAll(/"(?:[^"\\]|\\.)*"|[{}\[\]:]/gu)].map(([token]) => token);
  tokens.forEach((token, index) => {
    if (token === '{') objects.push(new Set());
    if (token === '}') objects.pop();
    if (token.startsWith('"') && tokens[index + 1] === ':') {
      const key = JSON.parse(token);
      const keys = objects.at(-1);
      require(!keys.has(key), 'DUPLICATE_KEY');
      keys.add(key);
    }
  });
  return value;
}

function serialize(value) {
  if (Array.isArray(value)) return '[' + value.map(serialize).join(',') + ']';
  if (value !== null && typeof value === 'object') {
    const fields = Object.keys(value).sort().map((key) => serialize(key) + ':' + serialize(value[key]));
    return '{' + fields.join(',') + '}';
  }
  if (typeof value === 'string') require(value.isWellFormed(), 'JSON');
  if (typeof value === 'number') require(Number.isFinite(value), 'NUMBER_RANGE');
  return JSON.stringify(value);
}

// Keccak-f[1600], using x + 5*y lane order. Ethereum's sponge delimiter is 0x01.
const roundConstants = [
  0x1n, 0x8082n, 0x800000000000808an, 0x8000000080008000n, 0x808bn, 0x80000001n,
  0x8000000080008081n, 0x8000000000008009n, 0x8an, 0x88n, 0x80008009n, 0x8000000an,
  0x8000808bn, 0x800000000000008bn, 0x8000000000008089n, 0x8000000000008003n,
  0x8000000000008002n, 0x8000000000000080n, 0x800an, 0x800000008000000an,
  0x8000000080008081n, 0x8000000000008080n, 0x80000001n, 0x8000000080008008n,
];
const offsets = [
  0n, 1n, 62n, 28n, 27n, 36n, 44n, 6n, 55n, 20n, 3n, 10n, 43n, 25n, 39n,
  41n, 45n, 15n, 21n, 8n, 18n, 2n, 61n, 56n, 14n,
];
const rotate = (lane, shift) => BigInt.asUintN(64, (lane << shift) | (lane >> (64n - shift)));

function permute(state) {
  for (const roundConstant of roundConstants) {
    const parity = state.slice(0, 5).map((lane, x) => lane ^ state[x + 5] ^ state[x + 10] ^ state[x + 15] ^ state[x + 20]);
    const rotated = [];
    for (let y = 0; y < 5; y++) {
      for (let x = 0; x < 5; x++) {
        const i = x + 5 * y;
        const theta = state[i] ^ parity[(x + 4) % 5] ^ rotate(parity[(x + 1) % 5], 1n);
        rotated[y + 5 * ((2 * x + 3 * y) % 5)] = rotate(theta, offsets[i]);
      }
    }
    for (let row = 0; row < 25; row += 5) {
      for (let x = 0; x < 5; x++) {
        state[row + x] = rotated[row + x] ^ (~rotated[row + (x + 1) % 5] & rotated[row + (x + 2) % 5]);
      }
    }
    state[0] ^= roundConstant;
  }
}

function keccak256(data) {
  const rate = 136;
  const padded = Buffer.alloc((Math.floor(data.length / rate) + 1) * rate);
  data.copy(padded);
  padded[data.length] = 0x01;
  padded[padded.length - 1] |= 0x80;
  const state = Array(25).fill(0n);
  for (let offset = 0; offset < padded.length; offset += rate) {
    for (let lane = 0; lane < rate / 8; lane++) state[lane] ^= padded.readBigUInt64LE(offset + 8 * lane);
    permute(state);
  }
  const hash = Buffer.alloc(32);
  for (let lane = 0; lane < 4; lane++) hash.writeBigUInt64LE(state[lane], lane * 8);
  return hash.toString('hex');
}

const label = (name) => 'AGENTCAPITAL_' + name + '_V1';
const domainWord = (name) => keccak256(utf8(label(name)));

function word(value, width = 256) {
  const n = BigInt(value);
  require(BigInt.asUintN(width, n) === n, 'INTEGER_RANGE');
  return n.toString(16).padStart(64, '0');
}

function bytes32(value) {
  require(hex(value).length === 32, 'DIGEST_LENGTH');
  return value;
}

function address(value) {
  assert.equal(hex(value).length, 20);
  return value.padStart(64, '0');
}

function arrayCommit(domain, seasonId, rows) {
  const head = [domainWord(domain), word(seasonId, 64), word(3 * 32)];
  return [...head, word(rows.length), ...rows.flat()].join('');
}

function encodeRoster({ seasonId, entries }) {
  return arrayCommit('ROSTER', seasonId, entries.map(([id, slot, seq, artifact, source]) => [
    word(id, 32), word(slot, 8), word(seq, 64), bytes32(artifact), bytes32(source),
  ]));
}

function checkBaselineArtifacts(baselineSet) {
  const artifacts = baselineSet.baselines.map((row) => row.artifactSha256);
  require(new Set(artifacts).size === artifacts.length, 'DUPLICATE_BASELINE_ARTIFACT');
}

function encodeFinalRoster({ roster, baselineSet }) {
  validateJson('final-roster', utf8(JSON.stringify(roster)));
  validateJson('baseline-set', utf8(JSON.stringify(baselineSet)));
  checkBaselineArtifacts(baselineSet);
  const artifacts = new Map(baselineSet.baselines.map((row) => [row.baselineId, row.artifactSha256]));
  for (const row of roster.entrants.filter((row) => row.kind === '1')) {
    require(artifacts.get(row.baselineId) === row.artifactSha256, 'BASELINE_IDENTITY_MISMATCH');
  }
  return arrayCommit('FINAL_ROSTER', roster.seasonId, roster.entrants.map((row) => [
    word(row.kind, 8), word(row.participantId, 32), word(row.slot, 8), bytes32(row.artifactSha256),
  ]));
}

function checkSeeds(v, observed) {
  function hash(name, ...words) {
    const abi = domainWord(name) + words.join('');
    if (!observed.has(name)) observed.set(name, abi);
    return keccak256(hex(abi));
  }
  const { season: s, scenario, match, agent } = v;
  const commitment = hash('SEASON', word(s.chainId), address(s.registryAddress), word(s.seasonId, 64),
    word(s.mode, 8), bytes32(s.rulesetSha256), bytes32(s.calibrationReportSha256), bytes32(s.rosterKeccak256),
    bytes32(s.schedulePolicySha256), bytes32(s.baselineSetSha256), word(s.targetBlock, 64));
  const master = hash('MASTER_SEED', commitment, bytes32(v.targetBlockHash));
  const scenarioSeed = hash('SCENARIO', master, word(scenario.stage, 8), word(scenario.scenarioIndex, 32));
  const matchSeed = hash('MATCH', scenarioSeed, word(match.tierId, 8), word(match.matchIndex, 32));
  const agentSeed = hash('AGENT_SEED', matchSeed, word(agent.seatId, 8));
  assert.deepEqual([commitment, master, scenarioSeed, matchSeed, agentSeed],
    [v.seasonCommitment, v.masterSeed, v.scenarioSeed, v.matchSeed, v.agentSeed]);
  if (v.baseline) {
    const { tierId, seatId, artifactSha256 } = v.baseline;
    assert.equal(hash('BASELINE_SEED', scenarioSeed, word(tierId, 8), word(seatId, 8), bytes32(artifactSha256)),
      v.baselineSeed);
  }
}

const [archiveLimits] = interfaces.split('\n').filter((line) => line.includes('Candidate limits [P]'));
const [pathLimit, fileLimit, archiveMiB] = [...archiveLimits.matchAll(/≤ (\d+)/gu)].map((match) => Number(match[1]));
const archiveLimit = archiveMiB * 2 ** 20;
const magic = utf8('ACAR1');

function checkEntry(path, mode) {
  const parts = path.split('/');
  require(path.length > 0 && Buffer.byteLength(path) <= pathLimit && !path.startsWith('/')
    && !parts.some((part) => part === '.' || part === '..'), 'ACAR_PATH');
  require(!parts.includes(''), 'ACAR_PATH_EMPTY_SEGMENT');
  require(!parts.some((part) => part.endsWith('.')), 'ACAR_PATH_TRAILING_DOT');
  require(!parts.some((part) => part.endsWith(' ')), 'ACAR_PATH_TRAILING_SPACE');
  require(/^[A-Za-z0-9._/-]+(?![\s\S])/u.test(path), 'ACAR_PATH');
  require(!parts.some((part) => /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/iu.test(part)),
    'ACAR_PATH_RESERVED_DEVICE');
  require(mode === 0 || mode === 1, 'ACAR_MODE');
}

function checkPathNamespace(paths) {
  const namespace = new Map();
  for (const path of paths) {
    const parts = path.split('/');
    let prefix = '';
    for (const [index, part] of parts.entries()) {
      const name = prefix + part;
      const key = name.toLowerCase();
      const isFile = index === parts.length - 1;
      const previous = namespace.get(key);
      if (previous) {
        require(previous.isFile === isFile, 'ACAR_PATH_PREFIX_COLLISION');
        require(previous.name === name, 'ACAR_PATH_CASE_COLLISION');
      } else {
        namespace.set(key, { name, isFile });
      }
      prefix = name + '/';
    }
  }
}

function encodeArchive(entries) {
  require(entries.length <= fileLimit, 'ACAR_COUNT_LIMIT');
  const sorted = entries.map(({ path, mode, content }) => {
    checkEntry(path, mode);
    return { path: utf8(path), mode, data: expand(content) };
  }).sort((a, b) => Buffer.compare(a.path, b.path));
  const count = Buffer.alloc(4);
  count.writeUInt32BE(sorted.length);
  const chunks = [magic, count];
  sorted.forEach(({ path, mode, data }, index) => {
    require(index === 0 || !path.equals(sorted[index - 1].path), 'ACAR_DUPLICATE_PATH');
    const pathSize = Buffer.alloc(2);
    pathSize.writeUInt16BE(path.length);
    const metadata = Buffer.alloc(9);
    metadata[0] = mode;
    metadata.writeBigUInt64BE(BigInt(data.length), 1);
    chunks.push(pathSize, path, metadata, data);
  });
  const result = Buffer.concat(chunks);
  require(result.length <= archiveLimit, 'ACAR_SIZE_LIMIT');
  checkPathNamespace(sorted.map(({ path }) => path.toString('utf8')));
  return result;
}

function decodeArchive(data) {
  require(data.length <= archiveLimit, 'ACAR_SIZE_LIMIT');
  require(data.length >= 9, 'ACAR_TRUNCATED');
  require(data.subarray(0, 5).equals(magic), 'ACAR_MAGIC');
  const count = data.readUInt32BE(5);
  require(count <= fileLimit, 'ACAR_COUNT_LIMIT');
  const entries = [];
  let cursor = 9;
  let previous = Buffer.alloc(0);
  for (let i = 0; i < count; i++) {
    require(data.length - cursor >= 2, 'ACAR_TRUNCATED');
    const pathSize = data.readUInt16BE(cursor);
    cursor += 2;
    require(data.length - cursor >= pathSize + 9, 'ACAR_TRUNCATED');
    const raw = data.subarray(cursor, cursor + pathSize);
    cursor += pathSize;
    let path;
    try {
      path = textDecoder.decode(raw);
    } catch {
      require(false, 'UTF8');
    }
    const mode = data.readUInt8(cursor);
    const length = data.readBigUInt64BE(cursor + 1);
    cursor += 9;
    checkEntry(path, mode);
    require(!previous.equals(raw), 'ACAR_DUPLICATE_PATH');
    require(Buffer.compare(previous, raw) < 0, 'ACAR_PATH_ORDER');
    require(length <= BigInt(data.length - cursor), 'ACAR_TRUNCATED');
    entries.push({ path, mode, content: data.subarray(cursor, cursor + Number(length)) });
    previous = raw;
    cursor += Number(length);
  }
  require(cursor === data.length, 'ACAR_TRAILING');
  checkPathNamespace(entries.map(({ path }) => path));
  return entries;
}

const balanceBits = BigInt(ruleset.match(/Maximum balance: 2\^(\d+)/u)[1]);
const resourceLimit = BigInt(ruleset.match(/Maximum resource quantity per Agent per resource: ([\d,]+)/u)[1].replaceAll(',', ''));

function integerBounds(v) {
  const range = v.name.match(/^(u?)int(\d+)-/u);
  let bounds;
  if (range) {
    const signBit = 1n << (BigInt(range[2]) - 1n);
    bounds = range[1] ? [0n, (signBit << 1n) - 1n] : [-signBit, signBit - 1n];
  } else {
    const limits = {
      'balance-mgc': [0n, (1n << balanceBits) - 1n],
      'resource-quantity': [0n, resourceLimit],
      'above-js-safe-integer': [0n, (1n << 64n) - 1n],
    };
    bounds = limits[v.name.replace(/-(?:min|max|under|over)$/u, '')] ?? [-10n, 1000n];
  }
  assert.deepEqual(bounds.map(String), [v.min, v.max]);
  return bounds;
}

function parseInteger(input, [min, max]) {
  require(typeof input === 'string' && /^(?:0|-?[1-9][0-9]*)(?![\s\S])/u.test(input), 'INTEGER_SYNTAX');
  const value = BigInt(input);
  require(value >= min && value <= max, 'INTEGER_RANGE');
  return value.toString();
}

let checked = 0;
function check(name, handlers) {
  const vectors = load(name);
  assert.deepEqual(Object.keys(vectors).sort(), Object.keys(handlers).sort());
  const start = checked;
  for (const [kind, cases] of Object.entries(vectors)) {
    assert.ok(cases.length > 0);
    for (const [index, vector] of cases.entries()) {
      try {
        assert.equal(vector.schemaVersion, version);
        handlers[kind](vector, index);
      } catch (cause) {
        throw new Error(name + ' / ' + kind + ' / ' + vector.name, { cause });
      }
      checked++;
    }
  }
  console.log(name + ' ' + (checked - start) + ' verified');
}

const canonical = (data) => utf8(serialize(parseJson(data)));
check('canonical-json', {
  valid: (v) => assert.equal(canonical(hex(v.inputHex)).toString('hex'), v.canonicalHex),
  invalid: (v) => reject(v, () => canonical(hex(v.inputHex))),
});

const rosters = load('roster').valid;
check('roster', {
  valid: (v) => {
    if (v.roster) {
      validateJson('roster', utf8(JSON.stringify(v.roster)));
      assert.deepEqual(v.entries, v.roster.entries.map((entry) => [
        entry.participantId, entry.slot, entry.submissionSeq, entry.artifactSha256, entry.sourceManifestSha256,
      ]));
    }
    const abi = encodeRoster(v);
    assert.equal(abi, v.abiHex);
    assert.equal(keccak256(hex(abi)), v.digestHex);
  },
  invalid: (v) => reject(v, () => encodeRoster(v)),
});

const observed = new Map([['ROSTER', encodeRoster(rosters[1])]]);
check('final-roster', {
  valid: (v) => {
    const abi = encodeFinalRoster(v);
    assert.equal(abi, v.abiHex);
    assert.equal(keccak256(hex(abi)), v.digestHex);
    observed.set('FINAL_ROSTER', abi);
  },
  invalid: (v) => reject(v, () => encodeFinalRoster(v)),
});
check('seeds', { valid: (v) => checkSeeds(v, observed) });

const first = load('seeds').valid[0];
const artifactHash = digest(expand(load('acar1').valid[1].archive));
assert.equal(first.baseline.artifactSha256, artifactHash);
const seededBaseline = load('final-roster').valid[0].baselineSet.baselines
  .find((row) => row.baselineId === first.baseline.baselineId);
assert.deepEqual(seededBaseline, {
  kind: '1',
  participantId: first.baseline.participantId,
  slot: first.baseline.slot,
  baselineId: first.baseline.baselineId,
  artifactSha256: first.baseline.artifactSha256,
});
const additional = {
  RNG: domainWord('RNG') + first.scenarioSeed + word(7, 8) + word(60, 16) + word(0xffffffff, 32),
  CAL_DEV: domainWord('CAL_DEV') + word(0xffffffff, 32),
  CAL_HELDOUT: domainWord('CAL_HELDOUT') + first.season.rulesetSha256 + word(1, 32),
};
for (const [name, abi] of Object.entries(additional)) observed.set(name, abi);
assert.equal(keccak256(Buffer.alloc(0)), 'c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470');

const domains = load('domains');
const schemaByVector = {
  RULESET: 'ruleset',
  CALIBRATION_REPORT: 'calibration-report',
  RUNTIME_CONFIGURATION: 'runtime-configuration',
  SCHEDULE_POLICY: 'schedule-policy',
  BASELINE_SET: 'baseline-set',
  SEASON_MANIFEST: 'season-manifest',
  STATE: 'game-state',
  STATE_RECORD: 'game-state',
  STATE_NEXT_JOB_ID: 'game-state',
  OBSERVATION: 'observation',
  OBSERVATION_CASH: 'observation',
  OBSERVATION_INVENTORY: 'observation',
  OBSERVATION_JOBS: 'observation',
  OBSERVATION_REMAINING_ATTEMPTS: 'observation',
  CALIBRATION_SEED_SET_DEVELOPMENT: 'calibration-seed-set',
  CALIBRATION_SEED_SET_HELD_OUT: 'calibration-seed-set',
  BASELINE_SET_SCHEMA_REFERENCE: 'baseline-set',
  FINAL_MATRIX_SCHEMA_REFERENCE: 'final-matrix',
  SCHEDULE_MANIFEST: 'schedule-manifest',
  FINAL_MATRIX: 'final-matrix',
  MATCH_MANIFEST: 'match-manifest',
  QUALIFICATION_RESULT: 'stage-result',
  FINAL_STAGE_RESULT: 'stage-result',
  RESULT_MANIFEST: 'result-manifest',
  QUALIFICATION_EVIDENCE: 'evidence-manifest',
  EVIDENCE_MANIFEST: 'evidence-manifest',
  EVIDENCE_FAILED_BUILD_WITHOUT_LOG: 'evidence-manifest',
  EVIDENCE_FAILED_BUILD_WITH_LOG: 'evidence-manifest',
};
assert.deepEqual(domains.sha256Json.map((v) => v.name).sort(), Object.keys(schemaByVector).sort());
const domainSpec = interfaces.split('\n').find((line) => line.startsWith('Keccak domains:'));
const names = (line) => [...line.matchAll(/\x60([A-Z_]+)\x60/gu)].map((match) => match[1]).sort();
const [keccakSpec] = domainSpec.split('SHA-256 domains');
const typedDomains = changeLog.split('#### SHA-256')[1].split('#### ABI Keccak-256')[0].split('\n')
  .flatMap((line) => /^\| ([A-Z_]+) \|/u.exec(line)?.[1] ?? []);
const seedSetLabel = /\x60seedSetSha256\x60 \| SHA-256 of UTF-8 \x60(AGENTCAPITAL_[A-Z_]+_V1)\x60/u.exec(changeLog)[1];
typedDomains.push(seedSetLabel.slice('AGENTCAPITAL_'.length, -'_V1'.length));
assert.deepEqual(domains.keccak.map((v) => v.domain).sort(), names(keccakSpec));
assert.deepEqual([...new Set(domains.sha256Json.map((v) => v.domain))].sort(), typedDomains.sort());

function shaPreimage(v, ...parts) {
  assert.equal(v.domainUtf8, label(v.domain));
  const preimage = Buffer.concat([utf8(label(v.domain)), Buffer.of(0), ...parts]);
  assert.equal(preimage.toString('hex'), v.preimageHex);
  const hash = digest(preimage);
  assert.equal(hash, v.digestHex);
  return hash;
}

let previousHash;
const document = (name) => parseJson(hex(domains.sha256Json.find((v) => v.name === name).canonicalHex));
const typedHash = (name) => domains.sha256Json.find((v) => v.name === name).digestHex;
const rawByPath = new Map(domains.sha256Raw.filter((v) => v.path).map((v) => [v.path, digest(expand(v.content))]));
const buildSource = load('acar1').valid.find(({ name }) => name === 'native-build-source');
const schemaFixture = (name) => JSON.parse(read(`../../../tests/schema/fixtures/valid/${name}.json`));
const observationFields = {
  OBSERVATION_CASH: 'cashMgc',
  OBSERVATION_INVENTORY: 'inventory',
  OBSERVATION_JOBS: 'jobs',
  OBSERVATION_REMAINING_ATTEMPTS: 'remainingAttempts',
};

function checkTypedInput(schema, bytes) {
  const value = validateJson(schema, bytes);
  if (schema === 'baseline-set') checkBaselineArtifacts(value);
  if (schema === 'calibration-seed-set') {
    const indices = value.scenarios.map(({ scenarioIndex }) => BigInt(scenarioIndex));
    require(indices.every((index, i) => i === 0 || index > indices[i - 1]), 'SEED_SET_ORDER');
  }
}

function checkOnlyFieldChanged(name, baseName, field) {
  const base = document(baseName);
  const changed = document(name);
  assert.notDeepEqual(changed[field], base[field]);
  assert.deepEqual({ ...changed, [field]: base[field] }, base);
  assert.notEqual(typedHash(name), typedHash(baseName));
}

function checkEvidenceManifest(name, { files, externalReferences }) {
  const paths = files.map((entry) => entry.path);
  assert.deepEqual(paths, [...new Set(paths)].sort((a, b) => Buffer.compare(utf8(a), utf8(b))));
  for (const entry of files) assert.equal(entry.sha256, rawByPath.get(entry.path));
  if (name.startsWith('EVIDENCE_FAILED_BUILD_')) {
    const variant = name === 'EVIDENCE_FAILED_BUILD_WITH_LOG' ? 'with-log' : 'without-log';
    const directory = `build/failed-${variant}`;
    assert.deepEqual(new Set(paths), new Set([
      'build/Cargo.lock', 'build/source.acar1', `${directory}/native-build-provenance.json`,
      ...(variant === 'with-log' ? [`${directory}/build.log`] : []),
    ]));
    assert.deepEqual(externalReferences, document('QUALIFICATION_EVIDENCE').externalReferences.slice(0, 1));
    return;
  }
  const [sourceManifest, executable] = externalReferences;
  assert.equal(sourceManifest.availability, 'NOT_SUPPLIED');
  assert.equal(executable.availability, 'SUPPLIED');
  assert.equal(executable.sha256, rawByPath.get(executable.path));
  assert.equal(sourceManifest.contentVerification, 'NOT_VERIFIED');
  assert.equal(executable.contentVerification, 'NOT_VERIFIED');
}

function checkProvenance(path, bytes) {
  const provenance = validateJson('native-build-provenance', bytes);
  assert.equal(provenance.sourceArtifactSha256, rawByPath.get('build/source.acar1'));
  assert.equal(provenance.cargoLockSha256, rawByPath.get('build/Cargo.lock'));
  assert.equal(provenance.runtimeConfigurationSha256, typedHash('RUNTIME_CONFIGURATION'));
  assert.equal(provenance.sourceManifestSha256, document('QUALIFICATION_EVIDENCE').externalReferences[0].sha256);
  assert.deepEqual(bytes, utf8(serialize(provenance) + '\n'));
  const directory = path.slice(0, path.lastIndexOf('/'));
  if (directory === 'build') {
    assert.equal(provenance.buildOutcome, 'SUCCEEDED');
    assert.equal(provenance.executableSha256, rawByPath.get('build/agent.bin'));
    return;
  }
  const success = parseJson(expand(domains.sha256Raw.find((v) => v.name === 'native-build-provenance-file').content));
  const { buildOutcome, executableSha256, failureReason, buildLogSha256, ...configuration } = provenance;
  const { buildOutcome: _outcome, executableSha256: _digest, ...attempted } = success;
  assert.deepEqual(configuration, attempted);
  assert.equal(buildOutcome, 'FAILED');
  assert.equal(failureReason.code, 'COMPILE_ERROR');
  assert.equal(executableSha256, undefined);
  if (directory === 'build/failed-with-log') {
    assert.ok(rawByPath.has(`${directory}/build.log`));
    assert.equal(buildLogSha256, rawByPath.get(`${directory}/build.log`));
  } else {
    assert.equal(directory, 'build/failed-without-log');
    assert.equal(buildLogSha256, undefined);
  }
}

function checkTyped(v) {
  const input = hex(v.canonicalHex);
  const value = parseJson(input);
  assert.equal(v.schema, schemaByVector[v.name]);
  if (v.schema === 'observation') {
    const envelope = schemaFixture('observation-sidecar--ordered');
    envelope.observations[0].observation = value;
    validateJson('observation-sidecar', utf8(JSON.stringify(envelope)));
    if (v.name in observationFields) checkOnlyFieldChanged(v.name, 'OBSERVATION', observationFields[v.name]);
  } else {
    checkTypedInput(v.schema, input);
  }
  if (v.name === 'STATE') assert.equal(value.nextJobId, '1');
  if (v.name === 'STATE_NEXT_JOB_ID') checkOnlyFieldChanged(v.name, 'STATE_RECORD', 'nextJobId');
  if (v.schema === 'evidence-manifest') checkEvidenceManifest(v.name, value);
  if (v.schema === 'stage-result') {
    const expectedRanks = v.name === 'QUALIFICATION_RESULT' ? ['1', '1', '3', '4'] : ['1'];
    assert.deepEqual(value.rankings.filter((row) => row.kind === '0').map((row) => row.rank), expectedRanks);
    const key = (row) => [BigInt(row.stageScore), BigInt(row.worstTier), -BigInt(row.toolAttempts)];
    const compare = (a, b) => {
      const order = key(a).map((field, index) => field - key(b)[index]).find((difference) => difference !== 0n);
      return order === undefined ? 0 : order > 0n ? -1 : 1;
    };
    const participants = value.rankings.filter((row) => row.kind === '0');
    for (const row of value.rankings) {
      const scores = Object.values(row.tierScores).map(BigInt);
      assert.equal(BigInt(row.stageScore), scores.reduce((a, b) => a + b));
      assert.equal(BigInt(row.worstTier), scores.reduce((a, b) => a < b ? a : b));
      if (row.kind === '0') {
        assert.equal(row.rank, String(1 + participants.filter((other) => compare(other, row) < 0).length));
      } else {
        assert.ok(!Object.hasOwn(row, 'rank'));
      }
    }
  }
  shaPreimage(v, canonical(input));
}

check('domains', {
  sha256Json: checkTyped,
  invalidTyped: (v) => reject(v, () => checkTypedInput(v.schema, hex(v.inputHex))),
  sha256EventGenesis: (v) => {
    const matchManifest = domains.sha256Json.find((entry) => entry.domain === 'MATCH_MANIFEST');
    assert.equal(v.matchManifestSha256, matchManifest.digestHex);
    previousHash = shaPreimage(v, hex(v.matchManifestSha256));
  },
  sha256Event: (v, index) => {
    assert.equal(v.previousHash, previousHash);
    const event = validateJson('event', hex(v.canonicalHex));
    assert.equal(event.sequence, String(index + 1));
    if (v.name === 'first-event') assert.equal(event.payload.genesisStateSha256, typedHash('STATE'));
    if (v.name === 'turn-state-digest') assert.equal(event.payload.stateSha256, typedHash('STATE_NEXT_JOB_ID'));
    if (v.name === 'observation-issued') {
      const issued = schemaFixture('observation-sidecar--ordered').observations[0];
      assert.equal(event.turn, issued.turn);
      assert.equal(event.payload.seat, issued.seatId);
      assert.equal(event.payload.observationSha256, typedHash('OBSERVATION'));
    }
    if (v.name === 'drain-shock' || v.name === 'inject-shock') {
      assert.equal(event.payload.direction, v.name.split('-')[0].toUpperCase());
    }
    previousHash = shaPreimage(v, hex(v.previousHash), canonical(hex(v.canonicalHex)));
  },
  invalidEvent: (v) => reject(v, () => validateJson('event', hex(v.inputHex))),
  sha256Artifact: (v) => assert.equal(digest(expand(v.archive)), v.digestHex),
  sha256Raw: (v) => {
    const bytes = expand(v.content);
    assert.equal(digest(bytes), v.digestHex);
    if (v.name === 'receipts-file') {
      const receipts = validateJson('receipts', bytes);
      assert.deepEqual(receipts.season, document('SEASON_MANIFEST'));
      assert.deepEqual(receipts.roster, rosters[1].roster.entries);
      return;
    }
    if (v.name === 'provenance-file-schema-reference') {
      validateJson('native-build-provenance', bytes);
      assert.deepEqual(bytes, readFileSync(new URL(
        '../../../tests/schema/fixtures/valid/native-build-provenance--declared.json', import.meta.url,
      )));
      assert.ok(changeLog.includes(v.digestHex));
      return;
    }
    if (v.name === 'native-source-artifact') {
      assert.deepEqual(bytes, encodeArchive(buildSource.entries));
      return;
    }
    if (v.name === 'native-cargo-lock') {
      const [lock] = decodeArchive(expand(buildSource.archive));
      assert.equal(lock.path, 'Cargo.lock');
      assert.deepEqual(bytes, lock.content);
      return;
    }
    if (['raw-file-schema-reference', 'native-executable-file', 'native-failed-build-log'].includes(v.name)) return;
    if (v.path?.endsWith('/native-build-provenance.json')) {
      checkProvenance(v.path, bytes);
      return;
    }
    const names = {
      'qualification-result-file': 'QUALIFICATION_RESULT',
      'qualification-evidence-file': 'QUALIFICATION_EVIDENCE',
      'result-manifest-file': 'RESULT_MANIFEST',
    };
    assert.ok(Object.hasOwn(names, v.name));
    assert.deepEqual(bytes, utf8(serialize(document(names[v.name])) + '\n'));
  },
  invalidProvenance: (v) => {
    const bytes = hex(v.inputHex);
    const { executableSha256, ...attempted } = parseJson(bytes);
    const failed = domains.sha256Raw.find(({ name }) => name === 'native-failed-build-provenance-without-log');
    assert.deepEqual(attempted, parseJson(expand(failed.content)));
    assert.equal(executableSha256, v.name === 'failed-build-with-zero-executable-digest'
      ? '00'.repeat(32) : rawByPath.get('build/agent.bin'));
    assert.equal(v.expectedErrorCode, 'SCHEMA');
    assert.throws(() => validateJson('native-build-provenance', bytes), (error) => {
      assert.equal(error.code, v.expectedErrorCode);
      assert.ok(error.errors.some(({ keyword, schemaPath }) => keyword === 'not' && schemaPath === '#/else/not'));
      return true;
    });
  },
  keccak: (v) => {
    assert.equal(v.domainUtf8, label(v.domain));
    assert.equal(v.domainHex, domainWord(v.domain));
    assert.equal(v.abiHex, observed.get(v.domain));
    assert.equal(v.digestHex, keccak256(hex(v.abiHex)));
  },
});
const schemaHashVectors = JSON.parse(read('../../../tests/schema/fixtures/schema-hash-vectors.json'));
const schemaVectorNames = {
  'schedule-policy--exhibition.json': 'SCHEDULE_POLICY',
  'runtime-configuration--versioned.json': 'RUNTIME_CONFIGURATION',
  'baseline-set--declared.json': 'BASELINE_SET_SCHEMA_REFERENCE',
  'final-matrix--scheduled-final.json': 'FINAL_MATRIX_SCHEMA_REFERENCE',
  'calibration-seed-set--numeric-order.json': 'CALIBRATION_SEED_SET_DEVELOPMENT',
  'calibration-seed-set--held-out.json': 'CALIBRATION_SEED_SET_HELD_OUT',
};
assert.deepEqual(schemaHashVectors.flatMap((v) => v.fixture ?? []).sort(), Object.keys(schemaVectorNames).sort());
for (const { fixture, domain, canonicalHex, sha256, rawHex } of schemaHashVectors) {
  if (fixture) {
    const vector = domains.sha256Json.find(({ name }) => name === schemaVectorNames[fixture]);
    assert.deepEqual([vector.domainUtf8, vector.canonicalHex, vector.digestHex], [domain, canonicalHex, sha256], fixture);
  } else {
    const vector = domains.sha256Raw.find(({ name }) => name === 'raw-file-schema-reference');
    assert.deepEqual([expand(vector.content).toString('hex'), vector.digestHex], [rawHex, sha256]);
  }
}
console.log(schemaHashVectors.length + ' schema hash references matched');

const calibration = document('CALIBRATION_REPORT');
assert.equal(calibration.rulesetSha256, typedHash('RULESET'));
assert.deepEqual(calibration.seedSetSha256, ['DEVELOPMENT', 'HELD_OUT'].map((suite, index) => {
  const name = 'CALIBRATION_SEED_SET_' + suite;
  const { calibrationSuiteId, calibrationEpoch } = document(name);
  const legacy = index === 0 ? 'dev' : 'heldout';
  assert.equal(calibrationSuiteId, String(index + 2));
  assert.equal(calibration[legacy + 'Epoch'], calibrationEpoch);
  assert.equal(calibration[legacy + 'SeedSetSha256'], typedHash(name));
  return { calibrationSuiteId, calibrationEpoch, seedSetSha256: typedHash(name) };
}));

const finalRoster = load('final-roster').valid[0];
assert.deepEqual(finalRoster.baselineSet, document('BASELINE_SET'));
assert.equal(first.season.rosterKeccak256, rosters[1].digestHex);
assert.equal(first.season.baselineSetSha256, typedHash('BASELINE_SET'));
assert.equal(first.season.rulesetSha256, typedHash('RULESET'));
assert.equal(first.season.calibrationReportSha256, typedHash('CALIBRATION_REPORT'));
assert.equal(first.season.schedulePolicySha256, typedHash('SCHEDULE_POLICY'));
const seededSeason = document('SEASON_MANIFEST');
for (const [field, value] of Object.entries(first.season)) assert.equal(seededSeason[field], value);
assert.equal(seededSeason.targetBlockHash, first.targetBlockHash);
assert.equal(seededSeason.seasonCommitmentKeccak256, first.seasonCommitment);
assert.equal(seededSeason.masterSeed, first.masterSeed);
assert.equal(document('SCHEDULE_MANIFEST').schedulePolicySha256, typedHash('SCHEDULE_POLICY'));
const matchManifest = document('MATCH_MANIFEST');
assert.equal(matchManifest.genesisStateSha256, typedHash('STATE'));
assert.equal(matchManifest.runtimeConfigurationSha256, typedHash('RUNTIME_CONFIGURATION'));
const abiDigest = (domain, ...words) => keccak256(hex(domainWord(domain) + words.join('')));
for (const name of ['SCHEDULE_MANIFEST', 'FINAL_MATRIX']) {
  for (const planned of document(name).matches) {
    if (name === 'SCHEDULE_MANIFEST') {
      for (const [field, value] of Object.entries(planned)) assert.deepEqual(matchManifest[field], value);
    }
    const scenario = abiDigest('SCENARIO', seededSeason.masterSeed, word(planned.stage, 8), word(planned.scenarioIndex, 32));
    const match = abiDigest('MATCH', scenario, word(planned.tierId, 8), word(planned.matchIndex, 32));
    assert.equal(planned.scenarioSeed, scenario);
    assert.equal(planned.matchSeed, match);
    for (const seat of planned.seats) {
      assert.equal(seat.agentSeed, abiDigest('AGENT_SEED', match, word(seat.seatId, 8)));
      if (seat.kind === '1') {
        assert.equal(seat.baselineSeed,
          abiDigest('BASELINE_SEED', scenario, word(planned.tierId, 8), word(seat.seatId, 8), seat.artifactSha256));
      }
    }
  }
}
for (const name of ['QUALIFICATION_EVIDENCE', 'EVIDENCE_MANIFEST']) {
  const files = document(name).files;
  assert.ok(files.some(({ path }) => path === 'chain/receipts.json'));
  assert.ok(!files.some(({ path }) => path === 'publication-manifest.json' || path === 'evidence-manifest.json'));
}
const snapshotPath = 'stages/qualification-evidence-manifest.json';
assert.ok(!document('QUALIFICATION_EVIDENCE').files.some(({ path }) => path === snapshotPath));
assert.deepEqual(document('EVIDENCE_MANIFEST').files.find(({ path }) => path === snapshotPath), {
  path: snapshotPath,
  sha256: rawByPath.get(snapshotPath),
});
assert.deepEqual(document('RESULT_MANIFEST'), {
  schemaVersion: version,
  seasonId: finalRoster.roster.seasonId,
  qualificationResultSha256: typedHash('QUALIFICATION_RESULT'),
  finalRosterKeccak256: finalRoster.digestHex,
  finalMatrixSha256: typedHash('FINAL_MATRIX'),
  finalResultSha256: typedHash('FINAL_STAGE_RESULT'),
});

check('acar1', {
  valid: (v) => {
    const wire = expand(v.archive);
    assert.deepEqual(encodeArchive(v.entries), wire);
    if (v.name.startsWith('portable-')) assert.deepEqual(encodeArchive(v.entries.toReversed()), wire);
    assert.equal(digest(wire), v.digestHex);
    assert.deepEqual(decodeArchive(wire), v.decodedEntries.map((entry) => ({ ...entry, content: expand(entry.content) })));
  },
  invalidDecode: (v) => {
    const archive = expand(v.archive);
    reject(v, () => decodeArchive(archive));
  },
  invalidEncode: (v) => reject(v, () => encodeArchive(v.entries)),
});

check('arithmetic', {
  valid: (v) => assert.equal(parseInteger(v.input, integerBounds(v)), v.expected),
  invalid: (v) => {
    const bounds = integerBounds(v);
    reject(v, () => parseInteger(v.input, bounds));
  },
});

console.log(checked + ' vectors verified');
