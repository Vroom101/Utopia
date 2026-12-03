import { basename } from 'node:path/posix';
import fixture from '../../fixtures/verifier/bundle.cjs';
import { validateJson } from './validate.mjs';

const { bundle, chain } = fixture.evidenceCase('valid');
const aliases = new Map([
  ['qualification-matrix', 'schedule-manifest'],
  ['qualification-result', 'stage-result'],
  ['final-result', 'stage-result'],
  ['qualification-evidence-manifest', 'evidence-manifest'],
]);
const requiredSidecars = ['observation-sidecar.json', 'byte-counter-sidecar.json'];
let passed = 0;
let failed = 0;
const diagnostics = new Map();

function fail(name, message) {
  failed++;
  if (!diagnostics.has(name)) diagnostics.set(name, message);
}

function check(schema, bytes) {
  try {
    validateJson(schema, bytes);
    passed++;
  } catch (error) {
    fail(schema, error.errors?.slice(0, 3).map((issue) =>
      `${issue.instancePath || '/'} ${issue.message} ${JSON.stringify(issue.params)}`).join(', ') ?? error.message);
  }
}

for (const [path, bytes] of bundle) {
  if (path.endsWith('/trace.jsonl')) {
    const lines = bytes.toString('utf8').split('\n');
    if (lines.at(-1) === '') lines.pop();
    for (const line of lines) check('match-trace', Buffer.from(line));
  } else if (path.endsWith('.json')) {
    const name = basename(path, '.json');
    check(aliases.get(name) ?? name, bytes);
  }
  if (path.endsWith('/match-manifest.json')) {
    const directory = path.slice(0, -'match-manifest.json'.length);
    for (const sidecar of requiredSidecars) {
      if (!bundle.has(directory + sidecar)) fail(sidecar, `Missing ${directory + sidecar}`);
    }
  }
}

check('chain-evidence', Buffer.from(JSON.stringify(chain)));
check('publication-manifest', Buffer.from(JSON.stringify({
  schemaVersion: chain.schemaVersion,
  seasonId: chain.season.seasonId,
  qualificationCommitment: chain.qualificationCommitment,
  resultsCommitment: chain.resultsCommitment,
})));

for (const [name, message] of diagnostics) process.stderr.write(`${name}: ${message}\n`);
process.stdout.write(`${passed} passed, ${failed} failed\n`);
process.exitCode = Number(failed > 0);
