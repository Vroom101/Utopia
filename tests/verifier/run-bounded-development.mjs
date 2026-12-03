import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { resolve } from 'node:path';
import { evaluateDevelopmentMetrics } from './development-metrics.mjs';

const PLAN = '9d690106c34b9f1aec2d513df1e77278b098471c538d3947ea7170f06bc3097c';

try {
  const [verifier, verifierSha256, directory, inventorySha256] = process.argv.slice(2);
  if (process.argv.length !== 6 || !/^[a-f0-9]{64}$/.test(verifierSha256) || !/^[a-f0-9]{64}$/.test(inventorySha256)) {
    throw new Error('Expected <verifier> <verifierSha256> <offline-calibration directory> <inventorySha256>');
  }
  const image = resolve(verifier);
  const hash = createHash('sha256');
  for await (const bytes of createReadStream(image)) hash.update(bytes);
  if (hash.digest('hex') !== verifierSha256) throw new Error('VERIFIER_IMAGE_MISMATCH');

  // The report comes only from the bound verifier process. The evaluator folds
  // its compact Match projections into fixed-size policy, Tier and Seat cells.
  const result = spawnSync(image, ['--verify-offline-directory', directory, PLAN, inventorySha256], {
    encoding: 'utf8',
    maxBuffer: 4 * 1024 * 1024,
    timeout: 45 * 60 * 1000,
    windowsHide: true,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`VERIFIER_PROCESS_FAILED ${result.status ?? result.signal}`);
  const response = JSON.parse(result.stdout);
  if (response.ok !== true) throw new Error(response.error?.code ?? 'VERIFIER_REQUEST_FAILED');
  const report = response.output;
  if (report?.verdict !== 'OFFLINE_TRACE_VERIFIED') {
    throw new Error([report?.verdict ?? 'VERIFIER_REPORT_MISSING', ...(report?.failedChecks ?? [])].join(' '));
  }
  console.log(evaluateDevelopmentMetrics(report, { inventorySha256, verifierSha256 }));
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
