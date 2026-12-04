$ErrorActionPreference = 'Stop'
$results = Join-Path $PSScriptRoot '../test-results'
$segments = @('shock-isolated', 'shock-sequence-0', 'shock-sequence-1', 'shock-unreachable')
$rows = foreach ($segment in $segments) {
    Get-Content -Raw -LiteralPath (Join-Path $results "$segment.json") | ConvertFrom-Json
}
$summary = [ordered]@{}
foreach ($field in $rows[0].PSObject.Properties.Name) {
    $summary[$field] = [long]($rows | ForEach-Object { $_.$field } | Measure-Object -Sum).Sum
}
$summary.total_shocks = $summary.isolated_cases + $summary.sequence_shocks
$summary.sequence_steps = $summary.sequence_shocks + $summary.sequence_swaps
$summary.accepted_swaps = $summary.sequence_swaps - $summary.rejected_swaps
if ($summary.total_shocks -ne ($summary.inject + $summary.drain) -or
    $summary.total_shocks -ne ($summary.realized_positive + $summary.realized_zero)) {
    throw 'Inconsistent shock counts'
}
$json = $summary | ConvertTo-Json
Set-Content -LiteralPath (Join-Path $results 'shock_summary.json') -Value $json -Encoding ascii
Write-Output $json
