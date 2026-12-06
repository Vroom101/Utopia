import { cp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const dist = resolve(root, 'dist');
await rm(dist, { recursive: true, force: true });
await mkdir(resolve(dist, 'out'), { recursive: true });
await mkdir(resolve(dist, 'assets'), { recursive: true });
await writeFile(resolve(dist, 'index.html'), await readFile(resolve(root, 'index.html')));
await cp(resolve(root, 'out/app.js'), resolve(dist, 'out/app.js'));
await cp(resolve(root, 'out/app.css'), resolve(dist, 'out/app.css'));
// Painted backgrounds have unconfirmed redistribution rights; they are never part of the public payload.
const withheld = new Set(['utopia-valley-bg.png', 'valley-hero-bg.jpg', 'city-buildings.png']);
// The native smoke replay is a development fixture, not contract-backed evidence, and is not published.
// OpenGFX2 (GPL-2.0, compatibility unresolved) is only distributed for an explicit OPENGFX=1 checkpoint build.
if (process.env.OPENGFX !== '1') withheld.add('opengfx2');
// IsoCity illustrations: MIT repository licence only, no per-asset provenance; shipped only for an explicit ISOCITY=1 build.
if (process.env.ISOCITY !== '1') withheld.add('isocity');
const fixtures = ['exhibition-native-1'];
await cp(resolve(root, 'assets'), resolve(dist, 'assets'), {
  recursive: true, force: true, filter: (source) => { const parts = source.split(/[\\/]/); return !withheld.has(parts.at(-1)) && !fixtures.some((name) => parts.includes(name)); },
});
process.stdout.write(`Static site prepared at ${dist}\n`);
