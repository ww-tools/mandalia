# Installs, repairs or updates mandalia. Safe to run again at any time.
#   double-click install.cmd, or: powershell -ExecutionPolicy Bypass -File install.ps1
param(
  [string]$Products = (Join-Path $env:USERPROFILE 'mandalia'),
  [int]$Port = 7700,
  [string]$Name = 'mandalia',
  [switch]$Yes,
  [switch]$NoOpen
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Join-Path $env:USERPROFILE ".$Name"
$record = Join-Path $root 'installed.txt'
$envFile = Join-Path $root '.env'
$compose = Join-Path $root 'compose.yaml'
$release = Get-Content (Join-Path $here 'release.json') -Raw | ConvertFrom-Json

function Say($t) { Write-Host $t }
function Stop-Here($t) { Write-Host ''; Write-Host $t -ForegroundColor Red; exit 1 }
# Runs a program without its warnings ending the script. True when it worked.
function Try-Run([scriptblock]$what) {
  $before = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
  & $what 2>&1 | Out-Null
  $ok = $LASTEXITCODE -eq 0
  $ErrorActionPreference = $before
  $ok
}
# Each change is written down before it is made, so that removing mandalia can take it back.
function Note($what) {
  $known = if (Test-Path $record) { @(Get-Content $record) } else { @() }
  if ($known -notcontains $what) { [IO.File]::AppendAllText($record, "$what`r`n") }
}
function Has($command) { [bool](Get-Command $command -ErrorAction SilentlyContinue) }
function Docker-Answers { Try-Run { docker version --format '{{.Server.Version}}' } }
function Read-PathAgain { $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User') }

# ---- Look first, change nothing -------------------------------------------------------------
Say "mandalia $($release.version)"
$os = Get-CimInstance Win32_OperatingSystem
if ([int]$os.BuildNumber -lt 19045) { Stop-Here 'mandalia needs Windows 10 version 22H2 or Windows 11.' }
if ($os.TotalVisibleMemorySize -lt 7500000) { Stop-Here 'mandalia needs a computer with at least 8 GB of memory.' }
$drive = (Get-Item $env:USERPROFILE).PSDrive
$freeGb = [math]::Round($drive.Free / 1GB)
if ($freeGb -lt 15) { Stop-Here "mandalia needs 15 GB of free space on drive $($drive.Name). There is $freeGb GB." }
$again = Test-Path $envFile
# What was chosen before stays as it is.
$old = @{}
if ($again) {
  Get-Content $envFile | ForEach-Object { $k, $v = $_ -split '=', 2; $old[$k] = $v }
  $Products = $old['PRODUCTS'] -replace '/', '\'
  $Port = $old['PORT']
}
if (-not $again -and (Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue)) {
  Stop-Here "Another program already uses port $Port. Close it, or run this again with -Port and another number."
}
$needDocker = -not (Has 'docker')
$needGit = -not (Has 'git')
# The three large parts are downloaded when they do not lie beside this installer.
$missing = @('engine', 'step', 'db' | Where-Object { -not (Test-Path -LiteralPath (Join-Path $here "$_.tar.gz")) })

Say ''
Say 'This will:'
if ($needDocker) {
  Say '  - install Docker Desktop, for you only (free for personal use and small businesses)'
  Say '    Its terms: https://www.docker.com/legal/docker-subscription-service-agreement'
}
if ($needGit) { Say '  - install Git' }
if ($missing) { Say "  - download mandalia (about $($release.gigabytes) GB)" }
Say "  - load mandalia into Docker (about $($release.gigabytes) GB)"
Say "  - keep your products in $Products"
Say "  - add the command '$Name' and a shortcut on your desktop"
if ((Has 'claude') -and $Name -eq 'mandalia') { Say '  - add the mandalia plugin to Claude Code' }
Say 'It changes nothing else, and all of it can be removed again.'
if ($Yes) {
  if ($needDocker) { Stop-Here 'Docker is not installed, and its terms need your own yes. Run this without -Yes.' }
} else {
  $question = if ($needDocker) { 'Do you agree, also to the terms of Docker? (y/n)' } else { 'Go on? (y/n)' }
  if ((Read-Host $question) -notmatch '^[yY]') { Say 'Nothing was changed.'; exit 0 }
}
New-Item -ItemType Directory -Force $root, (Join-Path $root 'bin') | Out-Null
Note "folder $root"

# ---- What is missing ------------------------------------------------------------------------
if ($needDocker) {
  Say 'Downloading Docker Desktop...'
  $exe = Join-Path $env:TEMP 'DockerDesktopInstaller.exe'
  $ProgressPreference = 'SilentlyContinue'
  Invoke-WebRequest 'https://desktop.docker.com/win/main/amd64/Docker%20Desktop%20Installer.exe' -OutFile $exe -UseBasicParsing
  $signature = Get-AuthenticodeSignature $exe
  if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O="?Docker Inc') {
    Remove-Item $exe
    Stop-Here 'The Docker download is not signed by Docker, so it was not run.'
  }
  Say 'Installing Docker Desktop. This takes a few minutes...'
  Note 'program Docker Desktop'
  $p = Start-Process $exe -ArgumentList 'install', '--user', '--quiet', '--accept-license', '--backend=docker-vmm' -Wait -PassThru
  Remove-Item $exe
  if ($p.ExitCode -ne 0) { Stop-Here "Docker Desktop could not be installed (code $($p.ExitCode)). Install it from https://www.docker.com/products/docker-desktop and run this again." }
  Read-PathAgain
}
if ($needGit) {
  if (-not (Has 'winget')) { Stop-Here 'Git is missing. Install it from https://git-scm.com and run this again.' }
  Say 'Installing Git...'
  Note 'program Git'
  if (-not (Try-Run { winget install --id Git.Git -e --source winget --silent --accept-package-agreements --accept-source-agreements })) { Stop-Here 'Git could not be installed. Install it from https://git-scm.com and run this again.' }
  Read-PathAgain
}
if (-not (Docker-Answers)) {
  Say 'Starting Docker...'
  $app = "$env:LOCALAPPDATA\Programs\DockerDesktop\Docker Desktop.exe", "$env:ProgramFiles\Docker\Docker\Docker Desktop.exe" | Where-Object { Test-Path $_ } | Select-Object -First 1
  if ($app) { Start-Process $app }
  for ($i = 0; $i -lt 90 -and -not (Docker-Answers); $i++) { Start-Sleep 2 }
  if (-not (Docker-Answers)) { Stop-Here 'Docker did not start. Restart the computer, open Docker Desktop once, then run this again. It goes on where it stopped.' }
}

# ---- mandalia itself ------------------------------------------------------------------------
# Where this version's parts lie. "latest" would give an older download the parts of a newer version.
$from = [string]$release.releases
if ($from.EndsWith('/releases/latest/download/')) { $from = $from.Substring(0, $from.Length - 'latest/download/'.Length) + "download/v$($release.version)/" }
# A part gets its own name only when it is complete and right, so a later run can rely on it.
function Fetch($part) {
  $file = Join-Path $here "$part.tar.gz"
  Say "Downloading part $part..."
  $ok = $false
  if ($from) {
    # curl.exe by its full name: "curl" alone is something else in PowerShell. It shows the progress.
    $before = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    curl.exe -fL --progress-bar -o "$file.part" "$from$part.tar.gz"
    $ok = $LASTEXITCODE -eq 0
    $ErrorActionPreference = $before
  }
  if (-not $ok) {
    Remove-Item -LiteralPath "$file.part" -ErrorAction SilentlyContinue
    Stop-Here "$part.tar.gz could not be downloaded. Check the internet connection, then run this again."
  }
  if ((Get-FileHash -LiteralPath "$file.part" -Algorithm SHA256).Hash -ne $release."${part}_sha256") {
    Remove-Item -LiteralPath "$file.part"
    Stop-Here "The download of $part.tar.gz is damaged and was removed. Check the internet connection, then run this again."
  }
  Move-Item -LiteralPath "$file.part" -Destination $file -Force
}
foreach ($part in 'engine', 'step', 'db') {
  $file = Join-Path $here "$part.tar.gz"
  if (-not (Test-Path -LiteralPath $file)) { Fetch $part }
  Say "Loading part $part..."
  if ((Get-FileHash $file -Algorithm SHA256).Hash -ne $release."${part}_sha256") { Stop-Here "The file $part.tar.gz is damaged. Get mandalia again." }
  if (-not (Try-Run { docker load -q -i $file })) { Stop-Here 'Docker could not load it. Check that the disk has free space.' }
}
if (-not (Test-Path $Products)) { New-Item -ItemType Directory -Force $Products | Out-Null }

if (-not $old['DB_PASSWORD']) {
  $bytes = New-Object byte[] 24
  [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
  $old['DB_PASSWORD'] = ($bytes | ForEach-Object { $_.ToString('x2') }) -join ''
}
if ($again) {
  Say 'Saving a backup first...'
  if (-not (Try-Run { docker exec "$Name-engine" mandalia backup })) { Say '  mandalia is not running, so there is no new backup.' }
  Copy-Item $envFile "$envFile.before" -Force
  if (Test-Path "$compose.before") { Remove-Item "$compose.before" -Force }
  if (Test-Path $compose) { Copy-Item $compose "$compose.before" -Force }
}
# Where newer versions are looked for. A release that does not say keeps what was there.
$releases = if ($release.releases) { $release.releases } else { $old['RELEASES'] }
Note "docker $Name"
[IO.File]::WriteAllLines($envFile, @(
  "NAME=$Name", "PORT=$Port", "PRODUCTS=$($Products -replace '\\', '/')", "DB_PASSWORD=$($old['DB_PASSWORD'])",
  "ENGINE_IMAGE=$($release.engine)", "STEP_IMAGE=$($release.step)", "DB_IMAGE=$($release.db)", "RELEASES=$releases"))
Copy-Item (Join-Path $here 'compose.yaml') $compose -Force
Copy-Item (Join-Path $here 'uninstall.ps1') $root -Force
$before = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
$said = docker run --rm --label "mandalia.name=$Name" -v /var/run/docker.sock:/var/run/docker.sock -e "MANDALIA_NAME=$Name" $release.engine networks 2>&1 | Out-String
$made = $LASTEXITCODE -eq 0
$ErrorActionPreference = $before
# An update has its networks already, and a new version that cannot run is put back below.
if (-not $made -and -not $again) { Stop-Here "mandalia did not start. $said" }

# Compose takes a variable of the environment before the one in .env, so it gets none of ours.
function Start-All {
  $kept = @{}
  foreach ($n in 'NAME', 'PORT', 'PRODUCTS', 'DB_PASSWORD', 'ENGINE_IMAGE', 'STEP_IMAGE', 'DB_IMAGE', 'RELEASES', 'MANDALIA_FOLDER') {
    if (Test-Path "Env:$n") { $kept[$n] = (Get-Item "Env:$n").Value; Remove-Item "Env:$n" }
  }
  try { Try-Run { docker compose -f $compose --env-file $envFile up -d } | Out-Null }
  finally { foreach ($n in $kept.Keys) { Set-Item "Env:$n" $kept[$n] } }
}
function Answers {
  for ($i = 0; $i -lt 60; $i++) {
    try { Invoke-RestMethod "http://localhost:$Port/health" -TimeoutSec 3 | Out-Null; return $true } catch { Start-Sleep 1 }
  }
  $false
}
Say 'Starting mandalia...'
Start-All
if (-not (Answers)) {
  if ($again) {
    Say 'The new version did not start, so the one before is put back...'
    Copy-Item "$envFile.before" $envFile -Force
    if (Test-Path "$compose.before") { Copy-Item "$compose.before" $compose -Force }
    Start-All
    if (Answers) { Stop-Here 'mandalia runs again as it was before. Nothing was lost.' }
  }
  docker logs --tail 20 "$Name-engine"
  Stop-Here 'mandalia did not start. The lines above say why.'
}

# ---- The command, the shortcut and the plugin -----------------------------------------------
$bin = Join-Path $root 'bin'
Copy-Item (Join-Path $here 'open.ps1') $bin -Force
[IO.File]::WriteAllText((Join-Path $bin "$Name.cmd"), (@(
  '@echo off',
  "if /i `"%~1`"==`"open`" (powershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0open.ps1`" -Name $Name & exit /b)",
  "if /i `"%~1`"==`"uninstall`" (powershell -NoProfile -ExecutionPolicy Bypass -File `"%~dp0..\uninstall.ps1`" -Name $Name & exit /b)",
  "docker exec $Name-engine mandalia %*", '') -join "`r`n"))
# The same for shells that do not read .cmd files, such as the one Claude Code uses.
[IO.File]::WriteAllText((Join-Path $bin $Name), "#!/bin/sh`n[ `"`$1`" = open ] && exec powershell -NoProfile -ExecutionPolicy Bypass -File `"`$(cygpath -w `"`$(dirname `"`$0`")`")/open.ps1`" -Name $Name`nMSYS_NO_PATHCONV=1 exec docker exec $Name-engine mandalia `"`$@`"`n")
$userPath = [string][Environment]::GetEnvironmentVariable('Path', 'User')
if (($userPath -split ';') -notcontains $bin) {
  Note "path $bin"
  [Environment]::SetEnvironmentVariable('Path', ($userPath.TrimEnd(';') + ';' + $bin), 'User')
}
Copy-Item (Join-Path $here 'mandalia.ico') $root -Force
$link = Join-Path ([Environment]::GetFolderPath('Desktop')) "$Name.lnk"
Note "shortcut $link"
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
$s.TargetPath = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
$s.Arguments = "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$bin\open.ps1`" -Name $Name"
$s.WindowStyle = 7
$s.IconLocation = Join-Path $root 'mandalia.ico'
$s.Save()
if ((Has 'claude') -and $Name -eq 'mandalia') {
  $plugin = Join-Path $root 'plugin'
  if (Test-Path $plugin) { Remove-Item $plugin -Recurse -Force }
  Copy-Item (Join-Path $here 'plugin') $plugin -Recurse
  Note 'plugin mandalia'
  Try-Run { claude plugin marketplace add $plugin } | Out-Null
  if (-not (Try-Run { claude plugin install mandalia@mandalia })) { Say 'The Claude Code plugin could not be added. Everything else works.' }
}

Say ''
Say 'mandalia is ready.'
Say "Open it with the shortcut on your desktop, or type this in a new terminal: $Name open"
if (-not $NoOpen) { & (Join-Path $bin 'open.ps1') -Name $Name }
