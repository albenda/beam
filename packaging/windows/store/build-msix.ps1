# Builds the package for the Microsoft Store: dist\Beam-Windows-Store.msix. Microsoft signs it
# when it is published there, so Windows shows no warning to people who install it.
# The four values come from the Store account, under "View app identity details". Without them
# you get a package for trying out, which must be signed with a certificate of your own.
param(
  [string]$Name = "Beam.Test",
  [string]$Publisher = "CN=Beam Test",
  [string]$PublisherTitle = "Beam Test",
  [string]$Title = "Beam"
)
$ErrorActionPreference = "Stop"
$Root = Resolve-Path "$PSScriptRoot\..\..\.."
$Stage = "$Root\dist\msix"
$Version = (Select-String -Path "$Root\engine\Cargo.toml" -Pattern '^version = "(.*)"').Matches[0].Groups[1].Value
$Kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
  Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty DirectoryName

Remove-Item $Stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $Stage | Out-Null
Copy-Item "$Root\target\release\beam-engine.exe", "$Root\LICENSE", "$Root\THIRD_PARTY_NOTICES.md" $Stage
Copy-Item "$Root\ui", "$Root\assets", "$PSScriptRoot\images" $Stage -Recurse
$Values = @{ NAME = $Name; PUBLISHER = $Publisher; PUBLISHER_TITLE = $PublisherTitle; TITLE = $Title; VERSION = $Version }
$Manifest = Get-Content "$PSScriptRoot\AppxManifest.xml" -Raw
foreach ($Key in $Values.Keys) { $Manifest = $Manifest.Replace("@$Key@", [Security.SecurityElement]::Escape($Values[$Key])) }
[IO.File]::WriteAllText("$Stage\AppxManifest.xml", $Manifest)

& "$Kit\makepri.exe" createconfig /cf "$Root\dist\priconfig.xml" /dq en-US /o | Out-Null
# One package with all the picture sizes in it, not one more for every size.
$Config = [xml](Get-Content "$Root\dist\priconfig.xml" -Raw)
$Config.resources.RemoveChild($Config.resources.SelectSingleNode("packaging")) | Out-Null
$Config.Save("$Root\dist\priconfig.xml")
& "$Kit\makepri.exe" new /pr $Stage /cf "$Root\dist\priconfig.xml" /mn "$Stage\AppxManifest.xml" /of "$Stage\resources.pri" /o | Out-Null
if ($LASTEXITCODE) { throw "makepri failed" }
& "$Kit\makeappx.exe" pack /d $Stage /p "$Root\dist\Beam-Windows-Store.msix" /o
if ($LASTEXITCODE) { throw "makeappx failed" }
