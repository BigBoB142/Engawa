$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$asset = 'mpv-x86_64-20261111-git-bcde6b93cc.7z'
$sha256 = 'f259b5fd4b5c395617c948a4fadcdf55bba1c5282fb7c13e88626b3f71072baf'
$tools = Join-Path $root '.release-tools'
$destination = Join-Path $root 'desktop/src-tauri/resources/mpv'
New-Item -ItemType Directory -Force $tools,$destination | Out-Null
$archive = Join-Path $tools $asset
if (!(Test-Path -LiteralPath $archive)) {
  curl.exe -fLsS --retry 2 -o $archive "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261111/$asset"
  if ($LASTEXITCODE -ne 0) { throw 'MPV download failed' }
}
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $sha256) { throw 'MPV archive SHA-256 mismatch' }
tar.exe -xf $archive -C $destination mpv.exe d3dcompiler_43.dll
if ($LASTEXITCODE -ne 0) { throw 'MPV extraction failed' }
Write-Output "MPV ready: $destination"
