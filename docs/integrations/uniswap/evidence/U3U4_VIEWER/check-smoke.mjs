import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire, register } from 'node:module';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// Run from the repository root. The optional argument names a web package with Ajv installed.
const dependencyPackage = resolve(process.argv[2] ?? 'apps/web/package.json');
const requireDependency = createRequire(dependencyPackage);
const ajvVersion = requireDependency('ajv/package.json').version;
const webPackage = JSON.parse(readFileSync('apps/web/package.json', 'utf8'));
assert.equal(ajvVersion, webPackage.dependencies.ajv);
const ajvUrl = pathToFileURL(requireDependency.resolve('ajv/dist/2020.js')).href;

// Resolve only Ajv from the already-installed dependency tree. The viewer code and schemas
// still come from this worktree. The hook performs no package installation or file writes.
const hook = `let ajvUrl;
export function initialize(data) { ajvUrl = data.ajvUrl; }
export function resolve(specifier, context, nextResolve) {
  return nextResolve(specifier === 'ajv/dist/2020.js' ? ajvUrl : specifier, context);
}`;
register(`data:text/javascript,${encodeURIComponent(hook)}`, { data: { ajvUrl } });

const { retailReplayShape, retailReportShape } = await import(pathToFileURL(resolve('apps/web/src/replay/retail-schema.ts')));
const { ReplayPlayer } = await import(pathToFileURL(resolve('apps/web/src/replay/player.ts')));
const { p20RulesetDigest } = await import(pathToFileURL(resolve('apps/web/src/replay/retail.ts')));

const smoke = 'contracts/uniswap-v4/script/u4/runs/smoke1/out';
const bundleRoot = `${smoke}/contract-match-v1`;
const replayPath = 'replay/replay-viewer-input.json';
const refPath = 'replay/contract-evidence-ref.json';
const calibrationPath = 'replay/calibration-report.json';
const read = (path) => readFileSync(`${bundleRoot}/${path}`);
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');
const bundle = JSON.parse(read('bundle.json'));
const summary = JSON.parse(readFileSync(`${smoke}/run-summary.json`));

console.log(`Node ${process.version}, Ajv ${ajvVersion} from ${dependencyPackage}`);
console.log(`Input: ${bundleRoot}/${replayPath}`);
for (const path of [replayPath, refPath, calibrationPath]) {
  const bytes = read(path);
  const record = bundle.files.find((entry) => entry.path === path);
  assert.equal(record?.sha256, sha256(bytes));
  assert.equal(record.bytes, String(bytes.length));
  console.log(`PASS bundle-index raw digest and length: ${path} ${record.sha256} ${record.bytes} bytes`);
}

const replay = JSON.parse(read(replayPath));
const ref = JSON.parse(read(refPath));
const calibration = JSON.parse(read(calibrationPath));
assert.equal(ref.replayViewerInput, replayPath);
assert.equal(ref.calibrationReport.path, calibrationPath);
assert.equal(ref.calibrationReport.typedSha256, replay.calibrationReportSha256);
assert.equal(calibration.overallResult, 'NOT_CALIBRATED');
assert.equal(replay.matchManifest.rulesetSha256, p20RulesetDigest);
assert.equal(ref.verificationReportPath, null);
assert.equal(ref.verificationStatus, 'PENDING_INDEPENDENT_VERIFICATION');
assert.deepEqual(replay.verification.failedChecks, ['CONTRACT_VERIFICATION_PENDING']);
console.log(`PASS recorded calibration reference agrees: ${replay.calibrationReportSha256}`);
console.log(`Smoke classification: ${summary.startGate}, qualifying=${summary.qualifying}, parity=${summary.parityVerdict}`);

assert.ok(retailReplayShape(replay), JSON.stringify(retailReplayShape.errors));
assert.ok(retailReportShape(replay.verification), JSON.stringify(retailReportShape.errors));
console.log('PASS viewer Ajv retail replay and embedded report schemas');
const player = new ReplayPlayer();
player.loadRetail(replay);
const start = player.seekRetail('0');
const end = player.seekRetail('60');
assert.equal(start.events.length, 0);
assert.equal(end.events.at(-1)?.type, 'MATCH_END');
assert.equal(end.finalMarks?.length, 6);
assert.deepEqual(end.finalMarks, summary.finalMarks);
console.log(`PASS ReplayPlayer.loadRetail and seekRetail(0/60): ${end.events.length} events, ${replay.financialUpdates.length} financial updates, ${end.finalMarks.length} final marks matching run-summary.json`);

const missingCalibration = { ...replay };
delete missingCalibration.calibrationReportSha256;
assert.equal(retailReplayShape(missingCalibration), false);
assert.equal(retailReplayShape({ ...replay, settlementEvidence: ref }), false);
assert.throws(() => player.loadRetail(replay, { ok: true, output: ref }), /Expected a successful retail verifier report/);
console.log('PASS negative controls: missing calibration digest, extra settlement field, and reference as retail report rejected');
console.log(JSON.stringify(replay.verification, null, 2));
