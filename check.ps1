# .\check.ps1 [-Fast]: the same as ./check, for a PowerShell prompt.
param([switch]$Fast)
$mode = if ($Fast) { 'fast' } else { 'full' }
$src = $PSScriptRoot -replace '\\', '/'
# A missing program is not an error to PowerShell by itself, and would end in exit code 0.
if (-not (Get-Command docker -ErrorAction SilentlyContinue)) { Write-Host 'docker is not installed or not on the path'; exit 1 }
docker build -q -t mandalia-toolchain "$PSScriptRoot\build" | Out-Null
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
# The stages are the script ./check runs, in the sh that comes with Git, so both run the same ones.
$sh = $null
if (Get-Command git -ErrorAction SilentlyContinue) { $sh = Join-Path (git --exec-path) '..\..\..\bin\sh.exe' }
if (-not $sh -or -not (Test-Path $sh)) { $sh = (Get-Command sh -ErrorAction SilentlyContinue).Source }
if (-not $sh) { Write-Host 'sh was not found: it comes with Git'; exit 1 }
& $sh "$src/build/stages.sh" $mode
exit $LASTEXITCODE
