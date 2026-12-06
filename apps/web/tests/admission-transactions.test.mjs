import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Worker } from 'node:worker_threads';
import { DatabaseSync } from 'node:sqlite';
import { recoverMessageAddress, keccak256, stringToHex } from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { createIdentitySnapshot } from '../src/identity/snapshot.ts';
import { admissionSigningTextV2 } from '../src/identity/admission-v2.ts';
import { openAdmissionService } from '../server/admission.mjs';
import { startAdmissionServer } from '../server/admission-server.mjs';

const controller = privateKeyToAccount('0x' + '12'.repeat(32));
const registry = '0x' + '33'.repeat(20), blockHash = '0x' + 'ab'.repeat(32);
const addressFor = id => '0x' + keccak256(stringToHex(id)).slice(-40);
const context = (participantId, matchId = 'match', seatId = '0', extra = {}) => ({
  participantId, competitionId: 'test-competition', matchId, seatId, agentId: participantId,
  ensChainId: 11155111, accountChainId: 11155111, governedAccount: addressFor(participantId),
  ...extra,
});
const options = (extra = {}) => ({
  clientForChain: chainId => ({ getChainId: async () => chainId,
    verifyMessage: async input => (await recoverMessageAddress(input)).toLowerCase() === input.address.toLowerCase() }),
  approvedRegistries: { 1: [registry], 11155111: [registry] },
  readAuthority: async () => ({ current: { registry } }), verifyAccount: async () => true,
  ...extra,
});
async function identity(c, name = c.participantId + '.utopia.eth') {
  const network = c.ensChainId === 1 ? 'mainnet' : 'sepolia';
  const records = { participant: c.participantId, governedAccount: c.governedAccount,
    artifactCommitment: 'ff'.repeat(32), artifactVersion: 'v1', competitionHistory: null };
  return createIdentitySnapshot({ participantId: c.participantId, agentName: name,
    governedAccount: c.governedAccount, accountChainId: c.accountChainId,
    submittedArtifactCommitment: records.artifactCommitment, submittedArtifactVersion: 'v1', network }, {
    network, chainId: c.ensChainId, blockNumber: '123', blockHash, rpcEndpoint: 'https://rpc.example',
    normalizedName: name, resolvedAddress: null, primaryNameForResolvedAddress: null, records,
    source: 'ENS_UNIVERSAL_RESOLVER_V2_VIEM', viemVersion: '2.35.0',
  });
}
async function candidate(service, c, name) {
  const snapshot = await identity(c, name);
  const result = await service.issue(c, { snapshot, controller: controller.address });
  assert.equal(result.status, 'CHALLENGE_ISSUED', JSON.stringify(result));
  return { snapshot, proof: { ...result.message,
    ensControllerSignature: await controller.signMessage({ message: admissionSigningTextV2(result.message) }),
    governedAccountSignature: '0x1234' } };
}
async function workspace(work) {
  const directory = await mkdtemp(join(tmpdir(), 'utopia-transaction-'));
  try { await work(join(directory, 'admission.db')); }
  finally { await rm(directory, { recursive: true, force: true }); }
}
async function race(filename, requests) {
  const workers = requests.map(([c, request]) => new Worker(new URL('./helpers/admission-worker.mjs', import.meta.url), {
    workerData: { filename, context: c, candidate: request, registry },
  }));
  try {
    await Promise.all(workers.map(worker => new Promise((resolve, reject) => {
      worker.once('error', reject);
      worker.once('message', message => message.ready ? resolve() : reject(new Error(JSON.stringify(message))));
    })));
    const results = workers.map(worker => new Promise((resolve, reject) => {
      worker.once('error', reject);
      worker.once('message', message => message.error ? reject(new Error(message.error)) : resolve(message.result));
    }));
    workers.forEach(worker => worker.postMessage('go'));
    return await Promise.all(results);
  } finally { await Promise.all(workers.map(worker => worker.terminate())); }
}

