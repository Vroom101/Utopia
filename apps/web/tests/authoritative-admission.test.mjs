import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { privateKeyToAccount } from 'viem/accounts';
import { recoverMessageAddress, keccak256, stringToHex } from 'viem';
import { namehash, normalize } from 'viem/ens';
import { openAdmissionService, verifyGovernedAccount } from '../server/admission.mjs';
import { createAdmissionHandler } from '../server/admission-http.mjs';
import { admissionSigningTextV2 } from '../src/identity/admission-v2.ts';
import { createIdentitySnapshot } from '../src/identity/snapshot.ts';
import { readEnsAuthority } from '../src/identity/ens-authority.ts';
import { readContractOverlay, readContractReport, readIdentityRoster, readMarketOperations } from '../src/replay/team-evidence.ts';

// Deterministic test wallet, never funded or used on chain.
const controller = privateKeyToAccount('0x' + '12'.repeat(32));
const account = '0x' + '22'.repeat(20);
const registry = '0x' + '33'.repeat(20);
const resolver = '0x' + '44'.repeat(20);
const blockHash = '0x' + 'ab'.repeat(32);
const signed = async (input) => (await recoverMessageAddress(input)).toLowerCase() === input.address.toLowerCase();
const accountFor = (participant) => participant === 'p1' ? account : '0x' + keccak256(stringToHex(participant)).slice(-40);
const session = (participantId, matchId, seatId = '0') => ({
  participantId, competitionId: 'exhibition-test', matchId, seatId, agentId: participantId,
  ensChainId: 11155111, accountChainId: 11155111, governedAccount: accountFor(participantId),
});

async function snapshot(participantId = 'p1') {
  const agentName = participantId === 'p1' ? 'idle.utopia.eth' : normalize(participantId + '.utopia.eth');
  const governedAccount = accountFor(participantId);
  const draft = {
    participantId, agentName, governedAccount, submittedArtifactCommitment: 'ff'.repeat(32),
    submittedArtifactVersion: 'v1', network: 'sepolia',
  };
  return createIdentitySnapshot(draft, {
    network: 'sepolia', chainId: 11155111, blockNumber: '123', blockHash, rpcEndpoint: 'https://rpc.example',
    normalizedName: agentName, resolvedAddress: null, primaryNameForResolvedAddress: null,
    records: { participant: participantId, governedAccount, artifactCommitment: 'ff'.repeat(32),
      artifactVersion: 'v1', competitionHistory: null },
    source: 'ENS_UNIVERSAL_RESOLVER_V2_VIEM', viemVersion: '2.35.0',
  });
}

async function issue(service, context) {
  const identity = await snapshot(context.participantId);
  const response = await service.issue(context, { snapshot: identity, controller: controller.address });
  assert.equal(response.status, 'CHALLENGE_ISSUED');
  return {
    snapshot: identity, proof: { ...response.message,
      ensControllerSignature: await controller.signMessage({ message: admissionSigningTextV2(response.message) }),
      governedAccountSignature: '0x1234',
    },
  };
}

