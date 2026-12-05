# Frontend evidence integration readiness

This note maps the current spectator UI to the evidence it can honestly display and identifies what must arrive from the team before contract-backed integrations can be connected.

## Inputs supported today

- **Native replay and market activity:** the retail replay contains recorded swaps, reserves, shocks, stores, online sales and event sequence data. These are native Match events. They are not claims of Uniswap contract transactions; the UI does not invent transaction hashes.
- **Verifier result:** the viewer consumes the existing retail verification report and displays its status dimensions, failed checks, trusted facts, and schema-defined external evidence references. The frozen reference schema contains evidence kind, digest, availability and content-verification status; it does not contain transaction hashes.
- **ENS identity:** browser-captured identity snapshots are labelled local previews and matched to replay participant/artifact data. They are not an admitted roster. The v2 sidecar is ready for the authoritative admission interface described in `ADMISSION_SERVICE_INTERFACE.md`.
- **Governance:** `agentcapital.governance-evidence.v1` can display account status, market operation status/references, treasury release and timelock status, and reviewer actions. The current sample is explicitly `ILLUSTRATIVE_FIXTURE`; it is not evidence for an actual account.

## Evidence needed before live integration

The repository does not contain the requested `TEAM_INTEGRATION_INTERFACE.md`, U3 independent verification artifact, U4 six-Agent/60-Turn exhibition replay, Uniswap transaction reference format, or ParticleCS evidence. The UI therefore cannot show confirmed on-chain settlement, sponsor transaction identity, actual admitted roster membership, or contract-backed treasury/reviewer decisions yet. ParticleCS is not represented as connected.

When supplied, the shared interface should identify schema versions and fields for match/competition IDs, chain and transaction references, settlement confirmation, verifier report binding, admission receipt and roster commitment, Governed Account, ParticleCS source references, treasury request/timelock state, and operator/reviewer decisions. The frontend adapter must consume those actual artifacts, preserve frozen economic/replay schemas, and keep fixture and native-only evidence visibly distinct. No sample result in this repository should be promoted to sponsor or settlement proof.
