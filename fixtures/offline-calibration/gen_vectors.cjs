'use strict';
// Independent (non-Rust) construction of the offline-cal-2 golden vectors. Node built-ins only.
// Usage: node fixtures/offline-calibration/gen_vectors.cjs [--write]   (prints or writes vectors.json)
// The Rust implementation never produced these values; it must reproduce them.
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

// ---- Keccak-256 (Ethereum, 0x01 padding), BigInt lanes ------------------------------------------------------
const MASK = (1n << 64n) - 1n;
const RC = [
  0x0000000000000001n, 0x0000000000008082n, 0x800000000000808an, 0x8000000080008000n, 0x000000000000808bn,
  0x0000000080000001n, 0x8000000080008081n, 0x8000000000008009n, 0x000000000000008an, 0x0000000000000088n,
  0x0000000080008009n, 0x000000008000000an, 0x000000008000808bn, 0x800000000000008bn, 0x8000000000008089n,
  0x8000000000008003n, 0x8000000000008002n, 0x8000000000000080n, 0x000000000000800an, 0x800000008000000an,
  0x8000000080008081n, 0x8000000000008080n, 0x0000000080000001n, 0x8000000080008008n,
];
const ROT = [
  [0, 36, 3, 41, 18], [1, 44, 10, 45, 2], [62, 6, 43, 15, 61], [28, 55, 25, 21, 56], [27, 20, 39, 8, 14],
];
const rotl = (x, n) => (n === 0 ? x : ((x << BigInt(n)) | (x >> BigInt(64 - n))) & MASK);
function keccakF(a) {
  for (let round = 0; round < 24; round++) {
    const c = [0, 1, 2, 3, 4].map(x => a[x][0] ^ a[x][1] ^ a[x][2] ^ a[x][3] ^ a[x][4]);
    const d = [0, 1, 2, 3, 4].map(x => c[(x + 4) % 5] ^ rotl(c[(x + 1) % 5], 1));
    for (let x = 0; x < 5; x++) for (let y = 0; y < 5; y++) a[x][y] ^= d[x];
    const b = [0, 1, 2, 3, 4].map(() => [0n, 0n, 0n, 0n, 0n]);
    for (let x = 0; x < 5; x++) for (let y = 0; y < 5; y++) b[y][(2 * x + 3 * y) % 5] = rotl(a[x][y], ROT[x][y]);
    for (let x = 0; x < 5; x++) for (let y = 0; y < 5; y++) a[x][y] = b[x][y] ^ (~b[(x + 1) % 5][y] & MASK & b[(x + 2) % 5][y]);
    a[0][0] ^= RC[round];
  }
}
function keccak256(bytes) {
  const rate = 136;
  const padded = Buffer.alloc(Math.ceil((bytes.length + 1) / rate) * rate);
  bytes.copy(padded);
  padded[bytes.length] ^= 0x01;
  padded[padded.length - 1] ^= 0x80;
  const a = [0, 1, 2, 3, 4].map(() => [0n, 0n, 0n, 0n, 0n]);
  for (let offset = 0; offset < padded.length; offset += rate) {
    for (let i = 0; i < rate / 8; i++) a[i % 5][Math.floor(i / 5)] ^= padded.readBigUInt64LE(offset + i * 8);
    keccakF(a);
  }
  const out = Buffer.alloc(32);
  for (let i = 0; i < 4; i++) out.writeBigUInt64LE(a[i % 5][Math.floor(i / 5)], i * 8);
  return out;
}

// ---- ABI helpers --------------------------------------------------------------------------------------------
const word = value => { const b = Buffer.alloc(32); b.writeBigUInt64BE(BigInt(value), 24); return b; };
const domainWord = name => keccak256(Buffer.from(`AGENTCAPITAL_${name}_V1`, 'utf8'));
const calDev = epoch => keccak256(Buffer.concat([domainWord('CAL_DEV'), word(epoch)]));
const scenarioSeed = (master, stage, index) => keccak256(Buffer.concat([domainWord('SCENARIO'), master, word(stage), word(index)]));
const matchSeed = (scenario, tier, index) => keccak256(Buffer.concat([domainWord('MATCH'), scenario, word(tier), word(index)]));
const agentSeed = (match, seat) => keccak256(Buffer.concat([domainWord('AGENT_SEED'), match, word(seat)]));

