param(
    [Parameter(Mandatory)][ValidateRange(1024,65535)][int]$Port,
    [Parameter(Mandatory)][ValidatePattern('^[A-Za-z0-9][A-Za-z0-9_-]*$')][string]$RunName,
    [Parameter(Mandatory)][string]$CanonicalPlan,
    [string]$RustTestBinary,
    [string]$FoundryBin = "$env:USERPROFILE/.foundry/bin"
)

$ErrorActionPreference = 'Stop'
$project = (Resolve-Path "$PSScriptRoot/../..").Path
$root = (Resolve-Path "$project/../..").Path
$plan = (Resolve-Path -LiteralPath $CanonicalPlan).Path
$run = "$PSScriptRoot/runs/$RunName"
$fixture = "$run/fixture"
$package = "$fixture/integrations/particlecs"
$originalPackage = "$root/integrations/particlecs"
$anvil = (Resolve-Path "$FoundryBin/anvil.exe").Path
$node = (Get-Command node.exe).Source
$ledger = 'C:/Users/avane/Desktop/Utopia_U3_U4_prep/proc/proc-worker-n.log'
$results = [Collections.Generic.List[object]]::new()
$ownedNode = $null
$readback = $null
$outcome = 'FAIL'
$phase = 'setup'
$saved = @{}
foreach ($name in 'PARTICLECS_RPC_URL','PARTICLECS_EVIDENCE_DIR','PARTICLECS_AGENT_COUNT','PARTICLECS_U2_UNASSOCIATED_PROBE','PARTICLECS_SMOKE_RUST_BINARY') {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}

function Step([string]$Name, [string[]]$Arguments) {
    $script:phase = $Name
    # Keep output available on error without changing the native exit code.
    $log = "$run/$Name.log"
    $process = Start-Process -FilePath $node -ArgumentList $Arguments -WorkingDirectory $package `
        -RedirectStandardOutput $log -RedirectStandardError "$run/$Name.stderr.log" -WindowStyle Hidden -PassThru
    $null = $process.Handle
    Add-Content -LiteralPath $ledger -Value "$(Get-Date -Format o) START PID $($process.Id) node $($Arguments -join ' ')"
    $process.WaitForExit()
    $results.Add(@{ step = $Name; executable = $node; workingDirectory = $package; arguments = $Arguments; exitCode = $process.ExitCode })
    Add-Content -LiteralPath $ledger -Value "$(Get-Date -Format o) EXIT PID $($process.Id) code $($process.ExitCode)"
    if ($process.ExitCode -ne 0) {
        Get-Content -LiteralPath "$run/$Name.stderr.log" -Tail 20 | Write-Host
        throw "$Name exited $($process.ExitCode)"
    }
    Write-Host "$Name exited 0"
}

function Read-Rpc([string]$Method) {
    $response = Invoke-RestMethod -Uri $env:PARTICLECS_RPC_URL -Method Post -ContentType application/json `
        -Body (@{ jsonrpc = '2.0'; id = 1; method = $Method; params = @() } | ConvertTo-Json -Compress) -TimeoutSec 2
    if ($response.error) { throw "RPC $Method failed" }
    $response.result
}

function ListenerOwners {
    $pattern = "^\s*TCP\s+127\.0\.0\.1:$Port\s+\S+\s+LISTENING\s+(\d+)\s*$"
    netstat.exe -ano -p TCP | ForEach-Object { if ($_ -match $pattern) { [int]$Matches[1] } }
}

