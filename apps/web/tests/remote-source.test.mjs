import assert from 'node:assert/strict';
import { test } from 'node:test';
import { build } from 'esbuild';
import { fileURLToPath } from 'node:url';

const built = await build({
  entryPoints: [fileURLToPath(new URL('../src/replay/remote-source.ts', import.meta.url))],
  bundle: true, write: false, platform: 'node', format: 'esm', target: 'node22',
});
const api = await import(`data:text/javascript;base64,${Buffer.from(built.outputFiles[0].text).toString('base64')}`);

test('remote replay loader accepts CORS JSON over HTTPS without credentials', async () => {
  let observed;
  const fetcher = async (url, options) => {
    observed = { url, options };
    return new Response('{"schemaVersion":"0.9"}', { headers: { 'content-type': 'application/json' } });
  };
  const result = await api.fetchReplayJson('https://arena.example/replay.json', 1024, undefined, fetcher);
  assert.equal(result.schemaVersion, '0.9');
  assert.equal(observed.options.credentials, 'omit');
  assert.equal(observed.options.referrerPolicy, 'no-referrer');
  assert.equal(observed.options.method, 'GET');
});

test('remote replay loader rejects credentials, non-HTTP schemes, and oversized responses', async () => {
  await assert.rejects(api.fetchReplayJson('file:///tmp/replay.json', 1024), /HTTP or HTTPS/);
  await assert.rejects(api.fetchReplayJson('https://user:secret@arena.example/replay.json', 1024), /embedded credentials/);
  const tooLarge = async () => new Response('{"long":"payload"}', { headers: { 'content-length': '100' } });
  await assert.rejects(api.fetchReplayJson('https://arena.example/replay.json', 8, undefined, tooLarge), /size limit/);
});

test('remote replay loader rejects malformed JSON and non-success responses', async () => {
  await assert.rejects(api.fetchReplayJson('https://arena.example/replay.json', 1024, undefined,
    async () => new Response('{bad json')), /valid UTF-8 JSON/);
  await assert.rejects(api.fetchReplayJson('https://arena.example/replay.json', 1024, undefined,
    async () => new Response('', { status: 503 })), /HTTP 503/);
});