test('admission limits, durable replay prevention and Seat conflicts survive reopening SQLite', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'utopia-admission-'));
  const file = join(dir, 'admission.db');
  const options = {
    clientForChain: () => ({ getChainId: async () => 11155111, verifyMessage: signed }),
    approvedRegistries: { 11155111: [registry] },
    readAuthority: async () => ({ current: { registry }, historical: { registry } }),
    verifyAccount: async (_client, { signature }) => signature === '0x1234',
  };
  const service = openAdmissionService(file, options);
  const second = openAdmissionService(file, options);
  try {
    const first = session('p1', 'm1');
    const candidate = await issue(service, first);
    const raced = await Promise.all([service.admit(first, candidate), second.admit(first, candidate)]);
    assert.equal(raced.filter(({ status }) => status === 'ADMITTED').length, 1);
    const shared = session('p2', 'm1', '1');
    assert.equal((await service.admit(shared, await issue(service, shared))).status, 'ADMITTED');
    const conflict = session('p3', 'm1');
    assert.equal((await service.admit(conflict, await issue(service, conflict))).reason, 'SEAT_OR_PARTICIPANT_CONFLICT');
    const contexts = ['m2', 'm3', 'm4'].map((match) => session('p1', match));
    const requests = await Promise.all(contexts.map((context) => issue(service, context)));
    const results = await Promise.all(contexts.map((context, index) =>
      (index % 2 ? service : second).admit(context, requests[index])));
    assert.equal(results.filter(({ status }) => status === 'ADMITTED').length, 2);
    assert.equal(results.filter(({ reason }) => reason === 'SUBMISSION_LIMIT').length, 1);

    const complete = openAdmissionService(file, options);
    try {
      assert.equal((await complete.admit(first, candidate)).reason, 'CHALLENGE_EXPIRED_OR_USED');
      for (let index = 2; index < 6; index++) {
        const context = session('extra-' + index, 'm1', String(index));
        assert.equal((await complete.admit(context, await issue(complete, context))).status, 'ADMITTED');
      }
      const { seats } = complete.exportRoster('exhibition-test', 'm1');
      assert.equal(seats[0].snapshotSha256, '0x' + candidate.snapshot.snapshotSha256);
      assert.equal(seats[0].namehash, namehash('idle.utopia.eth'));
      assert.deepEqual(seats.map(({ seatIndex }) => seatIndex), ['0','1','2','3','4','5']);
    } finally { complete.close(); }
  } finally {
    second.close();
    service.close();
    await rm(dir, { recursive: true, force: true });
  }
});

test('admission rejects changed context, bad signatures, ownership failure and expired challenges', async () => {
  let now = 2_000_000_000;
  let mode = 'ok';
  const service = openAdmissionService(':memory:', {
    clock: () => now, approvedRegistries: { 11155111: [registry] },
    clientForChain: () => ({
      getChainId: async () => {
        if (mode === 'offline') throw new Error('RPC unavailable');
        return mode === 'chain' ? 1 : 11155111;
      },
      verifyMessage: signed,
    }),
    readAuthority: async () => mode === 'authority' ? null : { current: { registry } },
    verifyAccount: async () => mode !== 'unsupported',
  });
  try {
    const context = session('p1', 'm1');
    const request = await issue(service, context);
    assert.equal((await service.admit({ ...context, competitionId: 'other' }, request)).reason, 'CHALLENGE_CONTEXT_MISMATCH');
    assert.equal((await service.admit(context, { ...request, proof: { ...request.proof, artifactVersion: 'v2' } })).reason, 'CHALLENGE_CONTEXT_MISMATCH');
    assert.equal((await service.admit(context, { ...request, proof: { ...request.proof, ensControllerSignature: '0x1234' } })).reason, 'INVALID_CONTROLLER_SIGNATURE');
    for (const [value, reason] of Object.entries({
      chain: 'INVALID_PROOF', offline: 'NETWORK_UNAVAILABLE', authority: 'ENS_CONTROLLER_UNAUTHORIZED',
      unsupported: 'ACCOUNT_AUTHORIZATION_INVALID_OR_UNSUPPORTED',
    })) {
      mode = value;
      assert.equal((await service.admit(context, request)).reason, reason);
    }
    now += 301;
    assert.equal((await service.admit(context, request)).reason, 'CHALLENGE_EXPIRED_OR_USED');
  } finally { service.close(); }
});

