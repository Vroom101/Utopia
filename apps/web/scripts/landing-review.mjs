import { chromium } from 'playwright';
import { mkdir } from 'node:fs/promises';
import assert from 'node:assert/strict';
const browser = await chromium.launch({ executablePath: 'C:/Program Files/Google/Chrome/Application/chrome.exe', args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
try {
  await mkdir('screenshots', { recursive: true });
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = []; page.on('pageerror', error => errors.push(error.message));
  await page.goto('http://127.0.0.1:8001/');
  await page.getByRole('heading', { name: 'Utopia', exact: true }).waitFor();
  assert.ok(await page.evaluate(async () => { const img = new Image(); img.src = '/assets/utopia-sunset-hero.png'; await img.decode(); return img.naturalWidth > 0; }));
  await page.screenshot({ path: 'screenshots/landing-desktop.png', fullPage: true });
  await page.getByRole('link', { name: /Watch Arena/ }).click();
  await page.waitForURL(/arena/);
  await page.goto('http://127.0.0.1:8001/');
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: 'screenshots/landing-mobile.png', fullPage: true });
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  assert.deepEqual(errors, []);
  console.log('Landing image, desktop, mobile, and arena navigation passed.');
} finally { await browser.close(); }
