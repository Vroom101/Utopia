import assert from 'node:assert/strict';
import { test } from 'node:test';
import { execFile } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { fileURLToPath } from 'node:url';

const execFileAsync = promisify(execFile);
const root = fileURLToPath(new URL('..', import.meta.url));

test('ENSv2 Sepolia provisioning planner produces calldata without signing or broadcasting', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'agentcapital-ensv2-plan-'));
  const manifestPath = join(directory, 'manifest.json');
  try {
    await writeFile(manifestPath, JSON.stringify({
      chainId: 11155111,
      parentName: 'example.eth',
      resolver: '0x0000000000000000000000000000000000000001',
      identities: [{ label: 'agent-one', participant: 'participant-1',
        governedAccount: '0x0000000000000000000000000000000000000002',
        artifactCommitment: 'ab'.repeat(32), artifactVersion: 'v1', competitionHistory: '' }],
    }));
    const { stdout } = await execFileAsync(process.execPath, ['scripts/ensv2/prepare-record-calls.mjs', manifestPath], { cwd: root });
    const plan = JSON.parse(stdout);
    assert.equal(plan.schemaVersion, 'agentcapital.ensv2-record-write-plan.v1');
    assert.equal(plan.network, 'Sepolia · ENSv2');
    assert.equal(plan.writes[0].name, 'agent-one.example.eth');
    assert.equal(plan.transaction.to, '0x0000000000000000000000000000000000000001');
    assert.match(plan.transaction.data, /^0x[\da-f]+$/i);
    assert.equal(plan.signingOrBroadcastPerformed, false);
    assert.equal(plan.ownerApprovalRequiredBeforeExecution, true);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});

test('ENSv2 provisioning planner refuses non-Sepolia manifests before making calls', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'agentcapital-ensv2-invalid-'));
  const manifestPath = join(directory, 'manifest.json');
  try {
    await writeFile(manifestPath, JSON.stringify({ chainId: 1, parentName: 'example.eth', resolver: '0x0000000000000000000000000000000000000001', identities: [] }));
    await assert.rejects(execFileAsync(process.execPath, ['scripts/ensv2/prepare-record-calls.mjs', manifestPath], { cwd: root }), /only targets ENSv2 Sepolia/);
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
});
