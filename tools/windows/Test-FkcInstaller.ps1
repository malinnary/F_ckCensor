$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\FkcInstaller.Core.ps1"
$scratch = Join-Path ([IO.Path]::GetTempPath()) ('FkcRS-Test-' + [Guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($scratch) | Out-Null
$compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$passed = 0
function Assert-Test([bool]$Condition, [string]$Name) {
    if (-not $Condition) { throw "FAILED: $Name" }
    $script:passed++
    Write-Output "PASS: $Name"
}
function Expect-Failure([scriptblock]$Action, [string]$Name) {
    $threw = $false
    try { & $Action | Out-Null } catch { $threw = $true }
    Assert-Test $threw $Name
}
function New-Fixture([string]$Name) {
    $directory = Join-Path $scratch $Name
    $payload = Join-Path $directory 'payload'
    $target = Join-Path $directory 'client\yamusic-rs.exe'
    [IO.Directory]::CreateDirectory($payload) | Out-Null
    [IO.Directory]::CreateDirectory((Split-Path -Parent $target)) | Out-Null
    Copy-Item -LiteralPath $oldExe -Destination $target
    Copy-Item -LiteralPath $newExe -Destination (Join-Path $payload 'yamusic-rs.exe')
    $manifest = @{file='yamusic-rs.exe';version='1.2.0+fkc.2';sha256=(Get-FileHash $newExe).Hash}
    $manifest | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $payload 'payload.json') -Encoding UTF8
    [pscustomobject]@{Directory=$directory;Payload=$payload;Target=$target}
}
try {
    foreach ($item in @(@('old','1.2.0'),@('new','1.2.0+fkc.2'))) {
        $folder = Join-Path $scratch $item[0]
        [IO.Directory]::CreateDirectory($folder) | Out-Null
        $code = 'using System.Reflection; [assembly: AssemblyVersion("1.2.0.0")] [assembly: AssemblyInformationalVersion("' + $item[1] + '")] [assembly: AssemblyProduct("Yandex Music RS")] class Fixture { static void Main() {} }'
        $source = Join-Path $folder 'Fixture.cs'
        [IO.File]::WriteAllText($source,$code)
        & $compiler /nologo /target:exe ("/out:$folder\yamusic-rs.exe") $source
        if ($LASTEXITCODE -ne 0) { throw 'Fixture compilation failed' }
    }
    $oldExe = Join-Path $scratch 'old\yamusic-rs.exe'
    $newExe = Join-Path $scratch 'new\yamusic-rs.exe'
    $oldHash = (Get-FileHash $oldExe).Hash
    $newHash = (Get-FileHash $newExe).Hash
    $f = New-Fixture 'replace with spaces'
    $profile = Join-Path $f.Directory 'profile.json'
    [IO.File]::WriteAllText($profile,'preserve user settings')
    $null = Install-FkcBinary $f.Payload $f.Target -Replace
    Assert-Test ((Get-FileHash $f.Target).Hash -eq $newHash) 'replacement uses verified payload'
    Assert-Test ((Get-FileHash ($f.Target + '.before-fkc.exe')).Hash -eq $oldHash) 'original binary backed up'
    $null = Install-FkcBinary $f.Payload $f.Target -Replace
    Assert-Test ((Get-FileHash ($f.Target + '.before-fkc.exe')).Hash -eq $oldHash) 'update preserves first backup'
    $null = Restore-FkcBinary $f.Target
    Assert-Test ((Get-FileHash $f.Target).Hash -eq $oldHash) 'restore returns original binary'
    Assert-Test ([IO.File]::ReadAllText($profile) -eq 'preserve user settings') 'profile preserved'
    $side = Join-Path $f.Directory 'separate installation\yamusic-rs.exe'
    $null = Install-FkcBinary $f.Payload $side
    Assert-Test ((Get-FileHash $side).Hash -eq $newHash -and (Get-FileHash $f.Target).Hash -eq $oldHash) 'side-by-side keeps original'
    Expect-Failure { Install-FkcBinary $f.Payload $f.Target } 'clean install never overwrites ordinary client'
    Assert-Test ((Get-FileHash $f.Target).Hash -eq $oldHash) 'ordinary client preserved without explicit replace'
    $f = New-Fixture 'tampered payload'
    [IO.File]::AppendAllText((Join-Path $f.Payload 'yamusic-rs.exe'),'tampered')
    Expect-Failure { Install-FkcBinary $f.Payload $f.Target -Replace } 'tampered payload refused'
    Assert-Test ((Get-FileHash $f.Target).Hash -eq $oldHash -and -not (Test-Path ($f.Target + '.before-fkc.exe'))) 'hash failure leaves target untouched'
    $f = New-Fixture 'unknown application'
    [IO.File]::WriteAllText($f.Target,'unrelated application')
    Expect-Failure { Install-FkcBinary $f.Payload $f.Target -Replace } 'unrelated application refused'
    Assert-Test ([IO.File]::ReadAllText($f.Target) -eq 'unrelated application') 'unrelated file preserved'
    $f = New-Fixture 'tampered backup'
    $null = Install-FkcBinary $f.Payload $f.Target -Replace
    [IO.File]::AppendAllText(($f.Target + '.before-fkc.exe'),'tampered')
    Expect-Failure { Restore-FkcBinary $f.Target } 'tampered backup refused'
    Assert-Test ((Get-FileHash $f.Target).Hash -eq $newHash) 'failed restore preserves installed binary'
    $f = New-Fixture 'running client'
    $mutex = New-Object Threading.Mutex($false,'Local\yamusic_rs_single_instance')
    try { Expect-Failure { Install-FkcBinary $f.Payload $f.Target -Replace } 'running client refused' }
    finally { $mutex.Dispose() }
    Assert-Test ((Get-FileHash $f.Target).Hash -eq $oldHash) 'running client remains unchanged'
    $f = New-Fixture 'read only'
    [IO.File]::SetAttributes($f.Target,[IO.FileAttributes]::ReadOnly)
    try { Expect-Failure { Install-FkcBinary $f.Payload $f.Target -Replace } 'read-only target fails safely' }
    finally { [IO.File]::SetAttributes($f.Target,[IO.FileAttributes]::Normal) }
    Assert-Test ((Get-FileHash $f.Target).Hash -eq $oldHash) 'failed replacement preserves original'
    Write-Output "$passed installer assertions passed"
} finally {
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
    if ([IO.Path]::GetFullPath($scratch).StartsWith($temp,[StringComparison]::OrdinalIgnoreCase) -and
        [IO.Path]::GetFileName($scratch).StartsWith('FkcRS-Test-')) { Remove-Item -LiteralPath $scratch -Recurse -Force }
}
