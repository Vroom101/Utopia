$ErrorActionPreference = 'Stop'
$results = Join-Path $PSScriptRoot '../test-results'
$names = @('engine-swap-0', 'engine-swap-1', 'engine-sequence') + @(0..9 | ForEach-Object { "arithmetic-$_" })
$shards = foreach ($name in $names) {
    Get-Content -Raw -LiteralPath (Join-Path $results "$name.json") | ConvertFrom-Json
}
$unreachable = Get-Content -Raw -LiteralPath (Join-Path $results 'unreachable.json') | ConvertFrom-Json
$codes = @(
    'PARAMS', 'QTY_CAP', 'INPUT_CAP', 'INSUFFICIENT_BALANCE', 'ZERO_OUTPUT',
    'OUTPUT_QTY_CAP', 'RESERVE_BOUND', 'SLIPPAGE', 'NO_FEE_CASH'
)
function Sum-Coverage([string] $key) {
    [long]($shards | ForEach-Object { $_.$key } | Measure-Object -Sum).Sum
}
$rejections = [ordered]@{}
foreach ($code in $codes) { $rejections[$code] = Sum-Coverage $code }
$unreachableReasons = [ordered]@{}
foreach ($group in ($unreachable.reasons | Group-Object | Sort-Object Name)) {
    $unreachableReasons[$group.Name] = $group.Count
}
$summary = [ordered]@{
    arithmetic_comparisons = Sum-Coverage 'arithmetic_comparisons'
    contract_backed_poolmanager_settlements = Sum-Coverage 'contract_backed_poolmanager_settlements'
    hook_executions = Sum-Coverage 'hook_executions'
    accepted_swaps = Sum-Coverage 'accepted_swaps'
    rejected_swaps = [long]($rejections.Values | Measure-Object -Sum).Sum
    rejected_by_code = $rejections
    stateful_sequence_steps = Sum-Coverage 'stateful_sequence_steps'
    provisional_exact_out_comparisons = Sum-Coverage 'provisional_exact_out_comparisons'
    excluded_from_hook_execution_by_reason = [ordered]@{
        'Router rejects zero input before calling PoolManager' = Sum-Coverage 'pre_hook_router_params'
        'Game fee cash gate rejects before submission' = $rejections.NO_FEE_CASH
        'Game Seat funding gate rejects before submission' = $rejections.INSUFFICIENT_BALANCE
    }
    unreachable_probes = $unreachable.reasons.Count
    unreachable_by_reason = $unreachableReasons
}
$summary.total_successful_poolmanager_settlements = (
    $summary.contract_backed_poolmanager_settlements + $summary.provisional_exact_out_comparisons
)
$json = $summary | ConvertTo-Json -Depth 8
Set-Content -LiteralPath (Join-Path $results 'parity_summary.json') -Value $json -Encoding ascii
Write-Output $json
