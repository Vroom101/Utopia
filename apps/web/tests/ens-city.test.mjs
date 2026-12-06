import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';

async function loadBundled(entry) {
  const result = await build({ entryPoints: [fileURLToPath(new URL(entry, import.meta.url))], bundle: true, write: false, platform: 'node', format: 'esm', target: 'node22' });
  return import(`data:text/javascript;base64,${Buffer.from(result.outputFiles[0].text).toString('base64')}`);
}
const E = await loadBundled('../src/app/model/ens-city.ts');
const R = await loadBundled('../src/app/model/strategy-roster.ts');
const dir = new URL('../assets/ens/sepolia/', import.meta.url);
const raw = (n) => new Uint8Array(readFileSync(new URL(n, dir)));
const json = (n) => JSON.parse(Buffer.from(raw(n)).toString('utf8'));
const enc = (o) => new TextEncoder().encode(JSON.stringify(o));
const strategies = new Map([['0', 'Idle'], ['1', 'Buy and Hold'], ['2', 'Producer'], ['3', 'Manufacturer'], ['4', 'Trader'], ['5', 'Adaptive']]);
const good = () => ({ manifestBytes: raw('identity-manifest.json'), transactionsBytes: raw('transactions.json'), checksBytes: raw('app-reader-checks.json'), strategies });
const mutated = async (fn, key = 'identity-manifest.json') => {
  const doc = json(key); fn(doc); const bytes = enc(doc); const digest = await R.sha256Hex(bytes);
  return key === 'identity-manifest.json' ? { ...good(), manifestBytes: bytes, expectedManifestSha256: digest } : { ...good(), transactionsBytes: bytes, expectedTransactionsSha256: digest };
};
const rejects = (input, code) => assert.rejects(E.verifyEnsCity(input), (e) => e.code === code);

test('ENS City: six Sepolia identities bind to the six Qual2 Seats under utopia.eth', async () => {
  const city = await E.verifyEnsCity(good());
  assert.equal(city.parent, 'utopia.eth'); assert.equal(city.chainId, 11155111);
  assert.deepEqual(city.agents.map((a) => a.name), ['idle', 'holder', 'producer', 'manufacturer', 'trader', 'adaptive'].map((l) => l + '.utopia.eth'));
  assert.deepEqual(city.agents.map((a) => a.seat), ['0', '1', '2', '3', '4', '5']);
  assert.equal(new Set(city.agents.map((a) => a.owner)).size, 1, 'all six share the single recorded wallet; no owners are invented');
  assert.equal(city.transactions.length, 19);
  assert.equal(city.readerChecks.total, 37); assert.equal(city.readerChecks.passed, 37);
  for (const a of city.agents) {
    assert.equal(a.governedAccount, 'PENDING'); assert.equal(a.admission, 'NOT_AVAILABLE');
    assert.match(a.registerTx.url, /^https:\/\/sepolia\.etherscan\.io\/tx\/0x[0-9a-f]{64}$/);
  }
  assert.equal(E.ensNamesBySeat(city)['4'], 'trader.utopia.eth');
  assert.deepEqual(E.ensNamesBySeat(undefined), {});
});

test('ENS City: altered or wrong-network evidence is refused', async () => {
  await rejects({ ...good(), manifestBytes: new Uint8Array([...raw('identity-manifest.json'), 32]) }, 'DIGEST');
  await rejects({ ...good(), transactionsBytes: new Uint8Array([...raw('transactions.json'), 32]) }, 'DIGEST');
  await rejects(await mutated((m) => { m.chainId = 1; }), 'NETWORK');
  await rejects(await mutated((m) => { m.parent = 'other.eth'; }), 'PARENT');
});

test('ENS City: identity-binding failures fail closed', async () => {
  await rejects(await mutated((m) => { m.identities.find((i) => i.name === 'trader.utopia.eth').seat = 3; }), 'AGENTS');
  await rejects(await mutated((m) => { m.identities = m.identities.filter((i) => i.name !== 'adaptive.utopia.eth'); }), 'AGENTS');
  await rejects(await mutated((m) => { m.identities.find((i) => i.name === 'idle.utopia.eth').owner = '0x' + '1'.repeat(40); }), 'AGENTS');
  await rejects(await mutated((m) => { m.identities.find((i) => i.name === 'holder.utopia.eth').records.competitionHistory = 'qual2:public'; }), 'RECORDS');
  await rejects(await mutated((m) => { m.identities.find((i) => i.name === 'idle.utopia.eth').records.governedAccount = '0x' + '2'.repeat(40); }), 'RECORDS');
  await rejects(await mutated((m) => { m.identities.find((i) => i.name === 'idle.utopia.eth').admission = 'ADMITTED'; }), 'RECORDS');
  await rejects(await mutated((m) => { m.identities.find((i) => i.name === 'producer.utopia.eth').records.artifactCommitment = '0x12'; }), 'RECORDS');
  await rejects({ ...good(), strategies: new Map([...strategies, ['2', 'Trader']]) }, 'STRATEGY');
  await rejects(await mutated((t) => { t.transactions[8].etherscanTx = 'https://example.com/tx/0'; }, 'transactions.json'), 'TRANSACTIONS');
  await rejects(await mutated((t) => { t.transactions = t.transactions.filter((x) => x.step !== 'S10_RECORDS_TRADER'); }, 'transactions.json'), 'TRANSACTIONS');
});

