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
const replay = JSON.parse(await readFile(new URL('../dist/assets/matches/qual2/replay-viewer-input.json', import.meta.url), 'utf8'));
const count = (type) => replay.events.filter((e) => e.type === type).length;
const expected = { events: replay.events.length, swaps: count('SWAP_EXECUTED'), shocks: count('SHOCK_APPLIED') };
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const problems = [];
  page.on('pageerror', (e) => problems.push(String(e)));
  page.on('console', (m) => { if (m.type() === 'error') problems.push(m.text()); });
  page.on('response', (r) => { if (r.status() >= 400) problems.push('HTTP ' + r.status() + ' ' + r.url()); });
  page.on('requestfailed', (r) => { if (!/ABORTED/.test(r.failure()?.errorText ?? '')) problems.push('REQFAIL ' + r.url()); });

  for (const route of ['home', 'arena', 'agents', 'competitions', 'leaderboard', 'evidence']) {
    await page.goto(origin + '#/' + route); await page.reload();
    await page.getByRole('navigation', { name: 'Main navigation' }).waitFor();
    assert.equal(await page.locator('.primary-nav [aria-current=page]').innerText(), route[0].toUpperCase() + route.slice(1), route);
    results.push('route ' + route + ' OK');
  }
  await page.goto(origin + '#/home'); await page.reload();
  await page.getByText('Genuine Qual2 replay loads automatically').waitFor();
  const metrics = await page.locator('.home-metrics').innerText();
  assert.ok(metrics.includes(expected.events.toLocaleString('en-US')) && metrics.includes(String(expected.swaps)), 'home metrics come from the Qual2 replay');

  await page.goto(origin + '#/arena'); await page.reload();
  await page.getByRole('slider', { name: 'Replay Turn' }).waitFor();
  assert.match(await page.locator('.match-state').innerText(), /REPLAY/);
  assert.equal(await page.getByText('LIVE', { exact: true }).count(), 0);
  await page.getByRole('slider', { name: 'Replay Turn' }).fill('30');
  await page.getByText('Turn 30 / 60').waitFor();
  // Minimap: viewport indicator navigation moves the camera but never the replay position.
  const surface = page.locator('.map-surface');
  await page.locator('.minimap canvas').waitFor();
  const camBefore = await surface.evaluate((el) => el.dataset.cameraX + ',' + el.dataset.cameraY);
  const box = await page.locator('.minimap canvas').boundingBox();
  await page.mouse.click(box.x + box.width * 0.2, box.y + box.height * 0.3);
  await page.waitForTimeout(400);
  const camAfter = await surface.evaluate((el) => el.dataset.cameraX + ',' + el.dataset.cameraY);
  assert.notEqual(camBefore, camAfter, 'minimap click pans the camera');
  await page.getByText('Turn 30 / 60').waitFor();
  // Building inspection: genuine hub and a vacant retail plot.
  await page.getByRole('button', { name: /Inspect/ }).click();
  await page.locator('#town-directory').selectOption('hub:ONLINE');
  await page.getByRole('region', { name: 'Online fulfilment hub' }).getByText('Online sellers active').waitFor();
  await page.locator('#town-directory').selectOption({ index: 1 });
  await page.getByText('Vacant plot').first().waitFor();
  await page.getByRole('slider', { name: 'Replay Turn' }).fill('60');
  await page.locator('#town-directory').selectOption('store:5/8');
  await page.getByRole('region', { name: 'Physical store 8' }).getByText('Open', { exact: true }).waitFor();
  await page.getByRole('slider', { name: 'Replay Turn' }).fill('30');
  await page.getByLabel('ENS names').waitFor();
  await page.waitForFunction(() => !document.querySelector('label input[type=checkbox][disabled]') || true);
  assert.equal(await page.getByLabel('ENS names').isEnabled(), true, 'ENS overlay enabled by the verified Sepolia manifest');
  await page.getByLabel('ENS names').check();
  await page.locator('.ens-label').first().waitFor();
  await page.getByLabel('ENS names').uncheck();
  await page.getByRole('button', { name: /ENS City Hall/ }).first().focus();
  await page.keyboard.press('Enter');
  await page.getByRole('region', { name: 'ENS City Hall' }).getByText('utopia.eth').first().waitFor();
  await page.getByRole('region', { name: 'ENS City Hall' }).getByText('PENDING').first().waitFor();
  assert.ok((await page.locator('.city-hall a[href^="https://sepolia.etherscan.io/tx/0x"]').count()) >= 2, 'Sepolia transactions link to Etherscan');
  await page.getByRole('button', { name: /^holder\.utopia\.eth/ }).click();
  await page.getByText('Seat 1 · Buy and Hold').first().waitFor();
  results.push('minimap navigation, building inspection, ENS labels and City Hall (keyboard-opened) OK');
  await page.getByRole('button', { name: /Market/ }).click();
  await page.getByRole('tab', { name: 'RAW market' }).click();
  await page.getByText(/Local chain 31337 \(not public\) · tx 0x/).first().waitFor();
  await page.getByText(/Supply shock INJECT/).first().waitFor();
  assert.equal(await page.locator('a[href*="etherscan"]').count(), 0, 'no public explorer link for local transactions');
  await page.getByRole('tab', { name: 'PART market' }).click();
  await page.getByRole('button', { name: /Govern/ }).click();
  await page.getByText('Evidence not supplied').first().waitFor();
  await page.getByRole('button', { name: /Play/ }).click();
  await page.waitForTimeout(1500);
  await page.getByRole('button', { name: /Pause/ }).click();
  results.push('arena playback, market and governance windows OK');

  await page.goto(origin + '#/leaderboard'); await page.reload();
  await page.getByText('RANKED_NOT_AUTHORIZED').first().waitFor();
  for (const name of ['Adaptive', 'Trader', 'Producer', 'Manufacturer', 'Buy and Hold', 'Idle']) await page.getByText(new RegExp('^\\s*' + name + '\\b')).first().waitFor();
  await page.goto(origin + '#/evidence'); await page.reload();
  await page.getByText('EXECUTION_NOT_VERIFIED').first().waitFor();
  await page.getByText('CONTRACT_BACKED_VERIFIED').first().waitFor();
  await page.getByText(/Local chain 31337/).first().waitFor();
  await page.getByText('Native strategy roster').waitFor();
  await page.getByText(/not ENS names/).waitFor();
  assert.equal(await page.locator('a[href*="etherscan"]').count(), 0);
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
