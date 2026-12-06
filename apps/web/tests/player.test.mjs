import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';
import { generatePrivateKey, privateKeyToAccount } from 'viem/accounts';
import { recoverMessageAddress } from 'viem';

async function loadBundled(entry) {
  const result = await build({
    entryPoints: [fileURLToPath(new URL(entry, import.meta.url))],
    bundle: true, write: false, platform: 'node', format: 'esm', target: 'node22', loader: { '.json': 'json' },
  });
  return import(`data:text/javascript;base64,${Buffer.from(result.outputFiles[0].text).toString('base64')}`);
}
const replay = JSON.parse(readFileSync(new URL('../assets/matches/qual2/replay-viewer-input.json', import.meta.url), 'utf8'));
const { seatRecords, compareSeats } = await loadBundled('../src/app/model/head-to-head.ts');
const wallet = await loadBundled('../src/app/wallet/wallet.ts');

test('head-to-head: figures come from the recorded Qual2 events and final marks', () => {
  const records = seatRecords(replay);
  assert.equal(records.size, 6);
  const end = replay.events.at(-1).payload.finalMarks;
  for (const mark of end) assert.equal(records.get(mark.seat).profitMgc, BigInt(mark.profitMgc));
  // Revenue and units across all Seats equal the recorded customer purchases.
  const purchases = replay.events.filter((e) => e.type === 'NPC_PURCHASED');
  const revenue = purchases.reduce((n, e) => n + BigInt(e.payload.askMgc) * BigInt(e.payload.qty), 0n);
  assert.equal([...records.values()].reduce((n, r) => n + r.revenueMgc, 0n), revenue);
  assert.equal([...records.values()].reduce((n, r) => n + r.swaps, 0), replay.events.filter((e) => e.type === 'SWAP_EXECUTED').length);
  // Recorded facility activations: seats 2, 3, 4 one each, seat 5 three (Trader, Producer, Manufacturer).
  assert.deepEqual(['0', '1', '2', '3', '4', '5'].map((s) => records.get(s).facilities), [0, 0, 1, 1, 1, 3]);
  assert.equal(records.get('5').stores, 1);
});

test('head-to-head: compares two Seats of the same Match and names who finished ahead', () => {
  const records = seatRecords(replay);
  const result = compareSeats(records, '5', '4');
  assert.equal(result.ahead, 'A');
  assert.equal(result.a.rank, 1); assert.equal(result.b.rank, 2);
  assert.equal(result.rows.find((r) => r.metric.key === 'profitMgc').edge, 'A');
  assert.equal(result.rows.find((r) => r.metric.key === 'swaps').edge, 'NONE', 'activity counts are not scored');
  assert.equal(compareSeats(records, '5', '5'), null);
  assert.equal(compareSeats(records, '5', '9'), null);
  // Rank is mirrored when the sides swap.
  assert.equal(compareSeats(records, '4', '5').ahead, 'B');
});

test('wallet: parses wallet responses strictly and formats balances without float error', () => {
  assert.deepEqual(wallet.parseAccounts(['0x' + 'a'.repeat(40), 'nope', 7]), ['0x' + 'a'.repeat(40)]);
  assert.deepEqual(wallet.parseAccounts(null), []);
  assert.equal(wallet.parseChainId('0xaa36a7'), 11155111);
  assert.equal(wallet.parseChainId('11155111'), null);
  assert.equal(wallet.formatEth('0x6f05b59d3b20000'), '0.5');
  assert.equal(wallet.formatEth('0x0'), '0');
  assert.equal(wallet.formatEth('0xde0b6b3a7640000'), '1');
  assert.equal(wallet.formatEth('0x1'), '0');
  assert.equal(wallet.formatEth('oops'), null);
  assert.ok(wallet.sameAddress('0xABCDEF' + '0'.repeat(34), '0xabcdef' + '0'.repeat(34)));
  assert.ok(!wallet.sameAddress(null, '0x' + '0'.repeat(40)));
  assert.equal(wallet.walletErrorMessage({ code: 4001 }), 'Request rejected in the wallet.');
});

test('wallet: sign-in message is EIP-4361 shaped and its signature recovers only to the signer', async () => {
  const account = privateKeyToAccount(generatePrivateKey());          // test-only key, generated per run
  const message = wallet.signInMessage({ domain: 'utopia.test', uri: 'https://utopia.test', address: account.address, chainId: 11155111, nonce: wallet.newNonce(), issuedAt: '2026-12-06T00:00:00.000Z' });
  assert.match(message, /^utopia\.test wants you to sign in with your Ethereum account:\n0x[0-9a-fA-F]{40}\n\n/);
  assert.match(message, /\nChain ID: 11155111\n/);
  assert.match(message, /no gas and approves no transaction/);
  // The app sends personal_sign the UTF-8 bytes as hex; that must be the same message the signature is recovered against.
  const signature = await account.signMessage({ message: { raw: wallet.toHexUtf8(message) } });
  assert.ok(wallet.sameAddress(await recoverMessageAddress({ message, signature }), account.address));
  const other = privateKeyToAccount(generatePrivateKey());
  const forged = await other.signMessage({ message });
  assert.ok(!wallet.sameAddress(await recoverMessageAddress({ message, signature: forged }), account.address));
});
