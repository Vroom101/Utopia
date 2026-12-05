# Original reviewer's F-A..F-E mutants (U2_WORKSTREAM_A_probes/mutate.ps1 + mutate2.ps1), re-run against the
# corrected journal.rs with review_r3c (and review_r3d) to check F-A..F-E regressions still bite.
$ErrorActionPreference = "Continue"
$root = "C:\Users\avane\AppData\Local\Temp\claude\s\575402367444\scratchpad\review-a2"
$env:CARGO_TARGET_DIR = "$root\target"
$crate = "$root\work\contracts\uniswap-v4\market-settlement"
$file = "$crate\src\journal.rs"
$orig = [System.IO.File]::ReadAllText($file)
$h0 = (Get-FileHash $file -Algorithm SHA256).Hash
"# journal.rs sha256 before=$h0"
$muts = [ordered]@{
  "M1 FINISHED model check removed" = @('self.check_finished()?;', 'let _ = self.check_finished();')
  "M1a FINISHED: fenced/quarantined clause removed" = @('if self.quarantined || self.fenced {', 'if false {')
  "M1b FINISHED: committed-Turn clause removed" = @('if self.last_committed().is_none() {', 'if false {')
  "M1c FINISHED: open-Turn clause removed" = @('if let Some(turn) = self.open_turn() {', 'if let Some(turn) = self.open_turn().filter(|_| false) {')
  "M1d FINISHED: terminal-op clause removed" = @('.find(|(_, view)| !matches!(view.state, State::Applied | State::Released))', '.find(|(_, view)| !matches!(view.state, State::Applied | State::Released) && false)')
  "M2' live marker check removed (now the A-2 rule)" = @('if fencing.is_none() && self.is_fenced() {', 'if false && self.is_fenced() {')
  "M3 verifier skips ATTEMPT_CLOSED check" = @("        model.check(&rec)?;`r`n        model.commit(&rec);", "        if rec.kind != RecordKind::AttemptClosed { model.check(&rec)?; }`r`n        model.commit(&rec);")
  "M4 reload skips ATTEMPT_CLOSED check" = @('            journal.model.check(&rec)?;', '            if rec.kind != RecordKind::AttemptClosed { journal.model.check(&rec)?; }')
  "M5 seal next-turn check removed" = @("self.check_next_turn(turn)?;`r`n                    if let Some(open)", "if let Some(open)")
  "M6 seal open-turn check removed" = @('if let Some(open) = self.open_turn() {', 'if let Some(open) = self.open_turn().filter(|_| false) {')
  "M7 plan without seal" = @('} else if !self.turn_records.contains_key(&(RecordKind::FramesSealed, turn)) {', '} else if rec.kind == RecordKind::TurnCommitted && !self.turn_records.contains_key(&(RecordKind::FramesSealed, turn)) {')
  "M8 artifacts ignored" = @('fn has_attempt_artifacts(dir: &Path) -> Result<bool, JournalError> {', "fn has_attempt_artifacts(dir: &Path) -> Result<bool, JournalError> {`r`n    if dir.exists() { return Ok(false); }")
  "M8m marker ignored" = @('        Ok(_) => return Ok(true),', '        Ok(_) => {}')
  "M9 firstTurn permissive" = @('.and_then(|text| text.parse::<u32>().ok().filter(|turn| turn.to_string() == text))', '.and_then(|text| text.parse::<u32>().ok())')
  "M10 turn narrowing cast" = @('            value => Some(u32::try_from(value.as_u64()?).ok()?),', '            value => Some(value.as_u64()? as u32),')
  "M11 canonical byte check removed" = @('    if bytes != canon(&rec.to_json()).as_bytes() {', '    if false && bytes != canon(&rec.to_json()).as_bytes() {')
}
Set-Location $crate
foreach ($name in $muts.Keys) {
  $pair = $muts[$name]
  $count = ([regex]::Matches($orig, [regex]::Escape($pair[0]))).Count
  if ($count -ne 1) { "$name : PATTERN COUNT $count (skipped)"; continue }
  [System.IO.File]::WriteAllText($file, $orig.Replace($pair[0], $pair[1]))
  $out = cargo test --offline --locked --no-fail-fast --test review_r3c --test review_r3d 2>&1 | Out-String
  $fails = ($out -split "`r?`n" | Where-Object { $_ -cmatch '^test (?!result).* FAILED$' } | ForEach-Object { $_ -replace '^test ', '' -replace ' \.\.\. FAILED', '' }) -join '; '
  if ($out -match 'error\[') { $fails = "COMPILE ERROR" }
  $verdict = if ($fails) { "KILLED" } else { "SURVIVED" }
  "$name : $verdict :: $fails"
  [System.IO.File]::WriteAllText($file, $orig)
}
[System.IO.File]::WriteAllText($file, $orig)
$h1 = (Get-FileHash $file -Algorithm SHA256).Hash
"# journal.rs sha256 after=$h1 identical=$($h0 -eq $h1)"
