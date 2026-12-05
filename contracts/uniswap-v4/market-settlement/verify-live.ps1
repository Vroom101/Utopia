# Qualify all live-EVM cases. The missing-tools self-test is run by the regular Cargo suite.
$ErrorActionPreference = 'Stop'

function Invoke-LiveCargo([string] $Arguments) {
    $command = "cargo test --offline --locked --test anvil_live -- $Arguments"
    Write-Host $command
    # Merge native stdout and stderr so machine outcome markers are preserved on PowerShell 5.
    $output = @(cmd /d /c "$command 2>&1")
    $code = $LASTEXITCODE
    $output | ForEach-Object { Write-Host $_ }
    Write-Host "cargo exit $code"
    return @{ Output = $output; Exit = $code }
}

Push-Location $PSScriptRoot
try {
    $counts = [ordered]@{
        EXECUTED_AND_PASSED = 0
        EXPLICITLY_SKIPPED = 0
        ENVIRONMENT_UNAVAILABLE = 0
        FAILED = 0
    }
    $exclude = '--skip live_missing_foundry_requires_an_explicit_skip_opt_out'
    $listed = Invoke-LiveCargo "live_ --list $exclude"
    $tests = @($listed.Output | ForEach-Object {
        if ($_ -match '^([\w:]+): test$') { $Matches[1] }
    })
    $success = $false
    if ($listed.Exit -ne 0 -or $tests.Count -eq 0) {
        Write-Host 'NON-PASS: could not enumerate required live cases'
        $counts.FAILED = 1
    } else {
        $run = Invoke-LiveCargo "live_ --test-threads=1 $exclude"
        $output = $run.Output -join "`n"
        foreach ($test in $tests) {
            $name = [regex]::Escape($test)
            if ($output -match "(?m)U2_LIVE_GATE ENVIRONMENT_UNAVAILABLE $name \|") {
                $outcome = 'ENVIRONMENT_UNAVAILABLE'
            } elseif ($output -match "(?m)U2_LIVE_GATE EXPLICITLY_SKIPPED $name \|") {
                $outcome = 'EXPLICITLY_SKIPPED'
            } elseif ($output -match "(?m)^test $name \.\.\. ok\s*$") {
                $outcome = 'EXECUTED_AND_PASSED'
            } else {
                $outcome = 'FAILED'
            }
            $counts[$outcome]++
            Write-Host "$outcome $test"
        }
        $success = $run.Exit -eq 0 -and $counts.EXECUTED_AND_PASSED -eq $tests.Count
    }
    foreach ($outcome in $counts.Keys) { Write-Host "$outcome=$($counts[$outcome])" }
    if (!$success) {
        Write-Host 'NON-PASS: mandatory live-EVM qualification was not met'
        exit 1
    }
    exit 0
} finally {
    Pop-Location
}
