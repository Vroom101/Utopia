# Windows operator-only, one controlled U4 job. Output is private runtime storage.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$RuntimeRoot,
    [Parameter(Mandatory)][ValidatePattern('^[a-z0-9][a-z0-9-]{0,63}$')][string]$Attempt,
    [Parameter(Mandatory)][ValidateRange(1024,65535)][int]$RpcPort
)

$ErrorActionPreference = 'Stop'
$runtime = (Resolve-Path -LiteralPath $RuntimeRoot).ProviderPath
$runner = Join-Path $runtime 'bin/agentcapital-match.exe'
$agent = Join-Path $runtime 'bin/native-agent.exe'
$config = Join-Path $runtime 'config/local-exhibition.json'
$attempts = Join-Path $runtime 'attempts'
$attemptRoot = Join-Path $attempts $Attempt
$out = Join-Path $attemptRoot 'output'
$log = Join-Path $attemptRoot 'runner.log'
$statusLog = Join-Path $attemptRoot 'status.jsonl'

function Write-RunStatus([string]$State, $RunnerExit) {
    [ordered]@{
        time = [DateTime]::UtcNow.ToString('o')
        attempt = $Attempt
        state = $State
        runnerExit = $RunnerExit
    } | ConvertTo-Json -Compress
}

function Confirm-PinnedBinary([string]$Path, [string]$PinFile) {
    $expected = (Get-Content -Raw -LiteralPath (Join-Path $runtime $PinFile)).Trim()
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash
    if ($expected -notmatch '^[a-fA-F0-9]{64}$' -or $expected -ne $actual) {
        throw 'Staged executable hash does not match its operator pin.'
    }
}

if ($RpcPort -eq 8545 -or ($RpcPort -ge 8601 -and $RpcPort -le 8609) -or
    ($RpcPort -ge 8611 -and $RpcPort -le 8619)) {
    throw 'Select a dedicated operator-owned local node outside the active development range.'
}
$configDocument = Get-Content -Raw -LiteralPath $config | ConvertFrom-Json
if ($configDocument.mode -cne 'uniswap-v4-local' -or $configDocument.rpc.host -cne '127.0.0.1' -or
    [string]$configDocument.rpc.chainId -ne '31337' -or [string]$configDocument.rpc.port -ne [string]$RpcPort) {
    throw 'Trusted config must target the dedicated loopback Anvil node.'
}
$agentPath = [string]$configDocument.agentExecutable
if (-not [IO.Path]::IsPathRooted($agentPath)) {
    $agentPath = Join-Path (Split-Path -Parent $config) $agentPath
}
if ((Resolve-Path -LiteralPath $agentPath).ProviderPath -ne $agent) {
    throw 'Trusted config must select the staged native Agent executable.'
}
Confirm-PinnedBinary $runner 'config/runner.sha256'
Confirm-PinnedBinary $agent 'config/native-agent.sha256'
if (-not (Test-Path -LiteralPath $attempts -PathType Container)) {
    throw 'Provision the persistent attempts directory first.'
}
$diskRoot = [IO.Path]::GetPathRoot($attempts)
if ([IO.DriveInfo]::new($diskRoot).AvailableFreeSpace -lt 1GB) {
    throw 'The attempt volume requires at least 1 GiB free.'
}
# Exclusive lock blocks concurrent attempts on this runtime. An interrupted run keeps its attempt directory.
$lockPath = Join-Path $runtime 'runner.lock'
$lock = [IO.File]::Open($lockPath, 'OpenOrCreate', 'ReadWrite', 'None')
try {
    if (Test-Path -LiteralPath $attemptRoot) {
        throw 'Attempt already exists. Inspect the authoritative journal before recovery.'
    }
    New-Item -ItemType Directory -Path $attemptRoot | Out-Null
    Write-RunStatus 'RUNNING' $null | Set-Content -Encoding ascii -LiteralPath $statusLog
    $ErrorActionPreference = 'Continue'
    & $runner run --config $config --out $out --rpc-port $RpcPort *>> $log
    $runnerExit = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    $state = if ($runnerExit -eq 0) { 'EXITED_AWAITING_VERIFICATION' } else { 'FAILED_REVIEW_JOURNAL' }
    $status = Write-RunStatus $state $runnerExit
    Add-Content -Encoding ascii -LiteralPath $statusLog -Value $status
    $status
    exit $runnerExit
} finally {
    $lock.Dispose()
}

