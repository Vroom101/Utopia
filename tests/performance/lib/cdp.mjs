import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';

// Minimal Chrome DevTools Protocol client (stdlib only: global fetch + WebSocket) for frame-interval capture.

/** Find an installed Playwright headless Chromium shell, or null. */
export function findChromium() {
  if (process.env.PERF_CHROMIUM && existsSync(process.env.PERF_CHROMIUM)) return process.env.PERF_CHROMIUM;
  const base = join(process.env.LOCALAPPDATA ?? join(homedir(), 'AppData', 'Local'), 'ms-playwright');
  if (!existsSync(base)) return null;
  const dirs = readdirSync(base).filter(d => d.startsWith('chromium_headless_shell-')).sort().reverse();
  for (const d of dirs) {
    const exe = join(base, d, 'chrome-headless-shell-win64', 'chrome-headless-shell.exe');
    if (existsSync(exe)) return exe;
  }
  return null;
}

export const SYNTHETIC_PAGE = (frames) => `data:text/html,<canvas id=c width=256 height=256></canvas><script>
window.__run=(n)=>new Promise(res=>{const ts=[];const gl=document.getElementById('c').getContext('webgl');
let ren=null;if(gl){const e=gl.getExtension('WEBGL_debug_renderer_info');ren=e?gl.getParameter(e.UNMASKED_RENDERER_WEBGL):gl.getParameter(gl.RENDERER);}
const f=(t)=>{ts.push(t);if(gl){gl.clearColor((ts.length%2),0,0,1);gl.clear(gl.COLOR_BUFFER_BIT);}
if(ts.length<n)requestAnimationFrame(f);else res({ts,renderer:ren,dpr:devicePixelRatio,ua:navigator.userAgent});};requestAnimationFrame(f);});
</script>#frames=${frames}`;

export async function captureFrames({ exe, url, frames = 120, timeoutMs = 30000, viewport = { width: 1280, height: 720 }, dpr = 1 }) {
  const profile = mkdtempSync(join(tmpdir(), 'perf-chromium-'));
  const args = ['--headless', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--enable-webgl', '--use-angle=swiftshader',
    '--enable-unsafe-swiftshader', '--no-first-run', '--disable-extensions', `--window-size=${viewport.width},${viewport.height}`, 'about:blank'];
  const proc = spawn(exe, args, { stdio: ['ignore', 'ignore', 'pipe'], windowsHide: true });
  const deadline = Date.now() + timeoutMs;
  try {
    const wsUrl = await new Promise((resolve, reject) => {
      let err = '';
      const t = setTimeout(() => reject(new Error('browser start timeout')), Math.min(15000, timeoutMs));
      proc.stderr.on('data', (d) => {
        err += d.toString();
        const m = err.match(/DevTools listening on (ws:\/\/\S+)/);
        if (m) { clearTimeout(t); resolve(m[1]); }
      });
      proc.once('exit', (c) => reject(new Error(`browser exited early (${c})`)));
    });
    const port = new URL(wsUrl).port;
    const target = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, { method: 'PUT' })).json();
    const ws = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((res, rej) => { ws.onopen = res; ws.onerror = () => rej(new Error('cdp connect failed')); });
    let id = 0;
    const pending = new Map();
    ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id && pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); } };
    const send = (method, params = {}) => new Promise((resolve, reject) => {
      const mid = ++id;
      const t = setTimeout(() => { pending.delete(mid); reject(new Error(`cdp timeout ${method}`)); }, Math.max(1000, deadline - Date.now()));
      pending.set(mid, (d) => { clearTimeout(t); d.error ? reject(new Error(d.error.message)) : resolve(d.result); });
      ws.send(JSON.stringify({ id: mid, method, params }));
    });
    await send('Emulation.setDeviceMetricsOverride', { width: viewport.width, height: viewport.height, deviceScaleFactor: dpr, mobile: false });
    await send('Page.enable');
    await send('Page.navigate', { url: url ?? SYNTHETIC_PAGE(frames) });
    await new Promise((r) => setTimeout(r, 500));
    const out = await send('Runtime.evaluate', { expression: `window.__run(${frames})`, awaitPromise: true, returnByValue: true });
    if (out.exceptionDetails) throw new Error(out.exceptionDetails.text);
    const version = await (await fetch(`http://127.0.0.1:${port}/json/version`)).json();
    ws.close();
    return { ...out.result.value, browserVersion: version.Browser };
  } finally {
    proc.kill();
    await new Promise((r) => setTimeout(r, 300));
    try { rmSync(profile, { recursive: true, force: true }); } catch { /* best effort */ }
  }
}