New-Item -ItemType Directory -Path "$PSScriptRoot/runs" -Force | Out-Null
New-Item -ItemType Directory -Path $run | Out-Null
try {
    $socket = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, $Port)
    try { $socket.Start() } finally { $socket.Stop() }
    $env:PARTICLECS_RPC_URL = "http://127.0.0.1:$Port"
    $env:PARTICLECS_EVIDENCE_DIR = $run
    $env:PARTICLECS_AGENT_COUNT = '6'
    $env:PARTICLECS_U2_UNASSOCIATED_PROBE = '0'
    $env:PARTICLECS_SMOKE_RUST_BINARY = if ($RustTestBinary) { (Resolve-Path -LiteralPath $RustTestBinary).Path } else { $null }

    New-Item -ItemType Directory -Path $package,"$fixture/contracts/particlecs" -Force | Out-Null
    Copy-Item -LiteralPath "$originalPackage/package.json" -Destination $package
    Copy-Item -LiteralPath "$originalPackage/src" -Destination "$package/src" -Recurse
    Copy-Item -LiteralPath "$PSScriptRoot/smoke.ts" -Destination "$package/src/smoke.ts"
    if ($RustTestBinary) {
        Copy-Item -LiteralPath "$PSScriptRoot/cast-dev.ts" -Destination "$package/src/cast-dev.ts"
        @('@echo off', 'node.exe --import tsx "%~dp0src\cast-dev.ts" %*') | Set-Content -LiteralPath "$package/cast-dev.cmd" -Encoding ascii
    }
    New-Item -ItemType Junction -Path "$package/node_modules" -Target "$originalPackage/node_modules" | Out-Null
    New-Item -ItemType Junction -Path "$fixture/contracts/particlecs/out-u2" -Target "$plan/out" | Out-Null

    $anvilArguments = @('--host','127.0.0.1','--port',"$Port",'--chain-id','31337','--accounts','30','--balance','1000000','--silent')
    $ownedNode = Start-Process -FilePath $anvil -ArgumentList $anvilArguments -WorkingDirectory $run `
        -RedirectStandardOutput "$run/anvil.stdout.log" -RedirectStandardError "$run/anvil.stderr.log" -WindowStyle Hidden -PassThru
    $null = $ownedNode.Handle
    $startedAt = $ownedNode.StartTime.ToUniversalTime()
    Add-Content -LiteralPath $ledger -Value "$(Get-Date -Format o) START PID $($ownedNode.Id) $anvil $($anvilArguments -join ' ')"
    $ready = $false
    foreach ($poll in 1..30) {
        if ($ownedNode.HasExited) { throw "Anvil exited $($ownedNode.ExitCode) before startup" }
        if ((ListenerOwners) -contains $ownedNode.Id) {
            try {
                $readback = Read-Rpc 'web3_clientVersion'
                $ready = $readback -match '^anvil/' -and (Read-Rpc 'eth_chainId') -eq '0x7a69' -and (Read-Rpc 'eth_blockNumber') -eq '0x0'
            } catch { $ready = $false }
            if ($ready) { break }
        }
        Start-Sleep -Milliseconds 200
    }
    if (!$ready) { throw 'The owned PID did not serve fresh loopback Anvil chain 31337' }
    Write-Host "Anvil PID $($ownedNode.Id) on 127.0.0.1:$Port"

    $tsx = @('--import','tsx')
    Step 'deploy' ($tsx + @('src/smoke.ts','deploy',('"{0}"' -f $project),('"{0}"' -f $plan)))
    Step 'provision-account' ($tsx + @('src/provision-account.ts'))
    Step 'provision-agents' ($tsx + @('src/provision-agents.ts'))
    Step 'provision-u2-agents' ($tsx + @('src/provision-u2-agents.ts'))
    Step 'qualify-smoke' ($tsx + @('src/smoke.ts','qualify'))
    $outcome = 'PASS'
} finally {
    $nodeInfo = $null
    try {
        if ($ownedNode) {
            $current = Get-Process -Id $ownedNode.Id -ErrorAction SilentlyContinue
            $nodeInfo = @{ pid = $ownedNode.Id; startTimeUtc = $startedAt.ToString('o'); port = $Port; executable = $anvil;
                arguments = $anvilArguments; clientVersion = $readback; pidVerifiedBeforeStop = $false; stopped = $false }
            if ($current -and !$ownedNode.HasExited) {
                if ($current.Path -ne $anvil -or $current.StartTime.ToUniversalTime() -ne $startedAt) {
                    throw "Refusing to stop PID $($ownedNode.Id): executable or start time differs"
                }
                $nodeInfo.pidVerifiedBeforeStop = $true
                $nodeInfo.ownedListeningPortBeforeStop = (ListenerOwners) -contains $ownedNode.Id
                Stop-Process -Id $ownedNode.Id
                if (!$ownedNode.WaitForExit(5000)) { throw "Owned Anvil PID $($ownedNode.Id) did not stop" }
                Add-Content -LiteralPath $ledger -Value "$(Get-Date -Format o) STOP verified Anvil PID $($ownedNode.Id) port $Port"
            }
            $nodeInfo.stopped = $ownedNode.HasExited -and (ListenerOwners) -notcontains $ownedNode.Id
            $nodeInfo.exitCode = $ownedNode.ExitCode
            Write-Host "Anvil PID $($ownedNode.Id) stopped: $($nodeInfo.stopped)"
            if (!$nodeInfo.stopped) { throw 'Owned Anvil cleanup failed' }
        }
    } catch {
        $outcome = 'FAIL'
        $phase = 'stop-anvil'
        throw
    } finally {
        @{ status = $outcome; lastPhase = $phase; node = $nodeInfo; canonicalPlan = $plan; steps = $results.ToArray() } |
            ConvertTo-Json -Depth 10 | Set-Content -LiteralPath "$run/run.json" -Encoding ascii
        foreach ($entry in $saved.GetEnumerator()) { [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process') }
    }
}
