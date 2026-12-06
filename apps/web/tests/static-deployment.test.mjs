import assert from 'node:assert/strict';
import { test } from 'node:test';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { access, readFile, stat } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const execFileAsync = promisify(execFile);
const root = fileURLToPath(new URL('..', import.meta.url));

test('static production package contains root-loadable bundles, route fallback, and active art assets', async () => {
  await build({ entryPoints: [`${root}/src/app/main.tsx`], bundle: true, outfile: `${root}/out/app.js`, format: 'esm' });
  await execFileAsync(process.execPath, ['scripts/prepare-static.mjs'], { cwd: root });

  const html = await readFile(`${root}/dist/index.html`, 'utf8');
  assert.match(html, /<base href="\/"\s*\/>/);
  assert.match(html, /href="\/out\/app\.css"/);
  assert.match(html, /src="\/out\/app\.js"/);
  const hostConfig = await readFile(`${root}/netlify.toml`, 'utf8');
  assert.match(hostConfig, /from\s*=\s*"\/\*"[\s\S]*to\s*=\s*"\/index\.html"[\s\S]*status\s*=\s*200/);

  for (const path of [
    'dist/out/app.js', 'dist/out/app.css', 'dist/assets/city-buildings.png',
    'dist/assets/matches/exhibition-native-1/replay.json',
  ]) {
    await access(`${root}/${path}`);
    assert.ok((await stat(`${root}/${path}`)).size > 0, `${path} should not be empty`);
  }

  for (const path of ['dist/assets/utopia-valley-bg.png', 'dist/assets/valley-hero-bg.jpg']) {
    await assert.rejects(access(`${root}/${path}`), `${path} has unconfirmed redistribution rights and must not ship`);
  }
});
