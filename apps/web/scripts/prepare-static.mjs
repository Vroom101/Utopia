import { cp, mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const dist = resolve(root, 'dist');
await mkdir(resolve(dist, 'out'), { recursive: true });
await mkdir(resolve(dist, 'assets'), { recursive: true });
await writeFile(resolve(dist, 'index.html'), await readFile(resolve(root, 'index.html')));
await cp(resolve(root, 'out/app.js'), resolve(dist, 'out/app.js'));
await cp(resolve(root, 'out/app.css'), resolve(dist, 'out/app.css'));
// Painted backgrounds have unconfirmed redistribution rights; they are never part of the public payload.
const withheld = new Set(['utopia-valley-bg.png', 'valley-hero-bg.jpg']);
await cp(resolve(root, 'assets'), resolve(dist, 'assets'), {
  recursive: true, force: true, filter: (source) => !withheld.has(source.split(/[\\/]/).at(-1)),
});
process.stdout.write(`Static site prepared at ${dist}\n`);