// ---- RFC 8785 for the vector subset (ASCII strings, arrays, objects, null) -------------------------------------
function jcs(value) {
  if (value === null) return 'null';
  if (typeof value === 'string') { if (!/^[\x20-\x7e]*$/.test(value)) throw new Error('non-ascii'); return JSON.stringify(value); }
  if (Array.isArray(value)) return `[${value.map(jcs).join(',')}]`;
  if (typeof value === 'object') {
    const keys = Object.keys(value).sort();
    return `{${keys.map(key => `${JSON.stringify(key)}:${jcs(value[key])}`).join(',')}}`;
  }
  throw new Error(`unsupported ${typeof value}`);
}
const sha = (...parts) => crypto.createHash('sha256').update(Buffer.concat(parts)).digest();
const typed = (domain, doc) => sha(Buffer.from(`AGENTCAPITAL_${domain}_V1`, 'utf8'), Buffer.from([0]), Buffer.from(jcs(doc), 'utf8'));
const armRoot = (planDigest, armId) => {
  const len = Buffer.alloc(2); len.writeUInt16BE(armId.length);
  return sha(Buffer.from('AGENTCAPITAL_OFFLINE_CAL_ARM_V1', 'utf8'), Buffer.from([0]), planDigest, len, Buffer.from(armId, 'utf8'));
};
const matchEvidenceId = (root, stage, index) => {
  const idx = Buffer.alloc(4); idx.writeUInt32BE(index);
  return sha(Buffer.from('AGENTCAPITAL_OFFLINE_CAL_MATCH_ID_V1', 'utf8'), Buffer.from([0]), root, Buffer.from([stage]), idx);
};

// ---- Vector documents ------------------------------------------------------------------------------------
const hex64 = char => char.repeat(64);
const ROLE_OF = ['IDLE', 'PRODUCER', 'MANUFACTURER', 'TRADER', 'ADAPTIVE', 'BUY_AND_HOLD'];
const policyDoc = (index, role, id, executable, dispatch, selector) => ({
  schemaRevision: 'offline-cal-2', policyId: id, calibrationRole: role, configVersion: 'cfg-1',
  configurationSha256: crypto.createHash('sha256').update(`config:${id}`).digest('hex'),
  executableSha256: executable, dispatchMechanism: dispatch, selectorValue: selector,
  provenance: {
    sourceAvailability: 'NOT_SUPPLIED', sourceArtifactSha256: null, cargoLockSha256: hex64('1'),
    compilerVersion: 'rustc 1.100.0', compilationTarget: 'x86_64-pc-windows-msvc', buildProfile: 'release',
    buildInputsSha256: hex64('2'),
  },
});
const ids = ['adaptive', 'buyandhold', 'idle', 'manufacturer', 'producer', 'trader'];
const roleById = { adaptive: 'ADAPTIVE', buyandhold: 'BUY_AND_HOLD', idle: 'IDLE', manufacturer: 'MANUFACTURER', producer: 'PRODUCER', trader: 'TRADER' };
const policies = ids.map((id, i) => policyDoc(i, roleById[id], id, String(i + 3).repeat(64), 'NATIVE_EXECUTABLE_ENV_SELECT_V1', id));
const slots = ['idle', 'producer', 'manufacturer', 'trader', 'adaptive', 'buyandhold'];
const plan = {
  schemaRevision: 'offline-cal-2', purpose: 'CORRECTNESS_FIXTURE', stage: '2', suiteId: 'CAL_DEV_STAGE2_V1', epoch: '777001',
  rulesetSha256: 'be40ebe16b9adff3fba42a3f1861b07dfd0754813a476b0c83f0197fa87e1efb',
  runtimeConfigurationSha256: hex64('a'), scenarioCount: '2', matchSelection: ['0', '5', '17'],
  policies, lineups: [{ lineupId: 'six_roles', slots }],
  arms: [{ armId: 'main', lineupId: 'six_roles', treatment: 'CANONICAL_STREAM_19' },
         { armId: 'paired', lineupId: 'six_roles', treatment: 'CANONICAL_STREAM_19' }],
};
const planDigest = typed('OFFLINE_CAL_PLAN', plan);

function manifestFor(armId, scenarioIndex, tier, rotation, attempt) {
  const root = armRoot(planDigest, armId);
  const index = (scenarioIndex * 3 + tier) * 6 + rotation;
  const master = calDev(Number(plan.epoch));
  const scenario = scenarioSeed(master, 2, scenarioIndex);
  const match = matchSeed(scenario, tier, index);
  const byId = Object.fromEntries(policies.map(p => [p.policyId, p]));
  const seats = [0, 1, 2, 3, 4, 5].map(seat => {
    const slot = (seat + 6 - rotation) % 6;
    const policy = byId[slots[slot]];
    return {
      seatId: String(seat), lineupSlot: String(slot), policyId: policy.policyId,
      policyIdentitySha256: typed('OFFLINE_CAL_POLICY', policy).toString('hex'), calibrationRole: policy.calibrationRole,
      executableSha256: policy.executableSha256, agentSeed: agentSeed(match, seat).toString('hex'),
    };
  });
  return {
    schemaRevision: 'offline-cal-2', planSha256: planDigest.toString('hex'), suiteId: 'CAL_DEV_STAGE2_V1', armId, armRootSha256: root.toString('hex'),
    stage: '2', scenarioIndex: String(scenarioIndex), tierId: String(tier), rotation: String(rotation),
    matchIndex: String(index), attempt: String(attempt), priorityTreatment: 'CANONICAL_STREAM_19',
    priorityBaseSeat: '3', scenarioSeed: scenario.toString('hex'), matchSeed: match.toString('hex'),
    rulesetSha256: plan.rulesetSha256, runtimeConfigurationSha256: plan.runtimeConfigurationSha256,
    genesisStateSha256: hex64('c'), seats,
  };
}

