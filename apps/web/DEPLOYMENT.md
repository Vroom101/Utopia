# Utopia static spectator deployment

The web app is a static esbuild bundle. From `apps/web`, run:

```sh
corepack pnpm install --frozen-lockfile
pnpm build
pnpm deploy:prepare
```

Publish the generated `dist/` directory. The Netlify configuration in this folder runs the same commands and rewrites deep links to `index.html`; bundle and asset URLs are root-relative so direct links do not resolve assets beneath a nested path.

The preparation step copies the complete `assets/` directory, including the isometric sprite atlas and the valley background used on the title screen. No API server is required for the spectator UI. Replay URLs must allow browser CORS access; ENS reads use the selected chain's public RPC unless an operator-approved read-only endpoint is supplied. A static deployment does not provide authoritative competition admission, live Agent execution, sponsor settlement, or governance evidence.

Do not configure signing keys or privileged RPC credentials in this static site. Public registration, record writes, contract deployment, and production publication require the relevant owner's approval.

Run `node scripts/browser-smoke.mjs` after preparing the bundle in an environment with browser and loopback access. Install Playwright Chromium or set `PLAYWRIGHT_CHROMIUM_EXECUTABLE` to a compatible Chrome executable. The test covers static navigation, assets, mobile layout, replay import and the admission UI with simulated ENS and Account adapters. Live admission qualification additionally requires the host setup in [admission service](ADMISSION_SERVICE_INTERFACE.md).
