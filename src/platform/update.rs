//! Обновление готовой сборки Windows/Linux из релизов нашего Rust-клиента.
use yamusic_core::update::{http_client, AppInfo, Release};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const AFTER_UPDATE: &str = "--after-update";
pub const REPOSITORY: &str = "https://github.com/malinnary/F_ckCensor";
pub const APP: AppInfo<'static> = AppInfo {
    name: env!("CARGO_PKG_NAME"), version: env!("CARGO_PKG_VERSION"), repository: REPOSITORY,
};
fn old_path(exe: &Path) -> PathBuf {
    if cfg!(windows) { exe.with_extension("old.exe") }
    else { exe.with_file_name(format!("{}.fkc-old", exe.file_name().unwrap_or_default().to_string_lossy())) }
}
fn new_path(exe: &Path) -> PathBuf {
    exe.with_file_name(format!(".{}.fkc-new-{}{}", exe.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id(), if cfg!(windows) { ".exe" } else { "" }))
}
pub fn pending() -> bool {
    std::env::current_exe().is_ok_and(|exe| old_path(&exe).exists())
}
fn probe(exe: &Path, version: &str) -> Result<(), String> {
    let mut child = Command::new(exe).arg("--version").stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("проверка новой сборки: {e}"))?;
    for _ in 0..150 {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            let output = child.wait_with_output().map_err(|e| e.to_string())?;
            if output.status.success() && String::from_utf8_lossy(&output.stdout).split_whitespace().last() == Some(version) { return Ok(()); }
            return Err("новая сборка не запускается или имеет другую версию; рабочий файл сохранён".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill(); let _ = child.wait();
    Err("новая сборка не ответила за 15 секунд; рабочий файл сохранён".into())
}
fn apply_bytes(exe: &Path, bytes: &[u8], sha: &str, check: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let got: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if got != sha { return Err("контрольная сумма не совпала".into()); }
    let old = old_path(exe);
    if old.exists() { return Err("сохранена предыдущая версия; завершите прошлое обновление перед новым".into()); }
    let new = new_path(exe);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&new)
        .map_err(|e| format!("нет доступа к папке приложения: {e}"))?;
    let result = (|| {
        file.write_all(bytes).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
        drop(file);
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(exe).map_err(|e| e.to_string())?.permissions().mode() & 0o777;
            std::fs::set_permissions(&new, std::fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
        }
        check(&new)?;
        #[cfg(unix)]
        std::fs::hard_link(exe, &old).map_err(|e| format!("не удалось сохранить прежнюю версию: {e}"))?;
        #[cfg(not(unix))]
        std::fs::rename(exe, &old).map_err(|e| format!("не удалось сохранить прежнюю версию: {e}"))?;
        if let Err(error) = std::fs::rename(&new, exe) {
            #[cfg(unix)] {
                let _ = std::fs::remove_file(&old);
                return Err(format!("замена: {error}; рабочий файл сохранён"));
            }
            #[cfg(not(unix))] {
            if let Err(restore) = std::fs::rename(&old, exe) {
                return Err(format!("замена: {error}; прежняя версия сохранена в {}: {restore}", old.display()));
            }
            return Err(format!("замена: {error}; прежняя версия восстановлена"));
            }
        }
        Ok(())
    })();
    if result.is_err() { let _ = std::fs::remove_file(&new); }
    result
}
fn restore(exe: &Path) -> Result<(), String> {
    let old = old_path(exe);
    if !old.exists() { return Err("нет сохранённой предыдущей версии".into()); }
    let failed = new_path(exe);
    if failed.exists() { return Err("временный файл занят; прежняя версия сохранена".into()); }
    std::fs::rename(exe, &failed).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(&old, exe) {
        let _ = std::fs::rename(&failed, exe);
        return Err(e.to_string());
    }
    let _ = std::fs::remove_file(failed);
    Ok(())
}
pub fn install(r: &Release) -> Result<PathBuf, String> {
    let (url, size, sha) = r.binary.as_ref().ok_or("в релизе нет сборки для этой платформы")?;
    if !url.starts_with(&format!("{REPOSITORY}/releases/download/")) || *size == 0 || *size > 256 * 1024 * 1024 {
        return Err("неверный источник или размер обновления".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = http_client(APP)?.get(url).timeout(Duration::from_secs(600)).send()
        .and_then(|r| r.error_for_status()).and_then(|r| r.bytes()).map_err(|e| format!("загрузка: {e}"))?;
    if bytes.len() as u64 != *size { return Err("файл скачался не целиком".into()); }
    apply_bytes(&exe, &bytes, sha, |new| probe(new, &r.version))?;
    Ok(exe)
}
pub fn relaunch(exe: &Path) -> Result<(), String> {
    if let Err(error) = Command::new(exe).arg(AFTER_UPDATE).spawn() {
        restore(exe)?;
        return Err(format!("новая версия не запустилась: {error}; прежняя восстановлена"));
    }
    Ok(())
}
pub fn rollback_current() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    restore(&exe)?;
    Command::new(exe).arg(AFTER_UPDATE).spawn().map(|_| ()).map_err(|e| e.to_string())
}
/// Вызывается после успешного старта интерфейса новой сборки.
pub fn cleanup() {
    let Ok(exe) = std::env::current_exe() else { return };
    let old = old_path(&exe);
    std::thread::spawn(move || {
        for _ in 0..10 {
            if std::fs::remove_file(&old).is_ok() || !old.exists() { return; }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sha(bytes: &[u8]) -> String { Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect() }
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("fkc-update-test-{}-{id}",std::process::id()));
            std::fs::create_dir(&dir).unwrap(); Self(dir)
        }
        fn exe(&self) -> PathBuf { let path = self.0.join("client.exe"); std::fs::write(&path,b"old working binary").unwrap(); path }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            assert!(self.0.starts_with(std::env::temp_dir()) && self.0.file_name().unwrap().to_string_lossy().starts_with("fkc-update-test-"));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[test] fn failed_hash_or_probe_preserves_working_file() {
        let f=Fixture::new(); let exe=f.exe();
        assert!(apply_bytes(&exe,b"new","wrong", |_| Ok(())).is_err());
        assert!(apply_bytes(&exe,b"new",&sha(b"new"), |_| Err("loader failed".into())).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(),b"old working binary");
        assert!(!old_path(&exe).exists()); assert!(!new_path(&exe).exists());
    }
    #[test] fn update_keeps_backup_until_success_and_can_roll_back() {
        let f=Fixture::new(); let exe=f.exe();
        apply_bytes(&exe,b"new",&sha(b"new"), |_| Ok(())).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(),b"new");
        assert_eq!(std::fs::read(old_path(&exe)).unwrap(),b"old working binary");
        assert!(apply_bytes(&exe,b"another",&sha(b"another"), |_| Ok(())).is_err());
        restore(&exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(),b"old working binary"); assert!(!old_path(&exe).exists());
    }
    #[cfg(unix)]
    #[test] fn replacement_preserves_execute_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let f=Fixture::new(); let exe=f.exe();
        std::fs::set_permissions(&exe,std::fs::Permissions::from_mode(0o751)).unwrap();
        apply_bytes(&exe,b"new",&sha(b"new"), |_| Ok(())).unwrap();
        assert_eq!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o777,0o751);
    }
    #[cfg(windows)]
    #[test] fn locked_target_is_not_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        let f=Fixture::new(); let exe=f.exe();
        let locked=std::fs::OpenOptions::new().read(true).share_mode(0).open(&exe).unwrap();
        assert!(apply_bytes(&exe,b"new",&sha(b"new"), |_| Ok(())).is_err());
        drop(locked);
        assert_eq!(std::fs::read(&exe).unwrap(),b"old working binary");
        assert!(!new_path(&exe).exists());
    }
    #[cfg(unix)]
    #[test] fn actual_probe_accepts_expected_version() {
        use std::os::unix::fs::PermissionsExt;
        let f=Fixture::new(); let exe=f.exe();
        std::fs::set_permissions(&exe,std::fs::Permissions::from_mode(0o755)).unwrap();
        let bytes=b"#!/bin/sh\nprintf 'RS 1.2.0+fkc.99\\n'\n";
        apply_bytes(&exe,bytes,&sha(bytes), |new| probe(new,"1.2.0+fkc.99")).unwrap();
        assert!(old_path(&exe).exists());
        assert!(exe.exists());
    }
    #[test] fn cleanup_removes_backup_in_new_process() {
        const CHILD: &str = "FKC_UPDATE_CLEANUP_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let exe=std::env::current_exe().unwrap();
            cleanup();
            for _ in 0..100 {
                if !old_path(&exe).exists() { assert!(exe.exists()); return; }
                std::thread::sleep(Duration::from_millis(20));
            }
            panic!("previous binary was not removed");
        }
        let f=Fixture::new(); let helper=f.0.join("cleanup-helper.exe");
        std::fs::copy(std::env::current_exe().unwrap(),&helper).unwrap();
        std::fs::write(old_path(&helper),b"previous version").unwrap();
        let status=Command::new(&helper).args(["--exact","platform::update::tests::cleanup_removes_backup_in_new_process"])
            .env(CHILD,"1").status().unwrap();
        assert!(status.success()); assert!(!old_path(&helper).exists()); assert!(helper.exists());
    }
}
