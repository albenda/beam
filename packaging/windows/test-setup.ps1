# Goes through the installer with the keyboard, in English and in Hebrew, and keeps a picture of each step.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$Folder = New-Item -ItemType Directory -Force dist\screens
$Setup = (Resolve-Path dist\Beam-Windows-Setup.exe).Path
$Exe = "$env:LOCALAPPDATA\Programs\Beam\beam-engine.exe"

function Save-Screen($Name) {
  $Size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $Image = New-Object System.Drawing.Bitmap $Size.Width, $Size.Height
  [System.Drawing.Graphics]::FromImage($Image).CopyFromScreen(0, 0, 0, 0, $Image.Size)
  $Image.Save("$Folder\$Name.png")
}
function Stop-Beam { Get-Process beam-engine -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 1 }

foreach ($Language in "english", "hebrew") {
  Stop-Beam
  if (Test-Path "$env:LOCALAPPDATA\Programs\Beam\unins000.exe") {
    Start-Process "$env:LOCALAPPDATA\Programs\Beam\unins000.exe" -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES" -Wait
    foreach ($i in 1..20) { if (Test-Path $Exe) { Start-Sleep 1 } }
  }
  if (Test-Path $Exe) { throw "Uninstalling left Beam behind" }
  Start-Process $Setup -ArgumentList "/LANG=$Language"
  foreach ($i in 1..30) {
    $Window = Get-Process | Where-Object { $_.ProcessName -like "Beam-Windows-Setup*" -and $_.MainWindowTitle } | Select-Object -First 1
    if ($Window) { break }
    Start-Sleep 1
  }
  if (-not $Window) { Save-Screen "$Language-failure"; throw "The installer did not open" }
  $Shell = New-Object -ComObject WScript.Shell
  $Shell.AppActivate($Window.Id) | Out-Null
  Start-Sleep 2
  Save-Screen "$Language-1-install"
  # One key is the whole installation.
  $Shell.SendKeys("{ENTER}")
  Start-Sleep -Milliseconds 400
  Save-Screen "$Language-2-working"
  foreach ($i in 1..60) { if (Test-Path $Exe) { break }; Start-Sleep 1 }
  Start-Sleep 5
  Save-Screen "$Language-3-ready"
  if (-not (Test-Path $Exe)) { throw "Beam was not installed" }
  if (-not (Test-Path ([Environment]::GetFolderPath("Desktop") + "\Beam.lnk"))) { throw "No icon on the desktop" }
  $Shell.AppActivate($Window.Id) | Out-Null
  $Shell.SendKeys("{ENTER}")
  foreach ($i in 1..20) { if (Get-Process beam-engine -ErrorAction SilentlyContinue) { break }; Start-Sleep 1 }
  if (-not (Get-Process beam-engine -ErrorAction SilentlyContinue)) { Save-Screen "$Language-failure"; throw "Beam did not open when the installation ended" }
}
Stop-Beam
