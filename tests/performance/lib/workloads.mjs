import { sha256Bytes } from './digest.mjs';
import { register } from 'node:module';
import { spawn } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { SCHEMA_VERSION } from './record.mjs';
import { hashFiles, machineIdentity, sha256File, toolVersions } from './env.mjs';
import { runRepeated } from './harness.mjs';
import { startSampler } from './sampler.mjs';
import { inventory } from './storage.mjs';
import { analyzeFrames, FRAME_TARGETS } from './frames.mjs';
import { captureFrames, findChromium } from './cdp.mjs';
import { validateProfiles } from './profiles.mjs';

export const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');
export const DESKTOP = resolve(REPO, '..', '..');
export const EVIDENCE_ROOT = join(DESKTOP, 'ETHWorld_Wave2', 'design', 'wave2b', 'evidence');
export const BUNDLES = { genuine_match_1: join(EVIDENCE_ROOT, 'genuine_match_1'), coverage_G01: join(EVIDENCE_ROOT, 'coverage_G01') };
const TARGET_DIR = process.env.W3_PERF_TARGET ?? process.env.CARGO_TARGET_DIR ?? join(REPO, 'target');
const sha = (b) => sha256Bytes(b);
const nowMs = () => performance.now();

export const WORKLOADS = ['native_startup', 'engine_cli', 'verifier_genuine_match_1', 'verifier_coverage_G01', 'storage_inventory',
  'replay_genuine', 'replay_coverage_G01', 'texture_memory', 'frame_intervals', 'mobile_profiles', 'pilot'];

function binary(envName, file) {
  const p = process.env[envName] ?? join(TARGET_DIR, 'release', file);
  return existsSync(p) ? p : null;
}

function common(config, extraBuild = {}) {
  return { machine: machineIdentity(), tools: toolVersions(), config, buildHashes: extraBuild };
}

function notRun(id, reason, extra = {}) {
  return { schemaVersion: SCHEMA_VERSION, status: 'NOT_RUN', workload: { id }, reason, machine: machineIdentity(), tools: toolVersions(), buildHashes: {}, ...extra };
}

function writeAndWait(proc, buf) {
  return new Promise((resolveWrite, rejectWrite) => {
    proc.stdin.on('error', rejectWrite);
    proc.stdin.end(buf, resolveWrite);
  });
}

