param(
    [string]$InputPath = "script/u2-attempt.local.json",
    [string]$OutputPath = "script/u2-attempt.manifest.json",
    [string]$HistoryPath,
    [switch]$FinalizeOnly,
    [string]$FoundryBin = "C:/Users/avane/.foundry/bin",
    [string]$Solc = "C:/Users/avane/AppData/Roaming/svm/0.8.26/solc-0.8.26"
)

$ErrorActionPreference = "Stop"
$rpc = "http://127.0.0.1:8545"
$forge = Join-Path $FoundryBin "forge.exe"
$cast = Join-Path $FoundryBin "cast.exe"
$cargoManifest = "market-settlement/Cargo.toml"
$previewPath = "$OutputPath.preview.json"
$broadcastPath = "broadcast/DeployU2Attempt.s.sol/31337/run-latest.json"
$input = Get-Content -LiteralPath $InputPath -Raw | ConvertFrom-Json

if (!$FinalizeOnly) {
    $preflight = @("preflight", $InputPath)
    if ($HistoryPath) { $preflight += $HistoryPath }
    & cargo run --offline --locked --manifest-path $cargoManifest --example verify_deployment -- @preflight
    if ($LASTEXITCODE -ne 0) { throw "Engine preflight exited $LASTEXITCODE" }

    & $forge script "script/DeployU2Attempt.s.sol:DeployU2Attempt" --sig "run(string,string)" $InputPath $previewPath `
        --rpc-url $rpc --broadcast --unlocked --sender $input.owner --slow --offline --use $Solc
    if ($LASTEXITCODE -ne 0) { throw "forge script exited $LASTEXITCODE" }
}

$manifest = Get-Content -LiteralPath $previewPath -Raw | ConvertFrom-Json
$broadcast = Get-Content -LiteralPath $broadcastPath -Raw | ConvertFrom-Json
$successful = @{}
foreach ($receipt in $broadcast.receipts) {
    if ($receipt.status -eq "0x1") { $successful[$receipt.transactionHash] = $true }
}
$transactions = @{}
$admission = $null
foreach ($tx in $broadcast.transactions) {
    if (!$successful.ContainsKey([string]$tx.hash)) { throw "Unconfirmed broadcast transaction $($tx.hash)" }
    if ($tx.transactionType -in @("CREATE", "CREATE2") -and $tx.contractAddress) {
        $transactions[$tx.contractAddress] = $tx.hash
    }
    foreach ($created in $tx.additionalContracts) {
        if ($created.address) { $transactions[$created.address] = $tx.hash }
    }
    if ($tx.contractAddress -eq $manifest.binding.authority -and $tx.function -like "admit(*") {
        $admission = $tx.hash
    }
}
if (!$admission) { throw "Admission transaction is missing from broadcast evidence" }

$deploymentHashes = [ordered]@{}
foreach ($role in @("authority", "poolManager", "controller", "vault", "gc", "raw", "part", "router", "hook")) {
    $address = $manifest.binding.$role
    if (!$transactions.ContainsKey([string]$address)) {
        if ($role -eq "authority" -and $input.authority -eq $address) { continue }
        throw "Missing deployment transaction for $role at $address"
    }
    $deploymentHashes[$role] = $transactions[$address]
}
$result = & $cast call $manifest.binding.authority "attempt(bytes32)" $manifest.attemptId --rpc-url $rpc --from $manifest.owner
if ($LASTEXITCODE -ne 0) { throw "cast call exited $LASTEXITCODE" }
& cargo run --offline --locked --manifest-path $cargoManifest --example verify_deployment -- $previewPath $result
if ($LASTEXITCODE -ne 0) { throw "V2 digest verification exited $LASTEXITCODE" }

$manifest | Add-Member -NotePropertyName deploymentTransactions -NotePropertyValue $deploymentHashes
$manifest | Add-Member -NotePropertyName admissionTransaction -NotePropertyValue $admission
$json = $manifest | ConvertTo-Json -Depth 20
[IO.File]::WriteAllText((Join-Path (Get-Location) $OutputPath), $json + [Environment]::NewLine)
Remove-Item -LiteralPath $previewPath
Write-Output $json