test('rejected transactional assignment releases the lock and remains safe across database reopening', async () => workspace(async filename => {
  const service = openAdmissionService(filename, options());
  const first = context('one');
  assert.equal((await service.admit(first, await candidate(service, first))).status, 'ADMITTED');
  const duplicate = context('two', 'match', '1', { governedAccount: first.governedAccount });
  const rejectedCandidate = await candidate(service, duplicate);
  assert.equal((await service.admit(duplicate, rejectedCandidate)).reason, 'GOVERNED_ACCOUNT_CONFLICT');
  // A rejection must roll back consumed=1 and leave the other connection writable.
  const check = new DatabaseSync(filename);
  assert.equal(check.prepare('SELECT consumed FROM challenges WHERE nonce = ?').get(rejectedCandidate.proof.admissionNonce).consumed, 0);
  check.close(); service.close();
  const reopened = openAdmissionService(filename, options());
  try {
    const valid = context('three', 'match', '2');
    assert.equal((await reopened.admit(valid, await candidate(reopened, valid))).status, 'ADMITTED');
  } finally { reopened.close(); }
}));

test('SQL write failure preserves its original error and rolls back nonce and all partial writes', async () => workspace(async filename => {
  const service = openAdmissionService(filename, options());
  const c = context('write-failure'), request = await candidate(service, c);
  const control = new DatabaseSync(filename);
  control.exec("CREATE TRIGGER fail_admission BEFORE INSERT ON submissions BEGIN SELECT RAISE(ABORT, 'forced admission write failure'); END;");
  try {
    await assert.rejects(service.admit(c, request), /forced admission write failure/);
    assert.equal(control.prepare('SELECT COUNT(*) AS count FROM submissions').get().count, 0);
    assert.equal(control.prepare('SELECT consumed FROM challenges WHERE nonce = ?').get(request.proof.admissionNonce).consumed, 0);
    control.exec('DROP TRIGGER fail_admission');
    assert.equal((await service.admit(c, request)).status, 'ADMITTED');
  } finally { control.close(); service.close(); }
}));

test('separate worker connections atomically consume a nonce once', async () => workspace(async filename => {
  const service = openAdmissionService(filename, options()), c = context('nonce-race');
  const request = await candidate(service, c); service.close();
  const results = await race(filename, [[c, request], [c, request]]);
  assert.equal(results.filter(r => r.status === 'ADMITTED').length, 1);
  assert.equal(results.filter(r => r.reason === 'CHALLENGE_EXPIRED_OR_USED').length, 1);
}));

test('separate worker connections enforce the durable three-submission participant limit', async () => workspace(async filename => {
  const service = openAdmissionService(filename, options());
  for (const match of ['first', 'second']) {
    const c = context('limit', match);
    assert.equal((await service.admit(c, await candidate(service, c))).status, 'ADMITTED');
  }
  const a = context('limit', 'third'), b = context('limit', 'fourth');
  const requests = [[a, await candidate(service, a)], [b, await candidate(service, b)]];
  service.close();
  const results = await race(filename, requests);
  assert.equal(results.filter(r => r.status === 'ADMITTED').length, 1);
  assert.equal(results.filter(r => r.reason === 'SUBMISSION_LIMIT').length, 1);
  const db = new DatabaseSync(filename);
  assert.equal(db.prepare('SELECT COUNT(*) AS count FROM submissions WHERE participant = ?').get('limit').count, 3); db.close();
}));

for (const duplicate of ['account', 'ens']) test(`concurrent duplicate ${duplicate} cannot occupy multiple Seats`, async () => workspace(async filename => {
  const service = openAdmissionService(filename, options()), first = context('alice'), second = context('bob', 'match', '1',
    duplicate === 'account' ? { governedAccount: first.governedAccount } : {});
  const a = await candidate(service, first, duplicate === 'ens' ? 'shared.utopia.eth' : undefined);
  const b = await candidate(service, second, duplicate === 'ens' ? 'shared.utopia.eth' : undefined);
  service.close();
  const results = await race(filename, [[first, a], [second, b]]);
  assert.equal(results.filter(r => r.status === 'ADMITTED').length, 1);
  assert.equal(results.filter(r => r.reason === (duplicate === 'account' ? 'GOVERNED_ACCOUNT_CONFLICT' : 'ENS_IDENTITY_CONFLICT')).length, 1);
}));

