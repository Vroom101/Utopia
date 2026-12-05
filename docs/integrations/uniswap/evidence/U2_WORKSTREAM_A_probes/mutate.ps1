$ErrorActionPreference = "Continue"
$root = "C:\Users\avane\AppData\Local\Temp\claude\s\575402367444\scratchpad\review-a"
$env:CARGO_TARGET_DIR = "$root\target"
$crate = "$root\work\contracts\uniswap-v4\market-settlement"
$file = "$crate\src\journal.rs"
$orig = [System.IO.File]::ReadAllText($file)
$muts = [ordered]@{
  "M1 FINISHED model check removed" = @('self.check_finished()?;', 'let _ = self.check_finished();')
  "M2 live marker check removed" = @('if rec.kind == RecordKind::AttemptClosed && rec.body["reasonCode"] == "FINISHED" && self.is_fenced() {', 'if false && self.is_fenced() {')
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
  $out = cargo test --offline --locked --test review_r3c 2>&1 | Out-String
  $fails = ($out -split "`r`n" | Where-Object { $_ -match '^test .* FAILED' }) -join '; '
  $res = ($out -split "`r`n" | Where-Object { $_ -match 'test result' }) -join ' '
  if ($out -match 'error\[') { $res = "COMPILE ERROR" }
  "$name : $res :: $fails"
}
[System.IO.File]::WriteAllText($file, $orig)
"restored"
