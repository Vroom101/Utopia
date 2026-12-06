import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { keccak256, recoverAddress, stringToHex, toEventSelector, toFunctionSelector } from 'viem';
import type { Abi, AbiFunction, Address } from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { adapterCalldata, authorizationHashes, authorizationTypedData, operationTypes, requestTypes } from './canonical-authorization.js';
import type { CustodianOp, Direction, EngineAuthorization } from './canonical-authorization.js';

const root = new URL('../../../', import.meta.url);
const read = (path: string) => JSON.parse(readFileSync(new URL(path, root), 'utf8'));
const abi: Abi = read('contracts/particlecs/out-u2/GovernedU2MarketAdapter.sol/GovernedU2MarketAdapter.json').abi;
const baseline = read('evidence/particlecs/sprint-six/provisional-eip191-vectors.json').vectors;
const directions = ['buyRaw', 'sellRaw', 'buyPart', 'sellPart'] as const;
const selectors = ['0x749d5dce', '0x7fd54083', '0x79afa135', '0x80348b79'];
const chainId = 31337;
const adapter = baseline[0].adapter as Address;
// Reproducible signing-only test identity. Public seed, never funded or used for any deployment.
const signer = privateKeyToAccount(keccak256(stringToHex('Utopia canonical authorization public vector fixture v1')));
const def = (t: typeof operationTypes | typeof requestTypes, name: keyof (typeof operationTypes & typeof requestTypes)) => {
  const members = (t as Record<string, readonly { name: string; type: string }[]>)[name]!;
  return name + '(' + members.map(({type, name}) => type + ' ' + name).join(',') + ')';
};
const p = def(operationTypes, 'PoolKey'), s = def(operationTypes, 'OperationSwap');
const c = def(operationTypes, 'CustodianOp'), e = def(operationTypes, 'EngineSwapAuthorizationV1');
const preimages = { PoolKey: p, OperationSwap: s+p, CustodianOp: c+s+p, EngineSwapAuthorizationV1: e+c+s+p,
  EngineSwapRequestV1: def(requestTypes, 'EngineSwapRequestV1')+s+p,
  EIP712Domain: 'EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)' };
const typehashes = Object.fromEntries(Object.entries(preimages).map(([k,v])=>[k,keccak256(stringToHex(v))]));
const convertOp = (op: CustodianOp): CustodianOp => ({
  ...op, swap: { ...op.swap, amountSpecified: BigInt(op.swap.amountSpecified), minOut: BigInt(op.swap.minOut) },
  expectedPrevQty: BigInt(op.expectedPrevQty), expectedPrevMgc: BigInt(op.expectedPrevMgc),
  expectedAmountIn: BigInt(op.expectedAmountIn), expectedAmountOut: BigInt(op.expectedAmountOut),
  deadlineBlock: BigInt(op.deadlineBlock), ordinal: BigInt(op.ordinal),
});
const artifact = fileURLToPath(new URL('evidence/particlecs/canonical-local/', root));
mkdirSync(artifact, { recursive: true });
const vectors = [];
for (const [index, direction] of directions.entries()) {
  const fn = abi.find((item) => item.type === 'function' && item.name === direction);
  assert(fn?.type === 'function');
  assert.equal(toFunctionSelector(fn), selectors[index], direction + ' compiled selector');
  const row = baseline[index];
  assert.equal(row.direction, index);
  const op = convertOp(row.op);
  const authorization: EngineAuthorization = { attemptId: row.attemptId, bindingDigest: row.bindingDigest,
    governedAccount: row.account, seat: op.swap.seat, signerEpoch: 1n, op };
  const hashes = authorizationHashes(chainId, adapter, authorization);
  const signature = await signer.signTypedData(authorizationTypedData(chainId, adapter, authorization));
  const recoveredSigner = await recoverAddress({ hash: hashes.digest, signature });
  assert.equal(recoveredSigner, signer.address);
  const calldata = adapterCalldata(abi, direction as Direction, authorization, signature);
  assert.equal(calldata.slice(0,10), selectors[index]);
  const renew = { ...authorization, signerEpoch: 2n, op: { ...op, deadlineBlock: op.deadlineBlock + 1n } };
  const renewalHashes = authorizationHashes(chainId, adapter, renew);
  assert.equal(renewalHashes.requestDigest, hashes.requestDigest);
  assert.notEqual(renewalHashes.digest, hashes.digest);
  vectors.push({direction, selector: selectors[index], historicalInputTransaction: row.transactionHash,
    authorization, hashes, signature, recoveredSigner, calldata,
    solidityInput: calldata.slice(10), renewal: { authorization: renew, hashes: renewalHashes, renewalOf: hashes.digest }});
}
const market = abi.filter((item): item is AbiFunction => item.type === 'function' && directions.includes(item.name as Direction));
const events = abi.filter((item) => item.type === 'event');
const base = vectors[0]!;
function leafPaths(value: object, prefix: string[] = []): string[][] {
  return Object.entries(value).flatMap(([key, val]) => val !== null && typeof val === 'object'
    ? leafPaths(val, [...prefix, key]) : [[...prefix, key]]);
}
const mutatedLeaves = leafPaths(base.authorization).map((path) => {
  const copy = structuredClone(base.authorization);
  const parent = path.slice(0,-1).reduce<Record<string, unknown>>((node, key) => node[key] as Record<string, unknown>,
    copy as unknown as Record<string, unknown>);
  const key = path.at(-1)!;
  const value = parent[key];
  const replacement = typeof value === 'bigint' ? value + 1n : typeof value === 'number' ? value + 1
    : typeof value === 'boolean' ? !value : String(value).slice(0,-1).toLowerCase() + (String(value).endsWith('0') ? '1' : '0');
  parent[key] = replacement;
  const mutated = authorizationHashes(chainId, adapter, copy);
  assert.notEqual(mutated.digest, base.hashes.digest);
  const unchangedRequest = key === 'deadlineBlock' || key === 'signerEpoch';
  assert.equal(mutated.requestDigest === base.hashes.requestDigest, unchangedRequest);
  return { baseVector: 0, path, replacement, digest: mutated.digest, requestDigest: mutated.requestDigest,
    expected: 'Original signature does not authenticate mutated input' };
});
const signatureS = BigInt('0x' + base.signature.slice(66,130));
const v = Number('0x' + base.signature.slice(130));
const highS = base.signature.slice(0,66) + (0xfffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141n-signatureS).toString(16).padStart(64,'0')
  + (v === 27 ? 28 : 27).toString(16);