/** Native Agent: OS spawn, first valid response, warm second response, exit. Uses archived INIT golden + archived delivered OBSERVATION frames. */
export async function nativeStartup(opts) {
  const bundle = BUNDLES.genuine_match_1;
  const archivedExe = join(bundle, 'bundle', 'builds', '367b987b2c27b682e134682b0fed8880d33b50e893429f697e89b83c3449d225', 'native-agent.exe');
  const scratch = join(opts.scratch, 'native');
  mkdirSync(scratch, { recursive: true });
  const exe = join(scratch, 'native-agent.exe');
  copyFileSync(archivedExe, exe);
  const init = readFileSync(join(REPO, 'fixtures', 'golden', 'retail', 'init-p20-byte-bound.json'), 'utf8').trim();
  const obsLines = readFileSync(join(bundle, 'delivered-observations.jsonl'), 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l));
  const frame1 = obsLines.find(o => o.seat === '0' && o.turn === '1').frame;
  const frame2 = obsLines.find(o => o.seat === '0' && o.turn === '2').frame;
  const shutdown = JSON.stringify({ schemaVersion: '0.9', type: 'SHUTDOWN' });
  const expectedDigests = [];
  const config = { warmup: opts.warmup, repetitions: opts.reps, timeoutMs: opts.timeoutMs, mode: 'serial', concurrency: 1 };
  const run = await runRepeated({
    workload: { id: 'native_startup', description: 'fresh native-agent process: spawn -> INIT+OBSERVATION(turn1) -> first valid response; then warm OBSERVATION(turn2) on the same process',
      fixtures: { init: 'fixtures/golden/retail/init-p20-byte-bound.json', observations: 'genuine_match_1/delivered-observations.jsonl seat 0 turns 1,2' },
      fixtureSha256: { init: sha(init), frame1: sha(frame1), frame2: sha(frame2) } },
    ...common(config, hashFiles({ nativeAgentExe: archivedExe })),
    fn: (index, phase, signal) => new Promise((resolveRun, rejectRun) => {
      const t0 = nowMs();
      const proc = spawn(exe, [], { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
      signal.addEventListener('abort', () => proc.kill());
      let spawnMs = null, firstMs = null, secondMs = null, sentSecondAt = null, out = '';
      const responses = [];
      proc.once('error', rejectRun);
      proc.once('spawn', () => {
        spawnMs = nowMs() - t0;
        proc.stdin.write(init + '\n' + frame1 + '\n');
      });
      proc.stdout.on('data', (d) => {
        out += d.toString();
        let i;
        while ((i = out.indexOf('\n')) >= 0) {
          const line = out.slice(0, i); out = out.slice(i + 1);
          let f; try { f = JSON.parse(line); } catch { return rejectRun(new Error('invalid JSON frame from agent')); }
          if (f.schemaVersion !== '0.9' || !['INTENT', 'WAIT', 'ERROR'].includes(f.type)) return rejectRun(new Error(`unexpected frame ${f.type}`));
          if (f.type === 'ERROR') return rejectRun(new Error('agent ERROR frame'));
          responses.push(line);
          if (firstMs === null) { firstMs = nowMs() - t0; }
          else if (sentSecondAt !== null && secondMs === null) { secondMs = nowMs() - sentSecondAt; }
        }
      });
      // After the first response burst settles, send the warm turn; a short settle delay is not part of any span.
      const poll = setInterval(() => {
        if (firstMs !== null && sentSecondAt === null && nowMs() - t0 > firstMs + 30) {
          sentSecondAt = nowMs(); proc.stdin.write(frame2 + '\n');
        }
        if (secondMs !== null) { clearInterval(poll); proc.stdin.end(shutdown + '\n'); }
      }, 2);
      proc.once('close', (code) => {
        clearInterval(poll);
        const exitMs = nowMs() - t0;
        if (code !== 0 || firstMs === null || secondMs === null) return rejectRun(new Error(`agent exit ${code}, first=${firstMs}, second=${secondMs}`));
        const digest = sha(responses.join('\n'));
        if (expectedDigests.length === 0) expectedDigests.push(digest);
        else if (expectedDigests[0] !== digest) return rejectRun(new Error('response digest differs between runs (determinism)'));
        resolveRun({ ms: firstMs, extra: { responseCount: responses.length, phasesMs: { osSpawn: spawnMs, firstValidResponseFromSpawnCall: firstMs, warmSecondResponse: secondMs, totalToExit: exitMs } } });
      });
    }),
  });
  run.authoritative = { responseStreamSha256: expectedDigests[0] ?? null, note: 'digest of agent response frames; timings excluded' };
  run.notes = 'Fresh process per repetition; ms = spawn() call to first valid INTENT/WAIT frame (includes OS spawn + Windows Defender scan if any). Warm second response measured on the same live process. First sample is warmup (cold file cache) retained in samples.';
  return run;
}

/** Engine: one CLI process per call, so the span is process wall, NOT an in-process Engine span. */
export async function engineCli(opts) {
  const exe = binary('AGENTCAPITAL_BIN_ENGINE', 'economy-engine.exe');
  if (!exe) return notRun('engine_cli', 'economy-engine release binary not built');
  const fx = JSON.parse(readFileSync(join(REPO, 'fixtures', 'engine', 'cases.json'), 'utf8'));
  const names = ['deterministic-replay', 'gc-conservation', 'multi-seat-charges'];
  const requests = names.map((n) => {
    const f = fx.cases[n];
    return [n, JSON.stringify({ schemaVersion: '0.8', op: 'step', input: {
      prevState: f.prevState, ruleset: f.rulesetOverride ?? fx.ruleset, scenarioContext: f.scenarioContext, agentInputs: f.agentInputs,
      agentInputPayloadBytes: f.agentInputPayloadBytes, runtimeFailureObservations: f.runtimeFailureObservations, lastEventSequence: f.lastEventSequence } })];
  });
  const digests = {};
  const config = { warmup: opts.warmup, repetitions: opts.reps, timeoutMs: opts.timeoutMs, mode: 'serial', concurrency: 1 };
  const run = await runRepeated({
    workload: { id: 'engine_cli', description: 'economy-engine CLI op=step on existing fixtures/engine/cases.json cases (process wall per call; not an in-process span)',
      fixtureSha256: { 'fixtures/engine/cases.json': sha256File(join(REPO, 'fixtures', 'engine', 'cases.json')) }, cases: names },
    ...common(config, hashFiles({ economyEngineExe: exe })),
    fn: async (index, phase, signal) => {
      const per = {};
      let total = 0;
      for (const [name, req] of requests) {
        const t0 = nowMs();
        const stdout = await new Promise((res, rej) => {
          const p = spawn(exe, [], { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
          signal.addEventListener('abort', () => p.kill());
          const chunks = [];
          p.stdout.on('data', c => chunks.push(c));
          p.once('error', rej);
          p.once('close', code => code === 0 ? res(Buffer.concat(chunks)) : rej(new Error(`engine exit ${code}`)));
          p.stdin.end(req);
        });
        const dt = nowMs() - t0;
        const d = sha(stdout);
        if (digests[name] === undefined) digests[name] = d;
        else if (digests[name] !== d) throw new Error(`engine output differs between runs for ${name}`);
        per[name] = dt; total += dt;
      }
      return { ms: total, extra: { phasesMs: per } };
    },
  });
  run.authoritative = { outputSha256ByCase: digests };
  run.notes = 'Spans include process spawn, JSON parse of the request and response serialisation. Engine-only step spans need an instrumentation hook (see REQUESTS/3F_to_3A_engine_spans.md).';
  return run;
}

/** Public verifier on the archived bundles. The bundle directory is only READ; request assembly happens in memory. */
export async function verifierBundle(opts, name) {
  const exe = binary('AGENTCAPITAL_BIN_VERIFIER', 'verifier.exe');
  if (!exe) return notRun(`verifier_${name}`, 'verifier release binary not built');
  const root = BUNDLES[name];
  const archived = readFileSync(join(root, 'verifier_output.json'));
  const bundleDir = join(root, 'bundle');
  const bundleInv = inventory(bundleDir);
  const verdicts = [];
  const config = { warmup: opts.warmup, repetitions: opts.reps, timeoutMs: opts.timeoutMs, mode: 'serial', concurrency: 1 };
  const run = await runRepeated({
    workload: { id: `verifier_${name}`, description: 'public verifier verifyEvidence on archived V7 bundle (read-only source)',
      bundleFiles: bundleInv.files, bundleLogicalBytes: bundleInv.bytes, archivedOutputSha256: sha(archived) },
    ...common(config, hashFiles({ verifierExe: exe, chainEvidence: join(root, 'chain-evidence.json') })),
    fn: async (index, phase, signal) => {
      const t0 = nowMs();
      const files = {};
      const walk = (d) => { for (const e of readdirSync(d, { withFileTypes: true })) { const p = join(d, e.name); e.isDirectory() ? walk(p) : files[relative(bundleDir, p).split('\\').join('/')] = readFileSync(p).toString('base64'); } };
      walk(bundleDir);
      const chain = JSON.parse(readFileSync(join(root, 'chain-evidence.json'), 'utf8'));
      const t1 = nowMs();
      const request = Buffer.from(JSON.stringify({ schemaVersion: '0.9', op: 'verifyEvidence', input: { chain, bundle: files } }) + '\n');
      const t2 = nowMs();
      const proc = spawn(exe, [], { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
      signal.addEventListener('abort', () => proc.kill());
      const chunks = [];
      proc.stdout.on('data', c => chunks.push(c));
      const closed = new Promise((res, rej) => { proc.once('error', rej); proc.once('close', res); });
      const sampler = startSampler(proc.pid, { intervalMs: 200 });
      const ts = nowMs();
      await writeAndWait(proc, request);
      const code = await closed;
      const tEnd = nowMs();
      const mem = await sampler.stop();
      if (code !== 0) throw new Error(`verifier exit ${code}`);
      const out = Buffer.concat(chunks);
      const t3 = nowMs();
      const parsed = JSON.parse(out.toString('utf8'));
      const t4 = nowMs();
      const byteEqual = Buffer.compare(out, archived) === 0;
      verdicts.push({ ok: parsed.ok, byteEqualArchived: byteEqual, commitment: parsed.output?.commitment, evidence: parsed.output?.evidence, execution: parsed.output?.execution });
      return { ms: tEnd - t0, extra: {
        requestBytes: request.length, outputBytes: out.length, byteEqualArchivedOutput: byteEqual,
        cpuSecondsObservedLowerBound: mem.cpuSecondsObservedLowerBound, peakTreeWorkingSetBytes: mem.peakTreeWorkingSetBytes,
        peakProcessCount: mem.peakProcessCount, memorySampleCount: mem.sampleCount, effectiveMeanSampleIntervalMs: mem.effectiveMeanIntervalMs,
        phasesMs: { readAndBase64Bundle: t1 - t0, serializeRequest: t2 - t1, verifierSubprocessWall: tEnd - ts, parseOutput: t4 - t3 } } };
    },
  });
  run.authoritative = { verdicts, expectedVerdict: 'ok:true, COMMITMENT_VERIFIED, EVIDENCE COMPLETE, EXECUTION_NOT_VERIFIED' };
  const bytesPerS = run.samples.filter(s => s.phase === 'measured' && s.ok).map(s => bundleInv.bytes / (s.extra.phasesMs.verifierSubprocessWall / 1000));
  run.summary.verifierThroughputLogicalBundleBytesPerSecond = bytesPerS.length ? { min: Math.min(...bytesPerS), max: Math.max(...bytesPerS) } : null;
  run.notes = 'Throughput = logical bundle bytes / verifier subprocess wall. Peak memory is a polling lower bound (sampler starts after spawn, ~200 ms nominal cadence). EXECUTION_NOT_VERIFIED is the archived verdict, not a failure.';
  return run;
}

export function storageInventory() {
  const rows = {};
  for (const [name, root] of Object.entries(BUNDLES)) {
    const bundle = inventory(join(root, 'bundle'));
    const bundleDir = join(root, 'bundle');
    let b64 = 0;
    const walk = (d) => { for (const e of readdirSync(d, { withFileTypes: true })) { const p = join(d, e.name); if (e.isDirectory()) walk(p); else b64 += Math.ceil(statSync(p).size / 3) * 4; } };
    walk(bundleDir);
    const replays = readdirSync(root).filter(f => /^replay-\d+\.json$/.test(f)).map(f => [f, statSync(join(root, f)).size]);
    rows[name] = { bundle, base64PayloadBytesBeforeJson: b64, replayFiles: Object.fromEntries(replays) };
  }
  return { schemaVersion: SCHEMA_VERSION, status: 'MEASURED', workload: { id: 'storage_inventory', description: 'read-only exact byte inventory of archived V7 bundles' },
    machine: machineIdentity(), tools: toolVersions(), buildHashes: {}, config: { warmup: 0, repetitions: 0, timeoutMs: 0, mode: 'serial', concurrency: 1 },
    samples: [], failures: [], summary: rows, authoritative: null, notes: 'Deterministic counts, not timings. Includes repeated executable copies; excludes compression.' };
}

/** Replay load + seek in the existing Node-side viewer core (no DOM, no rendering). */
export async function replayLoadSeek(opts, name) {
  const dir = join(REPO, 'fixtures', 'viewer', name === 'genuine' ? 'genuine' : 'genuine_coverage_G01');
  const replayPath = join(dir, 'replay-0.json');
  const reportPath = join(dir, 'verifier_output.json');
  register(pathToFileURL(join(dirname(fileURLToPath(import.meta.url)), 'resolve-fallback.mjs')).href);
  const { ReplayPlayer } = await import(pathToFileURL(join(REPO, 'apps', 'web', 'src', 'replay', 'index.ts')).href);
  const snapshots = {};
  const config = { warmup: opts.warmup, repetitions: opts.reps, timeoutMs: opts.timeoutMs, mode: 'serial', concurrency: 1 };
  const run = await runRepeated({
    workload: { id: `replay_${name}`, description: 'ReplayPlayer.loadRetail + seekRetail (Node-side core only; DOM/render excluded)',
      fixtureSha256: { 'replay-0.json': sha256File(replayPath), 'verifier_output.json': sha256File(reportPath) }, replayBytes: statSync(replayPath).size },
    ...common(config, {}),
    fn: () => {
      const t0 = nowMs();
      const rb = readFileSync(replayPath); const pb = readFileSync(reportPath);
      const t1 = nowMs();
      const replay = JSON.parse(rb.toString('utf8')); const report = JSON.parse(pb.toString('utf8'));
      const t2 = nowMs();
      const p = new ReplayPlayer();
      p.loadRetail(replay, report);
      const t3 = nowMs();
      const seeks = {};
      for (const [label, turn] of [['seekTurn1First', '1'], ['seekTurn30Middle', '30'], ['seekTurn60Late', '60'], ['seekTurn1Rewind', '1'], ['seekTurn0Start', '0']]) {
        const s = nowMs();
        const snap = p.seekRetail(turn);
        seeks[label] = nowMs() - s;
        const d = sha(JSON.stringify(snap));
        const key = `${label}`;
        if (snapshots[key] === undefined) snapshots[key] = d;
        else if (snapshots[key] !== d) throw new Error(`seek ${label} snapshot changed between runs`);
      }
      return { ms: t3 - t0, extra: { phasesMs: { readFiles: t1 - t0, jsonParse: t2 - t1, loadRetailValidate: t3 - t2, ...seeks } } };
    },
  });
  run.authoritative = { seekSnapshotSha256: snapshots, note: 'in-process snapshot digests equal across repetitions (cursor/state parity); timings excluded' };
  run.notes = 'Seek cost is state projection only; no DOM update, no first rendered frame. Rewind seek follows turn 60.';
  return run;
}

export function textureMemory() {
  return notRun('texture_memory', 'No atlas metadata exists in the successor workspace (3C art workspace not yet delivered). The computation (lib/texture.mjs) is unit-tested on synthetic metadata only; no measured or computed atlas value is reported.');
}

export async function frameIntervals(opts) {
  const exe = findChromium();
  if (!exe) return notRun('frame_intervals', 'no headless Chromium found');
  const frames = opts.frames ?? 120;
  const config = { warmup: opts.warmup, repetitions: opts.reps, timeoutMs: opts.timeoutMs, mode: 'serial', concurrency: 1 };
  let browser = null;
  const run = await runRepeated({
    workload: { id: 'frame_intervals', description: `rAF interval capture on a SYNTHETIC WebGL clear page (harness baseline, not the viewer); ${frames} frames per repetition, 1280x720, DPR 1` },
    ...common(config, hashFiles({ chromiumHeadlessShell: exe })),
    fn: async () => {
      const r = await captureFrames({ exe, frames, timeoutMs: opts.timeoutMs - 1000 });
      browser = { version: r.browserVersion, glRenderer: r.renderer, userAgent: r.ua, dpr: r.dpr, headless: true,
        backendClass: /swiftshader|llvmpipe|software/i.test(r.renderer ?? '') ? 'SOFTWARE_NOT_HARDWARE_GPU' : 'UNCLASSIFIED_CHECK_RENDERER_STRING' };
      const a = analyzeFrames(r.ts.slice(1), { budgetMs: FRAME_TARGETS.desktopP95Ms });
      return { ms: a.p95, extra: { frameAnalysis: a, rawTimestampsMs: r.ts } };
    },
  });
  run.browser = browser;
  run.notes = 'Sample ms = p95 frame interval of that repetition. Software WebGL (SwiftShader) is not a hardware GPU and gives no device result. 16.7 ms is a PROVISIONAL TARGET, not an achievement; the synthetic page is a harness baseline and says nothing about viewer rendering.';
  return run;
}

export function mobileProfiles() {
  const doc = JSON.parse(readFileSync(join(REPO, 'tests', 'performance', 'profiles', 'mobile-profiles.json'), 'utf8'));
  const errors = validateProfiles(doc);
  return notRun('mobile_profiles', 'Physical-device execution NOT RUN (PERF-2): profiles are definitions only.', { profileValidationErrors: errors, profileCount: doc.profiles.length, profiles: doc.profiles.map(p => p.id) });
}

export function pilotNotRun() {
  return notRun('pilot', 'The pilot requires eligible lineups and independent replay. This command only profiles archived fixtures.');
}
