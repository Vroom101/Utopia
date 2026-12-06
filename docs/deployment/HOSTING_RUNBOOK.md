# Exhibition hosting

## Build and serve the spectator site

On the integrated frontend source, use the esbuild workflow from `codex/agentcapital-ui-redesign` (inspected local commit `1d30b1c235db5cedd75f12263251138aa0479c81`).

```powershell
pnpm --dir apps/web install --frozen-lockfile
pnpm --dir apps/web run typecheck
pnpm --dir apps/web run build
pnpm --dir apps/web run test
pnpm --dir apps/web run deploy:prepare
```

Serve `apps/web/dist` at the origin root. The assembler stages `index.html`, `out/app.js`, `out/app.css` and `assets/city-buildings.png`. Direct requests to /, /index.html and listed files work. Replay selection uses the existing URL form. An arbitrary route returns 404. Use a dedicated public volume with `matches/<package-sha>` for completed evidence. The static server needs read access only.

```powershell
$env:AGENTCAPITAL_PUBLIC_HOST = 'spectator.example.org'
$env:AGENTCAPITAL_SITE_ROOT = (Resolve-Path apps/web/dist).Path
$env:AGENTCAPITAL_PUBLIC_ROOT = (Resolve-Path deployment/runtime/public).Path
caddy validate --config deployment/Caddyfile --adapter caddyfile
caddy run --config deployment/Caddyfile --adapter caddyfile
```

Use a real DNS name and network access for TLS. Caddy serves HTTPS and assigns HTML, CSS, JavaScript, PNG and JSON MIME types. Replay GET/HEAD supports uncredentialed cross-origin delivery. Check the replay URL with the frontend's remote loader and confirm `Content-Type: application/json`, CORS and immutable caching on a successful evidence response. Paste the replay URL into the form, optionally with the projected retail viewer-report URL. The independent contract report has a separate audit URL. Download any public artifact as JSON, or use `curl.exe -fSLo replay.json $ReplayUrl`. The package index links files by path/hash and lists transaction references. For public sponsor submissions use genuine Sepolia explorer links. Local transaction hashes are useful with their local capture and report.

## Package after local qualification

Keep the qualification node running until the external expectation has been prepared and captured by the independent verifier. Assign `$Verifier`, `$Bundle`, `$Expected`, `$Capture`, `$ReadOnlyPort`, `$Report`, `$ViewerReport` and `$FinalBundle` to operator-owned inputs and output paths. Use a UTF-8 write because Windows PowerShell redirection can default to UTF-16. The verifier CLI emits JSON envelopes and can report failure with exit 0.

```powershell
& $Verifier --capture-contract-chain $ReadOnlyPort $Bundle $Expected $Capture
$verified = & $Verifier --verify-contract-match $Bundle $Capture $Expected | ConvertFrom-Json
if (-not $verified.ok -or $verified.output.overall -ne 'CONTRACT_BACKED_VERIFIED') { throw 'U3 verification failed' }
$projected = & $Verifier --project-viewer-report $Bundle $Capture $Expected | ConvertFrom-Json
if (-not $projected.ok -or $projected.output.transitions -ne 'TRACE_VERIFIED') { throw 'Viewer projection failed' }
[IO.File]::WriteAllText($Report, ($verified.output | ConvertTo-Json -Depth 100))
[IO.File]::WriteAllText($ViewerReport, ($projected.output | ConvertTo-Json -Depth 100))
New-Item -ItemType Directory -Force deployment/runtime/public/matches | Out-Null
python -B tools/deployment/deploy.py package $FinalBundle $Report deployment/runtime/public/matches --kind completed --viewer-report $ViewerReport
if ($LASTEXITCODE -ne 0) { throw 'Publication staging failed' }
```

Person A's final U4 export must embed the U3 retail projection and update `replay/contract-evidence-ref.json` and its index entries. Use the final bundle for packaging. Keep the same authenticated core digest so the U3 report anchors the final replay. The known smoke requires `--kind smoke` and a supplied U3 rejection report on the same attempt. Synthetic input uses `--kind synthetic`. Only use real labelled Match output for a public exhibition.

## Controlled worker and persistent storage

Use a trusted Windows worker because the local integration invokes PowerShell during deployment. In an integrated source checkout, build the pinned runtime with `cargo build --release --locked -p native-agent -p verifier` and `cargo build --release --locked --manifest-path contracts/uniswap-v4/match-integration/Cargo.toml --bin agentcapital-match`. Stage `agentcapital-match.exe`, `native-agent.exe`, `verifier.exe`, trusted Foundry and solc, the contract tree and pinned Ruleset. Keep binaries and configuration writable only by the operator. Pin the runner and native Agent SHA-256 values in `config/runner.sha256` and `config/native-agent.sha256`. Pin and record other executable digests in the release inventory. Set `agentExecutable`, `foundryBin`, `solc` and `contractsDir` in the team-supplied `config/local-exhibition.json`. The current U4 deployment script writes under its contracts tree. Supply a dedicated writable runtime copy.

Provision `bin/`, `config/`, `attempts/` under a persistent runtime root. After qualification, use a fresh dedicated Anvil outside the reserved development ports. Run the wrapper once per attempt with the trusted config matching its loopback port.

```powershell
powershell -NoProfile -File deployment/Run-LocalExhibition.ps1 -RuntimeRoot $RuntimeRoot -Attempt $Attempt -RpcPort $DedicatedPort
```

Use a dedicated service account and one worker per runtime root. A Job Object or VM can cap this worker and its children to two CPU cores and 2 GiB RAM initially, with a quota on the attempt volume. Reassess limits against real Agent runtime measurements. Track the job/PID, `status.jsonl` structured boundaries, `runner.log` and exit code. U4 writes `failure.json` or `run-summary.json` when available. Check process and journal progress from inside the worker and HTTPS artifact reads from the spectator server. There is no runner HTTP health endpoint.

Preserve each `attempts/<attempt>/output/settlement/` tree (U4 journal root), private logs, runner config and sealed evidence using persistent volumes and restricted ACLs. Retain aborted attempts for recovery until the owner resolves them. Archive terminal attempts and captures after review. Keep journal and runtime paths outside the served tree. Only publish after independent verification or under the explicit non-qualifying exhibition label. The packager writes a hidden staging directory and renames it on the public volume into a digest-addressed directory. Give the Caddy identity read-only access, exclude symlinks/junctions from the served tree, and preserve old package URLs for the demo retention period. The job wrapper refuses attempt reuse, and machine-restart recovery depends on the team-owned journal workflow. Hosting serves static replay evidence.
