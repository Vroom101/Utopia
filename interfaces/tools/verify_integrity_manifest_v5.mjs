// Independent recomputation of interfaces/INTEGRITY_MANIFEST_V5.json (Node built-ins only).
// Run from the repository root: node interfaces/tools/verify_integrity_manifest_v5.mjs
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

const manifest = JSON.parse(readFileSync('interfaces/INTEGRITY_MANIFEST_V5.json', 'utf8'));
const skipDirs = new Set(['target', 'node_modules', 'dist', 'out', 'cache']);
const excludedPaths = ['apps/viewer-prototype', 'experiments'];
const skipFiles = new Set(['interfaces/INTEGRITY_MANIFEST_V5.json', 'interfaces/WAVE0_GATE_REPORT.md']);
const found = ['GLOSSARY.md', 'TOOLCHAIN.md', 'rust-toolchain.toml', '.gitignore', 'Cargo.toml', 'Cargo.lock'].filter(existsSync);
const walk = dir => {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    const relativePath = path.split('\\').join('/');
    if (excludedPaths.includes(relativePath)) continue;
    if (statSync(path).isDirectory()) { if (!skipDirs.has(name)) walk(path); } else found.push(relativePath);
  }
};
for (const top of ['schemas', 'interfaces', 'fixtures', 'docs', 'tests', 'contracts', 'crates', 'apps', 'packages', '.cargo', 'experiments']) if (!excludedPaths.includes(top) && existsSync(top)) walk(top);
const expected = found.filter(p => !skipFiles.has(p)).sort();
let bad = 0;
if (JSON.stringify(manifest.excludedPaths) !== JSON.stringify(excludedPaths) ||
    typeof manifest.exclusionNote !== 'string' || !manifest.exclusionNote.trim()) {
  bad++;
  console.log('MISMATCH exclusion metadata');
}
if (manifest.fileCount !== expected.length) {
  bad++;
  console.log('MISMATCH fileCount');
}
for (const p of expected) {
  const digest = createHash('sha256').update(readFileSync(p)).digest('hex');
  if (manifest.files[p] !== digest) { bad++; console.log('MISMATCH', p); }
}
for (const p of Object.keys(manifest.files)) if (!expected.includes(p)) { bad++; console.log('NOT ON DISK / EXCLUDED', p); }
const manifestDigest = createHash('sha256').update(readFileSync('interfaces/INTEGRITY_MANIFEST_V5.json')).digest('hex');
console.log(`files ${expected.length}, manifest entries ${Object.keys(manifest.files).length}, mismatches ${bad}`);
console.log(`manifest sha256 ${manifestDigest}`);
process.exit(bad ? 1 : 0);