test('chain-qualified identities permit the same Account address on different allowed execution networks', async () => {
  const service = openAdmissionService(':memory:', options());
  try {
    const a = context('sepolia'), b = context('anvil', 'match', '1', { governedAccount: a.governedAccount, accountChainId: 31337 });
    assert.equal((await service.admit(a, await candidate(service, a))).status, 'ADMITTED');
    assert.equal((await service.admit(b, await candidate(service, b))).status, 'ADMITTED');
  } finally { service.close(); }
});

test('ENS Mainnet and Anvil Account validation use independent clients and fail closed without Account authorization', async () => {
  const calls = [];
  const service = openAdmissionService(':memory:', options({ verifyAccount: async (client, input) => {
    calls.push(await client.getChainId()); return input.chainId === 31337;
  } }));
  const c = context('dual-network', 'match', '0', { ensChainId: 1, accountChainId: 31337 });
  try { assert.equal((await service.admit(c, await candidate(service, c))).status, 'ADMITTED'); assert.deepEqual(calls, [31337]); }
  finally { service.close(); }
  const { verifyAccount, ...closedOptions } = options();
  const closed = openAdmissionService(':memory:', closedOptions);
  try { assert.equal((await closed.admit(c, await candidate(closed, c))).reason, 'ACCOUNT_AUTHORIZATION_INVALID_OR_UNSUPPORTED'); }
  finally { closed.close(); }
});

test('challenge issuance is bounded across Match assignments and expires durably', async () => {
  let now = 2000000000;
  const service = openAdmissionService(':memory:', options({ clock: () => now }));
  try {
    for (let n = 0; n < 3; n++) await candidate(service, context('bounded', 'match-' + n));
    const c = context('bounded', 'other');
    assert.equal((await service.issue(c, { snapshot: await identity(c), controller: controller.address })).reason, 'OUTSTANDING_CHALLENGE_LIMIT');
    now += 301;
    await candidate(service, c);
  } finally { service.close(); }
});

test('HTTP server requires trusted adapters, authenticates requests and enforces request-size limits', async () => {
  const origin = 'http://127.0.0.1:8000';
  await assert.rejects(startAdmissionServer({ filename: ':memory:', origin, ...options() }), /trusted participant/);
  const running = await startAdmissionServer({ filename: ':memory:', origin, port: 0, ...options(), authenticate: async () => null });
  try {
    const headers = { Origin: origin, 'Content-Type': 'application/json' };
    const response = await fetch(running.url + '/api/admission/challenge', { method: 'POST', headers, body: '{}' });
    assert.equal(response.status, 401);
    const oversized = await fetch(running.url + '/api/admission/challenge', { method: 'POST', headers, body: ' '.repeat(97 * 1024) });
    assert.equal(oversized.status, 413);
  } finally { await running.close(); }
});

test('challenge issuance rate is durable across database reopening', async () => workspace(async filename => {
  let now = 2000000000;
  const c = context('rate');
  const settings = options({ clock: () => now, challengeTtlSeconds: 1, challengeRateLimit: 2 });
  let service = openAdmissionService(filename, settings);
  await candidate(service, c); now += 2;
  await candidate(service, c); now += 2;
  service.close(); service = openAdmissionService(filename, settings);
  try {
    assert.equal((await service.issue(c, { snapshot: await identity(c), controller: controller.address })).reason, 'CHALLENGE_RATE_LIMIT');
    now += 60;
    await candidate(service, c);
  } finally { service.close(); }
}));

test('the same ENS name on different ENS networks is a distinct Match identity', async () => {
  const service = openAdmissionService(':memory:', options());
  try {
    const a = context('testnet-name'), b = context('mainnet-name', 'match', '1', { ensChainId: 1 });
    assert.equal((await service.admit(a, await candidate(service, a, 'shared.utopia.eth'))).status, 'ADMITTED');
    assert.equal((await service.admit(b, await candidate(service, b, 'shared.utopia.eth'))).status, 'ADMITTED');
  } finally { service.close(); }
});
