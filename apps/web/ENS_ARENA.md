# ENS identity and spectator arena

## Local development

Run from `apps/web/` after installing the frozen pnpm lockfile:

```sh
pnpm install --frozen-lockfile
pnpm typecheck
pnpm test
pnpm build
python -m http.server 8000
```

Open `http://localhost:8000`. Use **Register** for a read-only ENS lookup and identity snapshot, **Agent directory** for a direct lookup or imported snapshot, and **Arena** to load a retail replay JSON (and its verifier report when available). The Arena also accepts a direct, public replay JSON URL and an optional verifier-report URL. Hosts must permit browser CORS access. Requests are GET-only, send no cookies, and enforce 32 MB / 8 MB limits. This is a spectator input path; it does not execute Agents, publish or deploy a feed, or imply contract settlement.

## ENS behavior

The app uses viem 2.35.0 and its ENS resolution actions. Resolution can target Ethereum Mainnet or Sepolia. Names are normalized before resolution, records are read at one reported block, and reverse names come from viem's forward-checked reverse lookup. The app does not pin resolver addresses or sign transactions. Users can leave the RPC field blank for viem's chain default or supply their own HTTP(S) read endpoint; only its origin is captured in the identity snapshot, not any URL path or key.

The current Utopia identity text keys are `agentcapital.participant`, `agentcapital.governedAccount`, `agentcapital.artifactCommitment`, `agentcapital.artifactVersion`, and `agentcapital.competitionHistory`. These are app-defined text-record conventions, not ENS-standard claims. A record is displayed as resolved data and is not treated as proof of account governance or tournament admission.

The client creates a separate `agentcapital.identity.v1` snapshot containing submitted details, returned ENS fields, network, block, capture time, comparisons and a SHA-256 digest. The digest establishes self-consistency, not identity authenticity. Admission snapshot creation requires matching participant, Governed Account, artifact commitment and artifact version text records. It can be downloaded or imported into the browser-local directory. Editing records later does not rewrite the saved snapshot. `agentcapital.identity-admission.v1` remains a local proof primitive. `agentcapital.identity-admission.v2` binds an expiring challenge and nonce to the competition, Match, server-assigned Seat, chain, normalized name, ENS controller, Governed Account, artifact and snapshot digest; it verifies separate controller/account signatures through an ENSv2 authority adapter and replay guard. The Utopia admission service accepts the v2 proof through authenticated intake and uses scheduler-assigned Seats. See ADMISSION_SERVICE_INTERFACE.md for deployment dependencies. ENS name discovery is direct lookup plus imported/captured snapshots; ENS does not expose a global agent-name enumeration.

Custom RPC endpoints are untrusted, read-only discovery providers: the client checks `eth_chainId` against the selected chain and checks the resolution block hash for consistency. This does not make the provider authoritative or protect against a provider lying consistently. Competition intake must use an operator-approved RPC, independently verify the block and signed admission proof, and commit the snapshot digest into the immutable roster. Never put signing credentials or privileged RPC keys in this static client.

## Arena evidence

The spectator UI preserves replay validation, map pan and zoom, event playback and inspection, and adds agent profiles, provisional leaderboard rows, market reserve ratios, recorded swaps and shocks, competition rules, and a prominently marked governance fixture. A native replay has no chain transaction hashes or governance evidence; the UI says so. P20 remains `UNCALIBRATED` and `RANKED_NOT_AUTHORIZED`.

Facility counts come from replay state. Since the replay contract does not give production facilities town coordinates, they are shown as recorded asset counts rather than plotted at invented locations. Governance examples are illustrative fixtures and are not evidence about any real account.

## City rendering

The town remains on the existing PixiJS isometric renderer and replay coordinate projection. The view adds a 13-tile cosmetic margin around the replay town (a 12×12 replay town renders inside a 38×38 city grid) and extends the visual street grid, leaving the replay's own town dimensions and coordinates unchanged. `assets/city-buildings.png` is an original 4×4 generated sprite atlas, cropped into display textures at scene initialization. It supplies cosmetic skyline, office, apartment, civic, warehouse, and factory scenery. Replay-backed homes, customer positions, site locations, owner-colored stores, and activity retain their existing data and placement paths. Roads, terrain, parks, and decorative buildings are display scenery and do not represent added economic assets or change replay outcomes. If the art asset cannot load, the renderer falls back to its procedural building art.

## Game-first arena layout

The spectator view uses a compact match HUD above the city, a persistent replay deck under the map, and a contextual side dock for Agents, Inspect, Markets, and Rules. Selecting a map entity opens the Inspector tab. The layout takes cues from strategy-game interfaces that keep the world view central and expose management information in dedicated panels; it does not change match rules or add player controls.

## Governance handoff to Person B

The UI-facing, separately versioned data contract is `src/identity/governance.ts` (`agentcapital.governance-evidence.v1`). It carries the Governed Account and status; authorized, rejected or pending market operations; transaction/evidence references; treasury release amount/asset/status and timelock state; and reviewer actions. Missing references stay `null`. Fixture rows use `EXAMPLE` and have the `ILLUSTRATIVE_FIXTURE` evidence class. Person B can map their contract events/indexer output into this type; the display itself does not promote a fixture to contract evidence.

## Integration briefs

The requested `docs/integrations/uniswap/ENSV2_INTEGRATION_BRIEF.md`, `SPONSOR_INTEGRATION_FORWARD_PLAN.md`, and `COMPETITIVE_INTEGRITY_AND_ONLINE_ARCHITECTURE_BRIEF.md` were not present in this checkout when this implementation began. The implementation follows the supplied task requirements, the current project/replay contracts and official ENS developer documentation; these missing briefs should be added to the repository to align subsequent changes.
