# Proposed Git checkpoints (NOT executed; no authorization given; no push/merge; no co-author trailers)

## U3/U4 worktree (branch feat/uniswap-game-integration, base da6b5df)
Commit 1 — "feat(uniswap-v4): START-phase shock gate for market settlement"
  market-settlement/src/{journal.rs,orchestrator.rs}, tests/anvil_live.rs (+1 line), tests/start_gate.rs, tests/anvil_live/start_gate.rs, U4_START_GATE_SPEC.md
Commit 2 — "feat(verifier): independent contract-backed Match verification (U3)"
  crates/verifier/src/{lib.rs,main.rs,market.rs,market/**}, crates/verifier/tests/** (smoke1 fixture ~4.3 MB: owner decision), tests/verifier/dependencies.test.cjs
Commit 3 — "feat(match-runner): contract-backed local Match runner, admit/play barrier, export-final (U4)"
  crates/match-runner/src/{lib.rs,play.rs,replay.rs,replay/local.rs}, contracts/uniswap-v4/match-integration/{Cargo.toml,Cargo.lock,src,tests} (NOT target/), script/u4/{u4-match*.json,issued/}
Commit 4 — "docs: U3/U4 evidence profile, trust-anchor procedure, interfaces and qualification record"
  docs/integrations/uniswap/U3U4_*.md, TEAM_INTEGRATION_INTERFACE.md, SEPOLIA_AND_DEPLOYMENT_READINESS.md
Commit 5 (evidence) — "test: record qualifying Match qual1 evidence"
  script/u4/runs/qual1/{out,logs} + prep/qual1 anchor files + qual1-final publication (copy under docs/integrations/uniswap/evidence/U3U4_qual1/). smoke1 run dir is NON_QUALIFYING; keep only if labelled.
EXCLUDE: contracts/uniswap-v4/broadcast/ (stale forge state), script/u4/runs/<pid>-<n>/forge-cache+broadcast, match-integration/target, dev-* run dirs (optionally keep dev-recovery1 as recovery evidence), docs/.../U2_C4B_evidence/run-*/ (unrelated per-run scratch; decide separately), prep/ scratch, buildlock.
Successor hashes (do not rewrite historical manifests): journal.rs 79674925c07f5495…, orchestrator.rs 6c0b86ea5bc1a16d…; binaries match e9987c40…6626 (ran qual1; later rebuilt with export-final), verifier e0b38ee8…12f5.

## Deployment worktree (feat/deployment-infrastructure)
Commit A — "feat(deployment): deployment infrastructure, runbooks and evidence packager"
  deployment/, docs/deployment/, tools/deployment/ (25 files + packager correction; 21 tests pass)
