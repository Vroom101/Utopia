import assert from 'node:assert/strict';
import { test } from 'node:test';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';

async function loadBundled(entry) {
  const result = await build({
    entryPoints: [fileURLToPath(new URL(entry, import.meta.url))],
    bundle: true,
    write: false,
    platform: 'node',
    format: 'esm',
    target: 'node22',
  });
  return import(`data:text/javascript;base64,${Buffer.from(result.outputFiles[0].text).toString('base64')}`);
}

const snapshotApi = await loadBundled('../src/identity/snapshot.ts');
const ensApi = await loadBundled('../src/identity/ens.ts');
const records = {
  participant: 'p-7', governedAccount: '0x0000000000000000000000000000000000000001',
  artifactCommitment: 'ab'.repeat(32), artifactVersion: 'v3', competitionHistory: null,
};
const resolution = {
  network: 'sepolia', chainId: 11155111, blockNumber: '123', blockHash: `0x${'cd'.repeat(32)}`,
  rpcEndpoint: 'https://rpc.example', normalizedName: 'agent.eth',
  resolvedAddress: '0x0000000000000000000000000000000000000001', primaryNameForResolvedAddress: 'agent.eth',
  records, source: 'ENS_UNIVERSAL_RESOLVER_V2_VIEM', viemVersion: '2.35.0',
};
const draft = {
  participantId: 'p-7', agentName: 'agent.eth', governedAccount: records.governedAccount,
  submittedArtifactCommitment: records.artifactCommitment, submittedArtifactVersion: 'v3', network: 'sepolia',
};

test('ENS name normalization accepts a complete ENS name and rejects a bare label', () => {
  assert.equal(ensApi.normalizeAgentName('  Agent.eth  '), 'agent.eth');
  assert.throws(() => ensApi.normalizeAgentName('agent'), /complete ENS or imported DNS name/);
});

test('identity snapshot captures a fixed record set and verifies its digest', async () => {
  const snapshot = await snapshotApi.createIdentitySnapshot(draft, resolution);
  assert.equal(snapshot.schemaVersion, 'agentcapital.identity.v1');
  assert.equal(snapshot.recordComparison.governedAccountMatches, true);
  assert.equal(snapshot.recordComparison.participantMatches, true);
  assert.equal(snapshot.recordComparison.artifactCommitmentMatches, true);
  assert.equal(snapshot.recordComparison.artifactVersionMatches, true);
  assert.equal(await snapshotApi.verifyIdentitySnapshot(snapshot), true);
  assert.equal(Object.isFrozen(snapshot), true);
  assert.equal(Object.isFrozen(snapshot.ens.records), true);
});

test('snapshot verification rejects edits and bad submission commitments', async () => {
  const snapshot = await snapshotApi.createIdentitySnapshot(draft, resolution);
  assert.equal(await snapshotApi.verifyIdentitySnapshot({ ...snapshot, governedAccount: '0x0000000000000000000000000000000000000002' }), false);
  await assert.rejects(snapshotApi.createIdentitySnapshot({ ...draft, submittedArtifactCommitment: 'bad' }, resolution), /32-byte SHA-256/);
});

test('canonical JSON sorts object keys and preserves array order', () => {
  assert.equal(snapshotApi.canonicalJson({ z: 1, a: [2, 1] }), '{"a":[2,1],"z":1}');
});
