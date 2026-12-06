# Match API

Read-only HTTP service that runs the native Rust Engine (six native Agents, no chain, no signing keys), verifies the result with the independent verifier and returns the replay and verifier report.

- `GET /health`
- `GET /api/match/replay?scenario=N` and `GET /api/match/report?scenario=N`, N in 0..999999

One Match runs at a time; results are cached per scenario. Scope: native economy only. It performs no Uniswap or ParticleCS settlement, holds no keys, and does not expose Anvil or admission.

Build from the repository root: `docker build -f services/match-api/Dockerfile .`
Railway: set `RAILWAY_DOCKERFILE_PATH=services/match-api/Dockerfile`.
