import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { mkdir, readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { test } from 'node:test';
import { ReplayPlayer } from '../../apps/web/src/replay/index.ts';

const require = createRequire(new URL('../../apps/web/package.json', import.meta.url));
const { chromium } = require(process.env.PLAYWRIGHT_MODULE ?? 'playwright');
const files = new Map([
  ['/', ['index.html', 'text/html']],
  ['/out/app.js', ['out/app.js', 'text/javascript']],
  ['/out/app.css', ['out/app.css', 'text/css']],
]);
const g01 = (file) => new URL((process.env.COVERAGE_G01_DIR ?? '../../fixtures/viewer/genuine_coverage_G01/') + file, import.meta.url);
const replay = JSON.parse(await readFile(g01('replay-0.json')));
const report = JSON.parse(await readFile(g01('verifier_output.json')));
const reference = new ReplayPlayer();
reference.loadRetail(replay, report);

async function runBrowser(check) {
  const server = createServer(async (request, response) => {
    try {
      const [path, type] = files.get(request.url);
      response.writeHead(200, { 'Content-Type': type }).end(await readFile(new URL('../../apps/web/' + path, import.meta.url)));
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
  const directory = process.env.LANE_D_COVERAGE_SCREENSHOTS;
  if (!directory) return;
  await mkdir(directory, { recursive: true });
  await page.screenshot({ path: resolve(directory, name + '.png') });
}

const gc = (mgc) => {
  const value = BigInt(mgc);
  const abs = value < 0n ? -value : value;
  const whole = (abs / 1000n).toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const fraction = (abs % 1000n).toString().padStart(3, '0').replace(/0+$/, '');
  return (value < 0n ? '-' : '') + whole + (fraction ? '.' + fraction : '') + ' GC';
};
const cashAt = (seat, turn, sequence) => reference.seekRetail(String(turn), sequence === undefined ? undefined : String(sequence)).seats[seat].cashMgc;

async function open(browser, url) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 1080 } });
  page.setDefaultTimeout(10000);
  page.errors = [];
  page.on('pageerror', (error) => page.errors.push(error.message));
  await page.goto(url);
  await page.locator('input[type=file]').setInputFiles([
    { name: 'replay-0.json', mimeType: 'application/json', buffer: await readFile(g01('replay-0.json')) },
    { name: 'verifier_output.json', mimeType: 'application/json', buffer: await readFile(g01('verifier_output.json')) },
  ]);
  await page.locator('[data-map-ready=true]').waitFor({ timeout: 15000 });
  return page;
}

async function seek(page, turn) {
  await page.getByRole('slider', { name: 'Replay Turn' }).fill(String(turn));
  await page.getByText('Turn ' + turn + ' / 60', { exact: true }).waitFor();
}

// Position the cursor exactly on a recorded event using only the public controls (slider, ticker, Previous/Next event).
async function gotoEvent(page, sequence) {
  const index = replay.events.findIndex((event) => event.sequence === String(sequence));
  const { turn } = replay.events[index];
  const lastOfTurn = replay.events.findLastIndex((event) => event.turn === turn);
  const lastOfPrevious = replay.events.findLastIndex((event) => Number(event.turn) < Number(turn));
  // Slider fills are no-ops on the current Turn, so start every positioning from the reset genesis cursor.
  await page.getByRole('button', { name: 'Reset replay' }).click();
  await page.getByText('Turn 0 / 60', { exact: true }).waitFor();
  if (lastOfTurn - index <= 15) {
    await seek(page, turn);
    await page.locator('.event-scroll button').filter({ hasText: '#' + sequence + 'T' + turn }).click();
  } else {
    await seek(page, Number(turn) - 1);
    for (let step = 0; step < index - lastOfPrevious; step++) await page.getByRole('button', { name: 'Next event' }).click();
  }
  await page.locator('.event-scroll button[aria-current=true]').filter({ hasText: '#' + sequence + 'T' + turn }).waitFor();
}

