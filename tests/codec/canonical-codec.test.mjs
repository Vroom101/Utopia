import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { call } from '../_adapters/codec.mjs';

const vectors = (name) => JSON.parse(readFileSync(
  new URL(`../../fixtures/golden/${name}.json`, import.meta.url), 'utf8',
));
const expand = ({ hex, zeroBytes = 0 }) => hex + '00'.repeat(zeroBytes);
const entryInput = ({ path, mode, content }) => ({ path, mode, contentHex: expand(content) });

function output(op, input, field) {
  const response = call(op, input);
  assert.equal(response.ok, true, JSON.stringify(response.error));
  return response.output[field];
}

function rejects(op, input, code) {
  const response = call(op, input);
  assert.equal(response.ok, false);
  assert.equal(typeof code, 'string');
  assert.equal(response.error.code, code);
}

function hash(op, input, expected) {
  assert.equal(output(op, input, 'digestHex'), expected);
}

for (const { name, entries, archive } of vectors('acar1').valid.filter(({ name }) => name.startsWith('portable-'))) {
  test(`acar1 / valid / ${name}-reversed-input`, () => {
    const encoded = output('encodeAcar1', { entries: entries.toReversed().map(entryInput) }, 'archiveHex');
    assert.equal(encoded, expand(archive));
  });
}

test('Final Roster rejects duplicate Baseline Artifacts before ABI projection', () => {
  const { roster, baselineSet } = vectors('final-roster').valid[0];
  baselineSet.baselines[1].artifactSha256 = baselineSet.baselines[0].artifactSha256;
  // Keep the roster pair consistent so the duplicate is the only violation.
  roster.entrants[2].artifactSha256 = baselineSet.baselines[1].artifactSha256;
  rejects('encodeFinalRoster', { roster, baselineSet }, 'DUPLICATE_BASELINE_ARTIFACT');
});

function baselineSeedInput(vector) {
  const { baselineId, artifactSha256, tierId, seatId } = vector.baseline;
  const { baselineSet } = vectors('final-roster').valid[0];
  return { scenarioSeed: vector.scenarioSeed, baselineId, artifactSha256, tierId, seatId, baselineSet };
}

const baselineVector = vectors('seeds').valid[0];
test('Baseline Seed accepts a frozen Baseline identity', () => {
  hash('deriveBaselineSeed', baselineSeedInput(baselineVector), baselineVector.baselineSeed);
});

const baselineSeedErrors = [
  ['unknown Baseline ID', (input) => { input.baselineId = 'Unknown'; },
    'BASELINE_ID_UNKNOWN', 'Baseline Unknown is absent from the frozen set'],
  ['Artifact belonging to another Baseline', (input) => {
    input.artifactSha256 = input.baselineSet.baselines[1].artifactSha256;
  }, 'BASELINE_IDENTITY_MISMATCH', 'Artifact does not belong to Baseline Producer'],
  ['Artifact absent from the frozen set', (input) => { input.artifactSha256 = '00'.repeat(32); },
    'BASELINE_ARTIFACT_UNKNOWN', 'Artifact is absent from the frozen set'],
  ['duplicate Artifact identity', (input) => {
    input.baselineSet.baselines[1].artifactSha256 = input.artifactSha256;
  }, 'DUPLICATE_BASELINE_ARTIFACT', 'Baseline Artifacts must be distinct'],
  ['Seat outside the Match range', (input) => { input.seatId = '6'; },
    'BASELINE_SEAT_INVALID', 'Baseline Seat must be in 0..=5'],
  ['Tier outside the schedule range', (input) => { input.tierId = '3'; },
    'BASELINE_TIER_INVALID', 'Baseline Tier must be in 0..=2'],
  ['missing identity inputs', (input) => {
    delete input.baselineId;
    delete input.baselineSet;
  }, 'BASELINE_IDENTITY_REQUIRED', 'baselineId and baselineSet are required'],
];

for (const [name, mutate, code, reason] of baselineSeedErrors) {
  test(`Baseline Seed rejects ${name}`, () => {
    const input = baselineSeedInput(baselineVector);
    mutate(input);
    assert.deepEqual(call('deriveBaselineSeed', input), { ok: false, error: { code, reason } });
  });
}

