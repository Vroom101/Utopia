// Mechanical guard for the Rust/TypeScript production boundary. Node built-ins only.
// Run from the repository root: node interfaces/tools/check_boundaries.mjs
// Exit code 1 on any violation.
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

const skipDirs = new Set(['node_modules', '.remember', '.git', 'out', 'cache', '__pycache__']);
const codeExt = /\.(ts|tsx|mts|cts|js|jsx|mjs|cjs)$/;
const violations = [];

const files = [];
const walk = dir => {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name).split('\\').join('/');
    if (statSync(path).isDirectory()) { if (!skipDirs.has(name)) walk(path); }
    else if (codeExt.test(name)) files.push(path);
  }
};
walk('.');

// Rule 1: JS/TS code may live only in these places.
const allowedRoots = ['tests/', 'fixtures/', 'interfaces/tools/', 'apps/web/', 'packages/sdk/', 'packages/blockchain/', 'contracts/anvil-tests/'];
for (const f of files) {
  if (!allowedRoots.some(r => f.startsWith(r))) violations.push(`RULE1 JS/TS outside allowed roots: ${f}`);
}

// Rule 2: no packages/ entry may re-implement a Rust production component.
if (existsSync('packages')) {
  for (const name of readdirSync('packages')) {
    if (!['sdk', 'blockchain'].includes(name)) violations.push(`RULE2 unexpected packages/${name}`);
  }
}

// Rule 3: adapters are thin: only these built-in imports, no hashing or domain logic.
const adapterImports = new Set(['node:child_process', 'node:fs', 'node:os', 'node:path', 'node:url']);
const forbiddenInAdapters = /(createHash|keccak|sha256|sha-256|noble|ethers|viem|ajv|matchIndex|scheduleFor|settle|swap)/i;
for (const f of files.filter(p => p.startsWith('tests/_adapters/'))) {
  const text = readFileSync(f, 'utf8');
  for (const m of text.matchAll(/(?:from\s+|import\s*\(\s*|import\s+|require\(\s*)['"]([^'"]+)['"]/g)) {
    if (!adapterImports.has(m[1])) violations.push(`RULE3 adapter ${f} imports ${m[1]}`);
  }
  // Computed loads cannot be checked statically and are rejected.
  if (/(?:import\s*\(\s*|require\(\s*)(?!['"])/.test(text)) violations.push(`RULE3 adapter ${f} uses a computed import or require`);
  if (forbiddenInAdapters.test(text)) violations.push(`RULE3 adapter ${f} contains domain or hashing logic`);
}

// Rule 4: production-style hashing in JS is allowed only in fixture tooling, schema tests and these tools.
const hashAllowed = ['fixtures/', 'interfaces/tools/', 'tests/schema/', 'tests/verifier/', 'tests/viewer/', 'tests/codec/', 'tests/scheduler/', 'tests/runtime/', 'tests/engine/'];
for (const f of files) {
  if (hashAllowed.some(r => f.startsWith(r))) continue;
  if (/node:crypto|createHash/.test(readFileSync(f, 'utf8'))) violations.push(`RULE4 hashing outside fixture tooling: ${f}`);
}

for (const v of violations) console.log(v);
console.log(`scanned ${files.length} JS/TS files, violations ${violations.length}`);
process.exit(violations.length ? 1 : 0);
