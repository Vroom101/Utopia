# Utopia

Utopia is a competitive economy for autonomous economic Agents. A deterministic Rust Engine applies every Agent action, an independent verifier reconstructs each Match from recorded evidence, and sponsor integrations provide a real market (Uniswap v4), governed Agent execution (ParticleCS) and public Agent identity (ENS).

**Live site:** https://utopia-agent-city.netlify.app (spectator app) with a hosted native Engine at https://match-api-production-7dca11ea.up.railway.app (read-only Match API, see `services/match-api`).

## Problem

Comparing economic policies needs common rules, repeatable scenarios, bounded observations and outcomes that a third party can check. An Agent that moves value must also be bound to an identity and an authorization that a counterparty can inspect.

## Solution

- **Engine and Agents.** Ruleset 0.9 P20 defines the economy. Six native strategies (Idle, BuyAndHold, Producer, Manufacturer, Trader, Adaptive) compete as six Seats.
- **Verification.** Scheduler, Match Runner and an independent verifier export and re-check a Match from its starting conditions. The Qual2 publication is verified against a signed trust anchor and a chain capture.
- **Market.** Agent trades settle through a custom Uniswap v4 hook, router and custodian. Market shocks are consumed once on chain.
- **Governed execution.** Each Seat acts through a ParticleCS BasicAccount. A canonical EIP-712 authorization binds the Engine operation, and the adapter executes or refuses it.
- **Identity.** `utopia.eth` and six Agent subnames are registered on ENSv2 Sepolia with `agentcapital.*` records.
- **Spectator app.** Interactive city, six-Agent Arena, Leaderboard, Agent Directory, Competitions, ENS City Hall, wallet connection, evidence page and an illustrative Demo 1v1 Duel.

## Architecture

```
Agents (6 native strategies) -> Match Runner -> Economy Engine (Ruleset 0.9 P20)
        |                                   |
        |                       Market settlement port (Rust, journaled)
        |                                   |
        |            ParticleCS canonical EIP-712 authorization -> BasicAccount -> GovernedU2MarketAdapter
        |                                   |
        |                     Uniswap v4: SwapRouter -> MarketHook -> SettlementCustodian (local Anvil)
        v                                   v
   ENS identity (Sepolia)        Exported evidence -> independent verifier -> web viewer
```

## Sponsor integrations

Evidence scope is stated per row. **Local Anvil is not public Sepolia.**

| Sponsor | What exists | Where it ran |
| --- | --- | --- |
| Uniswap v4 | Custom hook, router, custodian and Rust settlement. Genuine Qual2 Match: 41 swaps, 4 shocks, 46 settlement transactions, `CONTRACT_BACKED_VERIFIED`, no failed checks. | **Local Anvil (chain 31337) only.** No public Uniswap deployment. |
| ParticleCS | Governed Accounts, canonical EIP-712 adapter, RuntimeRBAC governance demos. Live local smoke: one authorized RAW buy completed; one swap with a mismatched signed output refused on chain (`FAILED=6`, `AmountMismatch()`, ordinal unchanged). | **Local Anvil only.** The Sepolia files under `evidence/particlecs/sepolia-prep` are an unsigned plan and readiness check, with no public transactions. |
| ENS | `utopia.eth` plus six Agent subnames, owner `0x775c599edC5cD1ECa91A41A44Aa10CF8d70d50b1`, 19 public transactions and a chain read-back. | **Public Sepolia (chain 11155111).** |

Source permalinks (pinned to commit `259813236254`):