const Live = await loadBundled('../src/app/model/ens-live.ts');
const city = await E.verifyEnsCity(good());
const agent = city.agents[4];
const liveFor = (a, over = {}) => ({
  blockNumber: '12281990',
  records: { participant: a.participant, governedAccount: null, artifactCommitment: a.artifactCommitment, artifactVersion: a.artifactVersion, competitionHistory: a.competitionHistory, ...(over.records ?? {}) },
  registration: over.registration === null ? null : { registry: a.registry, resolver: a.resolver, owner: a.owner, expiry: a.expiry, tokenId: a.tokenId, ...(over.registration ?? {}) },
});
const fast = { sleep: async () => {}, retries: 3 };

test('live refresh: a matching Sepolia read is VERIFIED and uses the explicit public RPC constant', async () => {
  assert.equal(Live.SEPOLIA_PUBLIC_RPC, 'https://ethereum-sepolia-rpc.publicnode.com');
  const r = await Live.refreshAgent(agent, async () => liveFor(agent), fast);
  assert.equal(r.status, 'VERIFIED'); assert.equal(r.attempts, 1);
});

test('live refresh: transient RPC failures are retried, then recover', async () => {
  let calls = 0;
  const r = await Live.refreshAgent(agent, async () => { if (++calls < 3) throw new Error('HTTP request failed'); return liveFor(agent); }, fast);
  assert.equal(r.status, 'VERIFIED'); assert.equal(r.attempts, 3); assert.equal(calls, 3);
});

test('live refresh: a null registration is retried and a recovering read wins', async () => {
  let calls = 0;
  const r = await Live.refreshAgent(agent, async () => (++calls === 1 ? liveFor(agent, { registration: null }) : liveFor(agent)), fast);
  assert.equal(r.status, 'VERIFIED'); assert.equal(calls, 2);
});

test('live refresh: RPC failure is never read as unregistered', async () => {
  let calls = 0;
  const r = await Live.refreshAgent(agent, async () => { calls++; throw new Error('HTTP request failed'); }, fast);
  assert.equal(r.status, 'LAST_VERIFIED_REFRESH_UNAVAILABLE'); assert.equal(calls, 3 + 0, 'bounded retries');
  const probe = await Live.probeName('unknown.utopia.eth', async () => { throw new Error('down'); }, fast);
  assert.equal(probe.status, 'RPC_UNAVAILABLE');
});

test('live refresh: empty answers alone do not prove absence; a healthy control does', async () => {
  const empty = async (n) => (n === 'utopia.eth' ? liveFor(city.agents[0]) : liveFor(agent, { registration: null }));
  assert.equal((await Live.refreshAgent(agent, empty, fast)).status, 'CONFIRMED_UNREGISTERED');
  const allEmpty = async () => liveFor(agent, { registration: null });
  assert.equal((await Live.refreshAgent(agent, allEmpty, fast)).status, 'LAST_VERIFIED_REFRESH_UNAVAILABLE', 'control also empty: endpoint untrustworthy');
});

test('live refresh: incorrect ownership and a populated Governed Account are flagged', async () => {
  const owner = await Live.refreshAgent(agent, async () => liveFor(agent, { registration: { owner: '0x' + '9'.repeat(40) } }), fast);
  assert.equal(owner.status, 'DIFFERS'); assert.match(owner.detail, /owner/);
  const account = await Live.refreshAgent(agent, async () => liveFor(agent, { records: { governedAccount: '0x' + '3'.repeat(40) } }), fast);
  assert.equal(account.status, 'DIFFERS'); assert.match(account.detail, /governedAccount/);
  assert.equal(city.agents[0].governedAccount, 'PENDING', 'the verified city keeps Governed Account PENDING regardless of live reads');
});
