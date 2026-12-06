# Deployment handoff

Worktree C:/Users/avane/Desktop/Utopia_Deployment verified on feat/deployment-infrastructure at da6b5df58d245bdf66402d5e47da7205d74fd9df. Initial Git status had no changes. Existing U3/U4, original and prep directories are read-only dependencies.

Initial resource probe reported 12 logical CPUs. WMI memory query was denied. No builds, nodes or Matches started. Earlier N1 provider interruption was excluded from this workstream.

The smoke Match is NON_QUALIFYING_EXHIBITION. Preserve EXECUTION_NOT_VERIFIED, UNCALIBRATED and RANKED_NOT_AUTHORIZED.

Configuration, read-only preflight, catalog, gas calculator, packaging, sponsor references, Caddy routing and Windows runner scaffold are implemented. The Windows available-memory counter reported 2746 MiB. Frontend inspection used the local read-only Git object 1d30b1c235db5cedd75f12263251138aa0479c81, whose static assembler copies four files into dist. Remote git ls-remote exited 128 with a Schannel credentials error.

PublicNode read-only chain-ID attempt returned PREFLIGHT_UNVERIFIED (exit 2, URLError). No public chain ID, block, gas or bytecode was obtained. Real smoke bundle index and transaction references parse with 45 operations (exit 0). The first synthetic test run found incorrect fixture setup and gas assertions. Corrected and rerunning.

## Checkpoint for resuming

| Acceptance status | Evidence |
| --- | --- |
| DEPLOYMENT_CONFIG_PASSED | Native example and synthetic Sepolia/contract/governed configs. Placeholder Sepolia fails closed. |
| SEPOLIA_PREFLIGHT_BLOCKED | No authorized project deployment or credentials in this workspace. The public documentation-only catalog attempt returned PREFLIGHT_UNVERIFIED. |
| ARTIFACT_PACKAGING_PASSED | Synthetic package publication and reproducibility tests. Real smoke structure/digests and 45 transaction references checked read-only. Genuine package is pending the supplied independent report and final export. |
| STATIC_HOSTING_CONFIG_READY | Caddy config for the inspected esbuild dist layout. Caddy executable unavailable and Docker engine inaccessible. HTTPS/runtime validation pending. |
| BACKEND_SCAFFOLD_READY | PowerShell parse and reserved-port rejection passed. Stage qualified binaries and trusted configuration before runtime validation. |
| PUBLIC_SIGNER_INTEGRATION_PENDING | Exact Person A changes in SEPOLIA_RUNBOOK.md. |
| PUBLIC_DEPLOYMENT_PENDING | Public signer, chain capture, official contract compatibility, RPC access and deployment manifest pending. No public transaction submitted. |
| SPONSOR_INTEGRATION_PENDING | Person B and Person C inputs in SPONSOR_EVIDENCE.md. |

### Commands and outcomes

- `git status --short --branch`, `git rev-parse HEAD` and `git rev-parse --show-toplevel` verified the exact starting worktree.
- `Get-Counter '\Memory\Available MBytes'` returned 2746 MiB. WMI query was denied. No Rust/Foundry build or Match run started.
- `python -B tools/deployment/deploy.py catalog-check AGENTCAPITAL_PUBLIC_SEPOLIA_RPC` exited 2 with a public PublicNode URL in the environment. The request reached only the eth_chainId attempt, which returned URLError. Separate curl.exe eth_chainId invocation exited 35 with a Schannel credentials error. Bytecode, block, gas and balances remain unverified.
- `python -B -m unittest discover -s tools/deployment -p 'test_*.py' -v` exited 0, 13 passed. Initial run exited 1 due to duplicate synthetic fixture rows and a gas expectation. The fixture and assertion were corrected.
- `python -B tools/deployment/deploy.py validate deployment/native-reference.example.json` exited 0. `python -B tools/deployment/deploy.py preflight deployment/sepolia.example.json` exited 1 as expected for the placeholder.
- `python -B tools/deployment/deploy.py readiness deployment/sponsor-references.example.json` exited 2 with missing public references.
- `python -B tools/deployment/deploy.py gas deployment/gas-<scenario>.json` exited 0 for local-exhibition, sepolia-short-demo and sepolia-full-match. Known gas with 25% contingency at an illustrative 1 gwei costs 0.039837167, 0.118456378 and 0.614673838 ETH respectively. Both public figures exclude unknown policy configuration, governed market overhead and ENS provisioning.
- `python -B -c ...` imported load_bundle and refs from tools/deployment/evidence.py and inspected the real smoke fixture read-only. Exit 0, 45 operation references matched. No genuine evidence was packaged in this run.
- PowerShell Parser.ParseFile of deployment/Run-LocalExhibition.ps1 exited 0. `powershell -NoProfile -File deployment/Run-LocalExhibition.ps1 -RuntimeRoot deployment/runtime -Attempt isolated-negative-test -RpcPort 8601` exited 1 before any RPC or storage creation. The surrounding negative test exited 0.
- `docker images caddy --format '{{.Repository}}:{{.Tag}}'` exited 1 because the daemon pipe was inaccessible. `caddy validate` is in the runbook and was not run.
- `git diff --check` and `git ls-files --others --exclude-standard` exited 0. An ASCII and whitespace check covered all 25 proposed new files. Git warned that the global ignore file was unreadable.

### Resume order

1. Use the captured U3 report, anchor and qualified final U4 export. Commands for capture, verify, projection and local publication are in HOSTING_RUNBOOK.md.
2. Stage the pinned executable and site bundles, run Caddy validation and check public paths, types and CORS in an approved hosting environment.
3. After Person A's public changes and sponsor inputs, run the catalog-only and configured Sepolia preflights from SEPOLIA_RUNBOOK.md. Use the readiness checklist before any separately authorized public operation.

Proposed uncommitted checkpoint includes only deployment/, tools/deployment/ and docs/deployment/. Keep existing U3/U4, ParticleCS, ENS and frontend source ownership. Preserve EXECUTION_NOT_VERIFIED, UNCALIBRATED and RANKED_NOT_AUTHORIZED.
