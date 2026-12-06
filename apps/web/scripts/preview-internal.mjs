// Internal artwork preview (NOT deployable): builds with the uncleared atlas and valley painting included.
// The public build (pnpm build:public + deploy:prepare) never contains them.
import { build } from 'esbuild';
import { cp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const out = resolve(root, 'dist-internal');
await rm(out, { recursive: true, force: true });
await mkdir(resolve(out, 'out'), { recursive: true });
await build({ entryPoints: [resolve(root, 'src/app/main.tsx')], bundle: true, outfile: resolve(out, 'out/app.js'), format: 'esm', define: { __CITY_ATLAS__: 'true' } });
await writeFile(resolve(out, 'index.html'), await readFile(resolve(root, 'index.html')));
await cp(resolve(root, 'assets'), resolve(out, 'assets'), { recursive: true });
process.stdout.write(`Internal preview (not for deployment) at ${out}\n`);
