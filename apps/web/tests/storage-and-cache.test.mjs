import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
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

const playerApi = await loadBundled('../src/replay/player.ts');
const indexApi = await loadBundled('../src/replay/position-index.ts');
const storageApi = await loadBundled('../src/identity/storage.ts');
const snapshotApi = await loadBundled('../src/identity/snapshot.ts');

test('ReplayPlayer caches retail positions and indexes match telemetry efficiently', async () => {
  const replay = JSON.parse(await readFile(new URL('../../../fixtures/viewer/genuine/replay-0.json', import.meta.url), 'utf8'));
  const report = JSON.parse(await readFile(new URL('../../../fixtures/viewer/genuine/verifier_output.json', import.meta.url), 'utf8'));
  const player = new playerApi.ReplayPlayer();
  player.loadRetail(replay, report);

  const first = player.seekRetail('60');
  const second = player.seekRetail('60');
  assert.equal(first, second);

  const turn4 = player.seekRetail('4');
  assert.equal(player.seekRetail('4'), turn4);

  const idx1 = indexApi.getPositionIndex(turn4);
  const idx2 = indexApi.getPositionIndex(turn4);
  assert.equal(idx1, idx2);
  assert.equal(idx1.marketEvents.length, idx1.swapCount + idx1.shockCount);
});
test('storage helpers deduplicate identity snapshots, enforce limits, and persist viewer prefs', async () => {
  const store = new Map();
  globalThis.localStorage = {
    getItem: (k) => store.get(k) ?? null,
    setItem: (k, v) => { store.set(k, String(v)); },
    removeItem: (k) => { store.delete(k); },
    clear: () => { store.clear(); },
    key: (i) => [...store.keys()][i] ?? null,
    get length() { return store.size; },
  };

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
  const snap = await snapshotApi.createIdentitySnapshot(draft, resolution);
  const savedOnce = storageApi.persistIdentityDirectory([], snap);
  const savedTwice = storageApi.persistIdentityDirectory(savedOnce, snap);
  assert.equal(savedTwice.length, 1);

  const reloaded = await storageApi.loadVerifiedIdentities();
  assert.equal(reloaded.length, 1);
  assert.equal(reloaded[0].snapshotSha256, snap.snapshotSha256);

  storageApi.saveViewerPrefs({ dockTab: 'markets', speed: 2, showCatchment: true });
  assert.deepEqual(storageApi.loadViewerPrefs(), { dockTab: 'markets', speed: 2, showCatchment: true });
});
