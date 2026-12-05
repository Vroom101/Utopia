param([string]$Tests = "--test review_r3d", [string[]]$Only = @())
$ErrorActionPreference = "Continue"
$root = "C:\Users\avane\AppData\Local\Temp\claude\s\575402367444\scratchpad\review-a2"
$env:CARGO_TARGET_DIR = "$root\target"
$crate = "$root\work\contracts\uniswap-v4\market-settlement"
$file = "$crate\src\journal.rs"
$orig = [System.IO.File]::ReadAllText($file)
$h0 = (Get-FileHash $file -Algorithm SHA256).Hash
"# journal.rs sha256 before=$h0 tests=[$Tests]"
$muts = [ordered]@{
  "M1 A-1 append: FINISHED unpublished check removed" = @('if let Some(turn) = first_unpublished(&self.dir, &self.model) {', 'if let Some(turn) = first_unpublished(&self.dir, &self.model).filter(|_| false) {')
  "M2 A-1 reload: scope always Applied" = @('let scope = if journal.model.closed && !journal.model.fenced { Publications::Committed } else { Publications::Applied };', 'let scope = Publications::Applied;')
  "M3 A-1 checkpointSha256 requirement removed" = @('if !rec.body["checkpointSha256"].is_string() {', 'if false && !rec.body["checkpointSha256"].is_string() {')
  "M4 A-2 reverted to FINISHED-only" = @('if fencing.is_none() && self.is_fenced() {', 'if rec.kind == RecordKind::AttemptClosed && rec.body["reasonCode"] == "FINISHED" && self.is_fenced() {')
  "M4b A-2 record-only (marker ignored)" = @('if fencing.is_none() && self.is_fenced() {', 'if fencing.is_none() && self.model.fenced {')
  "M4c A-2 handle-marker only (disk stat ignored)" = @('if fencing.is_none() && self.is_fenced() {', 'if fencing.is_none() && (self.model.fenced || self.marker) {')
  "M5a A-3 opId/from/to rule removed" = @('if (rec.kind != RecordKind::OpTransition && op_fields) || (!turn_kind && rec.turn.is_some()) {', 'if (!turn_kind && rec.turn.is_some()) {')
  "M5b A-3 turn rule removed" = @('if (rec.kind != RecordKind::OpTransition && op_fields) || (!turn_kind && rec.turn.is_some()) {', 'if (rec.kind != RecordKind::OpTransition && op_fields) {')
  "M5c A-3 only opId checked" = @('let op_fields = rec.op_id.is_some() || rec.from.is_some() || rec.to.is_some();', 'let op_fields = rec.op_id.is_some();')
  "M5d A-3 turn allowed on ATTEMPT_CLOSED" = @('(!turn_kind && rec.turn.is_some())', '(!turn_kind && rec.kind != RecordKind::AttemptClosed && rec.turn.is_some())')
  "M5e A-3 turn allowed on OP_TRANSITION" = @('(!turn_kind && rec.turn.is_some())', '(!turn_kind && rec.kind != RecordKind::OpTransition && rec.turn.is_some())')
  "M6 reload scope always Committed (exemption removed)" = @('let scope = if journal.model.closed && !journal.model.fenced { Publications::Committed } else { Publications::Applied };', 'let scope = Publications::Committed;')
}
Set-Location $crate
foreach ($name in $muts.Keys) {
  if ($Only.Count -gt 0 -and -not ($Only | Where-Object { $name.StartsWith($_ + " ") })) { continue }
  $pair = $muts[$name]
  $count = ([regex]::Matches($orig, [regex]::Escape($pair[0]))).Count
  if ($count -ne 1) { "$name : PATTERN COUNT $count (skipped)"; continue }
  [System.IO.File]::WriteAllText($file, $orig.Replace($pair[0], $pair[1]))
  $out = Invoke-Expression "cargo test --offline --locked --no-fail-fast $Tests 2>&1" | Out-String
  $fails = ($out -split "`r?`n" | Where-Object { $_ -cmatch '^test (?!result).* FAILED$' } | ForEach-Object { $_ -replace '^test ', '' -replace ' \.\.\. FAILED', '' }) -join '; '
  $res = ($out -split "`r?`n" | Where-Object { $_ -match 'test result: FAILED' -or $_ -match 'error\[' }).Count
  if ($out -match 'error\[') { $fails = "COMPILE ERROR" }
  $verdict = if ($fails) { "KILLED" } else { "SURVIVED" }
  "$name : $verdict :: $fails"
  [System.IO.File]::WriteAllText($file, $orig)
}
[System.IO.File]::WriteAllText($file, $orig)
$h1 = (Get-FileHash $file -Algorithm SHA256).Hash
"# journal.rs sha256 after=$h1 identical=$($h0 -eq $h1)"
