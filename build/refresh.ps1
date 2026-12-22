# The monthly refresh (ADR 0006 section 7), for a PowerShell prompt. Same as build/refresh.sh:
# cargo update inside the lines of the table, a list of newer interface packages, newer image
# digests reported. It changes no line by itself and ends by asking you to run the full check.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$src = $root -replace '\\', '/'
$web = Get-Content (Join-Path $root 'build/web.sh') | Where-Object { $_ -match '^IMAGE=(\S+)' } | ForEach-Object { $Matches[1] } | Select-Object -First 1

docker build -q -t mandalia-toolchain "$root\build" | Out-Null
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

function Get-LockVersions([string]$text) {
  $map = @{}; $name = ''
  foreach ($l in $text -split "`n") {
    if ($l -match '^name = "(.*)"') { $name = $Matches[1] }
    elseif ($l -match '^version = "(.*)"') { $map["$name $($Matches[1])"] = $true }
  }
  $map
}

$failed = $false
Write-Host '== Rust packages: cargo update, inside the lines of the table'
$lockFile = Join-Path $root 'Cargo.lock'
$beforeText = Get-Content $lockFile -Raw
$before = Get-LockVersions $beforeText
docker run --rm --network bridge -v "${src}:/src" -v mandalia-build-target:/target -v mandalia-build-cargo:/usr/local/cargo/registry -w /src mandalia-toolchain cargo update
if ($LASTEXITCODE -ne 0) {
  # A failed update must not read as "nothing moved".
  Write-Host 'cargo update FAILED: Cargo.lock was not refreshed.'
  $failed = $true
  Write-Host 'Cargo.lock: unchanged (the update failed)'
} else {
  $after = Get-LockVersions (Get-Content $lockFile -Raw)
  $was = $before.Keys | Where-Object { -not $after.ContainsKey($_) } | Sort-Object
  $now = $after.Keys | Where-Object { -not $before.ContainsKey($_) } | Sort-Object
  if (-not $was -and -not $now) { Write-Host 'Cargo.lock: nothing moved' } else {
    Write-Host 'Cargo.lock moved:'
    $was | ForEach-Object { Write-Host "  was  $_" }
    $now | ForEach-Object { Write-Host "  now  $_" }
    # There is no version control to go back to, so the old file is kept beside it.
    Set-Content -Path "$lockFile.before-refresh" -Value $beforeText -NoNewline -Encoding utf8
    Write-Host '  (the old file is kept as Cargo.lock.before-refresh; copy it back over Cargo.lock to undo, then delete it)'
  }
}

Write-Host '== Interface packages: newer versions that exist (nothing is changed)'
docker run --rm --network bridge -e CI=1 -e TZ=UTC -v "${src}/web:/src/web" -v mandalia-web-node-modules:/src/web/node_modules -v mandalia-web-npm-cache:/root/.npm -w /src/web $web sh -c 'npm outdated --long >/tmp/outdated 2>&1; code=$?; cat /tmp/outdated; grep -q npm.error /tmp/outdated && exit 2; [ $code -le 1 ]'
if ($LASTEXITCODE -ne 0) { Write-Host 'npm outdated FAILED: newer versions were not listed.'; $failed = $true }
Write-Host "  (a newer version is taken by editing the exact line in web/package.json and stack.toml, then 'build\web.ps1 lock')"

Write-Host '== Images: is the digest we hold still what the tag points at?'
$pinned = 0
foreach ($l in Get-Content (Join-Path $root 'stack.toml')) {
  if ($l -match '^line = "(.*)@(sha256:[0-9a-f]+)"$') {
    $tag = $Matches[1]; $held = $Matches[2]
    $pinned++
    # Windows PowerShell 5.1 throws on any stderr text when stderr is redirected under 'Stop'.
    $ErrorActionPreference = 'Continue'
    $out = docker buildx imagetools inspect $tag 2>$null
    $ErrorActionPreference = 'Stop'
    $d = ($out | Where-Object { $_ -match '^Digest:\s*(\S+)' } | Select-Object -First 1)
    $cur = if ($d -match '^Digest:\s*(\S+)') { $Matches[1] } else { '' }
    if (-not $cur) { Write-Host "  ${tag}: could not be looked up"; $failed = $true }
    elseif ($cur -eq $held) { Write-Host "  ${tag}: unchanged" }
    else { Write-Host "  ${tag}: NEWER digest $cur (we hold $held); edit stack.toml and the Dockerfile or script to take it" }
  }
}

if ($pinned -eq 0) { Write-Host 'no pinned image could be read from stack.toml'; $failed = $true }

Write-Host ''
if ($failed) {
  Write-Host 'The refresh did not finish: see the error above. Nothing else was changed.'
  exit 1
}
Write-Host 'Nothing in stack.toml, a manifest or a Dockerfile was changed by this script.'
Write-Host 'Next: run the full check:  .\check.ps1'
exit 0
