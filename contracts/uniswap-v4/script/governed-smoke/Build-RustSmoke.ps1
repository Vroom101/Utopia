param(
    [Parameter(Mandatory)][ValidatePattern('^[A-Za-z0-9][A-Za-z0-9_-]*$')][string]$BuildName,
    [string]$TargetDir = 'C:/Users/avane/Desktop/Utopia_U3_U4_prep/target-h'
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/../../../..").Path
$lock = 'C:/Users/avane/Desktop/Utopia_U3_U4_prep/buildlock'
$ledger = 'C:/Users/avane/Desktop/Utopia_U3_U4_prep/proc/proc-worker-n.log'
$build = "$PSScriptRoot/runs/$BuildName"
$cargo = (Get-Command cargo.exe).Source
$savedTarget = $env:CARGO_TARGET_DIR
$savedJobs = $env:CARGO_BUILD_JOBS
$deadline = (Get-Date).AddMinutes(20)
$held = $false

function Cargo-Step([string]$Name, [string[]]$Arguments) {
    $process = Start-Process -FilePath $cargo -ArgumentList $Arguments -WorkingDirectory $root `
        -RedirectStandardOutput "$build/$Name.stdout" -RedirectStandardError "$build/$Name.stderr" -WindowStyle Hidden -PassThru
    $null = $process.Handle
    Add-Content -LiteralPath $ledger -Value "$(Get-Date -Format o) START PID $($process.Id) cargo $($Arguments -join ' ')"
    $process.WaitForExit()
    $code = $process.ExitCode
    Add-Content -LiteralPath $ledger -Value "$(Get-Date -Format o) EXIT PID $($process.Id) code $code"
    @{ executable = $cargo; pid = $process.Id; arguments = $Arguments; exitCode = $code;
        targetDir = $TargetDir; buildJobs = 3; workingDirectory = $root } |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$build/$Name.json" -Encoding ascii
    if ($code -ne 0) {
        Get-Content -LiteralPath "$build/$Name.stderr" -Tail 20 | Write-Host
        throw "Cargo step $Name exited $code"
    }
}

New-Item -ItemType Directory -Path "$PSScriptRoot/runs" -Force | Out-Null
New-Item -ItemType Directory -Path $build | Out-Null
while (!$held) {
    try { New-Item -ItemType Directory -Path $lock | Out-Null; $held = $true }
    catch { if (!(Test-Path -LiteralPath $lock) -or (Get-Date) -ge $deadline) { throw }; Start-Sleep -Seconds 30 }
}
try {
    Set-Content -LiteralPath "$lock/owner.txt" -Value "Worker N governed smoke Rust PID $PID"
    $env:CARGO_BUILD_JOBS = '3'
    $env:CARGO_TARGET_DIR = $TargetDir
    $common = @('test','--offline','--locked','--manifest-path','contracts/uniswap-v4/market-settlement/Cargo.toml')
    Cargo-Step 'build-anvil-live' ($common + @('--test','anvil_live','--no-run','--message-format=json'))
    Get-Content -LiteralPath "$build/build-anvil-live.stdout" | ForEach-Object {
        $row = $_ | ConvertFrom-Json
        if ($row.executable -and $row.target.name -eq 'anvil_live') {
            $row.executable | Set-Content -LiteralPath "$build/executable.txt"
        }
    }
    if (!(Test-Path -LiteralPath "$build/executable.txt")) { throw 'Cargo produced no anvil_live executable' }
    Cargo-Step 'journal-inner-failed' ($common + @('--test','governed_port',
        'outer_success_inner_failed_spends_account_nonce_without_economic_application','--','--exact','--test-threads=1'))
    Get-Content -LiteralPath "$build/journal-inner-failed.stdout"
    Get-Content -LiteralPath "$build/executable.txt"
} finally {
    Remove-Item -LiteralPath "$lock/owner.txt"
    Remove-Item -LiteralPath $lock
    $env:CARGO_TARGET_DIR = $savedTarget
    $env:CARGO_BUILD_JOBS = $savedJobs
}
