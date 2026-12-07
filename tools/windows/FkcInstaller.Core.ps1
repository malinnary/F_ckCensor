Set-StrictMode -Version 2

function Assert-FkcClientClosed {
    try { $mutex = [Threading.Mutex]::OpenExisting('Local\yamusic_rs_single_instance') }
    catch [Threading.WaitHandleCannotBeOpenedException] { return }
    $mutex.Dispose()
    throw 'Закройте Яндекс Музыку RS, включая значок в трее, и повторите установку.'
}

function Assert-RsExecutable([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { throw "Файл не найден: $Path" }
    if ((Get-Item -LiteralPath $Path).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw 'Выберите обычный файл RS, а не символическую ссылку.'
    }
    $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($Path)
    if ($info.InternalName -notin @('yamusic-rs', 'yamusic-rs.exe')) {
        throw 'Это не исполняемый файл Яндекс Музыки RS. Официальное приложение не поддерживается.'
    }
    return $info
}

function Get-FkcPayload([string]$Directory) {
    $manifest = Get-Content -LiteralPath (Join-Path $Directory 'payload.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($manifest.file -ne 'yamusic-rs.exe' -or $manifest.sha256 -notmatch '^[a-fA-F0-9]{64}$' -or
        $manifest.version -notmatch '^\d+\.\d+\.\d+\+fkc\.\d+$') { throw 'Некорректный манифест установщика.' }
    $binary = [IO.Path]::GetFullPath((Join-Path $Directory 'yamusic-rs.exe'))
    if ((Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash -ne $manifest.sha256) {
        throw 'Контрольная сумма приложения не совпала. Скачайте установщик заново.'
    }
    $info = Assert-RsExecutable $binary
    if ($info.ProductVersion -ne $manifest.version) { throw 'Версия приложения не соответствует манифесту.' }
    [pscustomobject]@{ Binary = $binary; Version = $manifest.version; Sha256 = $manifest.sha256 }
}

function Copy-FkcAtomic([string]$Source, [string]$Target, [string]$ExpectedHash) {
    $parent = Split-Path -Parent $Target
    [IO.Directory]::CreateDirectory($parent) | Out-Null
    $stage = Join-Path $parent ('.fkc-stage-' + [Guid]::NewGuid().ToString('N') + '.exe')
    try {
        [IO.File]::Copy($Source, $stage, $false)
        if ((Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash -ne $ExpectedHash) { throw 'Ошибка проверки скопированного файла.' }
        if (Test-Path -LiteralPath $Target) { [IO.File]::Replace($stage, $Target, [NullString]::Value) }
        else { [IO.File]::Move($stage, $Target) }
    } finally { if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Force } }
}

function Install-FkcBinary {
    param([string]$PayloadDirectory, [string]$TargetPath, [switch]$Replace)
    Assert-FkcClientClosed
    $payload = Get-FkcPayload $PayloadDirectory
    $target = [IO.Path]::GetFullPath($TargetPath)
    if ($target -eq $payload.Binary) { throw 'Выберите папку вне распакованного установщика.' }
    if (Test-Path -LiteralPath $target) {
        $existing = Assert-RsExecutable $target
        if (-not $Replace -and $existing.ProductVersion -notmatch '\+fkc\.\d+$') {
            throw 'В папке уже есть обычный клиент RS. Используйте «Заменить файл RS», чтобы сохранить резервную копию.'
        }
    }
    elseif ($Replace) { throw 'Выбранный файл RS больше не существует.' }
    $backup = $target + '.before-fkc.exe'
    $checksum = $backup + '.sha256'
    if ($Replace) {
        # Первая копия никогда не перезаписывается при последующих обновлениях.
        if ((Test-Path -LiteralPath $backup) -or (Test-Path -LiteralPath $checksum)) {
            if (-not (Test-Path -LiteralPath $backup) -or -not (Test-Path -LiteralPath $checksum)) { throw 'Неполная резервная копия. Сохраните её вручную перед повторной установкой.' }
            $saved = (Get-Content -LiteralPath $checksum -Raw).Trim()
            if ((Get-FileHash -LiteralPath $backup -Algorithm SHA256).Hash -ne $saved) { throw 'Резервная копия повреждена; установка остановлена.' }
        } else {
            $hash = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash
            [IO.File]::Copy($target, $backup, $false)
            [IO.File]::WriteAllText($checksum, $hash)
            if ((Get-FileHash -LiteralPath $backup -Algorithm SHA256).Hash -ne $hash) { throw 'Не удалось проверить резервную копию.' }
        }
    }
    Copy-FkcAtomic $payload.Binary $target $payload.Sha256
    return $target
}

function Restore-FkcBinary([string]$TargetPath) {
    Assert-FkcClientClosed
    $target = [IO.Path]::GetFullPath($TargetPath)
    $null = Assert-RsExecutable $target
    $backup = $target + '.before-fkc.exe'
    $null = Assert-RsExecutable $backup
    $hash = (Get-Content -LiteralPath ($backup + '.sha256') -Raw).Trim()
    if ($hash -notmatch '^[a-fA-F0-9]{64}$' -or (Get-FileHash -LiteralPath $backup -Algorithm SHA256).Hash -ne $hash) {
        throw 'Контрольная сумма резервной копии не совпала. Восстановление остановлено.'
    }
    Copy-FkcAtomic $backup $target $hash
    return $target
}

function New-FkcShortcut([string]$TargetPath) {
    $programs = [Environment]::GetFolderPath('Programs')
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut((Join-Path $programs 'Яндекс Музыка RS — F_ckCensor.lnk'))
    $shortcut.TargetPath = $TargetPath
    $shortcut.WorkingDirectory = Split-Path -Parent $TargetPath
    $shortcut.IconLocation = $TargetPath + ',0'
    $shortcut.Save()
}

function Find-FkcClients {
    $candidates = @()
    $command = Get-Command yamusic-rs.exe -ErrorAction SilentlyContinue
    if ($command) { $candidates += $command.Source }
    foreach ($folder in @([Environment]::GetFolderPath('Desktop'), (Join-Path $env:USERPROFILE 'Downloads'),
        (Join-Path $env:LOCALAPPDATA 'Programs\YamusicRS-F_ckCensor'), (Join-Path $env:LOCALAPPDATA 'Programs\yamusic-rs'))) {
        if (Test-Path -LiteralPath $folder) { $candidates += @(Get-ChildItem -LiteralPath $folder -Filter '*yamusic-rs*.exe' -File -ErrorAction SilentlyContinue | ForEach-Object FullName) }
    }
    foreach ($candidate in ($candidates | Select-Object -Unique)) {
        try { $null = Assert-RsExecutable $candidate; $candidate } catch { }
    }
}