const output = JSON.stringify({ abiStatus: 'ABI_PENDING', chainId, adapter, signer: signer.address, epoch: '1',
  fixture: 'Public signing-only test identity; no funds or operational credentials',
  domain: authorizationTypedData(chainId, adapter, vectors[0]!.authorization).domain, preimages, typehashes, vectors,
  negativeCases: [
    ...mutatedLeaves,
    {baseVector: 0, chainId: chainId+1, digest: authorizationHashes(chainId+1, adapter, base.authorization).digest, expected: 'wrong domain'},
    {baseVector: 0, adapter: '0x0000000000000000000000000000000000000001',
      digest: authorizationHashes(chainId,'0x0000000000000000000000000000000000000001',base.authorization).digest, expected: 'wrong domain'},
    {baseVector: 0, signature: highS, expected: 'high-s rejected'},
    {baseVector: 0, signature: '0x1234', expected: 'malformed signature rejected'},
    {baseVector: 0, signature: baseline[0].signature, expected: 'legacy EIP-191 rejected'},
    {inputs: 'Previous or future epoch, revoked current epoch', expected: 'rejected by canonical adapter even with a signature on those inputs'},
    {inputs: 'Change deadline or epoch only', expected: 'same request digest, different authorization digest'},
  ]}, (_k,x)=>typeof x==='bigint'?x.toString():x, 2)+'\n';
writeFileSync(artifact+'canonical-authorization-vectors.json', output);
writeFileSync(artifact+'canonical-adapter-abi.json', JSON.stringify({abiStatus:'ABI_PENDING',abi,
  selectors: Object.fromEntries(market.map((i)=>[i.name,toFunctionSelector(i)])),
  eventTopics: Object.fromEntries(events.map((i)=>[i.name,toEventSelector(i)])),
  accountEventTopics: {
    TransactionEvent: toEventSelector('TransactionEvent(uint256,bytes4,uint8,address,address,bytes32,bytes32)'),
    TxExecutionResult: toEventSelector('TxExecutionResult(uint256,bytes)'),
  }}, null, 2)+'\n');
console.log('canonical vectors SHA-256 '+createHash('sha256').update(output).digest('hex'));