const panels = (page) => {
  const directory = page.getByRole('combobox', { name: 'Town directory' });
  return {
    directory,
    inspection: page.locator('.town-sidebar details.panel').filter({ has: directory }),
    merchant: page.locator('.town-sidebar details.panel').filter({ has: page.getByRole('heading', { name: 'Merchant inspection' }) }),
    competition: page.locator('.standings'),
    metric: (panel, label) => panel.locator('.metrics > div').filter({ has: page.getByText(label, { exact: true }) }).locator('dd'),
  };
};

// Wait for a transient animation marker, retrying the idempotent step-forward because software WebGL can be slow.
async function observeAnimation(page, kind, sequence) {
  const marker = page.locator('[data-animation=' + kind + '][data-animation-sequence="' + sequence + '"]');
  for (let attempt = 0; attempt < 4; attempt++) {
    await gotoEvent(page, Number(sequence) - 1);
    await page.getByRole('button', { name: 'Next event' }).click();
    if (await marker.waitFor({ state: 'attached', timeout: 2500 }).then(() => true, () => false)) return;
  }
  assert.fail('recorded ' + kind + ' animation for event ' + sequence + ' was never observed');
}

test('coverage_g01_viewer_shows_store_construction_and_next_start_activation', { timeout: 180000 }, async () => {
  await runBrowser(async (browser, url) => {
    const page = await open(browser, url);
    const { directory, inspection, metric, competition } = panels(page);
    assert.match(await page.locator('.synthetic-badge').innerText(), /P20.*UNCALIBRATED/);
    assert.match(await page.locator('.map-stats').innerText(), /12 × 12.*96.*12/s);

    await gotoEvent(page, 31);
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /RETAIL_STORE_BUILT Seat 0/);
    await directory.selectOption('store:0/4');
    assert.equal(await metric(inspection, 'Listing').innerText(), 'PENDING');
    assert.equal(await metric(inspection, 'Target GOODS').innerText(), '12');
    assert.equal(await metric(inspection, 'Ask per GOODS').innerText(), '20 GC');
    await capture(page, 'g01-01-store-construction-turn-1');

    await gotoEvent(page, 51);
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /RETAIL_STORE_BUILT Seat 2/);
    await gotoEvent(page, 64);
    await directory.selectOption('store:0/4');
    assert.equal(await metric(inspection, 'Listing').innerText(), 'PENDING');
    await gotoEvent(page, 65);
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /RETAIL_STORE_ACTIVATED Seat 0/);
    assert.equal(await metric(inspection, 'Listing').innerText(), 'ACTIVE');
    await gotoEvent(page, 66);
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /RETAIL_STORE_ACTIVATED Seat 2/);
    await capture(page, 'g01-02-store-activation-turn-2');

    // backward seek across the activation Turn
    await seek(page, 1);
    await directory.selectOption('store:0/4');
    assert.equal(await metric(inspection, 'Listing').innerText(), 'PENDING');
    await seek(page, 2);
    assert.equal(await metric(inspection, 'Listing').innerText(), 'ACTIVE');
    assert.equal(await competition.locator('tr[data-status=ACTIVE]').count(), 6);
    assert.deepEqual(page.errors, []);
  });
});

