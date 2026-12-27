#Requires -Version 5.1
$ErrorActionPreference = "Stop"

$RepoDir = Split-Path -Parent $PSScriptRoot
$InstallDir = Join-Path $env:LOCALAPPDATA "Beam"
$CargoToml = Join-Path $RepoDir "Cargo.toml"
$PrebuiltExe = Join-Path $RepoDir "beam-engine.exe"

Write-Host "==> Preparing Beam for Windows..." -ForegroundColor Cyan

if (Test-Path $PrebuiltExe) {
    $ExeSource = $PrebuiltExe
} elseif (Test-Path $CargoToml) {
    Write-Host "==> Building beam-engine.exe (cargo build --release)..." -ForegroundColor Cyan
    Push-Location $RepoDir
    try {
        cargo build --release -p beam-engine
    } finally {
        Pop-Location
    }
    $ExeSource = Join-Path $RepoDir "target\release\beam-engine.exe"
} else {
    throw "Could not find Cargo.toml or prebuilt beam-engine.exe."
}

Write-Host "==> Installing files to $InstallDir..." -ForegroundColor Cyan
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Get-Process beam-engine -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
Copy-Item -Force $ExeSource (Join-Path $InstallDir "beam-engine.exe")

foreach ($folder in @("ui", "assets")) {
    $dest = Join-Path $InstallDir $folder
    if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
    Copy-Item -Recurse -Force (Join-Path $RepoDir $folder) $dest
}

$WshShell = New-Object -ComObject WScript.Shell
$StartMenuShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Beam.lnk"
$DesktopShortcut = Join-Path ([Environment]::GetFolderPath("Desktop")) "Beam.lnk"
$TargetExe = Join-Path $InstallDir "beam-engine.exe"
$IconPath = Join-Path $InstallDir "assets\beam.ico"

foreach ($lnkPath in @($StartMenuShortcut, $DesktopShortcut)) {
    $Shortcut = $WshShell.CreateShortcut($lnkPath)
    $Shortcut.TargetPath = $TargetExe
    $Shortcut.Arguments = "--open-window"
    $Shortcut.WorkingDirectory = $InstallDir
    $Shortcut.IconLocation = $IconPath
    $Shortcut.Description = "Send files to nearby computers and phones"
    $Shortcut.Save()
}

Write-Host ""
Write-Host "Beam installed successfully!" -ForegroundColor Green
Write-Host "  • Start Menu & Desktop shortcuts created."
Write-Host "  • When Windows Firewall asks, allow Beam on private networks."
