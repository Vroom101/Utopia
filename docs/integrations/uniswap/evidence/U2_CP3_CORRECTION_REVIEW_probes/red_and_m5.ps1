# (1) M5 with the disambiguated pattern from the original mutate2.ps1. (2) RED reproduction: review_r3d against the
# previous reviewed journal.rs (59a0aaee...). The corrected journal.rs is restored and its hash checked afterwards.
$ErrorActionPreference = "Continue"
$root = "C:\Users\avane\AppData\Local\Temp\claude\s\575402367444\scratchpad\review-a2"
$env:CARGO_TARGET_DIR = "$root\target"
$crate = "$root\work\contracts\uniswap-v4\market-settlement"
$file = "$crate\src\journal.rs"
$old = "C:\Users\avane\AppData\Local\Temp\claude\s\575402367444\scratchpad\review-a\snapshot\contracts\uniswap-v4\market-settlement\src\journal.rs"
$orig = [System.IO.File]::ReadAllText($file)
"# corrected journal.rs sha256=" + (Get-FileHash $file -Algorithm SHA256).Hash
Set-Location $crate
$p = "self.check_next_turn(turn)?;`r`n                    if let Some(open) = self.open_turn()"
"M5 pattern count=" + ([regex]::Matches($orig, [regex]::Escape($p))).Count
[System.IO.File]::WriteAllText($file, $orig.Replace($p, "if let Some(open) = self.open_turn()"))
$out = cargo test --offline --locked --no-fail-fast --test review_r3c --test review_r3d 2>&1 | Out-String
"M5 seal next-turn check removed: " + (($out -split "`r?`n" | Where-Object { $_ -cmatch '^test (?!result).* FAILED$' }) -join '; ')
[System.IO.File]::WriteAllText($file, $orig); (Get-Item $file).LastWriteTime = Get-Date
"# RED: old journal.rs sha256=" + (Get-FileHash $old -Algorithm SHA256).Hash
Copy-Item $old $file -Force; (Get-Item $file).LastWriteTime = Get-Date
$out = cargo test --offline --locked --no-fail-fast --test review_r3d -- --test-threads=1 2>&1 | Out-String
($out -split "`r?`n" | Where-Object { $_ -cmatch '^test |test result|panicked' }) -join "`n"
[System.IO.File]::WriteAllText($file, $orig); (Get-Item $file).LastWriteTime = Get-Date
"# restored sha256=" + (Get-FileHash $file -Algorithm SHA256).Hash
