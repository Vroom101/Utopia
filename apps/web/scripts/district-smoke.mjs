import assert from 'node:assert/strict';
import { chromium } from 'playwright';
import { mkdir } from 'node:fs/promises';

const browser = await chromium.launch({ executablePath: 'C:/Program Files/Google/Chrome/Application/chrome.exe', args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
try {
  await mkdir('screenshots', { recursive: true });
  const index = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
  await index.goto('http://127.0.0.1:8000/?world=144');
  await index.locator('input[type=file]').first().setInputFiles('../../fixtures/viewer/genuine_coverage_G01/replay-0.json');
  await index.locator('[data-map-ready=true]').waitFor({ timeout: 60000 });
  const ids = await index.locator('#city-district option').evaluateAll(options => options.map(option => option.value).filter(value => value.startsWith('district:')));
  await index.close();
  assert.ok(ids.length > 0, 'expanded districts are missing from the selector');
  for (const id of ids) {
    const clean = id.replaceAll(':', '-');
    const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
    await page.goto('http://127.0.0.1:8000/?world=144');
    await page.locator('input[type=file]').first().setInputFiles('../../fixtures/viewer/genuine_coverage_G01/replay-0.json');
    await page.locator('[data-map-ready=true]').waitFor({ timeout: 60000 });
    await page.locator('#city-district').selectOption(id);
    await page.waitForTimeout(700);
    await page.screenshot({ path: `screenshots/district-${clean}-overview.png` });
    await page.getByRole('button', { name: 'Zoom in', exact: true }).click();
    await page.waitForTimeout(700);
    await page.screenshot({ path: `screenshots/district-${clean}-detail.png` });
    await page.close();
  }
  console.log(`Captured ${ids.length} expanded district overview/detail pairs.`);
} finally {
  await browser.close();
}
