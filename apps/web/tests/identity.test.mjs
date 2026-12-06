import assert from 'node:assert/strict';
import { test } from 'node:test';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';
import { privateKeyToAccount } from 'viem/accounts';
import { recoverMessageAddress } from 'viem';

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
const admissionApi = await loadBundled('../src/identity/admission.ts');
const admissionV2Api = await loadBundled('../src/identity/admission-v2.ts');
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

test('snapshot validation rejects malformed nested addresses and unsupported chain bindings', async () => {
  const snapshot = await snapshotApi.createIdentitySnapshot(draft, resolution);
  const malformed = structuredClone(snapshot);
  malformed.ens.records.governedAccount = 'not-an-address';
  assert.equal(await snapshotApi.verifyIdentitySnapshot(malformed), false);
  const wrongChain = structuredClone(snapshot);
  wrongChain.ens.chainId = 1;
  assert.equal(await snapshotApi.verifyIdentitySnapshot(wrongChain), false);
  const wrongAddress = { ...draft, governedAccount: 'not-an-address' };
  await assert.rejects(snapshotApi.createIdentitySnapshot(wrongAddress, resolution), /valid EVM address/);
});

test('admission refuses missing or mismatching ENS identity associations', async () => {
  const missing = { ...resolution, records: { ...records, participant: null } };
  await assert.rejects(snapshotApi.createIdentitySnapshot(draft, missing), /requires matching ENS participant/);
  const mismatched = { ...resolution, records: { ...records, governedAccount: '0x0000000000000000000000000000000000000002' } };
  await assert.rejects(snapshotApi.createIdentitySnapshot(draft, mismatched), /requires matching ENS participant/);
});

test('admission message binds identity, match context, Seat and snapshot; roster rejects duplicate participant or Seat', async () => {
  const snapshot = await snapshotApi.createIdentitySnapshot(draft, resolution);
  const message = await admissionApi.createAdmissionMessage(snapshot, 'competition-1', 'match-4', '2');
  assert.equal(message.identitySnapshotSha256, snapshot.snapshotSha256);
  assert.equal(message.seatId, '2');
  const row = { ...message, signature: '0x' + '11'.repeat(65) };
  assert.equal(admissionApi.validateAdmissionRoster([row]), true);
  assert.equal(admissionApi.validateAdmissionRoster([row, { ...row, participantId: 'p-8', seatId: '3' }]), true);
  assert.equal(admissionApi.validateAdmissionRoster([row, { ...row, participantId: 'p-7', seatId: '3' }]), false);
  assert.equal(admissionApi.validateAdmissionRoster([row, { ...row, participantId: 'p-8', seatId: '2' }]), false);
  assert.equal(admissionApi.validateAdmissionRoster([row, { ...row, participantId: 'p-8', seatId: '3', artifactCommitment: 'ff'.repeat(32) }]), true);
});

test('signed admission authorization binds the snapshot and rejects a recomputed unsigned identity change', async () => {
  const account = privateKeyToAccount('0x' + '00'.repeat(31) + '01');
  const signedRecords = { ...records, governedAccount: account.address };
  const signedResolution = { ...resolution, resolvedAddress: account.address, records: signedRecords };
  const signedDraft = { ...draft, governedAccount: account.address };
  const snapshot = await snapshotApi.createIdentitySnapshot(signedDraft, signedResolution);
  const message = await admissionApi.createAdmissionMessage(snapshot, 'competition-1', 'match-4', '2');
  const signature = await account.signMessage({ message: admissionApi.admissionSigningText(message) });
  const admission = { ...message, signature };
  const client = {
    getChainId: async () => 11155111,
    verifyMessage: async ({ address, message: text, signature: sig }) =>
      (await recoverMessageAddress({ message: text, signature: sig })).toLowerCase() === address.toLowerCase(),
  };
  assert.equal(await admissionApi.verifyAdmissionAuthorization(client, admission, snapshot), true);
  const changedBody = structuredClone(snapshot);
  changedBody.participantId = 'attacker';
  changedBody.ens.records.participant = 'attacker';
  changedBody.recordComparison.participantMatches = true;
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(snapshotApi.canonicalJson(
    Object.fromEntries(Object.entries(changedBody).filter(([key]) => key !== 'snapshotSha256')))));
  changedBody.snapshotSha256 = [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
  assert.equal(await snapshotApi.verifyIdentitySnapshot(changedBody), true, 'a recomputed digest is self-consistent, not authenticated');
  assert.equal(await admissionApi.verifyAdmissionAuthorization(client, admission, changedBody), false);
  assert.equal(await admissionApi.verifyAdmissionAuthorization({ ...client, getChainId: async () => 1 }, admission, snapshot), false);
});

