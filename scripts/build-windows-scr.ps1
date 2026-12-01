# Build Drivey.scr, the Windows screensaver.
#
#   powershell -ExecutionPolicy Bypass -File scripts\build-windows-scr.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\build-windows-scr.ps1 -Install
#
# The result is dist\Drivey.scr.  -Install copies it to %SystemRoot%\System32
# (needs an elevated prompt) or, without elevation, to %LOCALAPPDATA%\Drivey
# and tells you how to pick it.  A .scr is just an .exe with another name.
param([switch]$Install)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

cargo build --profile dist -p drivey-scr
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force -Path dist | Out-Null
Copy-Item target\dist\drivey-scr.exe dist\Drivey.scr -Force
Write-Host "built dist\Drivey.scr"

if ($Install) {
    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if ($isAdmin) {
        Copy-Item dist\Drivey.scr (Join-Path $env:SystemRoot "System32\Drivey.scr") -Force
        Write-Host "installed to System32; choose Drivey in Settings > Personalization > Lock screen > Screen saver settings"
    } else {
        $dest = Join-Path $env:LOCALAPPDATA "Drivey"
        New-Item -ItemType Directory -Force -Path $dest | Out-Null
        Copy-Item dist\Drivey.scr $dest -Force
        Write-Host "installed to $dest\Drivey.scr"
        Write-Host "Right-click it and choose Install, or run it with /s to try it."
    }
}
