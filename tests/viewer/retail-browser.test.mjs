import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { mkdir, readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { playbackFixture } from '../../fixtures/viewer/retail-fixture.mjs';

const require = createRequire(new URL('../../apps/web/package.json', import.meta.url));
const { chromium, devices } = require(process.env.PLAYWRIGHT_MODULE ?? 'playwright');
const files = new Map([
  ['/', ['index.html', 'text/html']],
  ['/out/app.js', ['out/app.js', 'text/javascript']],
  ['/out/app.css', ['out/app.css', 'text/css']],
]);
const fixture = { name: 'retail-fixture.json', mimeType: 'application/json',
  buffer: Buffer.from(JSON.stringify(playbackFixture({ completed: true }))) };
const genuineFile = (file) => new URL('../../fixtures/viewer/genuine/' + file, import.meta.url);

async function runBrowser(check) {
  const server = createServer(async (request, response) => {
    try {
      const [path, type] = files.get(request.url);
      const data = await readFile(new URL('../../apps/web/' + path, import.meta.url));
      response.writeHead(200, { 'Content-Type': type }).end(data);
    } catch {
      response.writeHead(404).end();
    }
  });
  await new Promise((done) => server.listen(0, '127.0.0.1', done));
  let browser;
  try {
    browser = await chromium.launch({ headless: true, args: ['--enable-webgl', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    await check(browser, 'http://127.0.0.1:' + server.address().port);
  } finally {
    await browser?.close();
    await new Promise((done) => server.close(done));
  }
}

async function capture(page, name) {
  const directory = name.startsWith('genuine-') ? process.env.LANE_D_GENUINE_SCREENSHOTS : process.env.LANE_D_SCREENSHOTS;
  if (!directory) return;
  await mkdir(directory, { recursive: true });
  await page.screenshot({ path: resolve(directory, name + '.png') });
}

async function load(page, url, file = fixture) {
  await page.goto(url);
  await page.getByRole('checkbox', { name: 'Fixture file' }).check();
  await page.locator('input[type=file]').setInputFiles(file);
  await page.locator('.synthetic-badge').filter({ hasText: 'FIXTURE' }).waitFor({ timeout: 6000 });
  await page.locator('[data-map-ready=true]').waitFor({ timeout: 10000 });
}

async function seek(page, turn) {
  const control = page.getByRole('slider', { name: 'Replay Turn' });
  await control.fill(String(turn));
  await page.getByText('Turn ' + turn + ' / 60', { exact: true }).waitFor();
}

test('retail_viewer_imports_the_genuine_replay_and_standalone_verifier_report', { timeout: 120000 }, async () => {
  await runBrowser(async (browser, url) => {
    const page = await browser.newPage({ viewport: { width: 1440, height: 1080 } });
    const picker = page.locator('input[type=file]');
    const evidence = page.locator('.evidence');
    const replay = await readFile(genuineFile('replay-0.json'));
    const report = await readFile(genuineFile('verifier_output.json'));
    const replayFile = { name: 'replay-0.json', mimeType: 'application/json', buffer: replay };
    const reportFile = { name: 'verifier_output.json', mimeType: 'application/json', buffer: report };
    await page.goto(url);
    await picker.setInputFiles(replayFile);
    await page.locator('[data-map-ready=true]').waitFor({ timeout: 10000 });
    await seek(page, 4);
    await picker.setInputFiles(reportFile);
    await evidence.getByText('Standalone verifier report matched to replay', { exact: true }).waitFor({ timeout: 5000 });
    await page.getByText('Turn 4 / 60', { exact: true }).waitFor();
    assert.equal(await page.getByRole('alert').count(), 0);
    assert.match(await page.locator('.synthetic-badge').innerText(), /P20.*UNCALIBRATED/);
    assert.doesNotMatch(await page.locator('.synthetic-badge').innerText(), /FIXTURE/);
    const output = JSON.parse(report).output;
    for (const dimension of ['evidence', 'commitment', 'transitions', 'validity', 'mode', 'ruleset', 'execution']) {
      const row = evidence.locator('.metrics > div').filter({ has: page.getByText(dimension, { exact: true }) });
      assert.equal(await row.locator('dd').innerText(), output[dimension]);
    }
    assert.equal(await evidence.getByText('EXECUTION_VERIFIED', { exact: true }).count(), 0);
    assert.equal(await evidence.getByText('CALIBRATION_PASSED', { exact: true }).count(), 0);

    const divergent = JSON.parse(report);
    divergent.output.evidence = 'INCOMPLETE';
    await picker.setInputFiles({ ...reportFile, buffer: Buffer.from(JSON.stringify(divergent)) });
    await page.getByRole('alert').filter({ hasText: 'differs from the replay report' }).waitFor();
    await evidence.getByText('COMPLETE', { exact: true }).waitFor();
    await page.getByText('Turn 4 / 60', { exact: true }).waitFor();

    await picker.setInputFiles([reportFile, replayFile]);
    await page.getByText('Turn 0 / 60', { exact: true }).waitFor();
    await evidence.getByText('Standalone verifier report matched to replay', { exact: true }).waitFor();
    assert.equal(await page.getByRole('alert').count(), 0);
    await evidence.scrollIntoViewIfNeeded();
    await capture(page, 'genuine-06-verifier-report');
  });
});

test('retail_viewer_plays_and_rewinds_the_genuine_match', { timeout: 120000 }, async () => {
  await runBrowser(async (browser, url) => {
    const page = await browser.newPage({ viewport: { width: 1440, height: 1080 } });
    page.setDefaultTimeout(10000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto(url);
    await page.locator('input[type=file]').setInputFiles([
      { name: 'replay-0.json', mimeType: 'application/json', buffer: await readFile(genuineFile('replay-0.json')) },
      { name: 'verifier_output.json', mimeType: 'application/json', buffer: await readFile(genuineFile('verifier_output.json')) },
    ]);
    await page.locator('[data-map-ready=true]').waitFor();
    assert.match(await page.locator('.map-stats').innerText(), /12 × 12.*96.*12/s);
    await capture(page, 'genuine-01-genesis-town');
    const directory = page.getByRole('combobox', { name: 'Town directory' });
    const metric = (panel, label) => panel.locator('.metrics > div').filter({ has: page.getByText(label, { exact: true }) }).locator('dd');
    const inspection = page.locator('.town-sidebar details.panel').filter({ has: directory });
    const merchant = page.locator('.town-sidebar details.panel').filter({ has: page.getByRole('heading', { name: 'Merchant inspection' }) });
    const competition = page.locator('.standings');
    await directory.selectOption('npc:11');
    await page.getByText('971.503 GC', { exact: true }).waitFor();
    await seek(page, 60);
    assert.equal(await competition.locator('tr[data-status=ACTIVE]').count(), 6);
    assert.equal(await competition.locator('.rank').filter({ hasText: /^1$/ }).count(), 1);
    assert.equal(await competition.getByText('ACTIVE · BASELINE', { exact: true }).count(), 5);
    await competition.getByText('-118.941 GC', { exact: true }).waitFor();
    await capture(page, 'genuine-05-final-match-standings');

    await seek(page, 2);
    await competition.getByRole('button', { name: 'Manufacturer ACTIVE', exact: true }).click();
    assert.equal(await metric(merchant, 'Trader facilities').innerText(), '1');
    assert.equal(await metric(merchant, 'Production jobs').innerText(), '1');
    await merchant.getByText('produce', { exact: true }).waitFor();
    await merchant.scrollIntoViewIfNeeded();
    await capture(page, 'genuine-02-factory-and-recorded-actions');

    await seek(page, 4);
    await page.getByText('856.503 GC', { exact: true }).waitFor();
    await inspection.getByText(/ONLINE · Turn 4/).waitFor();
    await inspection.scrollIntoViewIfNeeded();
    await capture(page, 'genuine-03-customer-wallet-and-online-purchase');
    const charge = page.locator('.event-scroll button').filter({ hasText: '#289T4' });
    assert.match(await charge.innerText(), /ONLINE_FULFILMENT.*4 GC.*Seat 3 → FEE/s);
    await competition.getByRole('button', { name: 'Trader ACTIVE', exact: true }).click();
    await page.locator('.event-scroll button').filter({ hasText: '#288T4' }).click();
    assert.equal(await metric(merchant, 'Cash').innerText(), '9,680.575 GC');
    await page.getByRole('button', { name: 'Next event' }).click();
    assert.equal(await metric(merchant, 'Cash').innerText(), '9,676.575 GC');
    await capture(page, 'genuine-04-fulfilment-expense');
    await page.getByRole('checkbox', { name: 'Reduced motion' }).uncheck();
    const marker = page.locator('[data-animation=van][data-animation-sequence="290"]');
    let seen = false;
    for (let attempt = 0; attempt < 4 && !seen; attempt++) {
      await seek(page, 4);
      await charge.click();
      await page.getByRole('button', { name: 'Next event' }).click();
      seen = await marker.waitFor({ state: 'attached', timeout: 2500 }).then(() => true, () => false);
    }
    assert.ok(seen, 'recorded online animation for event 290 was never observed');
    await page.getByRole('button', { name: 'Reset replay' }).click();
    await page.getByText('971.503 GC', { exact: true }).waitFor();
    await page.waitForTimeout(1100);
    assert.equal(await page.locator('[data-animation]').count(), 0);

    await page.getByRole('checkbox', { name: 'Reduced motion' }).check();
    await page.getByRole('button', { name: '▶ Play', exact: true }).click();
    await page.getByText('Playing', { exact: true }).waitFor();
    await page.getByText('Turn 1 / 60', { exact: true }).waitFor();
    await seek(page, 0);
    await page.getByText('Paused', { exact: true }).waitFor();
    await page.waitForTimeout(350);
    await page.getByText('Turn 0 / 60', { exact: true }).waitFor();
    assert.deepEqual(errors, []);
  });
});

test('retail_viewer_mobile_fullscreen_seek_and_gestures', { timeout: 120000 }, async () => {
  await runBrowser(async (browser, url) => {
    const context = await browser.newContext({ ...devices['Pixel 7'], reducedMotion: 'reduce' });
    const page = await context.newPage();
    await load(page, url);
    assert.equal(await page.locator('html').evaluate((e) => e.scrollWidth <= innerWidth), true);
    await page.getByRole('button', { name: 'Fullscreen town' }).tap();
    await page.locator('.map-panel:fullscreen, .map-panel[data-expanded=true]').waitFor();
    const map = await page.locator('.map-surface').boundingBox();
    const cdp = await context.newCDPSession(page);
    const touch = (type, points) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: points });
    const x = Math.round(map.x + map.width / 2);
    const y = Math.round(map.y + map.height / 2);
    const zoom = page.locator('.map-tools output');
    const before = await zoom.textContent();
    const camera = page.locator('.map-surface');
    const initialPan = await camera.getAttribute('data-camera-x');
    await touch('touchStart', [{ x, y, id: 1 }]);
    await touch('touchMove', [{ x: x + 48, y: y + 32, id: 1 }]);
    await touch('touchEnd', []);
    assert.notEqual(await camera.getAttribute('data-camera-x'), initialPan);
    await touch('touchStart', [{ x: x - 24, y, id: 1 }, { x: x + 24, y, id: 2 }]);
    await touch('touchMove', [{ x: x - 61, y, id: 1 }, { x: x + 61, y, id: 2 }]);
    await touch('touchEnd', []);
    assert.notEqual(await zoom.textContent(), before);
    await capture(page, '06-mobile-fullscreen');
    await page.getByRole('button', { name: 'Exit fullscreen town' }).tap();
    await seek(page, 60);
    const competition = page.locator('details').filter({ hasText: 'Competition' });
    assert.equal(await competition.evaluate((e) => e.open), false);
    await competition.locator('summary').tap();
    await competition.getByText('SHARED', { exact: false }).first().waitFor();
    await capture(page, '07-mobile-panels');
    const portrait = page.viewportSize();
    await page.setViewportSize({ width: portrait.height, height: portrait.width });
    await page.getByRole('button', { name: 'Fullscreen town' }).tap();
    await page.locator('.map-panel:fullscreen, .map-panel[data-expanded=true]').waitFor();
    const landscape = await page.locator('.map-surface').boundingBox();
    assert(landscape.width > landscape.height);
    await page.getByRole('button', { name: 'Exit fullscreen town' }).tap();
    await page.getByText('Turn 60 / 60', { exact: true }).waitFor();
  });
});

test('retail_viewer_desktop_fixture_inspection_and_live_seek', { timeout: 120000 }, async () => {
  await runBrowser(async (browser, url) => {
    const page = await browser.newPage({ viewport: { width: 1440, height: 1080 } });
    page.setDefaultTimeout(10000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await load(page, url);
    await seek(page, 4);
    await page.getByRole('heading', { name: 'Retail town' }).waitFor();
    assert.match(await page.locator('.map-stats').innerText(), /12 × 12.*96.*12/s);
    await capture(page, '01-overall-city');
    const directory = page.getByRole('combobox', { name: 'Town directory' });
    await directory.selectOption('store:0/0');
    await page.getByText('119 GC', { exact: true }).first().waitFor();
    await page.getByRole('checkbox', { name: 'Store catchments' }).check();
    await page.getByRole('heading', { name: 'Physical store 0' }).waitFor();
    await capture(page, '02-store-and-merchant');
    await directory.selectOption('npc:0');
    await page.getByText('507.269 GC', { exact: true }).waitFor();
    await capture(page, '03-customer-inspection');
    const doc = playbackFixture({ completed: true });
    const online = doc.events.find(e => e.type === 'NPC_PURCHASED' && e.payload.fulfilment);
    const physical = doc.events.find(e => e.type === 'NPC_PURCHASED' && !e.payload.fulfilment);
    const preceding = event => '#' + (Number(event.sequence) - 1) + 'T4';
    for (const [event, kind] of [[physical, 'walk'], [online, 'van']]) {
      // The animation lasts under a second and software WebGL can be slow under load, so retry the
      // (idempotent) step-forward a bounded number of times before failing.
      const marker = page.locator('[data-animation=' + kind + '][data-animation-sequence="' + event.sequence + '"]');
      let seen = false;
      for (let attempt = 0; attempt < 4 && !seen; attempt += 1) {
        await page.locator('.event-scroll button').filter({ hasText: preceding(event) }).click();
        await page.getByRole('button', { name: 'Next event' }).click();
        seen = await marker.waitFor({ state: 'attached', timeout: 2500 }).then(() => true, () => false);
      }
      assert.ok(seen, 'recorded ' + kind + ' animation for event ' + event.sequence + ' was never observed');
      await capture(page, kind === 'walk' ? '08-physical-purchase' : '09-online-fulfilment');
      await page.getByRole('button', { name: 'Reset replay' }).click();
      await page.getByText('746.269 GC', { exact: true }).waitFor();
      await page.waitForTimeout(1100);
      assert.equal(await page.locator('[data-animation]').count(), 0);
      await seek(page, 4);
      await page.getByText('507.269 GC', { exact: true }).waitFor();
    }
    await seek(page, 60);
    const competition = page.locator('details').filter({ has: page.getByRole('heading', { name: 'Competition', exact: true }) });
    assert.equal(await competition.getByText('SHARED', { exact: true }).count(), 2);
    assert.equal(await competition.getByText('BANKRUPT', { exact: true }).count(), 1);
    await capture(page, '04-shared-rank-and-bankruptcy');
    const evidence = page.locator('.evidence');
    await evidence.getByText('EXECUTION_NOT_VERIFIED', { exact: true }).waitFor();
    await evidence.scrollIntoViewIfNeeded();
    await capture(page, '05-evidence');
    const incomplete = { ...fixture, buffer: Buffer.from(JSON.stringify(playbackFixture())) };
    await page.locator('input[type=file]').setInputFiles(incomplete, { timeout: 10000 });
    await page.getByText('Turn 0 / 60', { exact: true }).waitFor();
    assert.equal(await page.getByRole('combobox', { name: 'Town directory' }).locator('optgroup[label=Customers]').count(), 0);
    assert.deepEqual(errors, []);
  });
});
