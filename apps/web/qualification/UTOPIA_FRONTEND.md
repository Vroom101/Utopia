# Utopia frontend — integration status

Built on `codex/agentcapital-ui-redesign` (React, TypeScript, PixiJS, esbuild; no framework change, renderer, Engine, schemas and policies untouched).

## What changed
- Six destinations via hash routes: Home, Arena, Agents, Competitions, Leaderboard, Evidence (`src/app/model/route.ts`).
- The Arena auto-loads the genuine **Qual2** publication (`assets/matches/qual2/`, byte-identical copies, hashes checked by test against the publication manifest `8e3a0fa8…1143`). Always labelled **REPLAY**; the UI has no LIVE state. The native smoke replay (`assets/matches/exhibition-native-1/`) stays in the repo as a development fixture only and is not deployed.
- Arena windows: tabbed Agent window (Overview/Business/Inventory/Transactions/Governance/Identity), Uniswap resource market window (RAW/PART reserves, price history, shock markers, trades that seek on click), ParticleCS governance window (4-stage authorization path driven only by supplied evidence), readable event ticker, 0.5×–4× speeds.
- Evidence page separates the native verdicts (TRACE_VERIFIED, EXECUTION_NOT_VERIFIED, UNCALIBRATED, RANKED_NOT_AUTHORIZED) instead of one VERIFIED badge.
- Cream/forest-green restyle via tokens plus an appended stylesheet section.

## Qual2 integration
- Archive `utopia-qual2-transfer.zip` SHA-256 `0253378c…f6068` verified; `SHA256SUMS.txt` all OK; all 31 manifest rows verified against files.
- Replay: 6 Seats, 60 Turns, 2,805 events, 41 swaps, 4 shocks, a physical store (Seat 5, site 8) and online outlets — all read from the data, none hardcoded.
- `src/app/model/qual2.ts` reads the published formats exactly (`utopia-contract-evidence-ref/v1`, `utopia-contract-verification-report/v1`, `operations.json`) and cross-checks attempt, binding, completion tx and every settlement tx. `reconcileOperations` compares each of the 45 settlements (41 swaps + 4 shocks) with its replay event: seat, intent, pool, direction, amounts and reserves. Any mismatch hides the evidence and shows an alert.
- The Evidence page shows chain 31337 labelled **local (not public)**, A/B/C = PASS, CONTRACT_BACKED_VERIFIED under TRUSTED_LOCAL_RPC, anchors, admission and completion transactions, acknowledgement VERIFIED, bundle and capture digests. The Market window shows each trade's local transaction hash and ordinal, and the four shocks with their transactions. No public explorer link is ever generated for chain 31337.
- Finding for the owner: the published `contract-evidence-ref` uses `txHashesByTurn`, `completionTransaction`, bare-hex `bundleSha256` and no `chainId`, which the pre-existing `readContractOverlay`/`readContractReport` in `replay/team-evidence.ts` do not accept. Those functions were left untouched (Person C's files); a new adapter reads the genuine format.
- The Qual2 replay is six participant Seats; their strategies are not named in the publication, so they are labelled Participant 1–6.

## Deployment payload
- `pnpm build:public` + `pnpm deploy:prepare` (Netlify config updated). The public bundle never references `city-buildings.png` (rights unconfirmed); the renderer's original procedural building art is used. `deploy:prepare` also withholds both painted backgrounds and the native fixture, and clears `dist/` first. Tests assert all of this. `pnpm build` (dev) still uses the atlas.
- `dist/` contains only: `index.html`, `out/app.js`, `out/app.css`, and `assets/matches/qual2/*`.

## Tests (apps/web)
`pnpm test` — 53 pass.
`pnpm typecheck` passes. `pnpm build && pnpm deploy:prepare` produce `dist/`.
`node scripts/utopia-smoke.mjs` — browser smoke (routes, playback, seek, market, governance, mobile overflow, console errors): passed in this container with Chromium at 1440×900 and 390×844.
Screenshots from that run: `qualification/screenshots/`.

## Reproduce
```sh
pnpm install --frozen-lockfile --ignore-scripts --config.strict-dep-builds=false
pnpm test && pnpm typecheck && pnpm build:public && pnpm deploy:prepare
PLAYWRIGHT_CHROMIUM_EXECUTABLE=/path/to/chrome node scripts/utopia-smoke.mjs
```

## Exact limitations
- Qual2 is a local Anvil Exhibition (chain 31337, TRUSTED_LOCAL_RPC, EXECUTION_NOT_VERIFIED, UNCALIBRATED, RANKED_NOT_AUTHORIZED); nothing is public-chain evidence.
- ParticleCS: no governance artifacts were supplied; the Govern window shows "evidence not supplied" and an isolated-governance vs governed-Match distinction. Stages 3–4 are never marked successful without evidence. The Qual2 acknowledgement is the orchestrator Match-level ack, not ParticleCS authorization.
- ENS/admission: Person C's corrected branch is not pushed (`origin/codex/agentcapital-ui-redesign` is still `d798c88`). No identity roster was supplied, so no ENS names appear and the ENS overlay is disabled.
- Without `city-buildings.png` the town renders with procedural art, which looks different from the development atlas.
- FPS, real-device and hardware-GPU testing: NOT_RUN. Browser checks ran in headless Chromium (software GL) at 1440×900 and 390×844.
- `src/replay/team-evidence.ts` sidecar readers do not match the genuine contract evidence format (see above).

## Proposed checkpoint
`feat(web): Utopia game shell, six destinations, Uniswap and ParticleCS windows, evidence page`
