//! Каталоги F_ckCensor: отдельный HTTP-клиент без токена Яндекса.
//! Наша база имеет приоритет; недоступные записи возвращаются только при точном ID.

use crate::api::Res;
use reqwest::blocking::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

mod catalog;
pub(crate) mod lookup;
mod sources;
pub mod local_likes;
pub mod bridge;
pub use catalog::lyrics;
pub use catalog::{album_value, artist_releases, artist_value, patch_track, search_values};
pub use sources::{change_source, revision, source_rows};

pub fn is_virtual(sid: &str) -> bool {
    catalog::virtual_id(sid)
}
pub fn is_unavailable(sid:&str)->bool {catalog::unavailable(sid)}
pub fn id_conflict(sid:&str)->bool {catalog::blocked("track",sid)}
pub fn album_conflict(id:&str)->bool {catalog::blocked("album",id)}

pub fn source_name(sid: &str) -> String {
    replacement(sid).map(|r| r.source).unwrap_or_default()
}

/// Проверяет страницы настоящим API без окна. Авторизация остаётся внутри клиента.
pub fn inspect(kind: &str, sid: &str) -> Res<String> {
    let token = crate::config::Config::load()
        .token
        .ok_or("В клиенте нет сохранённой авторизации")?;
    let api = crate::api::Api::new(&token);
    match kind {
        "album" => {
            let (a, tracks) = api.album(sid)?;
            Ok(format!(
                "{}: {} треков, {} с заменой; первые: {}",
                a.title,
                tracks.len(),
                tracks
                    .iter()
                    .filter(|t| replacement(&t.id).is_some())
                    .count(),
                tracks
                    .iter()
                    .take(5)
                    .map(|t| format!("{} — {}", t.id, t.title))
                    .collect::<Vec<_>>()
                    .join("; ")
            ))
        }
        "artist" => {
            let a = api.artist_full(sid)?;
            Ok(format!(
                "{}: {} популярных треков, {} студийных альбомов, {} альбомов",
                a.name,
                a.popular.len(),
                a.studio.len(),
                a.albums.len()
            ))
        }
        "lyrics" => {
            let l = api.lyrics(sid)?;
            Ok(format!(
                "Текст {sid}: {} синхронных строк, {} обычных",
                l.synced.len(),
                l.text.len()
            ))
        }
        "track" => {
            let tracks = api.tracks(&[sid.to_owned()])?;
            Ok(tracks
                .iter()
                .map(|t| format!("{} — {} · {}", t.artists, t.title, source_name(&t.id)))
                .collect::<Vec<_>>()
                .join("; "))
        }
        _ => Err("Нужен тип album, artist, lyrics или track".into()),
    }
}

const LIMIT: u64 = 16 * 1024 * 1024;
const SOURCES: &[&str] = &[
    "https://raw.githubusercontent.com/malinnary/FkCData/refs/heads/community/list_v2.json",
    "https://raw.githubusercontent.com/fcensor-data/FkCensorData/refs/heads/main/list_v2.json",
    "https://raw.githubusercontent.com/S4YN3X/FkCensorData/refs/heads/main/list_v2.json",
];
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Replacement {
    pub url: String,
    pub duration_ms: Option<u64>,
    /// Глобальное исправление названия разрешено только для нашей одобренной базы.
    pub title: Option<String>,
    #[serde(default)]
    pub source: String,
}
type Catalog = BTreeMap<String, Replacement>;
static CATALOG: OnceLock<RwLock<Catalog>> = OnceLock::new();
static HTTP: OnceLock<Client> = OnceLock::new();

fn http() -> &'static Client {
    HTTP.get_or_init(|| {
        Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("yamusic-rs-fkc/1")
            .build()
            .expect("catalog HTTP client")
    })
}