test('admission v2 requires controller and Governed Account signatures plus ENSv2 authority', async () => {
  const controller = privateKeyToAccount('0x' + '00'.repeat(31) + '03');
  const governed = privateKeyToAccount('0x' + '00'.repeat(31) + '04');
  const ownedRecords = { ...records, governedAccount: governed.address };
  const ownedResolution = { ...resolution, resolvedAddress: governed.address, records: ownedRecords };
  const ownedDraft = { ...draft, governedAccount: governed.address };
  const snapshot = await snapshotApi.createIdentitySnapshot(ownedDraft, ownedResolution);
  const challenge = {
    competitionId: 'competition-1', matchId: 'match-4', participantId: 'p-7', seatId: '2',
    admissionNonce: '0x' + 'ab'.repeat(32), expiresAtUnixSeconds: 2_000_000_000,
    authorizedEnsController: controller.address,
  };
  const message = admissionV2Api.createAdmissionMessageV2(snapshot, challenge);
  const signingText = admissionV2Api.admissionSigningTextV2(message);
  const proof = {
    ...message,
    ensControllerSignature: await controller.signMessage({ message: signingText }),
    governedAccountSignature: await governed.signMessage({ message: signingText }),
  };
  const client = {
    getChainId: async () => 11155111,
    verifyMessage: async ({ address, message: text, signature }) =>
      (await recoverMessageAddress({ message: text, signature })).toLowerCase() === address.toLowerCase(),
  };
  const authorityCalls = [];
  const ensReader = { isAuthorizedController: async (input) => { authorityCalls.push(input); return true; } };
  const consumed = new Set();
  const replayGuard = { consume: async (scope, nonce) => {
    const key = scope + '/' + nonce;
    if (consumed.has(key)) return false;
    consumed.add(key);
    return true;
  } };
  const context = { participantId: 'p-7', competitionId: 'competition-1', matchId: 'match-4', seatId: '2' };
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2(client, proof, snapshot, context, 1_900_000_000, ensReader, replayGuard, { client, verify: client.verifyMessage }), true);
  assert.equal(authorityCalls[0].normalizedName, 'agent.eth');
  assert.equal(authorityCalls[0].requiredTextKeys.length, 5);
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2(client, proof, snapshot, context, 1_900_000_000, ensReader, replayGuard, { client, verify: client.verifyMessage }), false, 'consumed nonce cannot be reused');
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2(client, proof, snapshot, { ...context, competitionId: 'other' }, 1_900_000_000, ensReader, replayGuard, { client, verify: client.verifyMessage }), false);
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2({ ...client, getChainId: async () => 1 }, proof, snapshot, context, 1_900_000_000, ensReader, replayGuard, { client, verify: client.verifyMessage }), false);
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2(client, { ...proof, expiresAtUnixSeconds: 1_800_000_000 }, snapshot, context, 1_900_000_000, ensReader, replayGuard, { client, verify: client.verifyMessage }), false);
});

