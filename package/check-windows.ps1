# Installs, updates and removes sozle with the setup file, as build.yml does on a fresh Windows.
param([string]$setup)
$ErrorActionPreference = 'Stop'
$dir = "$env:LOCALAPPDATA\Programs\sozle"
$link = "$([Environment]::GetFolderPath('Programs'))\s$([char]0xf6)zle.lnk"
$apps = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\sozle'
function Check($what, $ok) { if (-not $ok) { throw "not so: $what" }; "ok: $what" }

foreach ($time in 'first', 'second') {
    Start-Process $setup '/S' -Wait
    Check "$time setup: program" (Test-Path "$dir\sozle.exe")
    Check "$time setup: start menu and list of apps" ((Test-Path $link) -and (Test-Path $apps))
    Check "$time setup: nothing left over" (-not (Test-Path "$dir\sozle.new"))
    Check "$time setup: it starts" ((& "$dir\sozle.exe" version | Out-String).Trim() -match '^\d+\.\d+\.\d+$')
}
Start-Process "$dir\uninstall.exe" '/S' -Wait
for ($i = 0; $i -lt 50 -and (Test-Path $dir); $i++) { Start-Sleep -Milliseconds 200 } # it goes on as a copy of itself
Check 'removed' (-not ((Test-Path $dir) -or (Test-Path $link) -or (Test-Path $apps)))
Check 'the user keeps the texts' (Test-Path "$env:LOCALAPPDATA\sozle")
