$ErrorActionPreference = "Continue"
$root = "C:\Users\avane\AppData\Local\Temp\claude\s\575402367444\scratchpad\review-a"
$env:CARGO_TARGET_DIR = "$root\target"
$crate = "$root\work\contracts\uniswap-v4\market-settlement"
$file = "$crate\src\journal.rs"
$orig = [System.IO.File]::ReadAllText($file)
$muts = [ordered]@{
  "M5 seal next-turn check removed" = @("self.check_next_turn(turn)?;`r`n                    if let Some(open) = self.open_turn()", "if let Some(open) = self.open_turn()")
  "M1a FINISHED: fenced/quarantined clause removed" = @('if self.quarantined || self.fenced {', 'if false {')
  "M1b FINISHED: committed-Turn clause removed" = @('if self.last_committed().is_none() {', 'if false {')
  "M1c FINISHED: open-Turn clause removed" = @('if let Some(turn) = self.open_turn() {', 'if let Some(turn) = self.open_turn().filter(|_| false) {')
  "M1d FINISHED: terminal-op clause removed" = @('.find(|(_, view)| !matches!(view.state, State::Applied | State::Released))', '.find(|(_, view)| !matches!(view.state, State::Applied | State::Released) && false)')
}
Set-Location $crate
foreach ($name in $muts.Keys) {
  $pair = $muts[$name]
  $count = ([regex]::Matches($orig, [regex]::Escape($pair[0]))).Count
  if ($count -ne 1) { "$name : PATTERN COUNT $count (skipped)"; continue }
  [System.IO.File]::WriteAllText($file, $orig.Replace($pair[0], $pair[1]))
  $out = cargo test --offline --locked --test review_r3c 2>&1 | Out-String
  $fails = ($out -split "`r`n" | Where-Object { $_ -match '^test .* FAILED' }) -join '; '
  $res = ($out -split "`r`n" | Where-Object { $_ -match 'test result' }) -join ' '
  if ($out -match 'error\[') { $res = "COMPILE ERROR" }
  "$name : $res :: $fails"
}
[System.IO.File]::WriteAllText($file, $orig)
"restored"