test('admission v2 rejects invalid signatures, unauthorized ENS controllers, wrong accounts, and post-capture record changes', async () => {
  const controller = privateKeyToAccount('0x' + '00'.repeat(31) + '05');
  const governed = privateKeyToAccount('0x' + '00'.repeat(31) + '06');
  const ownedRecords = { ...records, governedAccount: governed.address };
  const ownedResolution = { ...resolution, resolvedAddress: governed.address, records: ownedRecords };
  const snapshot = await snapshotApi.createIdentitySnapshot({ ...draft, governedAccount: governed.address }, ownedResolution);
  const challenge = {
    competitionId: 'competition-1', matchId: 'match-4', participantId: 'p-7', seatId: '2',
    admissionNonce: '0x' + 'bc'.repeat(32), expiresAtUnixSeconds: 2_000_000_000,
    authorizedEnsController: controller.address,
  };
  const message = admissionV2Api.createAdmissionMessageV2(snapshot, challenge);
  const text = admissionV2Api.admissionSigningTextV2(message);
  const proof = { ...message, ensControllerSignature: await controller.signMessage({ message: text }),
    governedAccountSignature: await governed.signMessage({ message: text }) };
  const client = { getChainId: async () => 11155111, verifyMessage: async ({ address, message, signature }) =>
    (await recoverMessageAddress({ message, signature })).toLowerCase() === address.toLowerCase() };
  const neverReplay = { consume: async () => true };
  const context = { participantId: 'p-7', competitionId: 'competition-1', matchId: 'match-4', seatId: '2' };
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2(client, { ...proof, ensControllerSignature: '0x1234' }, snapshot, context, 1_900_000_000, { isAuthorizedController: async () => true }, neverReplay, { client, verify: client.verifyMessage }), false);
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2(client, proof, snapshot, context, 1_900_000_000, { isAuthorizedController: async () => false }, neverReplay, { client, verify: client.verifyMessage }), false);
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2(client, { ...proof, governedAccount: '0x0000000000000000000000000000000000000008' }, snapshot, context, 1_900_000_000, { isAuthorizedController: async () => true }, neverReplay, { client, verify: client.verifyMessage }), false);

  const changed = structuredClone(snapshot);
  changed.ens.records.artifactVersion = 'v4';
  changed.recordComparison.artifactVersionMatches = false;
  const body = Object.fromEntries(Object.entries(changed).filter(([key]) => key !== 'snapshotSha256'));
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(snapshotApi.canonicalJson(body)));
  changed.snapshotSha256 = [...new Uint8Array(digest)].map((byte) => byte.toString(16).padStart(2, '0')).join('');
  assert.equal(await snapshotApi.verifyIdentitySnapshot(changed), true, 'the recomputed digest is internally consistent');
  assert.equal(await admissionV2Api.verifyAdmissionAuthorizationV2(client, proof, changed, context, 1_900_000_000, { isAuthorizedController: async () => true }, neverReplay, { client, verify: client.verifyMessage }), false);
});

test('admission v2 roster detects Seat conflicts but permits shared artifacts across participants', () => {
  const row = { schemaVersion: 'agentcapital.identity-admission.v2', competitionId: 'c', matchId: 'm', participantId: 'p1', seatId: '1',
    network: 'sepolia', ensChainId: 11155111, accountChainId: 31337, governedAccount: '0x' + '11'.repeat(20), agentName: 'a.utopia.eth' };
  const other = { ...row, participantId: 'p2', seatId: '2', agentName: 'b.utopia.eth', governedAccount: '0x' + '22'.repeat(20) };
  assert.equal(admissionV2Api.validateAdmissionRosterV2([row, other]), true);
  assert.equal(admissionV2Api.validateAdmissionRosterV2([row, { ...row, participantId: 'p2', seatId: '1' }]), false);
});

test('RPC chain binding rejects a provider on the wrong network', () => {
  assert.equal(ensApi.assertSupportedRpcChain('sepolia', 11155111), 11155111);
  assert.throws(() => ensApi.assertSupportedRpcChain('sepolia', 1), /RPC network mismatch/);
});

test('canonical JSON sorts object keys and preserves array order', () => {
  assert.equal(snapshotApi.canonicalJson({ z: 1, a: [2, 1] }), '{"a":[2,1],"z":1}');
});