// SPEC-GAP: The adapter transport is frozen. Codec operation names and diagnostics
// lack a published interface. The cases below propose the byte-oriented CLI seam.
const groups = {
  'canonical-json': {
    valid: ({ inputHex, canonicalHex }) => {
      assert.equal(output('canonicalizeJson', { inputHex }, 'canonicalHex'), canonicalHex);
    },
    invalid: ({ inputHex, expectedErrorCode }) => rejects('canonicalizeJson', { inputHex }, expectedErrorCode),
  },
  domains: {
    sha256Json: ({ domain, schema, canonicalHex, digestHex }) => {
      hash('sha256Json', { domain, schema, inputHex: canonicalHex }, digestHex);
    },
    invalidTyped: ({ domain, schema, inputHex, expectedErrorCode }) => {
      rejects('sha256Json', { domain, schema, inputHex }, expectedErrorCode);
    },
    sha256EventGenesis: ({ matchManifestSha256, digestHex }) => {
      hash('sha256EventGenesis', { matchManifestSha256 }, digestHex);
    },
    sha256Event: ({ previousHash, canonicalHex, digestHex }) => {
      hash('sha256Event', { previousHash, inputHex: canonicalHex }, digestHex);
    },
    invalidEvent: ({ previousHash, inputHex, expectedErrorCode }) => {
      rejects('sha256Event', { previousHash, inputHex }, expectedErrorCode);
    },
    sha256Artifact: ({ archive, digestHex }) => hash('sha256Artifact', { inputHex: expand(archive) }, digestHex),
    sha256Raw: ({ path, content, digestHex }) => {
      const inputHex = expand(content);
      if (path?.endsWith('/native-build-provenance.json')) {
        assert.equal(call('validateJson', { schema: 'native-build-provenance', inputHex }).ok, true);
      }
      hash('sha256Raw', { inputHex }, digestHex);
    },
    invalidProvenance: ({ inputHex, expectedErrorCode }) => {
      rejects('validateJson', { schema: 'native-build-provenance', inputHex }, expectedErrorCode);
    },
    keccak: ({ domain, domainHex, abiHex, digestHex }) => {
      assert.equal(output('keccakDomain', { domain }, 'digestHex'), domainHex);
      hash('keccak256', { inputHex: abiHex }, digestHex);
    },
  },
  roster: {
    valid: ({ seasonId, entries, abiHex, digestHex }) => {
      const preimage = output('encodeRoster', { seasonId, entries }, 'abiHex');
      assert.equal(preimage, abiHex);
      hash('keccak256', { inputHex: preimage }, digestHex);
    },
    invalid: ({ seasonId, entries, expectedErrorCode }) => {
      rejects('encodeRoster', { seasonId, entries }, expectedErrorCode);
    },
  },
  'final-roster': {
    valid: ({ roster, baselineSet, abiHex, digestHex }) => {
      const preimage = output('encodeFinalRoster', { roster, baselineSet }, 'abiHex');
      assert.equal(preimage, abiHex);
      hash('keccak256', { inputHex: preimage }, digestHex);
    },
    invalid: ({ roster, baselineSet, expectedErrorCode }) => {
      rejects('encodeFinalRoster', { roster, baselineSet }, expectedErrorCode);
    },
  },
  seeds: {
    valid: (v) => {
      const seasonCommitmentKeccak256 = output('deriveSeasonCommitment', v.season, 'digestHex');
      assert.equal(seasonCommitmentKeccak256, v.seasonCommitment);
      const masterSeed = output('deriveMasterSeed', { seasonCommitmentKeccak256, targetBlockHash: v.targetBlockHash }, 'digestHex');
      assert.equal(masterSeed, v.masterSeed);
      const scenarioSeed = output('deriveScenarioSeed', { masterSeed, ...v.scenario }, 'digestHex');
      assert.equal(scenarioSeed, v.scenarioSeed);
      const matchSeed = output('deriveMatchSeed', { scenarioSeed, ...v.match }, 'digestHex');
      assert.equal(matchSeed, v.matchSeed);
      hash('deriveAgentSeed', { matchSeed, ...v.agent }, v.agentSeed);
      if (v.baseline) {
        hash('deriveBaselineSeed', { ...baselineSeedInput(v), scenarioSeed }, v.baselineSeed);
      }
    },
  },
  acar1: {
    valid: ({ entries, archive, digestHex, decodedEntries }) => {
      const encoded = output('encodeAcar1', { entries: entries.map(entryInput) }, 'archiveHex');
      assert.ok(encoded === expand(archive), 'archive bytes differ');
      hash('sha256Artifact', { inputHex: encoded }, digestHex);
      const decoded = output('decodeAcar1', { archiveHex: encoded }, 'entries');
      const expected = decodedEntries.map(entryInput);
      assert.equal(decoded.length, expected.length);
      expected.forEach((entry, i) => {
        assert.equal(decoded[i].path, entry.path);
        assert.equal(decoded[i].mode, entry.mode);
        assert.ok(decoded[i].contentHex === entry.contentHex, 'file bytes differ');
      });
    },
    invalidDecode: ({ archive, expectedErrorCode }) => rejects('decodeAcar1', { archiveHex: expand(archive) }, expectedErrorCode),
    invalidEncode: ({ entries, expectedErrorCode }) => rejects('encodeAcar1', { entries: entries.map(entryInput) }, expectedErrorCode),
  },
  arithmetic: {
    valid: ({ input, min, max, expected }) => {
      assert.equal(output('parseDecimalInteger', { input, min, max }, 'value'), expected);
    },
    invalid: ({ input, min, max, expectedErrorCode }) => rejects('parseDecimalInteger', { input, min, max }, expectedErrorCode),
  },
};

for (const [file, kinds] of Object.entries(groups)) {
  const data = vectors(file);
  assert.deepEqual(Object.keys(data).sort(), Object.keys(kinds).sort());
  for (const kind of Object.keys(kinds)) {
    const cases = data[kind];
    assert.ok(cases.length > 0);
    for (const vector of cases) {
      test(`${file} / ${kind} / ${vector.name}`, () => kinds[kind](vector));
    }
  }
}
