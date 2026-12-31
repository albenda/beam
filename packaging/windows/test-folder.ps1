# Chooses the folder for received files the way a person does, with a picture of the dialog.
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$Folder = New-Item -ItemType Directory -Force dist\screens
$Exe = (Resolve-Path dist\Beam-Windows-Portable.exe).Path
Get-Process beam* -ErrorAction SilentlyContinue | Stop-Process -Force
Remove-Item "$env:APPDATA\Beam\session.json" -ErrorAction SilentlyContinue
Start-Process $Exe -ArgumentList "--headless"
foreach ($i in 1..20) { if (Test-Path "$env:APPDATA\Beam\session.json") { break }; Start-Sleep 1 }
$Session = Get-Content "$env:APPDATA\Beam\session.json" | ConvertFrom-Json

$Ask = {
  param($Port, $Cookie)
  $Answer = Invoke-WebRequest "http://127.0.0.1:$Port/api/action" -Method Post -Headers @{ Cookie = $Cookie } `
    -ContentType "application/json" -Body '{"action":"choose_folder"}' -UseBasicParsing -TimeoutSec 60
  $Answer.Content
}
function Get-Me { (Invoke-WebRequest "http://127.0.0.1:$($Session.port)/api/state" -Headers @{ Cookie = $Session.cookie } -UseBasicParsing).Content | ConvertFrom-Json | Select-Object -ExpandProperty me }
$Shell = New-Object -ComObject WScript.Shell
# With a Hebrew name, which the dialog has to give back whole.
$Mine = (New-Item -ItemType Directory -Force "$env:USERPROFILE\Beam תיקייה").FullName

function Set-Folder($Path) {
  $Body = [Text.Encoding]::UTF8.GetBytes((@{ action = "set_settings"; save_dir = $Path } | ConvertTo-Json))
  Invoke-WebRequest "http://127.0.0.1:$($Session.port)/api/action" -Method Post -Headers @{ Cookie = $Session.cookie } -ContentType "application/json" -Body $Body -UseBasicParsing | Out-Null
}
Set-Folder $Mine

foreach ($Key in "{ESC}", "{ENTER}") {
  $Job = Start-Job $Ask -ArgumentList $Session.port, $Session.cookie
  Start-Sleep 8
  $Size = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $Image = New-Object System.Drawing.Bitmap $Size.Width, $Size.Height
  [System.Drawing.Graphics]::FromImage($Image).CopyFromScreen(0, 0, 0, 0, $Image.Size)
  $Image.Save("$Folder\folder-$($Key.Trim('{}').ToLower()).png")
  $Shell.SendKeys($Key)
  $Answer = Receive-Job (Wait-Job $Job -Timeout 30)
  Write-Output "$Key $Answer"
  if ($Key -eq "{ESC}" -and $Answer -notmatch "cancelled") { throw "Leaving the dialog changed something: $Answer" }
  if ($Key -eq "{ENTER}" -and $Answer -notmatch '"ok":true' ) { throw "The folder was not chosen: $Answer" }
  if ((Get-Me).download_dir -ne $Mine) { throw "Files go to $((Get-Me).download_dir), not to $Mine" }
}
Set-Folder ""
if ((Get-Me).own_folder) { throw "Going back to Downloads failed" }
Write-Output "Files go to $((Get-Me).download_dir)"
Get-Process beam* -ErrorAction SilentlyContinue | Stop-Process -Force
