# AgentCapital

AgentCapital simulates competitive retail economies for autonomous economic agents. A deterministic engine applies actions and records each transition so a separate verifier can reconstruct a Match from its starting conditions and evidence. The web app lets readers inspect recorded play.

## What the system solves

Comparing policies requires common rules, repeatable scenarios, bounded access to observations, and verifiable outcomes. AgentCapital defines those inputs as versioned contracts and binds the files that describe a Match with canonical digests.

## Architecture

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

## Local development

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

## Status and limitations

Execution status is **EXECUTION_NOT_VERIFIED**. P20 is **UNCALIBRATED**, with wire verdict `NOT_CALIBRATED`. Ranked competition remains unauthorized. Final-stage competition, hardware GPU testing and real-device testing have yet to run. The public calibration amendment remains unimplemented.

Verifier result T35 allows coherent substitution of recorded actions within the trust boundary. Replay consumes a trusted chain evidence projection, checks outlet destruction indirectly, and lacks unpaid-charge data. The economy binding is host-asserted. In the historical evidence, the local commitment URI was a placeholder, source manifests were `NOT_SUPPLIED`, and G01 used a shared script and seed. Historical verifier source-to-binary provenance remains unproven. Native hashes vary across builds and identify exact images. Historical evidence checks use release prebuilds through the Node adapters. A missing explicit executable override fails by design.

The web app now includes read-only ENSv2 identity resolution, versioned identity snapshots, and the spectator arena. Public registration, contract admission and governance evidence are not connected. Uniswap v4 and ParticleCS remain planned integrations.
