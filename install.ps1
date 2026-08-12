$ErrorActionPreference = "Stop"
$Repository = if ($env:PROVESPEC_REPOSITORY) { $env:PROVESPEC_REPOSITORY } else { "Sebuliba-Adrian/provespec" }
$Version = if ($env:PROVESPEC_VERSION) { $env:PROVESPEC_VERSION } else { "latest" }
$InstallDir = if ($env:PROVESPEC_INSTALL_DIR) { $env:PROVESPEC_INSTALL_DIR } else { "$env:LOCALAPPDATA\ProveSpec\bin" }
$Asset = "provespec-x86_64-pc-windows-msvc.zip"
$Url = if ($Version -eq "latest") {
  "https://github.com/$Repository/releases/latest/download/$Asset"
} else {
  "https://github.com/$Repository/releases/download/$Version/$Asset"
}
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("provespec-" + [System.Guid]::NewGuid())
New-Item -ItemType Directory -Path $TempDir | Out-Null
try {
  $Archive = Join-Path $TempDir $Asset
  Invoke-WebRequest -Uri $Url -OutFile $Archive
  Expand-Archive -Path $Archive -DestinationPath $TempDir
  New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
  Copy-Item (Join-Path $TempDir "provespec.exe") (Join-Path $InstallDir "provespec.exe") -Force
  Write-Host "Installed provespec to $InstallDir\provespec.exe"
  Write-Host "Add $InstallDir to PATH, then run: provespec doctor"
} finally {
  Remove-Item -Recurse -Force $TempDir
}
