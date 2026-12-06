import { chromium } from 'playwright';
import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
const browser = await chromium.launch({ executablePath: 'C:/Program Files/Google/Chrome/Application/chrome.exe', args: ['--use-angle=swiftshader','--enable-unsafe-swiftshader'] });
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = []; page.on('pageerror', e => errors.push(e.message));
  await page.goto('http://127.0.0.1:8001/#/arena');
  await page.getByRole('slider', { name: 'Replay Turn' }).waitFor({timeout:60000});
  await mkdir('screenshots', { recursive:true });
  await page.screenshot({path:'screenshots/arena-sunset.png'});
  const slider = page.getByRole('slider', { name:'Replay Turn' });
  await page.getByRole('button', { name:'Next Turn', exact:true }).click();
  assert.equal(await slider.inputValue(), '1');
  await page.getByRole('button', { name:'Reset replay', exact:true }).click();
  assert.equal(await slider.inputValue(), '0');
  for (const name of ['Market','Govern','Rules','City Hall','Agents']) {
    const button = page.getByRole('navigation',{name:'Arena panels'}).getByRole('button',{name:new RegExp(name)});
    await button.click(); assert.equal(await button.getAttribute('aria-pressed'),'true');
  }
  await page.setViewportSize({width:390,height:844});
  await page.screenshot({path:'screenshots/arena-sunset-mobile.png',fullPage:true});
  assert.deepEqual(errors,[]);
  console.log('Arena replay controls and panel tabs passed; desktop and mobile screenshots captured.');
} finally { await browser.close(); }
