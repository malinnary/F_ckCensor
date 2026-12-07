# Яндекс Музыка RS — F_ckCensor для Windows

Готовая модифицированная сборка [Rust-клиента Яндекс Музыки RS](https://github.com/SpolzerMod/yamusic-rs).
Windows 10/11 x64.

## Запуск

1. [Скачайте `yamusic-rs.exe`](https://github.com/malinnary/F_ckCensor/releases/latest/download/yamusic-rs.exe).
2. Положите файл в постоянную папку и запустите.

Можно скачать ZIP из того же релиза: внутри находится этот же exe, инструкция и лицензия.
Собственные базы, их переключатели и приоритет доступны в настройках клиента.

## Обновление и возврат к оригиналу

Если RS уже есть, закройте его, включая значок в трее, и замените прежний exe готовой сборкой.
Клиент также проверяет обновления этого форка: скачивает новый exe, сверяет SHA-256 и предлагает перезапуск.
В папках без права записи файл заменяется вручную.

Чтобы вернуться к обычному клиенту, закройте модификацию и скачайте
[оригинальный `yamusic-rs.exe`](https://github.com/SpolzerMod/yamusic-rs/releases/latest/download/yamusic-rs.exe).
Обе сборки используют `%APPDATA%\yamusic-rs`: вход и настройки сохраняются.
Одновременно может работать только один клиент. Скачанная музыка остаётся на месте.

У приложения пока нет цифровой подписи издателя. Контрольные суммы файлов опубликованы в релизе.

## Сборка

В PowerShell с установленным Rust и инструментами сборки MSVC:

```powershell
$env:CARGO_PROFILE_FAST_PANIC = 'unwind'
cargo tests --locked
cargo clippy --locked --workspace --all-targets --profile fast -- -D warnings
cargo fast --locked
powershell -NoProfile -File tools/package-fkc-windows.ps1
```

Сборка и проверки Windows выполняются также в GitHub Actions.
