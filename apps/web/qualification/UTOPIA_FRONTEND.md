# Utopia frontend — integration status

Built on `codex/agentcapital-ui-redesign` (React, TypeScript, PixiJS, esbuild; no framework change, renderer, Engine, schemas and policies untouched).

## What changed
- Six destinations via hash routes: Home, Arena, Agents, Competitions, Leaderboard, Evidence (`src/app/model/route.ts`).
- The Arena auto-loads the bundled genuine native Exhibition replay + verifier report (`assets/matches/exhibition-native-1/`, SHA-256 checked by test). Always labelled **REPLAY**; the UI has no LIVE state.
- Arena windows: tabbed Agent window (Overview/Business/Inventory/Transactions/Governance/Identity), Uniswap resource market window (RAW/PART reserves, price history, shock markers, trades that seek on click), ParticleCS governance window (4-stage authorization path driven only by supplied evidence), readable event ticker, 0.5×–4× speeds.
- Evidence page separates the native verdicts (TRACE_VERIFIED, EXECUTION_NOT_VERIFIED, UNCALIBRATED, RANKED_NOT_AUTHORIZED) instead of one VERIFIED badge.
- Cream/forest-green restyle via tokens plus an appended stylesheet section.

## Tests (apps/web)
`pnpm test` — 37 pass (26 existing + 11 new covering routing, explorer scoping, standings/shared ranks, ticker, market history, governance path, asset hashes).
`pnpm typecheck` passes. `pnpm build && pnpm deploy:prepare` produce `dist/`.
`node scripts/utopia-smoke.mjs` — browser smoke (routes, playback, seek, market, governance, mobile overflow, console errors): passed in this container with Chromium at 1440×900 and 390×844.
Screenshots from that run: `qualification/screenshots/`.

## Reproduce
```sh
pnpm install --frozen-lockfile --ignore-scripts --config.strict-dep-builds=false
pnpm test && pnpm typecheck && pnpm build && pnpm deploy:prepare
PLAYWRIGHT_CHROMIUM_EXECUTABLE=/path/to/chrome node scripts/utopia-smoke.mjs
```

## Exact limitations
- The bundled Match is the native smoke replay (34 swaps, 5 shocks, 2,922 events), **not** Qual1/Qual2. Those contract-backed bundles, roster/contract-evidence sidecars and the governance artifacts are not in this checkout; load them via Open replay / Evidence → sidecars. No numbers from the brief were hardcoded.
- Market window shows Engine-recorded trades only; no transaction hashes exist in a native replay, so no explorer links are produced (`model/explorer.ts` links only chains 1 and 11155111; local chains are labelled local).
- ParticleCS window shows "evidence not supplied" until real governance evidence is imported; stages 3–4 (adapter, inner Uniswap settlement) stay "not supplied" because the existing evidence format has no field for them. No ABI was invented.
- Seat 0 is a participant submission whose strategy name is not in the replay; it is not guessed. The replay roster has no Idle policy.
- Added after the first checkpoint: minimap with viewport indicator and click/drag navigation, contextual building window (vacant plot / occupied / open / pending / suspended / closed), ENS name overlay (enabled only when a supplied roster associates names). Facilities have no recorded coordinates, so they are listed per owner and never placed on the map. The bundled replay has online outlets only; the physical-store inspection path is covered by a synthetic-clone unit test, not by genuine data.
- Not done: event-level seek back via ticker for non-visible events, Idle/6-policy roster mapping, performance/FPS measurement (NOT_RUN), real-device and hardware GPU testing (NOT_RUN). Sprite art is the existing procedural renderer; `assets/utopia-valley-bg.png` (painted, provenance unconfirmed) is no longer used by any page and should not be published until cleared.
- Nothing committed, pushed or merged.

## Proposed checkpoint
`feat(web): Utopia game shell, six destinations, Uniswap and ParticleCS windows, evidence page`
