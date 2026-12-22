# .\check.ps1 [-Fast]: the same as ./check, for a PowerShell prompt.
param([switch]$Fast)
$mode = if ($Fast) { 'fast' } else { 'full' }
$src = $PSScriptRoot -replace '\\', '/'
docker build -q -t mandalia-toolchain "$PSScriptRoot\build" | Out-Null
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$vols = @('-e', 'MANDALIA_RELEASE', '-e', 'MANDALIA_TODAY', '-e', 'MANDALIA_ADVISORY_MAX_AGE', '-v', "${src}:/src", '-v', 'mandalia-build-target:/target', '-v', 'mandalia-build-cargo:/usr/local/cargo/registry', '-v', 'mandalia-advisory-db:/advisory-db')
docker run --rm --network bridge @vols mandalia-toolchain sh /src/build/check.sh fetch
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
docker run --rm --network none @vols mandalia-toolchain sh /src/build/check.sh $mode
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
if ($mode -eq 'full') {
  # Known vulnerabilities in the interface's packages (ADR 0006 section 6); needs the network.
  & "$PSScriptRoot\build\web.ps1" audit
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  docker run --rm --network bridge @vols -v /var/run/docker.sock:/var/run/docker.sock mandalia-toolchain sh /src/build/check.sh e2e
}
exit $LASTEXITCODE
