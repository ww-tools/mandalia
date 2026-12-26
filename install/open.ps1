# Opens mandalia in the browser, starting Docker first if it is not running.
param([string]$Name = 'mandalia')
function Docker-Answers { docker version --format '{{.Server.Version}}' 2>$null | Out-Null; $LASTEXITCODE -eq 0 }
if (-not (Docker-Answers)) {
  $app = "$env:LOCALAPPDATA\Programs\DockerDesktop\Docker Desktop.exe", "$env:ProgramFiles\Docker\Docker\Docker Desktop.exe" | Where-Object { Test-Path $_ } | Select-Object -First 1
  if ($app) { Start-Process $app }
  for ($i = 0; $i -lt 90 -and -not (Docker-Answers); $i++) { Start-Sleep 2 }
}
for ($i = 0; $i -lt 60; $i++) {
  $link = docker exec "$Name-engine" mandalia open 2>$null
  if ($link -like 'http://localhost:*') { Start-Process $link; exit 0 }
  Start-Sleep 1
}
(New-Object -ComObject WScript.Shell).Popup('mandalia did not start. See whether Docker Desktop is running, then try again.', 0, 'mandalia', 48) | Out-Null
exit 1