pub fn safe_audio_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https"
        || url.host_str() != Some("raw.githubusercontent.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    let segments: Vec<_> = url.path().trim_start_matches('/').split('/').collect();
    if segments.len() < 5 {
        return false;
    }
    // Пользовательские репозитории тоже допустимы. Хост фиксирован: никакого
    // обращения к локальной сети и никакой передачи авторизации Яндекса.
    segments.iter().all(|s| {
        !s.is_empty()
            && *s != ".."
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    }) && segments
        .iter()
        .position(|s| *s == "tracks")
        .is_some_and(|i| i >= 3 && i + 2 == segments.len())
}

fn id(v: &Value) -> Option<String> {
    let s = v
        .as_str()
        .map(String::from)
        .or_else(|| v.as_u64().map(|n| n.to_string()))?;
    (!s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit())).then_some(s)
}

fn entry(
    out: &mut Catalog,
    sid: &str,
    value: &Value,
    template: &str,
    metadata: Option<&Value>,
    own: bool,
) {
    if id(&Value::String(sid.into())).is_none() {
        return;
    }
    let raw = value.get("url").unwrap_or(value);
    let Some(raw) = raw
        .as_str()
        .map(String::from)
        .or_else(|| raw.as_u64().map(|n| n.to_string()))
    else {
        return;
    };
    let mut url = if raw.contains("://") {
        raw
    } else {
        template.replace("%%", &raw)
    };
    if url.starts_with("raw.githubusercontent.com/") {
        url = format!("https://{url}");
    }
    if let Some(version) = value
        .get("v")
        .and_then(|v| {
            v.as_str()
                .map(String::from)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .filter(|v| {
            v.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
    {
        url.push_str(if url.contains('?') { "&v=" } else { "?v=" });
        url.push_str(&version);
    }
    if !safe_audio_url(&url) {
        return;
    }
    let title = own
        .then(|| {
            metadata
                .and_then(|m| m.get("title"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty() && s.chars().count() <= 300)
                .map(String::from)
        })
        .flatten();
    out.entry(sid.into()).or_insert(Replacement {
        url,
        duration_ms: value
            .get("durationMs")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0 && *n <= 10_800_000),
        title,
        source: String::new(),
    });
}

fn parse(data: &Value, own: bool) -> Res<Catalog> {
    let sources = data
        .get("sources")
        .and_then(Value::as_array)
        .ok_or("нет sources в каталоге")?;
    let mut out = Catalog::new();
    for source in sources {
        let metadata = source.get("tracks");
        // Как в FkCensorData: последнее хранилище перекрывает предыдущие.
        if let Some(storages) = source.get("tracksStorages").and_then(Value::as_array) {
            for storage in storages.iter().rev() {
                let template = storage
                    .get("urlTemplate")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if let Some(tracks) = storage.get("tracks").and_then(Value::as_object) {
                    for (sid, value) in tracks {
                        entry(
                            &mut out,
                            sid,
                            value,
                            template,
                            metadata.and_then(|m| m.get(sid)),
                            own,
                        );
                    }
                }
                if let Some(tracks) = storage.get("trackIds").and_then(Value::as_array) {
                    for value in tracks {
                        if let Some(sid) = id(value.get("id").unwrap_or(value)) {
                            let mut item = value.clone();
                            if let Some(obj) = item.as_object_mut() {
                                obj.insert("url".into(), Value::String(sid.clone()));
                            }
                            entry(
                                &mut out,
                                &sid,
                                &item,
                                template,
                                metadata.and_then(|m| m.get(&sid)),
                                own,
                            );
                        }
                    }
                }
            }
        }
    }
    if out.is_empty() {
        return Err("каталог не содержит допустимых замен".into());
    }
    Ok(out)
}

pub fn init() {
    sources::init();
}

pub fn replacement(sid: &str) -> Option<Replacement> {
    if catalog::blocked("track",sid){return None;}
    CATALOG.get()?.read().ok()?.get(sid).cloned()
}

pub fn count() -> usize {
    CATALOG
        .get()
        .and_then(|c| c.read().ok().map(|m| m.len()))
        .unwrap_or(0)
}

pub fn open(url: &str, from: u64) -> Res<Response> {
    if !safe_audio_url(url) {
        return Err("недопустимый адрес замены".into());
    }
    let mut request = http()
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(30));
    if from > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={from}-"));
    }
    let response = request.send().map_err(|e| e.to_string())?;
    let expected = if from == 0 {
        reqwest::StatusCode::OK
    } else {
        reqwest::StatusCode::PARTIAL_CONTENT
    };
    if response.status() != expected {
        return Err(format!("аудио замены: HTTP {}", response.status()));
    }
    if response
        .content_length()
        .is_some_and(|n| n > 160 * 1024 * 1024)
    {
        return Err("аудио замены слишком большое".into());
    }
    Ok(response)
}

/// Проверка настоящим потоковым декодером, без входа в Яндекс и без аудиоустройства.
pub fn check(sid: &str) -> Res<String> {
    use rodio::Source;
    let replacement = replacement(sid).ok_or("для этого ID нет замены")?;
    let url = replacement.url.clone();
    let buf = crate::audio::stream::Buf::download(open(&url, 0)?, move |from| open(&url, from))?;
    let mut decoded = crate::audio::decode::Decoded::open_stream(buf.reader(), false)?;
    let rate = decoded.sample_rate();
    let channels = decoded.channels();
    let count = decoded
        .by_ref()
        .take(rate as usize * channels as usize)
        .filter(|v| v.is_finite())
        .count();
    if count < rate as usize * channels as usize {
        return Err("не удалось декодировать секунду аудио".into());
    }
    Ok(format!(
        "ID {sid}: {rate} Hz, {channels} каналов, декодирована секунда аудио"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn supports_both_catalog_storage_formats_and_owner_titles() {
        let v = json!({"sources":[{"tracks":{"42":{"title":"Правильное название"}},"tracksStorages":[
            {"urlTemplate":"https://raw.githubusercontent.com/malinnary/FkCData/refs/heads/community/tracks/%%","trackIds":[{"id":42,"durationMs":123000,"v":"abc"}]},
            {"urlTemplate":"https://raw.githubusercontent.com/S4YN3X/FkCensorData/refs/heads/main/tracks/%%","tracks":{"43":{"url":"43"}}}
        ]}]});
        let parsed = parse(&v, true).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed["42"].title.as_deref(), Some("Правильное название"));
        assert_eq!(parsed["42"].duration_ms, Some(123000));
        assert!(parsed["42"].url.ends_with("42?v=abc"));
        assert!(parse(&v, false).unwrap()["42"].title.is_none());
    }

    #[test]
    fn rejects_foreign_hosts_credentials_traversal_and_non_audio_paths() {
        for u in [
            "http://raw.githubusercontent.com/malinnary/FkCData/main/tracks/42",
            "https://raw.githubusercontent.com.evil.test/malinnary/FkCData/main/tracks/42",
            "https://u@raw.githubusercontent.com/malinnary/FkCData/main/tracks/42",
            "https://127.0.0.1/tracks/42",
            "https://raw.githubusercontent.com/malinnary/FkCData/main/tracks/%2e%2e%2fsecret",
            "https://raw.githubusercontent.com/unknown/repo/main/secrets/42",
            "https://raw.githubusercontent.com/malinnary/FkCData/main/README.md",
        ] {
            assert!(!safe_audio_url(u), "{u}");
        }
    }

    #[test]
    fn official_sharded_catalog_accepts_bare_templates_numeric_ids_and_versions() {
        let value = json!({"sources":[{"tracksStorages":[{"urlTemplate":"raw.githubusercontent.com/fcensor-data/FkCensorData_18/refs/heads/main/tracks/%%", "trackIds":[42,{"id":43,"v":123,"durationMs":160000}]}]}]});
        let tracks = parse(&value, false).unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks["43"].url,"https://raw.githubusercontent.com/fcensor-data/FkCensorData_18/refs/heads/main/tracks/43?v=123");
        assert!(safe_audio_url(&tracks["42"].url));
        assert!(safe_audio_url(
            "https://raw.githubusercontent.com/custom/repo/custom-branch/tracks/42"
        ));
    }
}
