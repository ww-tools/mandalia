# Builds the installer inside a container. Needs Docker only; nothing is
# installed on Windows. The result is in dist\.
#   .\build.ps1          lint, test, build the installer
#   .\build.ps1 check    lint only
#   .\build.ps1 test     tests only
param([ValidateSet('all', 'check', 'test')][string]$Mode = 'all')
$repo = $PSScriptRoot -replace '\\', '/'
# A missing program is not an error to PowerShell by itself, and would end in exit code 0.
if (-not (Get-Command docker -ErrorAction SilentlyContinue)) { Write-Host 'docker is not installed or not on the path'; exit 1 }

docker build -q -t mandalia-toolchain "$PSScriptRoot\build"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
docker run --rm -v "${repo}:/src" -v mandalia-build-target:/target -v mandalia-build-cargo:/usr/local/cargo/registry mandalia-toolchain sh /src/build/build.sh $Mode
exit $LASTEXITCODE
