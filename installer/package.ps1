# Builds dist/ (a ready-to-run folder), a portable zip and the installer
# from an existing release build. Used by CI and the release workflow.
#   pwsh installer/package.ps1 -Version 0.1.0
param(
    [Parameter(Mandatory)] [string] $Version
)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')

Remove-Item -Recurse -Force dist, installer/Output -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force dist/wallpapers | Out-Null
Copy-Item target/release/animashund.exe, target/release/animashun.exe, target/release/animashun-ui.exe dist/
Copy-Item LICENSE-MIT, LICENSE-APACHE, README.md dist/
Copy-Item -Recurse wallpapers/samples dist/wallpapers/samples

New-Item -ItemType Directory -Force installer/Output | Out-Null
Compress-Archive -Path dist/* -DestinationPath "installer/Output/animashun-$Version-portable.zip"

$iscc = Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'
if (-not (Test-Path $iscc)) {
    choco install innosetup -y --no-progress | Out-Host
}
if (-not (Test-Path $iscc)) { throw "Inno Setup not found at $iscc" }
& $iscc /Q "/DAppVersion=$Version" "/DDist=..\dist" installer/animashun.iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with $LASTEXITCODE" }
Get-ChildItem installer/Output | Format-Table Name, Length | Out-Host
