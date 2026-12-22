# The interface's build, in a container. Node never runs on the host.
#   .\build\web.ps1 lock | fetch | check | audit | run <cmd...> | browser [args] | pull-browsers | serve [port]
# Same stages as build/web.sh; see it for what each does.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path -replace '\\', '/'
# node:26-trixie-slim (Node 26 LTS on Debian 13), v26.15.1 when pinned
$image = 'node@sha256:a74d637856659a6f5bb7e8e815a0c9c0be1901711ae0d0279c1e8a53e8d0c27e'
$playwright = 'mcr.microsoft.com/playwright@sha256:6e51ecafc37cbc4a35e851b5610767561f89e7f0de7d2e91032b74a24f854199'
$nm = 'mandalia-web-node-modules'
$cache = 'mandalia-web-npm-cache'
$stage = if ($args.Count -gt 0) { $args[0] } else { 'check' }
$rest = if ($args.Count -gt 1) { $args[1..($args.Count - 1)] } else { @() }

function Invoke-Web([string]$net, [string[]]$cmd) {
  docker run --rm --network $net -e CI=1 -e TZ=UTC `
    -v "${root}/web:/src/web" -v "${nm}:/src/web/node_modules" -v "${cache}:/root/.npm" `
    -v "${root}/crates/api/golden:/src/crates/api/golden:ro" `
    -w /src/web $image @cmd
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

switch ($stage) {
  'lock'  { Invoke-Web 'bridge' @('npm', 'install', '--package-lock-only', '--ignore-scripts', '--no-audit', '--no-fund') }
  'fetch' { Invoke-Web 'bridge' @('npm', 'ci', '--ignore-scripts', '--no-audit', '--no-fund') }
  'check' { Invoke-Web 'none' @('npm', 'run', 'check') }
  'audit' {
    # Same as `web.sh audit`: accepted ids from stack.toml, npm audit with the network on.
    $today = if ($env:MANDALIA_TODAY) { $env:MANDALIA_TODAY } else { (Get-Date).ToUniversalTime().ToString('yyyy-MM-dd') }
    # Windows PowerShell 5.1 throws on any stderr text when stderr is redirected under 'Stop'
    # (cargo prints warnings there), so the redirect is made under 'Continue'.
    $ErrorActionPreference = 'Continue'
    $accepted = @(docker run --rm --network none -v "${root}:/src" -v mandalia-build-target:/target -v mandalia-build-cargo:/usr/local/cargo/registry mandalia-toolchain cargo run -q --offline -p xtask -- stack --accepted --today $today)
    $acceptedCode = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($acceptedCode -ne 0) { Write-Host 'audit: the accepted advisories could not be read from stack.toml'; exit 1 }
    # Only ids of the form the audit tools expect are passed on (second lock on the door).
    $accepted = @($accepted | ForEach-Object { "$_".Trim() } | Where-Object { $_ -match '^(RUSTSEC-\d{4}-\d{4,}|GHSA-[0-9a-z]{4}-[0-9a-z]{4}-[0-9a-z]{4}|\d+)$' })
    $json = docker run --rm --network bridge -e CI=1 -e TZ=UTC -v "${root}/web:/src/web" -w /src/web $image sh -c 'npm audit --package-lock-only --json || true'
    $json | docker run --rm -i --network none -v "${root}/build:/src/build" -w /src/build $image node audit.mjs @accepted
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  }
  'run'   { if ($rest.Count -gt 0 -and $rest[0] -eq '--') { $rest = $rest[1..($rest.Count - 1)] }; Invoke-Web 'none' $rest }
  'pull-browsers' { docker pull $playwright; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE } }
  'browser' {
    Invoke-Web 'none' @('npm', 'run', 'build')
    # A browser that crashes would dump gigabytes onto the disk; a limit of 1 stops the dump.
    docker run --rm --network none --ipc=host --ulimit core=1 -e CI=1 -e TZ=UTC -e MANDALIA_BROWSER_WORKERS -v "${root}/web:/src/web" -v "${nm}:/src/web/node_modules" -w /src/web $playwright npx playwright test -c browser/playwright.config.ts @rest
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  }
  'serve' {
    $port = if ($rest.Count -gt 0) { $rest[0] } else { '5180' }
    docker run --rm --network bridge -e CI=1 -e TZ=UTC -e PORT=$port -p "${port}:${port}" `
      -v "${root}/web:/src/web" -v "${nm}:/src/web/node_modules" -w /src/web $image node scripts/serve-mock.mjs
  }
  default { Write-Error 'usage: build\web.ps1 lock | fetch | check | audit | run <cmd> | browser [args] | pull-browsers | serve [port]'; exit 2 }
}
