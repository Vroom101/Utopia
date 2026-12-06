import assert from 'node:assert/strict';
import { test } from 'node:test';
import { encodeAbiParameters, encodeEventTopics } from 'viem';
import { OFFICIAL, ADAPTER_SELECTORS, validateGovernedAccounts } from '../scripts/ensv2/validate-governed-accounts.mjs';
import { readFileSync } from 'node:fs';

// Synthetic addresses for logic tests only; they are not deployed anywhere.
const adapter = '0x' + 'a1'.repeat(20), account = '0x' + 'b2'.repeat(20), owner = '0x' + 'c3'.repeat(20), operator = '0x' + 'd4'.repeat(20);
const attemptId = '0x' + '11'.repeat(32), bindingDigest = '0x' + '22'.repeat(32), tx1 = '0x' + '33'.repeat(32), tx2 = '0x' + '44'.repeat(32);
const ensWallet = '0x775c599edC5cD1ECa91A41A44Aa10CF8d70d50b1';
const cloned = { type: 'event', name: 'BloxCloned', inputs: [{ name: 'original', type: 'address', indexed: true }, { name: 'clone', type: 'address', indexed: true }, { name: 'initialOwner', type: 'address', indexed: true }] };
const seatEv = JSON.parse(readFileSync(new URL('../scripts/ensv2/governed-account-abi.json', import.meta.url))).adapter.find(x => x.name === 'SeatAssociated');

function client(over = {}) {
  const st = { status: 'success', emitter: null, chain: 11155111, isClone: true, lineage: true, owner, wallets: [operator], targets: [adapter], supported: ADAPTER_SELECTORS, assoc: { seatAccount: '0x' + '50'.repeat(20), operator, configured: true }, seat: 0, anchored: bindingDigest, ...over };
  const seatData = (seat) => ({ topics: encodeEventTopics({ abi: [seatEv], eventName: 'SeatAssociated', args: { attemptId, seat, account } }),
    data: encodeAbiParameters(seatEv.inputs.filter(i => !i.indexed).map(i => ({ type: i.type })), seatEv.inputs.filter(i => !i.indexed).map(i => i.name === 'operator' ? operator : '0x')) });
  return {
    getChainId: async () => st.chain,
    getCode: async () => '0x6001',
    readContract: async ({ functionName, args }) => ({
      anchoredBinding: st.anchored, isClone: st.isClone, owner: st.owner, getAuthorizedWallets: st.wallets,
      getFunctionWhitelistTargets: st.targets, getSupportedFunctions: st.supported, association: st.assoc,
    })[functionName],
    getTransactionReceipt: async ({ hash }) => hash === tx1
      ? { status: st.status, transactionHash: hash, logs: [{ address: st.emitter ?? OFFICIAL.basicFactory, ...(st.lineage ? { topics: encodeEventTopics({ abi: [cloned], eventName: 'BloxCloned', args: { original: OFFICIAL.basicAccount, clone: account, initialOwner: owner } }), data: '0x' } : { topics: [], data: '0x' }) }] }
      : { status: st.status, transactionHash: hash, logs: [{ address: st.emitter ?? adapter, ...seatData(st.seat) }] },
  };
}
const input = (label = 'idle', row = {}) => ({ accountChainId: 11155111, factory: OFFICIAL.basicFactory, adapter, attemptId, bindingDigest,
  accounts: { [label]: { account, owner, operator, creationTransaction: tx1, associationTransaction: tx2, ...row } } });
const run = (i, c) => validateGovernedAccounts(i, { accountClient: c, ensWallet });

test('a genuine-looking public Account with correct lineage, owner, permissions and Seat passes', async () => {
  const r = await run(input(), client()); assert.deepEqual(r.errors, []); assert.equal(r.ok, true);
});
test('local Anvil chain ID is rejected outright', async () => { assert.equal((await run({ ...input(), accountChainId: 31337 }, client())).ok, false); });
test('RPC on the wrong chain is rejected', async () => { assert.equal((await run(input(), client({ chain: 31337 }))).ok, false); });
test('an unofficial factory is rejected', async () => { assert.equal((await run({ ...input(), factory: '0x5fc8d32690cc91d4c39d9d3abcbd16989f875707' }, client())).ok, false); });
test('a local Anvil Account from the canonical-local evidence is rejected', async () => {
  const r = await run(input('idle', { account: '0x85FdC019CED2E45cf702ecc3ccBdfd01C7D78269' }), client()); assert.equal(r.ok, false);
  assert.match(r.errors.join(' '), /LOCAL_ANVIL/);
});
test('a non-clone, missing lineage, wrong owner, wrong permissions, and wrong Seat each fail closed', async () => {
  for (const over of [{ isClone: false }, { lineage: false }, { owner: '0x' + 'ee'.repeat(20) }, { targets: ['0x' + 'ff'.repeat(20)] }, { wallets: [] },
    { supported: [...ADAPTER_SELECTORS, '0x90bf7ee4'] }, { assoc: { seatAccount: owner, operator, configured: false } }, { seat: 3 }, { anchored: '0x' + '99'.repeat(32) }]) {
    assert.equal((await run(input(), client(over))).ok, false, JSON.stringify(over));
  }
});
test('the ENS owner wallet and duplicate Accounts are rejected', async () => {
  assert.equal((await run(input('idle', { account: ensWallet }), client())).ok, false);
  const dup = input(); dup.accounts.holder = dup.accounts.idle; assert.equal((await run(dup, client())).ok, false);
});
test('reverted receipts and events from the wrong emitter are rejected', async () => {
  assert.equal((await run(input(), client({ status: 'reverted' }))).ok, false);
  assert.equal((await run(input(), client({ emitter: '0x' + '77'.repeat(20) }))).ok, false);
});
