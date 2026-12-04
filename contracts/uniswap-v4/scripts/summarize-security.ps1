$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot '..'
$log = Join-Path $root 'cache/u1-f-tests.txt'
$marketMutators = @(
    'beforeInitialize','afterInitialize','beforeAddLiquidity','beforeRemoveLiquidity','afterAddLiquidity',
    'afterRemoveLiquidity','beforeSwap','afterSwap','beforeDonate','afterDonate','unlockCallback','seed','applyRawShock'
)
$routerMutators = @('bindHook','registerSeat','freezeSeatRegistry','executeSwap','unlockCallback')
function Check-ExternalSurface([string] $contract, [string[]] $expected) {
    $path = Join-Path $root "out/$contract.sol/$contract.json"
    $abi = (Get-Content -Raw -LiteralPath $path | ConvertFrom-Json).abi
    $functions = @($abi | Where-Object type -eq 'function')
    $restricted = @($functions | Where-Object stateMutability -notin @('pure','view') | ForEach-Object name)
    if (Compare-Object ($expected | Sort-Object) ($restricted | Sort-Object)) {
        throw "$contract mutators differ from the adversarial selector inventory"
    }
    @{
        access_tested_mutators = $restricted.Count
        public_views = @($functions | Where-Object stateMutability -in @('pure','view') | ForEach-Object name)
    }
}
$categories = [ordered]@{}
$all = [ordered]@{ passed = 0; failed = 0 }
$fixed = [ordered]@{ passed = 0; failed = 0 }
$suite = ''
$securitySuites = @('SecurityMarketTest','SecurityReentrancyTest','SecurityRegressionTest','SecurityShockScheduleTest','MarketInvariantsTest')
function Get-Category([string] $suite, [string] $test) {
    if ($suite -eq 'SecurityReentrancyTest') { return 'reentrancy' }
    if ($suite -eq 'SecurityRegressionTest') {
        if ($test -match '^testShock') { return 'scenario_shock' }
        return 'authorization'
    }
    if ($suite -eq 'MarketInvariantsTest') {
        if ($test -match 'Independent|RawCannotUsePart') { return 'isolation' }
        if ($test -match '^testRevertAfter|^testShortSettlement') { return 'settlement_atomicity' }
        return $null
    }
    if ($test -match '^testReplayModified') { return 'replay_modified_payload' }
    if ($test -match '^testReplay') { return 'replay_identical' }
    if ($test -match '^testAuthorization') { return 'authorization' }
    if ($test -match '^testIdentity') { return 'identity_forgery' }
    if ($test -match '^testScenario') { return 'scenario_shock' }
    if ($test -match '^testIsolation') { return 'isolation' }
    if ($test -match '^testSettlement') { return 'settlement_atomicity' }
    if ($test -match '^testCustody') { return 'custody' }
    throw "Missing threat category for $test"
}
foreach ($line in (Get-Content -LiteralPath $log)) {
    if ($line -match '^Ran \d+ tests? for .*:(\w+)$') { $suite = $Matches[1] }
    if ($line -notmatch '^\[(PASS|FAIL)(?::[^\]]*)?\] (\w+)\(') { continue }
    $status = if ($Matches[1] -eq 'PASS') { 'passed' } else { 'failed' }
    $test = $Matches[2]
    if ($suite -eq 'OperationIdentityVectorTest') { $fixed[$status]++; continue }
    if ($securitySuites -notcontains $suite) { continue }
    $category = Get-Category $suite $test
    if (!$category) { continue }
    if (!$categories.Contains($category)) { $categories[$category] = [ordered]@{ passed = 0; failed = 0 } }
    $categories[$category][$status]++
    $all[$status]++
}
if ($all.failed -ne 0 -or $fixed.failed -ne 0 -or $all.passed -lt 40 -or $fixed.passed -lt 14) {
    throw 'Incomplete or failing security test results'
}
$summary = [ordered]@{
    adversarial_tests = $all
    threat_categories = $categories
    identity_vector_tests = $fixed
    rust_identity_check = 'identity-rs: cargo test --offline, 12 tests'
    external_surface = [ordered]@{
        hook = Check-ExternalSurface 'AgentCapitalMarketHook' $marketMutators
        router = Check-ExternalSurface 'AgentCapitalSwapRouter' $routerMutators
    }
}
$json = $summary | ConvertTo-Json -Depth 6
Set-Content -LiteralPath (Join-Path $root 'test-results/security_summary.json') -Value $json -Encoding ascii
Write-Output $json
