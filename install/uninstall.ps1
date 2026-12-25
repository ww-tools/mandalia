# Removes mandalia: everything it added, and nothing else. Your products folder always stays.
param([string]$Name = 'mandalia', [switch]$Yes)
$root = Join-Path $env:USERPROFILE ".$Name"
$record = Join-Path $root 'installed.txt'
if (-not (Test-Path $record)) { Write-Host 'mandalia is not installed here.'; exit 0 }
$notes = @(Get-Content $record)
$products = @(Get-Content (Join-Path $root '.env') -ErrorAction SilentlyContinue | Where-Object { $_ -like 'PRODUCTS=*' }) -replace '^PRODUCTS=', ''

Write-Host 'This removes mandalia, its tickets, and the data saved inside your products.'
Write-Host "Your products folder stays: $products"
if (-not $Yes -and (Read-Host 'Remove mandalia? (y/n)') -notmatch '^[yY]') { Write-Host 'Nothing was removed.'; exit 0 }

$backup = docker exec "$Name-engine" mandalia backup --json 2>$null | Out-String
if ($backup -match '"file": "([^"]+)"') {
  $file = $Matches[1]
  docker cp "${Name}-engine:/data/backups/$file" (Join-Path ([Environment]::GetFolderPath('MyDocuments')) $file) 2>$null | Out-Null
  Write-Host "A last backup is in your Documents folder: $file"
} elseif (-not $Yes -and (Read-Host 'No last backup could be made. Remove mandalia all the same? (y/n)') -notmatch '^[yY]') { Write-Host 'Nothing was removed.'; exit 0 }

if ($notes -contains "docker $Name") {
  # Only what carries this installation's own label.
  $mine = "label=mandalia.name=$Name"
  docker ps -aq --filter $mine | ForEach-Object { docker rm -f $_ | Out-Null }
  docker network ls -q --filter $mine | ForEach-Object { docker network rm $_ | Out-Null }
  docker volume ls -q --filter $mine | ForEach-Object { docker volume rm $_ | Out-Null }
  # Claude Code, its sign-in and the package cache, by name.
  foreach ($v in 'programs', 'claude', 'cache') { docker volume rm "$Name-$v" 2>$null | Out-Null }
}
if ($notes -contains 'plugin mandalia') {
  claude plugin uninstall mandalia@mandalia 2>$null | Out-Null
  claude plugin marketplace remove mandalia 2>$null | Out-Null
}
foreach ($n in $notes) {
  $kind, $what = $n -split ' ', 2
  switch ($kind) {
    'shortcut' { Remove-Item $what -ErrorAction SilentlyContinue }
    'path' {
      $rest = [Environment]::GetEnvironmentVariable('Path', 'User') -split ';' | Where-Object { $_ -and $_ -ne $what }
      [Environment]::SetEnvironmentVariable('Path', ($rest -join ';'), 'User')
    }
    'program' { Write-Host "$what was installed for mandalia and is still there, in case you use it. You can remove it under Settings, Apps." }
  }
}
Remove-Item $root -Recurse -Force
Write-Host 'mandalia is gone. Its Claude sign-in was deleted from this computer; to end it at Claude too, look under https://claude.ai/settings.'
