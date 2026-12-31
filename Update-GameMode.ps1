# Обновление gamemode.exe только через PowerShell 7.7.1 (pwsh.exe), без .bat и консоли.
$ErrorActionPreference = 'Stop'

$scriptPath = Join-Path $PSScriptRoot 'Update-GameMode.ps1'
$exe = Join-Path $PSScriptRoot 'gamemode.exe'
$built = Join-Path $PSScriptRoot 'target\release\gamemode.exe'
if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Start-Process -FilePath 'pwsh.exe' `
        -ArgumentList '-NoLogo','-NoProfile','-ExecutionPolicy','Bypass','-File',"`"$scriptPath`"" `
        -Verb RunAs -WindowStyle Hidden
    return
}

Get-Process -Name gamemode -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 800
Copy-Item -LiteralPath $built -Destination $exe -Force
# gamemode.exe — GUI-подсистема, консоль не создаётся; STARTUPINFO Hidden не нужен.
Start-Process -FilePath $exe -ArgumentList '--watch'
'GameMode updated and restarted (elevated, silent).'
