import assert from 'node:assert/strict';
import { chromium } from 'playwright';
import { mkdir, writeFile } from 'node:fs/promises';
const browser=await chromium.launch({executablePath:'C:/Program Files/Google/Chrome/Application/chrome.exe',args:['--use-angle=swiftshader','--enable-unsafe-swiftshader']});
const results=[];
try {
 await mkdir('screenshots',{recursive:true});
 for(const size of [72,144,256,512]) {
  const page=await browser.newPage({viewport:{width:1440,height:1000}}), errors=[];
  page.on('pageerror',e=>errors.push(e.message));
  const started=Date.now();
  await page.goto(`http://127.0.0.1:8000/?world=${size}`);
  await page.locator('input[type=file]').first().setInputFiles('../../fixtures/viewer/genuine_coverage_G01/replay-0.json');
  const surface=page.locator('[data-map-ready=true]'); await surface.waitFor({timeout:60000});
  const loadingMs=Date.now()-started;
  await page.screenshot({path:`screenshots/metropolis-${size}-core.png`});
  if(size>72) {
   await page.locator('#city-district').selectOption('district:112:112');
   await page.waitForFunction(()=>Number(document.querySelector('[data-map-ready]')?.dataset.loadedChunks)>0);
   await page.screenshot({path:`screenshots/metropolis-${size}-expansion.png`});
  }
  const metrics=await page.evaluate(()=>new Promise(resolve=>{
   const intervals=[]; let last=performance.now();
   const finish=()=>resolve({samples:intervals.length,meanFrameMs:intervals.length?intervals.reduce((a,b)=>a+b,0)/intervals.length:null,
     heapBytes:performance.memory?.usedJSHeapSize??null,...document.querySelector('[data-map-ready]').dataset});
   setTimeout(finish,3000);
   function tick(now){ intervals.push(now-last);last=now;if(intervals.length<60) requestAnimationFrame(tick);
    else finish(); }
   requestAnimationFrame(tick);
  }));
  await page.getByRole('button',{name:'Fit town',exact:true}).click();
  await page.screenshot({path:`screenshots/metropolis-${size}-overview.png`});
  await page.locator('#city-district').selectOption('financial');
  await page.getByRole('slider',{name:'Replay Turn'}).fill('2');
  await page.getByRole('button',{name:'Reset replay',exact:true}).click();
  await page.waitForFunction(()=>document.querySelector('[data-map-ready]')?.dataset.occupiedSites==='0');
  assert.deepEqual(errors,[]); results.push({size,loadingMs,metrics}); await page.close();
 }
 await writeFile('screenshots/world-metrics.json',JSON.stringify(results,null,2)); console.log(JSON.stringify(results,null,2));
} finally {await browser.close();}