test('coverage_g01_viewer_plays_physical_purchase_and_online_fulfilment_with_fee', { timeout: 180000 }, async () => {
  await runBrowser(async (browser, url) => {
    const page = await open(browser, url);
    const { directory, inspection, merchant, competition, metric } = panels(page);
    await page.getByRole('checkbox', { name: 'Reduced motion' }).uncheck();

    await observeAnimation(page, 'walk', '186');
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /NPC_PURCHASED 1 GOODS · STORE · 20 GC each · Seat 0/);
    await directory.selectOption('store:0/4');
    await capture(page, 'g01-03-physical-npc-purchase');
    await page.getByRole('button', { name: 'Reset replay' }).click();
    await page.getByText('Turn 0 / 60', { exact: true }).waitFor();
    await page.waitForTimeout(1100);
    assert.equal(await page.locator('[data-animation]').count(), 0);

    await observeAnimation(page, 'van', '299');
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /NPC_PURCHASED 1 GOODS · ONLINE · 100 GC each · Seat 1/);
    await capture(page, 'g01-04-online-fulfilment');
    // step-wise exact cash around the fulfilment fee (Seat 1, Producer)
    await page.locator('.event-scroll button').filter({ hasText: '#297T6' }).click();
    await competition.getByRole('button', { name: 'Producer ACTIVE', exact: true }).click();
    assert.equal(await metric(merchant, 'Cash').innerText(), gc(cashAt(1, 6, 297)));
    await page.getByRole('button', { name: 'Next event' }).click();
    const fee = page.locator('.event-scroll button[aria-current=true]');
    assert.match(await fee.innerText(), /ONLINE_FULFILMENT · 4 GC · Seat 1 → FEE/);
    assert.equal(await metric(merchant, 'Cash').innerText(), gc(BigInt(cashAt(1, 6, 297)) - 4000n));
    assert.equal(BigInt(cashAt(1, 6, 297)) - BigInt(cashAt(1, 6, 298)), 4000n);

    // reset and stale animation cancellation
    await page.getByRole('button', { name: 'Reset replay' }).click();
    await page.getByText('Turn 0 / 60', { exact: true }).waitFor();
    await page.waitForTimeout(1100);
    assert.equal(await page.locator('[data-animation]').count(), 0);
    // a backward seek cancels an animation started a moment earlier
    await observeAnimation(page, 'van', '299');
    await seek(page, 1);
    await page.waitForTimeout(1100);
    assert.equal(await page.locator('[data-animation]').count(), 0);
    await seek(page, 6);
    assert.equal(await page.locator('[data-animation]').count(), 0);
    assert.deepEqual(page.errors, []);
    void inspection;
  });
});

test('coverage_g01_viewer_shows_seat_3_inactivity_and_seat_2_bankruptcy_at_turn_18', { timeout: 240000 }, async () => {
  await runBrowser(async (browser, url) => {
    const page = await open(browser, url);
    const { directory, merchant, competition, metric } = panels(page);
    await page.getByRole('checkbox', { name: 'Reduced motion' }).check();

    await gotoEvent(page, 167);
    assert.equal(await competition.locator('tr[data-status=INACTIVE]').count(), 0);
    await gotoEvent(page, 168);
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /RUNTIME_FAILURE Seat 3/);
    assert.equal(await competition.locator('tr[data-status=INACTIVE]').count(), 1);
    await competition.getByRole('button', { name: 'Trader INACTIVE', exact: true }).click();
    assert.equal(await metric(merchant, 'Cash').innerText(), '10,000 GC');
    assert.equal(await metric(merchant, 'Tool attempts').innerText(), reference.seekRetail('4', '168').seats[3].attemptsUsed);

    await gotoEvent(page, 1036);
    await competition.getByRole('button', { name: 'Manufacturer ACTIVE', exact: true }).click();
    assert.equal(await metric(merchant, 'Cash').innerText(), gc(cashAt(2, 18, 1036)));
    assert.equal(await metric(merchant, 'Physical stores').innerText(), '1');
    assert.equal(await metric(merchant, 'Online outlet').innerText(), 'Open');
    assert.equal(await metric(merchant, 'RAW').innerText(), '636');
    await gotoEvent(page, 1037);
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /BANKRUPTCY_SEIZURE · 27.3 GC · Seat 2 → SEIZURE/);
    assert.equal(await metric(merchant, 'Cash').innerText(), '0 GC');
    await gotoEvent(page, 1038);
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /RESOURCE_DESTROYED 636 RAW · Seat 2/);
    assert.equal(await metric(merchant, 'RAW').innerText(), '0');
    assert.equal(await competition.locator('tr[data-status=BANKRUPT]').count(), 0);
    await gotoEvent(page, 1039);
    assert.match(await page.locator('.event-scroll button[aria-current=true]').innerText(), /BANKRUPTCY Seat 2/);
    assert.equal(await competition.locator('tr[data-status=BANKRUPT]').count(), 1);
    await competition.getByRole('button', { name: 'Manufacturer BANKRUPT', exact: true }).click();
    assert.equal(await metric(merchant, 'Physical stores').innerText(), '0');
    assert.equal(await metric(merchant, 'Online outlet').innerText(), '—');
    assert.equal(await metric(merchant, 'Cash').innerText(), '0 GC');
    await directory.selectOption('store:2/11').then(() => assert.fail('bankrupt Seat 2 store 11 must be gone'), () => undefined);
    // the recorded events of Turn 18 stay on the ticker with the seizure and destruction
    const ticker = await page.locator('.event-scroll').innerText();
    assert.match(ticker, /BANKRUPTCY_SEIZURE/);
    assert.match(ticker, /RESOURCE_DESTROYED/);
    await capture(page, 'g01-05-bankruptcy-turn-18');

    // backward seek across the bankruptcy Turn, then forward again
    await seek(page, 17);
    await competition.getByRole('button', { name: 'Manufacturer ACTIVE', exact: true }).click();
    assert.equal(await metric(merchant, 'Physical stores').innerText(), '1');
    assert.equal(await metric(merchant, 'RAW').innerText(), '606');
    assert.equal(await competition.locator('tr[data-status=BANKRUPT]').count(), 0);
    await seek(page, 18);
    assert.equal(await competition.locator('tr[data-status=BANKRUPT]').count(), 1);
    assert.deepEqual(page.errors, []);
  });
});

