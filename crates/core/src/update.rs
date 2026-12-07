//! Проверка обновлений через релизы GitHub, общая для десктопа и Android.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Как часто спрашивать GitHub. У оригинала UPDATE_POLL_INTERVAL_MS — те же 30 минут.
pub const POLL: Duration = Duration::from_secs(30 * 60);

/// До какого времени (секунды Unix) GitHub просил больше не спрашивать (#128).
static RETRY_AT: AtomicU64 = AtomicU64::new(0);

/// Проверка включена в настройках («Проверять обновления»).
pub static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Сведения о приложении для запросов к GitHub Releases.
#[derive(Clone, Copy)]
pub struct AppInfo<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub repository: &'a str,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    /// Страница релиза на GitHub (или ссылка на APK для Android).
    pub page: String,
    /// Бинарник текущей платформы: адрес, размер и SHA-256.
    pub binary: Option<(String, u64, String)>,
}

/// Страница GitHub со всеми изменениями между запущенной версией и новой.
pub fn changes_url(app: AppInfo<'_>, version: &str) -> String {
    format!("{}/compare/v{}...v{version}", app.repository, app.version)
}

/// HTTP-клиент с обязательным для GitHub API заголовком User-Agent.
pub fn http_client(app: AppInfo<'_>) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(format!("{}/{}", app.name, app.version))
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())
}

/// «v1.2.3» / «1.2.3» → (1, 2, 3). Пре-релизы (`/releases/latest` их и так не отдаёт) не нужны.
fn parse_version(s: &str) -> Option<(u32, u32, u32, u32)> {
    let raw = s.trim().trim_start_matches('v');
    let (base, metadata) = raw.split_once('+').unwrap_or((raw, ""));
    let mut parts = base.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() { return None; }
    let revision = if let Some(value) = metadata.strip_prefix("fkc.") { value.parse().ok()? } else { 0 };
    Some((major, minor, patch, revision))
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Отказ из-за лимита запросов: когда спросить снова. Как велит документация GitHub
/// («Exceeding the rate limit»): через `Retry-After` секунд, а при `X-RateLimit-Remaining: 0` —
/// в `X-RateLimit-Reset`, и не раньше чем через минуту. None — отказ по другой причине.
fn retry_at(headers: &reqwest::header::HeaderMap, now: u64) -> Option<u64> {
    let num = |name: &str| headers.get(name)?.to_str().ok()?.trim().parse::<u64>().ok();
    let at = match num("retry-after") {
        Some(secs) => now.saturating_add(secs),
        None if num("x-ratelimit-remaining") == Some(0) => num("x-ratelimit-reset")?,
        None => return None,
    };
    Some(at.max(now + 60))
}

/// «GitHub ограничил запросы до 15:12» — по местному времени.
fn limited(at: u64) -> String {
    let time = chrono::DateTime::from_timestamp(at as i64, 0)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default();
    format!("GitHub ограничил запросы до {time}")
}

/// Когда проверять снова: через полчаса, а после отказа по лимиту — не раньше, чем разрешил GitHub.
pub fn next_check() -> Duration {
    POLL.max(Duration::from_secs(RETRY_AT.load(Ordering::Relaxed).saturating_sub(unix_now())))
}

/// Последний релиз, если он новее запущенной версии.
pub fn check(app: AppInfo<'_>) -> Result<Option<Release>, String> {
    // Пока лимит не сброшен, GitHub всё равно ответит 403: запрос не тратим.
    let at = RETRY_AT.load(Ordering::Relaxed);
    if at > unix_now() {
        return Err(limited(at));
    }
    let api = app.repository.replace("https://github.com/", "https://api.github.com/repos/");
    let resp = http_client(app)?.get(format!("{api}/releases/latest")).send().map_err(|e| crate::config::chain(&e))?;
    // 404 — релизов ещё нет.
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        if let Some(at) = retry_at(resp.headers(), unix_now()) {
            RETRY_AT.store(at, Ordering::Relaxed);
            return Err(format!("{} (HTTP {})", limited(at), resp.status().as_u16()));
        }
        return Err(format!("GitHub: HTTP {}", resp.status()));
    }
    let v: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
    parse_release(app, &v, std::env::consts::OS, std::env::consts::ARCH)
}

