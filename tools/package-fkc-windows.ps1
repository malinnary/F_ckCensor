param([string]$Binary, [string]$OutDirectory)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Binary) { $Binary = Join-Path $root 'target\fast\yamusic-rs.exe' }
if (-not $OutDirectory) { $OutDirectory = Join-Path $root 'target\fkc-windows-dist' }
$binary = (Resolve-Path -LiteralPath $Binary).Path
$version = [Diagnostics.FileVersionInfo]::GetVersionInfo($binary).ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+\+fkc\.\d+$') { throw 'У exe отсутствует корректная версия F_ckCensor.' }
[IO.Directory]::CreateDirectory($OutDirectory) | Out-Null
$out = (Resolve-Path -LiteralPath $OutDirectory).Path
$destination = Join-Path $out 'yamusic-rs.exe'
if ($binary -ne $destination) { Copy-Item -LiteralPath $binary -Destination $destination -Force }
if ((Get-FileHash -LiteralPath $binary).Hash -ne (Get-FileHash -LiteralPath $destination).Hash) { throw 'Ошибка копирования exe.' }
$zip = Join-Path $out ('yamusic-rs-fkc-' + $version.Replace('+','-') + '-windows-x86_64.zip')
Compress-Archive -LiteralPath @($destination, (Join-Path $root 'FKC-WINDOWS.md'), (Join-Path $root 'LICENSE')) -DestinationPath $zip -Force
@($destination,$zip) | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant(), [IO.Path]::GetFileName($_)
} | Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS-WINDOWS') -Encoding ascii
Write-Output $zip
