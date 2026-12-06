import assert from 'node:assert/strict';
import { test } from 'node:test';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { access, readFile, stat } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

const execFileAsync = promisify(execFile);
const root = fileURLToPath(new URL('..', import.meta.url));

test('static production package contains root-loadable bundles, route fallback, and active art assets', async () => {
  await execFileAsync(process.execPath, ['scripts/build-public.mjs'], { cwd: root });
  await execFileAsync(process.execPath, ['scripts/prepare-static.mjs'], { cwd: root });

  const html = await readFile(`${root}/dist/index.html`, 'utf8');
  assert.match(html, /<base href="\/"\s*\/>/);
  assert.match(html, /href="\/out\/app\.css"/);
  assert.match(html, /src="\/out\/app\.js"/);
  const hostConfig = await readFile(`${root}/netlify.toml`, 'utf8');
  assert.match(hostConfig, /from\s*=\s*"\/\*"[\s\S]*to\s*=\s*"\/index\.html"[\s\S]*status\s*=\s*200/);

  for (const path of [
    'dist/out/app.js', 'dist/out/app.css',
    'dist/assets/matches/qual2/replay-viewer-input.json', 'dist/assets/matches/qual2/operations.json',
    'dist/assets/matches/qual2/publication-manifest.json', 'dist/assets/matches/qual2/roster/qual2-seat-roster.json',
  ]) {
    await access(`${root}/${path}`);
    assert.ok((await stat(`${root}/${path}`)).size > 0, `${path} should not be empty`);
  }

  for (const path of ['dist/assets/utopia-valley-bg.png', 'dist/assets/valley-hero-bg.jpg', 'dist/assets/city-buildings.png',
    'dist/assets/matches/exhibition-native-1/replay.json']) {
    await assert.rejects(access(`${root}/${path}`), `${path} has unconfirmed redistribution rights or is a development fixture, and must not ship`);
  }
});

test('public bundle never requests the withheld atlas', async () => {
  const js = await readFile(`${root}/dist/out/app.js`, 'utf8');
  assert.ok(!/city-buildings\.png/.test(js), 'public bundle must not reference city-buildings.png');
  assert.ok(!/valley-bg|valley-hero/.test(js));
});

test('cleared public build ships CC0 Kenney sprites with provenance and withholds GPL OpenGFX2', async () => {
  const dir = `${root}/dist/assets/kenney-city`;
  for (const name of ['buildings.png', 'manifest.json', 'KENNEY-LICENSE.txt', 'LICENSE-WebCity-MIT.txt', 'UPSTREAM-CREDITS.md']) await readFile(`${dir}/${name}`);
  const manifest = JSON.parse(await readFile(`${dir}/manifest.json`, 'utf8'));
  assert.equal(manifest.commit, 'e0a0ea7c66f5178f6862a844945302da42e76bb1');
  assert.match(manifest.artLicense, /CC0/);
  await assert.rejects(access(`${root}/dist/assets/opengfx2`), 'OpenGFX2 (GPL, unresolved) is not in the default public payload');
});

test('OpenGFX2 checkpoint build (OPENGFX=1 only) carries licence, credits, pinned upstream commit and a notice', async (t) => {
  const dir = `${root}/dist/assets/opengfx2`;
  if (!(await access(dir).then(() => true, () => false))) return t.skip('not part of the default cleared payload');
  for (const name of ['buildings.png', 'terrain.png', 'van.png', 'trees.png', 'LICENSE-GPL-2.0.txt', 'CREDITS.md', 'NOTICE.md']) {
    await readFile(`${dir}/${name}`);
  }
  const manifest = JSON.parse(await readFile(`${dir}/manifest.json`, 'utf8'));
  assert.equal(manifest.commit, 'e51dbe9556ca028356a01fb1848c34671daf91ae');
  assert.equal(manifest.license, 'GPL-2.0');
  assert.match(await readFile(`${dir}/LICENSE-GPL-2.0.txt`, 'utf8'), /GNU GENERAL PUBLIC LICENSE\s+Version 2/);
});
