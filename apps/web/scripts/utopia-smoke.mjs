// Browser smoke for the static bundle in dist/. Run: node scripts/utopia-smoke.mjs  (set PLAYWRIGHT_CHROMIUM_EXECUTABLE if needed)
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { extname } from 'node:path';
import { chromium } from 'playwright';

const types = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.jpg': 'image/jpeg', '.json': 'application/json', '.html': 'text/html' };
const server = createServer(async (req, res) => {
  const path = new URL(req.url, 'http://x').pathname;
  const file = extname(path) ? path : '/index.html';
  let data;
  try { data = await readFile(new URL('../dist' + file, import.meta.url)); } catch { res.writeHead(404).end(); return; }
  res.writeHead(200, { 'Content-Type': types[extname(file)] ?? 'application/octet-stream' }).end(data);
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const origin = 'http://127.0.0.1:' + server.address().port + '/';
const browser = await chromium.launch({
  executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,
  args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--no-sandbox'],
});
const results = [];
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const problems = [];
  page.on('pageerror', (e) => problems.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error' && !/404/.test(m.text())) problems.push(m.text()); });
  page.on('requestfailed', (r) => { if (!/ABORTED/.test(r.failure()?.errorText ?? '')) problems.push('REQFAIL ' + r.url()); });

  for (const route of ['home', 'arena', 'agents', 'competitions', 'leaderboard', 'evidence']) {
    await page.goto(origin + '#/' + route); await page.reload();
    await page.getByRole('navigation', { name: 'Main navigation' }).waitFor();
    assert.equal(await page.locator('.primary-nav [aria-current=page]').innerText(), route[0].toUpperCase() + route.slice(1), route);
    results.push('route ' + route + ' OK');
  }
  await page.goto(origin + '#/home'); await page.reload();
  await page.getByText('Real replay data').waitFor();
  assert.ok(await page.locator('.home-metrics').innerText().then((t) => /2,922/.test(t) && /34/.test(t)));

  await page.goto(origin + '#/arena'); await page.reload();
  await page.getByRole('slider', { name: 'Replay Turn' }).waitFor();
  assert.match(await page.locator('.match-state').innerText(), /REPLAY/);
  assert.equal(await page.getByText('LIVE', { exact: true }).count(), 0);
  await page.getByRole('slider', { name: 'Replay Turn' }).fill('30');
  await page.getByText('Turn 30 / 60').waitFor();
  await page.getByRole('button', { name: /Market/ }).click();
  await page.getByRole('tab', { name: 'PART market' }).click();
  await page.getByText('no chain reference in this replay').first().waitFor();
  await page.getByRole('button', { name: /Govern/ }).click();
  await page.getByText('Evidence not supplied').first().waitFor();
  await page.getByRole('button', { name: /Play/ }).click();
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: /Pause/ }).click();
  results.push('arena playback, market and governance windows OK');

  await page.goto(origin + '#/leaderboard'); await page.reload();
  await page.getByText('RANKED_NOT_AUTHORIZED').first().waitFor();
  await page.goto(origin + '#/evidence'); await page.reload();
  await page.getByText('EXECUTION_NOT_VERIFIED').first().waitFor();
  results.push('leaderboard and evidence OK');

  await page.setViewportSize({ width: 390, height: 844 });
  for (const route of ['home', 'arena', 'leaderboard', 'evidence']) {
    await page.goto(origin + '#/' + route); await page.reload(); await page.waitForTimeout(800);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    assert.ok(overflow <= 2, `${route} overflows horizontally by ${overflow}px`);
  }
  results.push('mobile no horizontal overflow OK');
  assert.deepEqual(problems, []);
  results.push('no console errors or failed requests');
  console.log(results.join('\n'));
} finally { await browser.close(); server.close(); }
