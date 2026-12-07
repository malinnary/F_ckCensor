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
    Copy-Item -LiteralPath $binary -Destination (Join-Path $stage 'yamusic-rs.exe')
    Copy-Item -LiteralPath (Join-Path $root 'tools\windows\FkcInstaller.Core.ps1'), (Join-Path $root 'tools\windows\Install-F_ckCensor.ps1'), (Join-Path $root 'FKC-WINDOWS.md'), (Join-Path $root 'LICENSE') -Destination $stage
    $manifest = @{file='yamusic-rs.exe';version=$version;architecture='x86_64';sha256=(Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash.ToLowerInvariant()}
    [IO.File]::WriteAllText((Join-Path $stage 'payload.json'), ($manifest | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
    $launcher = '@echo off' + "`r`n" + '"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -STA -ExecutionPolicy Bypass -File "%~dp0Install-F_ckCensor.ps1"' + "`r`n"
    # CMD содержит только ASCII; текст интерфейса лежит в UTF-8 BOM PowerShell.
    [IO.File]::WriteAllText((Join-Path $stage 'Install.cmd'), $launcher.Replace('\"','"'), [Text.Encoding]::ASCII)
    $zip = Join-Path $out ('yamusic-rs-fkc-' + $version.Replace('+','-') + '-windows-x86_64.zip')
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
    Copy-Item -LiteralPath $binary -Destination (Join-Path $out 'yamusic-rs.exe') -Force
    $compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $setup = Join-Path $out 'F_ckCensor-RS-Setup-x64.exe'
    & $compiler /nologo /target:winexe /platform:x64 /codepage:65001 ("/out:$setup") ("/resource:$zip,Payload.zip") ("/win32icon:$root\icons\app.ico") /reference:System.Windows.Forms.dll /reference:System.IO.Compression.dll /reference:System.IO.Compression.FileSystem.dll (Join-Path $PSScriptRoot 'windows\Setup.cs')
    if ($LASTEXITCODE -ne 0) { throw 'Не удалось собрать установщик exe.' }
    $process = Start-Process -FilePath $setup -ArgumentList '--verify' -PassThru -Wait
    if ($process.ExitCode -ne 0) { throw 'Самопроверка установщика exe не прошла.' }
    Get-ChildItem -LiteralPath $out -File | Where-Object Extension -in @('.exe','.zip') | ForEach-Object {
        '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $_.Name
    } | Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS-WINDOWS') -Encoding ascii
    Write-Output $setup
} finally {
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
    if ([IO.Path]::GetFullPath($stage).StartsWith($temp, [StringComparison]::OrdinalIgnoreCase) -and
        [IO.Path]::GetFileName($stage).StartsWith('FkcRS-Package-')) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
