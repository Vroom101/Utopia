import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { keccak256, parseTransaction, recoverAddress, recoverTransactionAddress, stringToHex } from 'viem';
import type { Address, Hex } from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { authorizationHashes, signPreparedOuter, type EngineAuthorization } from './canonical-authorization.js';

const fixture = JSON.parse(readFileSync(new URL('../../../evidence/particlecs/canonical-local/canonical-authorization-vectors.json', import.meta.url), 'utf8'),
  (key, value) => ['signerEpoch','amountSpecified','minOut','expectedPrevQty','expectedPrevMgc','expectedAmountIn','expectedAmountOut','deadlineBlock','ordinal'].includes(key)
    && typeof value === 'string' ? BigInt(value) : value) as {
      adapter: Address; chainId: number; signer: Address;
      vectors: Array<{ authorization: EngineAuthorization; signature: Hex; hashes: ReturnType<typeof authorizationHashes> }>;
    };

test('four observed operations reproduce canonical signatures and nested digests', async () => {
  assert.equal(fixture.vectors.length,4);
  for (const v of fixture.vectors) {
    const h = authorizationHashes(fixture.chainId, fixture.adapter, v.authorization);
    assert.deepEqual(h, v.hashes);
    assert.equal(await recoverAddress({hash:h.digest, signature:v.signature}), fixture.signer);
  }
});

function leaves(value: Record<string,unknown>, prefix: string[] = []): string[][] {
  return Object.entries(value).flatMap(([key,x]) => typeof x === 'object' && x !== null
    ? leaves(x as Record<string,unknown>, [...prefix,key]) : [[...prefix,key]]);
}

function mutate(auth: EngineAuthorization, field: string[]): EngineAuthorization {
  const copy = structuredClone(auth);
  const parent = field.slice(0,-1).reduce<Record<string,unknown>>((p,key)=>p[key] as Record<string,unknown>, copy as unknown as Record<string,unknown>);
  const key = field.at(-1)!;
  const previous = parent[key];
  parent[key] = typeof previous === 'bigint' ? previous+1n
    : typeof previous === 'number' ? previous+1
    : typeof previous === 'boolean' ? !previous
    : typeof previous === 'string' ? previous.slice(0,-1).toLowerCase()+(previous.endsWith('0')?'1':'0')
    : assert.fail('Unexpected field');
  return copy;
}

test('all 24 signed leaves change authorization; only deadline and epoch preserve request digest', async () => {
  const v = fixture.vectors[0]!;
  const all = leaves(v.authorization as unknown as Record<string,unknown>);
  assert.equal(all.length, 24);
  for (const field of all) {
    const h = authorizationHashes(fixture.chainId, fixture.adapter, mutate(v.authorization, field));
    assert.notEqual(h.digest, v.hashes.digest, field.join('.'));
    assert.notEqual(await recoverAddress({hash:h.digest, signature:v.signature}), fixture.signer, field.join('.'));
    if (['deadlineBlock','signerEpoch'].includes(field.at(-1)!)) assert.equal(h.requestDigest,v.hashes.requestDigest,field.join('.'));
    else assert.notEqual(h.requestDigest,v.hashes.requestDigest,field.join('.'));
  }
});

test('wrong chain and adapter change EIP-712 domain only', () => {
  const v=fixture.vectors[0]!;
  for(const h of [
    authorizationHashes(fixture.chainId+1, fixture.adapter,v.authorization),
    authorizationHashes(fixture.chainId,'0x0000000000000000000000000000000000000001',v.authorization),
  ]) {
    assert.notEqual(h.domainSeparator,v.hashes.domainSeparator);
    assert.equal(h.authorization,v.hashes.authorization);
    assert.notEqual(h.digest,v.hashes.digest);
  }
});

test('outer preparation returns raw bytes and deterministic hash before any broadcast', async () => {
  const snapshot = fixture.vectors[0]!;
  const broadcaster = privateKeyToAccount(keccak256(stringToHex('Utopia public raw-transaction unit test, no funds')));
  const prepare = { authorization:snapshot.authorization, accountCalldata:'0xde0df793' } as const;
  const signed = await signPreparedOuter(prepare,broadcaster,{type:'eip1559',chainId:31337,nonce:4,
    maxPriorityFeePerGas:1n,maxFeePerGas:2n,gas:10_000_000n});
  assert.equal(signed.outerTransactionHash,keccak256(signed.rawTransaction));
  assert.equal(await recoverTransactionAddress({serializedTransaction:signed.rawTransaction}),broadcaster.address);
  const tx = parseTransaction(signed.rawTransaction);
  assert.equal(tx.to?.toLowerCase(),snapshot.authorization.governedAccount.toLowerCase());
  assert.equal(tx.data,prepare.accountCalldata);
  assert.equal(tx.nonce,4);
});
