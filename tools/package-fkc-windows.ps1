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
$stage = Join-Path ([IO.Path]::GetTempPath()) ('FkcRS-Package-' + [Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($stage) | Out-Null
try {
    $payload = Join-Path $stage 'payload'
    [IO.Directory]::CreateDirectory($payload) | Out-Null
    Copy-Item -LiteralPath $binary -Destination (Join-Path $payload 'yamusic-rs.exe')
    Copy-Item -LiteralPath (Join-Path $root 'tools\windows\FkcInstaller.Core.ps1'), (Join-Path $root 'tools\windows\Install-F_ckCensor.ps1'), (Join-Path $root 'FKC-WINDOWS.md'), (Join-Path $root 'LICENSE') -Destination $payload
    $manifest = @{file='yamusic-rs.exe';version=$version;architecture='x86_64';sha256=(Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash.ToLowerInvariant()}
    [IO.File]::WriteAllText((Join-Path $payload 'payload.json'), ($manifest | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
    $zip = Join-Path $out ('yamusic-rs-fkc-' + $version.Replace('+','-') + '-windows-x86_64.zip')
    $embedded = Join-Path $stage 'embedded.zip'
    Compress-Archive -Path (Join-Path $payload '*') -DestinationPath $embedded -Force
    Copy-Item -LiteralPath $binary -Destination (Join-Path $out 'yamusic-rs.exe') -Force
    $compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $setup = Join-Path $out 'F_ckCensor-RS-Setup-x64.exe'
    & $compiler /nologo /target:winexe /platform:x64 /codepage:65001 ("/out:$setup") ("/resource:$embedded,Payload.zip") ("/win32icon:$root\icons\app.ico") /reference:System.Drawing.dll /reference:System.Windows.Forms.dll /reference:System.IO.Compression.dll /reference:System.IO.Compression.FileSystem.dll (Join-Path $PSScriptRoot 'windows\Setup.cs')
    if ($LASTEXITCODE -ne 0) { throw 'Не удалось собрать установщик exe.' }
    $process = Start-Process -FilePath $setup -ArgumentList '--verify' -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw 'Самопроверка установщика exe не прошла.' }
    Compress-Archive -LiteralPath @($setup, (Join-Path $root 'FKC-WINDOWS.md'), (Join-Path $root 'LICENSE')) -DestinationPath $zip -Force
    Get-ChildItem -LiteralPath $out -File | Where-Object Extension -in @('.exe','.zip') | ForEach-Object {
        '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $_.Name
    } | Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS-WINDOWS') -Encoding ascii
    Write-Output $setup
} finally {
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
    if ([IO.Path]::GetFullPath($stage).StartsWith($temp, [StringComparison]::OrdinalIgnoreCase) -and
        [IO.Path]::GetFileName($stage).StartsWith('FkcRS-Package-')) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
