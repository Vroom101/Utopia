import { chromium } from 'playwright';
const browser = await chromium.launch({ executablePath: 'C:/Program Files/Google/Chrome/Application/chrome.exe', args: ['--use-angle=swiftshader','--enable-unsafe-swiftshader'] });
try {
 const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
 await page.goto('http://127.0.0.1:8001/#/arena');
 await page.locator('canvas').first().waitFor({ timeout: 60000 });
 await page.waitForTimeout(3000);
 await page.screenshot({path:'assets/home-arena-preview.png'});
} finally { await browser.close(); }
