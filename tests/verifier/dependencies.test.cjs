const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const { test } = require('node:test');
const path = require('node:path');

test('independent verifier has no transitive producer package in Cargo metadata', () => {
  const run = (program, args) => {
    const result = spawnSync(program, args, {
      cwd: path.resolve(__dirname, '../..'),
      encoding: 'utf8',
      maxBuffer: 16 * 1024 * 1024,
    });
    assert.ifError(result.error);
    assert.equal(result.status, 0, result.stderr);
    return result.stdout;
  };
  const host = /^host: (.+)$/m.exec(run('rustc', ['-vV']))[1].trim();
  const args = ['metadata', '--offline', '--locked', '--format-version', '1'];
  const metadata = JSON.parse(run('cargo', [...args, '--filter-platform', host]));
  const localDeclarations = JSON.parse(run('cargo', [...args, '--no-deps'])).packages;
  const packages = new Map(metadata.packages.map(pkg => [pkg.id, pkg]));
  const dependencies = new Map(metadata.resolve.nodes.map(node => [node.id, node.dependencies]));
  const allowedLocal = new Set(['verifier', 'canonical-codec', 'shared-schema']);
  const forbidden = new Set(['economy-engine', 'agent-runtime', 'match-runner', 'tournament-runner', 'native-agent',
    // Contract-backed evidence: the producer's settlement, identity and integration crates.
    'market-settlement', 'agent-capital-identity', 'match-integration']);
  const allowed = name => !forbidden.has(name) && !/calibration.*polic|polic.*calibration/i.test(name);
  for (const pkg of localDeclarations.filter(pkg => allowedLocal.has(pkg.name))) {
    for (const dep of pkg.dependencies) {
      assert.ok(allowed(dep.name), dep.name);
      if (dep.path) assert.ok(allowedLocal.has(dep.name), dep.name);
    }
  }
  const verifier = metadata.packages.find(pkg => pkg.name === 'verifier' && pkg.source === null);
  assert.ok(verifier);
  const visited = new Set();
  const todo = [verifier.id];
  while (todo.length) {
    const id = todo.pop();
    if (visited.has(id)) continue;
    visited.add(id);
    const pkg = packages.get(id);
    assert.ok(pkg, id);
    assert.ok(allowed(pkg.name), pkg.name);
    if (pkg.source === null) assert.ok(allowedLocal.has(pkg.name), pkg.name);
    todo.push(...dependencies.get(id));
  }
});
