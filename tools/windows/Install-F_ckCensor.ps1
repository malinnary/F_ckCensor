param([ValidateSet('Install','Replace','Restore','Verify','Find')][string]$Mode = 'Verify', [string]$TargetPath, [switch]$CreateShortcut)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
. "$PSScriptRoot\FkcInstaller.Core.ps1"
try {
    switch ($Mode) {
        'Verify' { (Get-FkcPayload $PSScriptRoot).Version }
        'Find' { Find-FkcClients }
        'Restore' { Restore-FkcBinary $TargetPath }
        default {
            if (-not $TargetPath) { throw 'Укажите -TargetPath.' }
            $installed = Install-FkcBinary -PayloadDirectory $PSScriptRoot -TargetPath $TargetPath -Replace:($Mode -eq 'Replace')
            if ($CreateShortcut) { New-FkcShortcut $installed }
            $installed
        }
    }
    exit 0
} catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
