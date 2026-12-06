import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';

async function loadBundled(entry) {
  const result = await build({
    entryPoints: [fileURLToPath(new URL(entry, import.meta.url))],
    bundle: true, write: false, platform: 'node', format: 'esm', target: 'node22', loader: { '.json': 'json' },
  });
  return import(`data:text/javascript;base64,${Buffer.from(result.outputFiles[0].text).toString('base64')}`);
}
const dir = new URL('../assets/matches/qual2/', import.meta.url);
const raw = (n) => new Uint8Array(readFileSync(new URL(n, dir)));
const json = (n) => JSON.parse(Buffer.from(raw(n)).toString('utf8'));
const replay = json('replay-viewer-input.json');
const ref = json('contract-evidence-ref.json');
const R = await loadBundled('../src/app/model/strategy-roster.ts');
const summary = await loadBundled('../src/app/model/match-summary.ts');
const ticker = await loadBundled('../src/app/model/ticker.ts');
const good = () => ({ rosterBytes: raw('roster/qual2-seat-roster.json'), publicationBytes: raw('publication-manifest.json'), ref, replay });
const enc = (o) => new TextEncoder().encode(JSON.stringify(o));
const mutated = async (fn) => {
  const roster = json('roster/qual2-seat-roster.json');
  fn(roster);
  const bytes = enc(roster);
  return { ...good(), rosterBytes: bytes, expectedRosterSha256: await R.sha256Hex(bytes) };
};
const rejects = (input, code) => assert.rejects(R.verifyStrategyRoster(input), (e) => e.code === code);

test('roster: verified names come from the supplied file, in Seat order', async () => {
  const roster = await R.verifyStrategyRoster(good());
  assert.deepEqual(roster.seats.map((s) => s.name), ['Idle', 'Buy and Hold', 'Producer', 'Manufacturer', 'Trader', 'Adaptive']);
  assert.equal(roster.names.get('4'), 'Trader');
  // a different (still self-consistent) roster yields different names: nothing is hardcoded
  const swapped = await mutated((r) => { r.seats[2].policy = 'trader'; r.seats[4].policy = 'producer'; });
  assert.equal((await R.verifyStrategyRoster(swapped)).names.get('2'), 'Trader');
});

test('roster: incorrect roster digest is refused', async () => {
  const input = good();
  input.rosterBytes = new Uint8Array([...input.rosterBytes, 32]);
  await rejects(input, 'DIGEST');
  await rejects({ ...good(), expectedRosterSha256: '0'.repeat(64) }, 'DIGEST');
});

test('roster: wrong publication binding is refused', async () => {
  const other = enc({ ...json('publication-manifest.json'), bundleCoreSha256: 'x' });
  await rejects({ ...good(), publicationBytes: other }, 'PUBLICATION_BINDING');
  await rejects(await mutated((r) => { r.publicationManifestSha256 = '1'.repeat(64); }), 'PUBLICATION_BINDING');
  await rejects(await mutated((r) => { r.bundleIndexSha256 = '2'.repeat(64); }), 'BUNDLE_BINDING');
  await rejects(await mutated((r) => { r.attemptId = '0xbad'; }), 'ATTEMPT_BINDING');
});

test('roster: invalid or duplicate Seat associations are refused', async () => {
  await rejects(await mutated((r) => { r.seats[3].seatIndex = 2; }), 'SEATS');
  await rejects(await mutated((r) => { r.seats[1].seatIndex = 9; }), 'SEATS');
  await rejects(await mutated((r) => { r.seats[1].seatId.operationsSeatField = '4'; }), 'SEATS');
  await rejects(await mutated((r) => { r.seats[5].policy = 'trader'; }), 'SEATS');
  await rejects(await mutated((r) => { r.seats[0].policy = ''; }), 'SEATS');
  await rejects(await mutated((r) => { r.seats.pop(); }), 'SEATS');
  await rejects(await mutated((r) => { r.seats[1].seatId.matchManifestParticipantId = '9'; }), 'REPLAY_BINDING');
  await rejects(await mutated((r) => { r.seats[4].profitMgc = '1'; }), 'REPLAY_BINDING');
});

test('roster names reach standings and the ticker; ENS and admission stay separate', async () => {
  const { names } = await R.verifyStrategyRoster(good());
  const rows = summary.standings(replay, names);
  assert.equal(rows.find((r) => r.seat === '5').strategy, 'Adaptive');
  assert.equal(rows.find((r) => r.seat === '5').participantId, '6');
  assert.equal(summary.standings(replay)[0].strategy.startsWith('Participant '), true);
  const swap = replay.events.find((e) => e.type === 'SWAP_EXECUTED');
  const label = (s) => `Seat ${s} · ${names.get(s)}`;
  assert.match(ticker.describeEvent(swap, label).text, new RegExp(`^Seat ${swap.payload.seat} · ${names.get(swap.payload.seat)} `));
  assert.match(ticker.describeEvent(swap).text, /^Seat \d /);
});
