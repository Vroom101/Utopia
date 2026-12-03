import { readdirSync, statSync } from 'node:fs';
import { sha256Files } from './digest.mjs';
import { join } from 'node:path';

// Read-only inventory of a directory tree: logical bytes, and bytes after content dedup.
export function inventory(dir) {
  let files = 0;
  let bytes = 0;
  const seen = new Map();
  const walk = (d) => {
    for (const e of readdirSync(d, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const p = join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.isFile()) {
        const size = statSync(p).size;
        files++;
        bytes += size;
        listed.push([p, size]);
      }
    }
  };
  const listed = [];
  walk(dir);
  const hashes = sha256Files(listed.map(([p]) => p));
  listed.forEach(([, size], i) => { if (!seen.has(hashes[i])) seen.set(hashes[i], size); });
  return { files, bytes, uniqueContentFiles: seen.size, dedupedBytes: [...seen.values()].reduce((a, b) => a + b, 0) };
}