fn parse_release(app: AppInfo<'_>, v: &serde_json::Value, os: &str, arch: &str) -> Result<Option<Release>, String> {
    let tag = v.get("tag_name").and_then(|t| t.as_str()).ok_or("в релизе нет версии")?;
    let (Some(latest), Some(current)) = (parse_version(tag), parse_version(app.version)) else {
        return Err(format!("непонятная версия {tag}"));
    };
    if latest <= current {
        return Ok(None);
    }
    let binary_name = match (os, arch) {
        ("windows", "x86_64") => Some(format!("{}.exe", app.name)),
        ("linux", "x86_64" | "aarch64") => Some(format!("{}-linux-{arch}", app.name)),
        _ => None,
    };
    let apk_asset = format!("{}-arm64-v8a.apk", app.name);
    let binary = binary_name.and_then(|name| {
        let asset = v.get("assets")?.as_array()?.iter().find(|a| a.get("name").and_then(|n| n.as_str()).is_some_and(|n| n == name))?;
        let url = asset.get("browser_download_url")?.as_str()?;
        if !url.starts_with(&format!("{}/releases/download/", app.repository)) { return None; }
        let size = asset.get("size")?.as_u64()?;
        let sha = asset.get("digest")?.as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
        if size == 0 || size > 256 * 1024 * 1024 || sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        Some((url.to_string(), size, sha))
    });
    let apk = v
        .get("assets")
        .and_then(|a| a.as_array())
        .filter(|_| cfg!(target_os = "android"))
        .and_then(|assets| assets.iter().find(|a| a.get("name").and_then(|n| n.as_str()) == Some(apk_asset.as_str())))
        .and_then(|a| a.get("browser_download_url")?.as_str());
    Ok(Some(Release {
        version: tag.trim_start_matches('v').to_string(),
        // Страницу откроет браузер системы: адрес из ответа берём, только если это https.
        page: apk
            .or_else(|| v.get("html_url").and_then(|u| u.as_str()))
            .and_then(crate::api::client::browser_url)
            .filter(|url| url.starts_with(&format!("{}/releases/", app.repository)))
            .unwrap_or_else(|| app.repository.to_string()),
        binary,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_only_matching_platform_and_repository_with_checksum() {
        let app = AppInfo {name:"yamusic-rs",version:"1.2.0+fkc.2",repository:"https://github.com/malinnary/F_ckCensor"};
        let asset = |name: &str| serde_json::json!({"name":name,"size":100,"digest":format!("sha256:{}","a".repeat(64)),
            "browser_download_url":format!("{}/releases/download/v1.2.0%2Bfkc.3/{name}",app.repository)});
        let mut release=serde_json::json!({"tag_name":"v1.2.0+fkc.3","html_url":format!("{}/releases/tag/v1.2.0%2Bfkc.3",app.repository),
            "assets":[asset("yamusic-rs.exe"),asset("yamusic-rs-linux-x86_64")]});
        assert!(parse_release(app,&release,"windows","x86_64").unwrap().unwrap().binary.unwrap().0.ends_with(".exe"));
        assert!(parse_release(app,&release,"linux","x86_64").unwrap().unwrap().binary.unwrap().0.ends_with("linux-x86_64"));
        assert!(parse_release(app,&release,"linux","aarch64").unwrap().unwrap().binary.is_none());
        release["assets"][1]["browser_download_url"]=serde_json::json!("https://github.com/other/client/releases/download/v1/file");
        assert!(parse_release(app,&release,"linux","x86_64").unwrap().unwrap().binary.is_none());
        release["assets"][0]["digest"]=serde_json::json!("sha256:broken");
        assert!(parse_release(app,&release,"windows","x86_64").unwrap().unwrap().binary.is_none());
        release["tag_name"]=serde_json::json!("v1.2.0+fkc.2");
        assert!(parse_release(app,&release,"linux","x86_64").unwrap().is_none());
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0, 0)));
        assert_eq!(parse_version("1.10"), Some((1, 10, 0, 0)));
        assert!(parse_version("v0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version("latest"), None);
        assert_eq!(parse_version("1.2.0+fkc.1"), Some((1,2,0,1)));
        assert!(parse_version("1.2.0+fkc.1") > parse_version("v1.2.0"));
        assert!(parse_version("1.2.0+fkc.2") > parse_version("1.2.0+fkc.1"));
        assert!(parse_version("1.2.1") > parse_version("1.2.0+fkc.99"));
        assert_eq!(parse_version("1.2.0+fkc.bad"),None);
    }

    #[test]
    fn fork_changes_keep_the_mod_revision() {
        let app = AppInfo { name:"yamusic-rs", version:"1.2.0+fkc.1", repository:"https://github.com/malinnary/F_ckCensor" };
        assert_eq!(changes_url(app,"1.2.1"),"https://github.com/malinnary/F_ckCensor/compare/v1.2.0+fkc.1...v1.2.1");
    }

    #[test]
    fn rate_limit() {
        let headers = |pairs: &[(&'static str, &str)]| {
            let mut h = reqwest::header::HeaderMap::new();
            for (name, value) in pairs {
                h.insert(*name, value.parse().unwrap());
            }
            h
        };
        assert_eq!(retry_at(&headers(&[("retry-after", "120")]), 1000), Some(1120));
        assert_eq!(retry_at(&headers(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "4600")]), 1000), Some(4600));
        // Сброс по часам GitHub уже прошёл — всё равно ждём минуту.
        assert_eq!(retry_at(&headers(&[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "900")]), 1000), Some(1060));
        // 403 не из-за лимита.
        assert_eq!(retry_at(&headers(&[("x-ratelimit-remaining", "41"), ("x-ratelimit-reset", "4600")]), 1000), None);
        assert_eq!(retry_at(&headers(&[]), 1000), None);
    }
}
