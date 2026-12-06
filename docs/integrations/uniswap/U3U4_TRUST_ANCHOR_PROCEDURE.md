# U3/U4 contract Match trust anchor

The orchestrator issues the Match manifest, Ruleset and stage 1 before deployment. Stage 1 derives the logical Match, attempt, scenario ID, Match domain and typed Match manifest and Ruleset digests. It pins the orchestrator's separate EIP-191 signing address in `ackSigner`. Record the exact stage-1 file SHA-256 outside the producer's files and pass that recorded value to play, seal, verification and publication.

Stage 2 reads the successful admission from the orchestrator's loopback RPC and reconciles the ExecutionBindingV2 digest and operators with the authority. It requires an ADMITTED attempt, zero settlement ordinal and a head equal to the admission block. The orchestrator repeats the readback before signing. Seal verifies the signed files against the indexed copies, rereads the admission block and completed authority state from RPC, checks the completion journal digest and pins the received bundle index.

## Acknowledgement format

`utopia-contract-anchor-ack/v2` is RFC 8785 JSON. The EIP-191 message is the 32 raw bytes of SHA-256 over the canonical ack object with its `signature` field omitted. The ack signs both stage file SHA-256 digests, `ackSigner`, the typed Match manifest and Ruleset digests, the scenario seed and scenario ID, Match domain, logical Match and attempt IDs, chain ID, genesis hash, authority, ExecutionBindingV2 digest, admission transaction, block number and block hash, and the swap and shock operators. Its `executables` object signs the raw SHA-256 of the authorized Match runner, native policy and verifier. `ack-issue` reads the signer's encrypted Foundry keystore and password file. Generate an independent wallet and keep both files under orchestrator-only access. Record the three executable digests in the run authorization digest list.

`play` opens all three files, verifies the signature against stage 1 and checks the runner and Agent executable bytes. It derives the expected Match from its configuration and uses its own RPC admission and head readback before it launches any Agent process or creates the economic journal. `run` requires the same files and can exercise START recovery with `--recovery-test yes`. Its former one-step and native-reference invocations require a different workflow.

Verification checks the indexed stages and ack against the external stage-1 digest and sealed expectation. It compares the signed Match and deployment commitments with the independently checked bundle and capture and checks the running verifier executable. Qualification uses the verifier's `anchor.ackVerified` and results A, B and C. Qual1 remains historical evidence. Its unsigned ack is readable as `LEGACY_UNSIGNED`, and its A, B and C results remain available in a rejected report. Preserve its original artifacts.

## Qual2 commands

The orchestrator supplies `$Config` (with `matchManifest` set to its issued manifest), `$Port` (its fresh loopback node), `$Signer` (the external wallet address), `$KeyStore` and `$PasswordFile` (private orchestrator files). Set `$Repo` and `$Prep` to the two workspace roots. Set the config Agent executable to the authorized `$Policy`. Use a fresh evidence directory and Match output path. Stop on any nonzero exit or response whose `ok` field is false.

```powershell
$env:UTOPIA_ANCHOR_CAST = 'C:/Users/avane/.foundry/bin/cast.exe'
$V = Join-Path $Prep 'target-f/debug/verifier.exe'
$M = Join-Path $Repo 'contracts/uniswap-v4/match-integration/target/release/agentcapital-match.exe'
$Policy = Join-Path $Repo 'target/release/native-policy.exe'
$Rules = Join-Path $Repo 'fixtures/golden/retail/ruleset-0.9.p20.json'
$Artifacts = Join-Path $Prep 'qual2'
$Out = Join-Path $Artifacts 'out'
$Manifest = Join-Path $Artifacts 'match-manifest.json'
$One = Join-Path $Artifacts 'stage1.json'
$Two = Join-Path $Artifacts 'stage2.json'
$Ack = Join-Path $Artifacts 'anchor-ack.json'
$Expected = Join-Path $Artifacts 'expectation.json'
$Capture = Join-Path $Artifacts 'chain-capture.v1.json'
$Report = Join-Path $Artifacts 'report.json'
$Viewer = Join-Path $Artifacts 'viewer-report.json'
$Bundle = Join-Path $Out 'contract-match-v1'
$Publication = Join-Path $Artifacts 'publication'

New-Item -ItemType Directory -Path $Artifacts | Out-Null
& $M manifest --config $Config --out $Manifest
$First = & $V --issue-expectation-stage1 $Manifest $Rules 31337 $Signer $One | ConvertFrom-Json
$Pin = $First.output.sha256
# Record $Pin from the orchestrator's result before deployment and keep it out of the producer's control.
# The orchestrator starts its node on $Port before admission.
$Admission = & $M admit --config $Config --out $Out --rpc-port $Port | ConvertFrom-Json
& $V --issue-expectation-stage2 $One $Port $Admission.authority $Two
& $V anchor ack-issue $One $Two $Pin $Port $M $Policy $KeyStore $PasswordFile $Ack
& $V anchor ack-verify $One $Two $Ack $Pin

& $M play --config $Config --out $Out --rpc-port $Port --stage1 $One --stage2 $Two --anchor-ack $Ack --stage1-sha256 $Pin
& $V --seal-expectation $One $Two $Ack $Pin $Port $Bundle $Expected
& $V --capture-contract-chain $Port $Bundle $Expected $Capture
& $V --verify-contract-match $Bundle $Capture $Expected $Pin | Set-Content -Encoding ascii $Report
& $V --project-viewer-report $Bundle $Capture $Expected $Pin | Set-Content -Encoding ascii $Viewer
& $M export-final --bundle $Bundle --report $Report --viewer-report $Viewer --capture $Capture --expectation $Expected --stage1-sha256 $Pin --out $Publication
```

## Trust assumptions

The orchestrator protects the key, trusted Cast executable, authorized binaries, stage-1 digest, node and independently obtained capture and report. The chain supports checks on block order and settlement state. Real wall-clock issuance and launch order rely on the orchestrator. `TRUSTED_LOCAL_RPC` relies on the node's answers and provides no chain re-execution or finality. The report retains `EXECUTION_NOT_VERIFIED`, `UNCALIBRATED` and `RANKED_NOT_AUTHORIZED`. Observation timing depends on the producer-recorded journal. The report and publication commit the exact completed capture SHA-256. This is a post-execution custody check and relies on the orchestrator to supply the capture and report it obtained.

Play exits 3 for missing anchor files, 4 for unsigned or failed signatures, 5 for executable commitment failures, 6 for genesis or RPC lifecycle mismatches and 7 for other anchor mismatches. Error messages identify the failed check. The verifier with a supplied stage-1 digest exits 1 on rejection. The three-argument verification command can still read historical evidence and prints its verdict.
