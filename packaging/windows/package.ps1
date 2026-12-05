# Builds the Windows installer with Inno Setup. The release workflow makes the zip itself.
#
# Usage: pwsh packaging/windows/package.ps1 -Tag v0.1.2 -ReleaseDir target\x86_64-pc-windows-msvc\release -OutDir dist
# Needs Inno Setup's iscc.exe on the PATH (the release job installs it).
param(
  [Parameter(Mandatory = $true)][string]$Tag,
  [Parameter(Mandatory = $true)][string]$ReleaseDir,
  [Parameter(Mandatory = $true)][string]$OutDir
)
$ErrorActionPreference = 'Stop'
$Version = $Tag.TrimStart('v')
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
# iscc resolves relative paths against the .iss file's folder, so hand it absolute ones.
$OutDir = (Resolve-Path $OutDir).Path
$stage = Join-Path ([System.IO.Path]::GetTempPath()) "kubecortex-installer-stage"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $stage | Out-Null
Copy-Item (Join-Path $ReleaseDir 'kubecortex.exe'), (Join-Path $ReleaseDir 'kubecortex-mcp-bridge.exe') $stage
Copy-Item (Join-Path $PSScriptRoot 'kubecortex.ico') $stage
Copy-Item (Join-Path $root 'LICENSE-*') $stage
Copy-Item (Join-Path $root 'LICENSING.md') $stage
Copy-Item (Join-Path $root 'NOTICE') (Join-Path $stage 'NOTICE.txt')
Copy-Item (Join-Path $root 'crates\kubecortex-app\assets\fonts\OFL.txt') (Join-Path $stage 'FONTS-OFL.txt')

& iscc.exe "/DAppVersion=$Version" "/DTag=$Tag" "/DSourceDir=$stage" "/O$OutDir" (Join-Path $PSScriptRoot 'kubecortex.iss')
if ($LASTEXITCODE -ne 0) { throw "iscc failed with exit code $LASTEXITCODE" }
Remove-Item -Recurse -Force $stage
Get-ChildItem (Join-Path $OutDir '*-setup.exe') | ForEach-Object { Write-Output "package: wrote $($_.FullName)" }
