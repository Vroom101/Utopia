# U3/U4 worker plan (Session 2)

Owner instruction (2026-12-05): **Claude subagents only.** Implementation workers are Claude Opus. The critical review is Claude Opus HIGH, by an agent that wrote none of the code. No Codex workers.

## Workspace

- Worktree: `C:/Users/avane/Desktop/Utopia_U3_U4`, branch `feat/uniswap-game-integration`, based on the exact qualified U2 commit.
- Foundry `lib/` is gitignored and absent from a fresh worktree. Copy it from `C:/Users/avane/Desktop/Utopia/contracts/uniswap-v4/lib`, then check each `git rev-parse HEAD` against `DEPENDENCIES.lock.md`.
- Session 1's tree `C:/Users/avane/Desktop/Utopia` is read-only for Session 2. Session 1's Anvil uses port **8545**, and its forge broadcasts go to its own `contracts/uniswap-v4/broadcast/`. Session 2 must not touch either.
- Ports:
  - Worker A (U3): 8611–8619.
  - Worker B (U4): 8601–8609.
  - Orchestrator runs: 8621–8629.
- Every process a worker starts is recorded by PID in its own ledger: `<worktree>/.u3u4/proc-<worker>.log` (gitignored scratch). Terminate only by recorded PID, never by executable name. Leave no Anvil running.
- Builds: set `CARGO_BUILD_JOBS=3`. The machine has 12 CPUs and only about 2.5 GB of RAM free. Do not start a cargo build while the other worker's build is visibly running (`Get-Process cargo,rustc`). Wait a short while and retry. Use `--offline --locked` where a lockfile exists.

## File ownership (no overlap)

| Area | Owner | May write |
|---|---|---|
| U3 verifier | Worker A | `crates/verifier/src/market.rs`, `crates/verifier/src/market/**`; minimal additive lines in `crates/verifier/src/lib.rs` and `src/main.rs` (new op/flags, legacy-route rejection); `crates/verifier/tests/market_*.rs`; `crates/verifier/tests/fixtures/market/**`; `tests/verifier/dependencies.test.cjs` (guard extension only) |
| U4 runner seam | Worker B | `crates/match-runner/src/play.rs` (the `RealStep` seam and `play_with` only), `crates/match-runner/src/lib.rs` (re-exports only), `crates/match-runner/src/replay.rs` (one `mod local;` line plus re-export), `crates/match-runner/src/replay/local.rs` (new) |
| U4 integration crate | Worker B | `contracts/uniswap-v4/match-integration/**` (new standalone crate with its own `[workspace]` and `Cargo.lock`), `contracts/uniswap-v4/script/u4/**` (new port-parameterized deploy wrapper; the existing U2 wrapper and `DeployU2Attempt.s.sol` stay unchanged and are reused as-is) |
| Shared docs and final evidence | Orchestrator | `docs/integrations/uniswap/U3U4_*.md`, `docs/integrations/uniswap/evidence/U3U4_*/**`, `docs/integrations/uniswap/TEAM_INTEGRATION_INTERFACE.md`, `SEPOLIA_*`, `DEPLOYMENT_*` |

**Read-only for both workers:**
- `economy-engine`, `agent-runtime`, `native-agent`, `tournament-runner`, `canonical-codec`, `shared-schema`.
- `contracts/uniswap-v4/market-settlement/**` and `identity-rs/**`.
- All Solidity under `src/` and `test/`, and all vectors.
- `schemas/**`, `fixtures/**`, `apps/web/**`.
- Root `Cargo.toml` and `Cargo.lock`.
- The U2 docs.

A worker that needs a change in a read-only area stops and reports. The orchestrator decides.

## Sequencing

1. Workers A and B start in parallel against `U3U4_SHARED_EVIDENCE_PROFILE.md`.
2. Worker A first builds its identity and replay-capture code with unit tests against the fixed vectors. Worker B first produces a real bundle from a short smoke Match: real Agents, real Anvil, Turns 1..N, then the full 60 Turns.
3. Once Worker B has a real 60-Turn bundle, Worker A runs positive qualification on it and builds the negative mutations from it.
4. The orchestrator then runs the combined qualification: native parity, a fresh 60-Turn Match, chain capture, verification, and replay export.
5. An independent Opus HIGH review follows. Material findings go back to the owning worker, then a focused re-review.

## Worker A prompt (U3) — see `prompts/worker-a-u3.md`
## Worker B prompt (U4) — see `prompts/worker-b-u4.md`
