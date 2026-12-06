// Utopia match API: runs the native Rust Engine (no chain, no signing keys) and serves a verified replay.
// Read-only HTTP surface: GET /health, GET /api/match/replay?scenario=N, GET /api/match/report?scenario=N.
import { createServer } from 'node:http';
import { execFile, spawn } from 'node:child_process';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const PORT = Number(process.env.PORT ?? 8080);
const BIN = process.env.MATCH_BIN_DIR ?? '/app/bin';
const EXE = process.platform === 'win32' ? '.exe' : '';
const MATCH_RUNNER = join(BIN, 'match-runner' + EXE);
const NATIVE_AGENT = join(BIN, 'native-agent' + EXE);
const VERIFIER = join(BIN, 'verifier' + EXE);
const RULESET = process.env.RULESET_FILE ?? '/app/ruleset-0.9.p20.json';
const ORIGIN = process.env.ALLOWED_ORIGIN ?? '*';
const STEP_TIMEOUT_MS = Number(process.env.STEP_TIMEOUT_MS ?? 240_000);
const MAX_SCENARIO = 999_999;
const CACHE_LIMIT = 25;

const cache = new Map(); // scenario -> Promise<{replay: Buffer, report: Buffer, ms: number}>
let tail = Promise.resolve(); // one Match at a time

const run = (file, args, input) => new Promise((resolve, reject) => {
  const child = spawn(file, args, { stdio: ['pipe', 'pipe', 'pipe'], timeout: STEP_TIMEOUT_MS, windowsHide: true });
  const out = [], err = [];
  child.stdout.on('data', (d) => out.push(d));
  child.stderr.on('data', (d) => err.push(d));
  child.on('error', reject);
  child.on('close', (code) => code === 0 ? resolve(Buffer.concat(out))
    : reject(new Error(`${file.split(/[\/]/).pop()} exited ${code}: ${Buffer.concat(err).toString().slice(0, 400)}`)));
  child.stdin.end(input ?? '');
});

async function produce(scenario) {
  const started = Date.now();
  const dir = await mkdtemp(join(tmpdir(), 'utopia-match-'));
  try {
    await run(MATCH_RUNNER, ['run', '--out', dir, '--scenario', String(scenario), '--agent-bin', NATIVE_AGENT, '--ruleset', RULESET, '--economy', '0.9']);
    const request = await run(MATCH_RUNNER, ['verification-request', '--run', dir]);
    const report = await run(VERIFIER, [], request);
    await writeFile(join(dir, 'verification-report.json'), report);
    const replayPath = join(dir, 'replay.json');
    await run(MATCH_RUNNER, ['to-replay', '--bundle', dir, '--verification', join(dir, 'verification-report.json'), '--out', replayPath]);
    return { replay: await readFile(replayPath), report, ms: Date.now() - started };
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

function matchFor(scenario) {
  if (!cache.has(scenario)) {
    const job = tail.then(() => produce(scenario));
    tail = job.catch(() => {});
    job.catch(() => cache.delete(scenario));
    cache.set(scenario, job);
    while (cache.size > CACHE_LIMIT) cache.delete(cache.keys().next().value);
  }
  return cache.get(scenario);
}

const headers = (extra = {}) => ({
  'Access-Control-Allow-Origin': ORIGIN, 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff', ...extra,
});

createServer(async (req, res) => {
  const url = new URL(req.url ?? '/', 'http://x');
  if (req.method === 'OPTIONS') { res.writeHead(204, headers({ 'Access-Control-Allow-Methods': 'GET', 'Access-Control-Max-Age': '600' })); return res.end(); }
  if (req.method !== 'GET') { res.writeHead(405, headers()); return res.end(); }
  if (url.pathname === '/health') { res.writeHead(200, headers({ 'Content-Type': 'application/json' })); return res.end('{"ok":true}'); }
  const kind = { '/api/match/replay': 'replay', '/api/match/report': 'report' }[url.pathname];
  if (!kind) { res.writeHead(404, headers()); return res.end(); }
  const raw = url.searchParams.get('scenario') ?? '0';
  const scenario = /^\d{1,6}$/.test(raw) ? Number(raw) : NaN;
  if (!Number.isInteger(scenario) || scenario > MAX_SCENARIO) {
    res.writeHead(400, headers({ 'Content-Type': 'application/json' })); return res.end('{"error":"scenario must be an integer 0-999999"}');
  }
  try {
    const result = await matchFor(scenario);
    res.writeHead(200, headers({ 'Content-Type': 'application/json', 'X-Match-Ms': String(result.ms) }));
    res.end(result[kind]);
  } catch (error) {
    console.error('match failed', scenario, String(error));
    res.writeHead(500, headers({ 'Content-Type': 'application/json' }));
    res.end('{"error":"match execution failed"}');
  }
}).listen(PORT, '0.0.0.0', () => console.log(`match-api listening on ${PORT}`));
