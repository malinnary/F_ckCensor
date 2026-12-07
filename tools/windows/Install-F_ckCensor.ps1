param([ValidateSet('Gui','Install','Replace','Restore','Verify')][string]$Mode = 'Gui', [string]$TargetPath)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\FkcInstaller.Core.ps1"
try {
    if ($Mode -eq 'Verify') { $payload = Get-FkcPayload $PSScriptRoot; $payload.Version; exit 0 }
    if ($Mode -eq 'Restore') { Restore-FkcBinary $TargetPath; exit 0 }
    if ($Mode -in @('Install','Replace')) {
        if (-not $TargetPath) { throw 'Укажите -TargetPath.' }
        Install-FkcBinary -PayloadDirectory $PSScriptRoot -TargetPath $TargetPath -Replace:($Mode -eq 'Replace')
        exit 0
    }
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    [Windows.Forms.Application]::EnableVisualStyles()
    $payload = Get-FkcPayload $PSScriptRoot
    $form = New-Object Windows.Forms.Form
    $form.Text = 'F_ckCensor для Яндекс Музыки RS'
    $form.ClientSize = New-Object Drawing.Size(620,330)
    $form.StartPosition = 'CenterScreen'
    $form.FormBorderStyle = 'FixedDialog'
    $form.MaximizeBox = $false
    $form.Font = New-Object Drawing.Font('Segoe UI',10)
    $label = New-Object Windows.Forms.Label
    $label.Location = New-Object Drawing.Point(22,18)
    $label.Size = New-Object Drawing.Size(576,72)
    $label.Text = "Яндекс Музыка RS — F_ckCensor $($payload.Version)`r`nЗакройте клиент, включая значок в трее.`r`nВход и настройки сохраняются. Официальное приложение не поддерживается."
    $form.Controls.Add($label)
    $path = New-Object Windows.Forms.TextBox
    $path.Location = New-Object Drawing.Point(22,100)
    $path.Size = New-Object Drawing.Size(576,28)
    $path.ReadOnly = $true
    $found = @(Find-FkcClients)
    if ($found.Count -gt 0) { $path.Text = $found[0] }
    else { $path.Text = 'Файл RS можно выбрать кнопкой «Заменить».' }
    $form.Controls.Add($path)
    $status = New-Object Windows.Forms.Label
    $status.Location = New-Object Drawing.Point(22,224)
    $status.Size = New-Object Drawing.Size(576,90)
    $status.Text = 'При замене первая резервная копия остаётся рядом с exe. Кнопка «Восстановить» возвращает этот файл. Для папки Program Files могут потребоваться права администратора.'
    $form.Controls.Add($status)
    $install = New-Object Windows.Forms.Button
    $install.Text = 'Установить рядом'
    $install.Location = New-Object Drawing.Point(22,160)
    $install.Size = New-Object Drawing.Size(180,42)
    $replace = New-Object Windows.Forms.Button
    $replace.Text = 'Заменить файл RS…'
    $replace.Location = New-Object Drawing.Point(218,160)
    $replace.Size = New-Object Drawing.Size(184,42)
    $restore = New-Object Windows.Forms.Button
    $restore.Text = 'Восстановить…'
    $restore.Location = New-Object Drawing.Point(418,160)
    $restore.Size = New-Object Drawing.Size(180,42)
    $form.Controls.AddRange(@($install,$replace,$restore))
    $install.Add_Click({
        try {
            $target = Join-Path $env:LOCALAPPDATA 'Programs\YamusicRS-F_ckCensor\yamusic-rs.exe'
            $installed = Install-FkcBinary -PayloadDirectory $PSScriptRoot -TargetPath $target
            New-FkcShortcut $installed
            $path.Text = $installed
            $status.Text = 'Установлено. Приложение доступно в меню «Пуск». Обычный клиент сохранён.'
        } catch { [Windows.Forms.MessageBox]::Show($_.Exception.Message,'Установка остановлена') | Out-Null }
    })
    $choose = {
        param([bool]$Restore)
        $dialog = New-Object Windows.Forms.OpenFileDialog
        $dialog.Filter = 'Яндекс Музыка RS (*.exe)|*.exe'
        $dialog.Title = 'Выберите исполняемый файл Яндекс Музыки RS'
        if (Test-Path -LiteralPath $path.Text -PathType Leaf) { $dialog.FileName = $path.Text }
        try {
            if ($dialog.ShowDialog($form) -ne 'OK') { return }
            $target = $dialog.FileName
            $action = if ($Restore) { 'Вернуть файл из первой резервной копии?' } else { 'Заменить выбранный файл сборкой F_ckCensor? Первая резервная копия будет сохранена.' }
            if ([Windows.Forms.MessageBox]::Show($action + "`r`n" + $target,'Подтверждение','YesNo','Question') -ne 'Yes') { return }
            if ($Restore) { $null = Restore-FkcBinary $target }
            else { $null = Install-FkcBinary -PayloadDirectory $PSScriptRoot -TargetPath $target -Replace }
            $path.Text = $target
            $status.Text = if ($Restore) { 'Предыдущий файл восстановлен. Вход и настройки сохранены.' } else { 'Готово. Запускайте RS прежним ярлыком. Резервная копия сохранена рядом с exe.' }
        } catch { [Windows.Forms.MessageBox]::Show($_.Exception.Message,'Операция остановлена') | Out-Null }
        finally { $dialog.Dispose() }
    }
    $replace.Add_Click({ & $choose $false })
    $restore.Add_Click({ & $choose $true })
    [Windows.Forms.Application]::Run($form)
} catch {
    if ($Mode -eq 'Gui') {
        Add-Type -AssemblyName System.Windows.Forms
        [Windows.Forms.MessageBox]::Show($_.Exception.Message,'F_ckCensor — ошибка') | Out-Null
    } else { Write-Error $_.Exception.Message }
    exit 1
}