test('ENS authority reads token ownership, delegated roles, expiry and records at both blocks', async () => {
  const identity = await snapshot();
  let mode = 'owner';
  const owner = controller.address;
  const other = '0x' + '88'.repeat(20);
  const client = {
    getChainId: async () => 11155111,
    getBlock: async ({ blockNumber }) => ({ number: blockNumber ?? 124n, hash: blockHash, timestamp: 100n }),
    getEnsResolver: async () => resolver,
    getEnsAddress: async () => null,
    getEnsText: async ({ key, blockNumber }) => mode === 'changed' && blockNumber === 124n
      ? null : identity.ens.records[key.split('.')[1]],
    readContract: async ({ functionName }) => {
      const actualOwner = mode === 'owner' || mode === 'changed' ? owner : other;
      switch (functionName) {
        case 'findParentRegistry': return registry;
        case 'getState': {
          const canonical = BigInt(keccak256(stringToHex('idle'))) & ~0xffffffffn;
          return { status: 2, expiry: mode === 'expired' ? 100n : 999n, latestOwner: actualOwner, tokenId: canonical | 2n, resource: canonical | 1n };
        }
        case 'getResolver': return resolver;
        case 'ownerOf': return actualOwner;
        case 'roles': return mode === 'delegated' ? 1n << 24n : 0n;
      }
    },
  };
  assert.ok(await readEnsAuthority(client, identity, owner));
  mode = 'delegated';
  assert.ok(await readEnsAuthority(client, identity, owner));
  for (const value of ['unauthorized', 'expired', 'changed']) {
    mode = value;
    assert.equal(await readEnsAuthority(client, identity, owner), null);
  }
});

test('deployed Account needs ERC-1271 magic value and the HTTP handler needs a session', async () => {
  const input = { address: account, message: 'test only', signature: '0x1234' };
  assert.equal(await verifyGovernedAccount({ getCode: async () => '0x' }, input), false);
  assert.equal(await verifyGovernedAccount({ getCode: async () => '0x01', readContract: async () => '0xffffffff' }, input), false);
  assert.equal(await verifyGovernedAccount({ getCode: async () => '0x01', readContract: async () => '0x1626ba7e' }, input), true);
  const origin = 'https://utopia.example';
  const handle = createAdmissionHandler({}, { authenticate: async () => null, origin });
  const req = new Request(origin + '/api/admission/challenge', {
    method: 'POST', headers: { origin, 'Content-Type': 'application/json' }, body: '{}',
  });
  assert.equal((await handle(req)).status, 401);
});

test('UTOPIA ENS vectors normalize before applying ENSIP-1 namehash', () => {
  assert.equal(normalize('Idle.UTOPIA.eth'), 'idle.utopia.eth');
  assert.equal(namehash('eth'), '0x93cdeb708b7545dc668eb9280176169d1c33cfd8ed6f04690a0bcc88a93fc4ae');
  assert.equal(namehash(normalize('Idle.UTOPIA.eth')), namehash('idle.utopia.eth'));
});

test('spectator sidecars bind Seat rows and reject unrelated report or operation identifiers', () => {
  const word = (pair) => '0x' + pair.repeat(32);
  const digest = word('ab');
  const ensName = 'idle.utopia.eth';
  const replay = { matchManifest: { seats: [{ seatId: '0', participantId: '1', artifactSha256: digest.slice(2) }] } };
  const roster = { format: 'utopia-identity-roster/v1', seats: [{
    seatIndex: '0', participantId: '1', agentId: 'fixture', ensName, namehash: namehash(ensName),
    governedAccount: account, accountChainId: '11155111', artifactSha256: digest, snapshotSha256: digest,
  }] };
  assert.equal(readIdentityRoster(roster, replay)[0].ensName, ensName);
  assert.throws(() => readIdentityRoster({ ...roster, seats: [{ ...roster.seats[0], artifactSha256: word('bc') }] }, replay), /roster mismatch/);
  const anchors = { bundleSha256: digest, attemptId: word('bc'), bindingDigest: word('cd') };
  const txHash = word('de');
  const overlay = readContractOverlay({ ...anchors, chainId: '31337', completionTxHash: txHash, turns: [{ turn: '1', txHashes: [txHash] }] });
  const operation = { kind: 'SWAP', turn: '1', ordinal: '1', txHash, logicalKey: word('ef'), payloadCommitment: word('ff') };
  assert.equal(readMarketOperations([operation], overlay)[0].logicalKey, operation.logicalKey);
  assert.throws(() => readMarketOperations([{ ...operation, txHash: word('dc') }], overlay), /Turn references/);
  assert.throws(() => readContractReport({ format: 'utopia-contract-verification-report/v1', anchors: { ...anchors, attemptId: digest } }, overlay), /incompatible anchors/);
});
