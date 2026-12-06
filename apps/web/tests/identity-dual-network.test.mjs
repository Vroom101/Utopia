import assert from 'node:assert/strict';
import { test } from 'node:test';
import { privateKeyToAccount } from 'viem/accounts';
import { keccak256, recoverMessageAddress, stringToHex } from 'viem';
import { createIdentitySnapshot } from '../src/identity/snapshot.ts';
import { createAdmissionMessageV2, admissionSigningTextV2, verifyAdmissionAuthorizationV2, validateAdmissionRosterV2 } from '../src/identity/admission-v2.ts';
import { readEnsAuthority } from '../src/identity/ens-authority.ts';

const controller = privateKeyToAccount('0x' + '13'.repeat(32));
const account = '0x' + '22'.repeat(20);
const registry = '0x' + '33'.repeat(20);
const resolver = '0x' + '44'.repeat(20);
const hash = '0x' + 'ab'.repeat(32);
const canonical = BigInt(keccak256(stringToHex('idle'))) & ~0xffffffffn;
async function identity(accountChainId = 31337, network = 'mainnet') {
  const draft = { participantId: 'p', agentName: 'idle.utopia.eth', governedAccount: account, accountChainId,
    submittedArtifactCommitment: 'ff'.repeat(32), submittedArtifactVersion: 'v1', network };
  return createIdentitySnapshot(draft, {
    network, chainId: network === 'mainnet' ? 1 : 11155111, blockNumber: '123', blockHash: hash,
    rpcEndpoint: 'https://rpc.example', normalizedName: draft.agentName, resolvedAddress: null,
    primaryNameForResolvedAddress: null, records: { participant: 'p', governedAccount: account,
      artifactCommitment: draft.submittedArtifactCommitment, artifactVersion: 'v1', competitionHistory: null },
    source: 'ENS_UNIVERSAL_RESOLVER_V2_VIEM', viemVersion: '2.35.0',
  });
}

test('ENS and Account networks are independently signed and authenticated; missing Account ABI fails closed', async () => {
  const snapshot = await identity();
  const context = { participantId: 'p', competitionId: 'c', matchId: 'm', seatId: '0', ensChainId: 1, accountChainId: 31337 };
  const message = createAdmissionMessageV2(snapshot, { ...context, accountChainId: 31337,
    admissionNonce: '0x' + '12'.repeat(32), expiresAtUnixSeconds: 2000000000, authorizedEnsController: controller.address });
  assert.equal(message.ensChainId, 1); assert.equal(message.accountChainId, 31337);
  const proof = { ...message, ensControllerSignature: await controller.signMessage({ message: admissionSigningTextV2(message) }), governedAccountSignature: '0x1234' };
  const ensClient = { getChainId: async () => 1, verifyMessage: async input => (await recoverMessageAddress(input)).toLowerCase() === input.address.toLowerCase() };
  const reader = { isAuthorizedController: async () => true }, guard = { consume: async () => true };
  const calls = [];
  const accountAuthorization = { client: { getChainId: async () => 31337 }, verify: async input => { calls.push(input); return true; } };
  assert.equal(await verifyAdmissionAuthorizationV2(ensClient, proof, snapshot, context, 1900000000, reader, guard, accountAuthorization), true);
  assert.equal(calls[0].chainId, 31337);
  assert.equal(await verifyAdmissionAuthorizationV2(ensClient, proof, snapshot, context, 1900000000, reader, guard), false);
  assert.equal(await verifyAdmissionAuthorizationV2(ensClient, proof, snapshot, context, 1900000000, reader, guard,
    { ...accountAuthorization, client: { getChainId: async () => 11155111 } }), false);
  assert.equal(await verifyAdmissionAuthorizationV2(ensClient, { ...proof, accountChainId: 11155111 }, snapshot, context, 1900000000, reader, guard, accountAuthorization), false);
  assert.throws(() => createAdmissionMessageV2(snapshot, { ...message, accountChainId: 11155111 }), /Account chain/);
});

test('ENS roles use the current permission resource and token regeneration does not invent lost authority', async () => {
  const snapshot = await identity(11155111, 'sepolia');
  let mode = 'owner';
  const other = '0x' + '88'.repeat(20), resources = [];
  const client = {
    getChainId: async () => 11155111,
    getBlock: async ({ blockNumber }) => ({ number: blockNumber ?? 124n, hash, timestamp: 100n }),
    getEnsResolver: async () => resolver, getEnsAddress: async () => null,
    getEnsText: async ({ key }) => snapshot.ens.records[key.split('.')[1]],
    readContract: async ({ functionName, args, blockNumber }) => {
      const owner = mode === 'owner' || mode === 'regenerated' ? controller.address : other;
      if (functionName === 'findParentRegistry') return registry;
      if (functionName === 'getResolver') return resolver;
      if (functionName === 'getState') return { status: 2, expiry: mode === 'expired' ? 100n : 999n, latestOwner: owner,
        tokenId: canonical | (blockNumber === 124n ? 10n : 8n), resource: mode === 'wrong-resource' ? 5n : canonical | 2n };
      if (functionName === 'ownerOf') return owner;
      if (functionName === 'roles') {
        resources.push(args[0]);
        assert.equal(args[0], canonical | 2n, 'never query permission by mutable token ID');
        return mode === 'delegated' || mode === 'revoked' && blockNumber === 123n ? 1n << 24n : 0n;
      }
    },
  };
  assert.ok(await readEnsAuthority(client, snapshot, controller.address));
  mode = 'delegated'; assert.ok(await readEnsAuthority(client, snapshot, controller.address)); assert.equal(resources.length, 2);
  mode = 'regenerated'; assert.ok(await readEnsAuthority(client, snapshot, controller.address));
  for (const value of ['unauthorized', 'wrong-resource', 'expired', 'revoked']) {
    mode = value; assert.equal(await readEnsAuthority(client, snapshot, controller.address), null, value);
  }
});

test('roster uniqueness includes normalized ENS and chain-qualified Accounts', () => {
  const base = { schemaVersion: 'agentcapital.identity-admission.v2', participantId: 'p1', competitionId: 'c', matchId: 'm', seatId: '0',
    network: 'sepolia', ensChainId: 11155111, accountChainId: 31337, governedAccount: account, agentName: 'idle.utopia.eth' };
  const second = { ...base, participantId: 'p2', seatId: '1', agentName: 'holder.utopia.eth', governedAccount: '0x' + '55'.repeat(20) };
  assert.equal(validateAdmissionRosterV2([base, second]), true);
  assert.equal(validateAdmissionRosterV2([base, { ...second, agentName: 'IDLE.utopia.eth' }]), false);
  assert.equal(validateAdmissionRosterV2([base, { ...second, governedAccount: account }]), false);
  assert.equal(validateAdmissionRosterV2([base, { ...second, governedAccount: account, accountChainId: 11155111 }]), true);
});
