param(
	[Parameter(Mandatory)] [string] $Name,
	[Parameter(Mandatory)] [string] $ClaudeDir,
	[Parameter(Mandatory)] [string[]] $Arguments,
	[int] $Runs = 10
)
$ErrorActionPreference = 'Stop'

$out = Join-Path $env:RUNNER_TEMP 'bench'
$home_ = Join-Path $env:RUNNER_TEMP 'bench-home'
New-Item -ItemType Directory -Force -Path $out, $home_, (Join-Path $home_ 'codex') | Out-Null
foreach ($variable in 'HOME', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_CACHE_HOME') { Set-Item "env:$variable" $home_ }
$env:CODEX_HOME = Join-Path $home_ 'codex'
$env:CLAUDE_CONFIG_DIR = $ClaudeDir
$env:CCUSAGE_TELEMETRY_DISABLED = '1'

$temp = $env:RUNNER_TEMP -replace '\\', '/'
# NOTE(2026-12-08): hyperfine splits -N commands like a POSIX shell. Backslashes in Windows paths would turn into escapes.
$binaries = [ordered]@{ base = "$temp/base.exe"; candidate = "$temp/candidate.exe" }
foreach ($label in $binaries.Keys) {
	& $binaries[$label] @Arguments | Set-Content -NoNewline (Join-Path $out "$Name-$label.json")
	if ($LASTEXITCODE -ne 0) { throw "$Name-$label exited with $LASTEXITCODE" }
}
if ((Get-FileHash (Join-Path $out "$Name-base.json")).Hash -ne (Get-FileHash (Join-Path $out "$Name-candidate.json")).Hash) {
	throw "${Name}: base and candidate reports differ"
}

$joined = $Arguments -join ' '
& "$env:RUNNER_TEMP\hyperfine\hyperfine.exe" -N --warmup 2 --runs $Runs --export-json (Join-Path $out "$Name.json") `
	-n base "$($binaries.base) $joined" -n candidate "$($binaries.candidate) $joined" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "hyperfine exited with $LASTEXITCODE" }

$results = (Get-Content (Join-Path $out "$Name.json") | ConvertFrom-Json).results
$mean = { param($result) [math]::Floor(($result.measurements.time_wall_clock.value | Measure-Object -Average).Average * 1000) }
$base = & $mean $results[0]
$candidate = & $mean $results[1]
$line = "| $Name | $env:NUMBER_OF_PROCESSORS | $base ms | $candidate ms | $('{0:+0.0;-0.0}%' -f (($candidate - $base) / $base * 100)) | |"
"BENCH $line"
$line | Add-Content $env:GITHUB_STEP_SUMMARY