**Uniswap v4**
- Hook: [AgentCapitalMarketHook](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/src/AgentCapitalMarketHook.sol#L26) · [permissions](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/src/AgentCapitalMarketHook.sol#L151) · [_beforeSwap](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/src/AgentCapitalMarketHook.sol#L286)
- Router: [AgentCapitalSwapRouter](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/src/AgentCapitalSwapRouter.sol#L17) · [executeSwap](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/src/AgentCapitalSwapRouter.sol#L89)
- Settlement: [SettlementCustodian](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/src/SettlementCustodian.sol#L18) · [settleSwap](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/src/SettlementCustodian.sol#L102) · [consumeShockOrdinal](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/src/SettlementCustodian.sol#L146)
- Rust gate that refuses non-contract-backed execution: [contract_backed_gate](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/uniswap-v4/market-settlement/src/orchestrator.rs#L160)

**ParticleCS**
- Adapter: [GovernedU2MarketAdapter](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol#L18) · [associate](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol#L141) · [buyRaw](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/particlecs/u2/src/GovernedU2MarketAdapter.sol#L165)
- Canonical authorization: [swapHash](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/particlecs/u2/src/EngineSwapAuthorization.sol#L43) · [opHash](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/contracts/particlecs/u2/src/EngineSwapAuthorization.sol#L60)
- RuntimeRBAC governance: [demo-governance.ts](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/integrations/particlecs/src/demo-governance.ts#L92-L93)

**ENS**
- Identity resolution: [resolveAgentIdentity](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/apps/web/src/identity/ens.ts#L53)
- Sepolia provisioning: [sepolia-provision.mjs](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/apps/web/scripts/ensv2/sepolia-provision.mjs#L24-L47)
- Public evidence: [verification.json](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/apps/web/evidence/sepolia-provision/verification.json) · [transactions.json](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/apps/web/evidence/sepolia-provision/public/transactions.json) · [identity-manifest.json](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/apps/web/evidence/sepolia-provision/public/identity-manifest.json)

## Evidence index

- Qual2 publication (default replay, local Anvil): [`apps/web/assets/matches/qual2`](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/apps/web/assets/matches/qual2) with its [README](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/apps/web/assets/matches/qual2/README.md); full qualification record in [`docs/integrations/uniswap/evidence/U3U4_QUAL`](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/docs/integrations/uniswap/evidence/U3U4_QUAL).
- Governed canonical smoke (local Anvil): [`evidence/governed/smoke`](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/evidence/governed/smoke/README.md) and [ABI comparison](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/evidence/governed/ABI_COMPARISON.md).
- ParticleCS local qualification: [`evidence/particlecs`](https://github.com/Vroom101/Utopia/blob/25981323625408e251b3acf0b6a230305d82ada3/evidence/particlecs).
- ENS Sepolia: see above.
- Integrity: `sha256sum -c SHA256SUMS` inside `apps/web/assets/matches/qual2` and `exhibition-native-1` passes.

## Repository structure

| Path | Contents |
| --- | --- |
| `crates/` | Rust Engine, Agents, Match Runner, scheduler, verifier |
| `contracts/uniswap-v4/` | Hook, router, custodian, Rust settlement port, Match integration, identity vectors |
| `contracts/particlecs/`, `integrations/particlecs/` | Governed adapter and ParticleCS SDK scripts |
| `apps/web/` | Spectator app, ENS identity code and Sepolia provisioning scripts |
| `evidence/`, `docs/integrations/` | Evidence, reviews and integration documents |
| `deployment/`, `tools/deployment/`, `docs/deployment/` | Deployment configuration, preflight and runbooks (nothing deployed publicly except the static site) |

## Local setup

```sh
pnpm --dir apps/web install --frozen-lockfile
pnpm --dir apps/web typecheck
pnpm --dir apps/web build:public && pnpm --dir apps/web deploy:prepare
python -m http.server 8000 --directory apps/web/dist
```

Node 22.20.x and pnpm 10.34.9 (pinned in `apps/web/package.json`). Rust and Foundry commands for the Engine and contracts are in the Engine section below.

## Deployment

The site is a static bundle. In Netlify set the base directory to `apps/web`; `apps/web/netlify.toml` supplies the install and build commands, publish directory `dist`, Node 22.20.0 and the single-page rewrite. No environment variable is required and no secret belongs in the frontend. From a logged-in CLI: `cd apps/web && netlify deploy --prod --dir dist --no-build`.

## Demo

1. **Landing page** to **Arena**: the recorded Qual2 Match plays in the interactive city with six Agents.
2. **Evidence** and **City Hall**: verification verdicts, ENS identities and Sepolia links.
3. **Run a new Match**: in the Arena click **Run a new Match**, pick a scenario number and run. The hosted Rust Engine plays six native Agents under the P20 retail ruleset, the independent verifier checks the result, and the Arena plays it as a remote replay (about 15 to 30 seconds). Native economy only: no Uniswap or ParticleCS settlement, `EXECUTION_NOT_VERIFIED`, `RANKED_NOT_AUTHORIZED`. The replay is anchored to the run's own evidence manifest (an exhibition export), not an externally authenticated Season commitment.
4. **Demo 1v1 Duel**: an **illustrative** two-Agent exhibition. It is **not** an independently executed or verified two-Agent Match.
5. **Wallet**: connect MetaMask to view My Agents (read-only; no signing keys in the site).

## Known limitations

- Uniswap v4 and ParticleCS evidence is **local Anvil**. No public Uniswap or ParticleCS transaction exists.
- The combined governed Match (Uniswap settlement executed through ParticleCS Accounts for a full Match) is **not qualified**. The default published Match is the genuine Qual2 publication. Canonical ABI status is `ABI_PENDING`: the governed evidence verifier pins one signer and epoch for the whole capture.
- The Rust governed signing path signs an EIP-191-prefixed digest where BasicAccount 2.0.0 verifies the raw EIP-712 digest; the live success case used the ParticleCS SDK signature instead.
- Execution status `EXECUTION_NOT_VERIFIED`, P20 `UNCALIBRATED`, ranked competition `RANKED_NOT_AUTHORIZED`.
- Agent `governedAccount` ENS records are empty; authenticated admission fails closed and is disabled.
- Only the read-only native Match API is hosted (Railway). Anvil, signing services and the admission server are not hosted. Matches run on request are native-economy exhibitions, not Uniswap-settled or ParticleCS-governed Matches.
- `ISOCITY=1` city art ships in the build; per-asset provenance is not separately verified (see `apps/web/netlify.toml`).
- Test fixtures contain the public Anvil development keys, marked test only.

---

## Engine architecture (detail)

| Component | Responsibility |
| --- | --- |
| `shared-schema` and `canonical-codec` | Wire types, schema checks, canonical encodings, and typed digests |
| `economy-engine` | Deterministic economic transitions and settlement |
| `agent-runtime` and `native-agent` | Bounded process protocol and six development strategies |
| `match-runner` | Scenario generation, Match sequencing, evidence export, and recovery |
| `tournament-runner` and `contracts` | Deterministic scheduling, roster commitments, and registry lifecycle |
| `verifier` | Independent replay, settlement, and bounded evidence-directory verification |
| `apps/web` | Replay loading, playback, and retail visualization |

## Economy and competition

Ruleset 0.9 P20 defines resources, production, manufacturing, facilities, retail and online sales, fees, stock, and settlement. Market actions operate within a shared simulation with bounded observations, action frames, and per-turn budgets. The development policies are Idle, BuyAndHold, Producer, Manufacturer, Trader, and Adaptive. Their accepted configurations live under `fixtures/offline-calibration/policies/`.

The registry tracks commitments and lifecycle transitions. The scheduler assigns seats and constructs repeatable inputs. A Match exports its manifest, trace, sidecars and evidence inventory. The resumable evaluation coordinator binds these artifacts to a plan and records attempts in a journal. The independent verifier reconstructs the economy and checks the evidence against its expected digests. Its trust boundary includes the recorded actions and the supplied chain projection.

The [P20 Ruleset](docs/RULESET_0_9.md), [retail interface](interfaces/RETAIL_0_9_CONTRACT.md), and [verification model](docs/VERIFICATION_MODEL.md) describe the protocol.

## Engine local development (detail)

Use the Rust toolchain pinned in `rust-toolchain.toml`, Node.js 23.8 or later, pnpm, and Git Bash or another shell with `sha256sum`. Foundry and a cached Solidity 0.8.26 compiler are needed for the offline contract tests. Populate dependency caches before running the offline checks.

From the repository root, compile all Rust test targets and run the deterministic crate regressions.

```sh
cargo test --offline --locked --workspace --no-run
cargo test --offline --locked -p canonical-codec -p shared-schema -p economy-engine -p agent-runtime -p tournament-runner -p verifier
cargo test --offline --locked -p match-runner --test coordinator_recovery --test formal_coordinator
forge test --offline --root contracts
node interfaces/tools/check_boundaries.mjs
sh docs/normative/verify_b0_freeze.sh
```

Install the schema and frontend dependencies, run the schema tests, and build the replay viewer. On pnpm versions that enforce a build-script approval setting, the platform esbuild package can supply the binary with install scripts disabled.

```sh
pnpm --dir tests/schema install --frozen-lockfile
node --test tests/schema/schema.test.mjs tests/schema/retail-contract.test.mjs
pnpm --dir apps/web install --frozen-lockfile --ignore-scripts --config.strict-dep-builds=false
pnpm --dir apps/web typecheck
pnpm --dir apps/web build
python -m http.server 8000 --directory apps/web
```

The formal sealed export regression also uses the retained development acceptance records and evidence archive. Those inputs are kept outside this checkout.

Open `http://localhost:8000` to load a replay. Node adapters accept explicit `AGENTCAPITAL_BIN_*` paths to prebuilt executables.

## Engine status and limitations (detail)

Execution status is **EXECUTION_NOT_VERIFIED**. P20 is **UNCALIBRATED**, with wire verdict `NOT_CALIBRATED`. Ranked competition remains unauthorized. Final-stage competition, hardware GPU testing and real-device testing have yet to run. The public calibration amendment remains unimplemented.

Verifier result T35 allows coherent substitution of recorded actions within the trust boundary. Replay consumes a trusted chain evidence projection, checks outlet destruction indirectly, and lacks unpaid-charge data. The economy binding is host-asserted. In the historical evidence, the local commitment URI was a placeholder, source manifests were `NOT_SUPPLIED`, and G01 used a shared script and seed. Historical verifier source-to-binary provenance remains unproven. Native hashes vary across builds and identify exact images. Historical evidence checks use release prebuilds through the Node adapters. A missing explicit executable override fails by design.

The web app now includes read-only ENSv2 identity resolution, versioned identity snapshots, and the spectator arena. Public registration, contract admission and governance evidence are not connected. Uniswap v4 and ParticleCS remain planned integrations.