test('coverage_g01_viewer_shows_final_standings_balances_and_the_real_verifier_report', { timeout: 180000 }, async () => {
  await runBrowser(async (browser, url) => {
    const page = await open(browser, url);
    const { competition } = panels(page);
    const evidence = page.locator('.evidence');
    await seek(page, 60);
    assert.equal(await competition.locator('tr[data-status=ACTIVE]').count(), 4);
    assert.equal(await competition.locator('tr[data-status=BANKRUPT]').count(), 1);
    assert.equal(await competition.locator('tr[data-status=INACTIVE]').count(), 1);
    assert.equal(await competition.locator('.rank').filter({ hasText: /^1$/ }).count(), 1);
    const final = reference.seekRetail('60');
    const rows = (await competition.locator('tbody tr').allInnerTexts()).map((row) => row.replace(/\s+/g, ' '));
    // at the final position the Competition table shows the recorded MATCH_END marked profit in place of cash
    for (const [index, { profitMgc }] of final.finalMarks.entries()) assert.ok(rows[index].includes(gc(profitMgc)), 'marked profit for Seat ' + index + ': ' + rows[index]);
    await competition.getByText('-4,429.5 GC', { exact: true }).waitFor();
    assert.equal(final.seats.reduce((sum, { cashMgc }) => sum + BigInt(cashMgc), 0n), 45554950n);
    await capture(page, 'g01-06-final-standings');

    await evidence.getByText('Standalone verifier report matched to replay', { exact: true }).waitFor();
    const output = report.output;
    assert.equal(output.execution, 'EXECUTION_NOT_VERIFIED');
    for (const dimension of ['evidence', 'commitment', 'transitions', 'validity', 'mode', 'ruleset', 'execution']) {
      const row = evidence.locator('.metrics > div').filter({ has: page.getByText(dimension, { exact: true }) });
      assert.equal(await row.locator('dd').innerText(), output[dimension]);
    }
    assert.match(await page.locator('.synthetic-badge').innerText(), /P20.*UNCALIBRATED/);
    assert.equal(await evidence.getByText('EXECUTION_NOT_VERIFIED', { exact: true }).count() > 0, true);
    assert.equal(await evidence.getByText('EXECUTION_VERIFIED', { exact: true }).count(), 0);
    assert.equal(await evidence.getByText('CALIBRATION_PASSED', { exact: true }).count(), 0);
    await evidence.scrollIntoViewIfNeeded();
    await capture(page, 'g01-07-verifier-report');
    assert.equal(await page.getByRole('alert').count(), 0);
    assert.deepEqual(page.errors, []);
  });
});