function enumeration(armIds, stage, scenarios) {
  const lines = [];
  for (const arm of armIds) {
    for (let s = 0; s < scenarios; s++) for (let t = 0; t < 3; t++) for (let r = 0; r < 6; r++) {
      lines.push(`${arm}|${stage}|${s}|${t}|${r}|${(s * 3 + t) * 6 + r}\n`);
    }
  }
  return { count: lines.length, sha256: crypto.createHash('sha256').update(lines.join('')).digest('hex') };
}

function build() {
  const main0 = manifestFor('main', 0, 0, 5, 1);
  const paired0 = manifestFor('paired', 0, 0, 5, 1);
  const root = armRoot(planDigest, 'main');
  const buildInputs = [
    { path: 'Cargo.lock', sha256: sha(Buffer.from('synthetic lock bytes\n')).toString('hex') },
    { path: 'crates/example/src/main.rs', sha256: sha(Buffer.from('fn main() {}\n')).toString('hex') },
  ];
  const attemptTrace = `offline-calibration/arms/${root.toString('hex')}/matches/2-5/attempt-1/trace.jsonl`;
  return {
    comment: 'offline-cal-2 golden vectors. Generated by fixtures/offline-calibration/gen_vectors.cjs (Node), not by Rust.',
    calDev: { epoch: plan.epoch, masterSeed: calDev(Number(plan.epoch)).toString('hex') },
    plan, planSha256: planDigest.toString('hex'),
    policyIdentities: policies.map(p => ({ policyId: p.policyId, identitySha256: typed('OFFLINE_CAL_POLICY', p).toString('hex') })),
    armRoots: ['main', 'paired'].map(armId => ({ armId, armRootSha256: armRoot(planDigest, armId).toString('hex') })),
    matchEvidenceIds: [
      { armId: 'main', stage: 2, matchIndex: 5, id: matchEvidenceId(root, 2, 5).toString('hex') },
      { armId: 'paired', stage: 2, matchIndex: 5, id: matchEvidenceId(armRoot(planDigest, 'paired'), 2, 5).toString('hex') },
    ],
    manifests: [
      { name: 'main-0-0-5', document: main0, sha256: typed('OFFLINE_CAL_MATCH_MANIFEST', main0).toString('hex') },
      { name: 'paired-0-0-5', document: paired0, sha256: typed('OFFLINE_CAL_MATCH_MANIFEST', paired0).toString('hex') },
    ],
    enumerations: [
      { name: 'stage2-24x3x6-one-arm', arms: ['main'], stage: 2, scenarios: 24, ...enumeration(['main'], 2, 24) },
      { name: 'stage3-60x3x6-one-arm', arms: ['main'], stage: 3, scenarios: 60, ...enumeration(['main'], 3, 60) },
      { name: 'stage2-24x3x6-two-arms', arms: ['main', 'paired'], stage: 2, scenarios: 24, ...enumeration(['main', 'paired'], 2, 24) },
    ],
    buildInputListing: {
      rows: buildInputs, canonicalUtf8: jcs(buildInputs), rawSha256: sha(Buffer.from(jcs(buildInputs))).toString('hex'),
    },
    negativePaths: [
      attemptTrace.replace('/2-5/', '/2-05/'),
      attemptTrace.replace('/attempt-1/', '/attempt-01/'),
      attemptTrace.replace('/matches/', '/matches//'),
      './' + attemptTrace,
      attemptTrace + '/',
    ],
    duplicateKeyJson: '{"schemaRevision":"offline-cal-2","schemaRevision":"offline-cal-2"}',
  };
}

if (require.main === module) {
  const vectors = build();
  const text = `${JSON.stringify(vectors, null, 2)}\n`;
  if (process.argv.includes('--write')) fs.writeFileSync(path.join(__dirname, 'vectors.json'), text);
  else process.stdout.write(text);
}
module.exports = { build, keccak256, calDev, typed, armRoot, jcs };
