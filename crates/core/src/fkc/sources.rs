//! Настройки и последний удачный снимок каждого источника хранятся раздельно.
use super::*;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Source {
    pub url: String,
    pub name: String,
    pub enabled: bool,
}
#[derive(Default, Serialize, Deserialize)]
struct State {
    sources: Vec<Source>,
    data: BTreeMap<String, Value>,
    #[serde(skip)]
    errors: BTreeMap<String, String>,
}
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static IO: Mutex<()> = Mutex::new(());
static REV: AtomicU64 = AtomicU64::new(1);
pub fn revision() -> u64 {
    REV.load(Ordering::Relaxed)
}
pub(super) fn changed(){REV.fetch_add(1,Ordering::Relaxed);}
fn state() -> &'static Mutex<State> {
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn defaults() -> Vec<Source> {
    SOURCES.iter().zip(["malinnary/FkCData", "F_ckCensor · fcensor-data", "F_ckCensor · S4YN3X"])
        .map(|(url, name)| Source { url: (*url).into(), name: name.into(), enabled: true })
        .chain(std::iter::once(Source { url: "https://raw.githubusercontent.com/Hazzz895/FckCensorData/refs/heads/main/list_v2.json".into(), name: "Hazzz895".into(), enabled: true })).collect()
}

fn valid_raw(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("raw.githubusercontent.com")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none()
        && !url.path().contains('%')
        && url.path_segments().is_some_and(|s| s.count() >= 4)
}

fn download(url: &str) -> Res<Value> {
    let response = http().get(url).send().map_err(|e| e.to_string())?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!("HTTP {}", response.status()));
    }
    let mut bytes = Vec::new();
    response
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("каталог больше 16 МБ".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

/// URL JSON, GitHub blob либо репозиторий (его default_branch берётся из GitHub).
fn resolve(input: &str) -> Res<Source> {
    let u = reqwest::Url::parse(input.trim().trim_end_matches('/'))
        .map_err(|_| "Нужна ссылка HTTPS на GitHub")?;
    let mut url = if valid_raw(&u) {
        u.to_string()
    } else {
        if u.scheme() != "https"
            || u.host_str() != Some("github.com")
            || !u.username().is_empty()
            || u.password().is_some()
            || u.port().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
        {
            return Err("Нужна ссылка на GitHub или raw.githubusercontent.com".into());
        }
        let p: Vec<_> = u.path().trim_matches('/').split('/').collect();
        if p.len() < 2
            || p.iter().any(|x| {
                x.is_empty()
                    || !x
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_ .".contains(&c))
                    || x.contains(' ')
            })
        {
            return Err("Неверная ссылка GitHub".into());
        }
        let repo = format!("{}/{}", p[0], p[1].trim_end_matches(".git"));
        if p.len() >= 5 && p[2] == "blob" {
            format!(
                "https://raw.githubusercontent.com/{repo}/{}",
                p[3..].join("/")
            )
        } else if p.len() == 2 {
            let info = download(&format!("https://api.github.com/repos/{repo}"))?;
            let branch = info
                .get("default_branch")
                .and_then(Value::as_str)
                .ok_or("GitHub не сообщил основную ветку")?;
            if !branch
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_/ .".contains(&c))
                || branch.contains(' ')
            {
                return Err("Не удалось определить ветку; вставьте ссылку на JSON".into());
            }
            let base = format!("https://raw.githubusercontent.com/{repo}/refs/heads/{branch}");
            // Проверяем содержимое, а не только наличие файла.
            for file in ["list_v2.json", "list.json"] {
                let candidate = format!("{base}/{file}");
                if download(&candidate)
                    .and_then(|v| parse_document(&v))
                    .is_ok()
                {
                    return Ok(Source {
                        url: candidate,
                        name: repo,
                        enabled: true,
                    });
                }
            }
            return Err("В основной ветке не найден совместимый list_v2.json или list.json".into());
        } else {
            return Err("Укажите репозиторий или конкретный JSON".into());
        }
    };
    let parsed = reqwest::Url::parse(&url).map_err(|e| e.to_string())?;
    if !valid_raw(&parsed) || !parsed.path().ends_with(".json") {
        return Err("Нужна прямая ссылка на JSON каталога".into());
    }
    url = parsed.to_string();
    let parts: Vec<_> = parsed.path().trim_matches('/').split('/').collect();
    Ok(Source {
        name: format!("{}/{}", parts[0], parts[1]),
        url,
        enabled: true,
    })
}

fn parse_document(v: &Value) -> Res<Catalog> {
    if v.get("sources").is_some() {
        return parse(v, true);
    }
    let tracks = v
        .get("tracks")
        .and_then(Value::as_object)
        .ok_or("Нет sources или tracks в каталоге")?;
    let mut result = Catalog::new();
    for (sid, url) in tracks {
        entry(&mut result, sid, url, "", None, false);
    }
    if result.is_empty() {
        return Err("Нет поддерживаемых GitHub-аудиофайлов".into());
    }
    Ok(result)
}

fn persist(s: &State) -> Res<()> {
    let dir = crate::config::dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let temp = dir.join("fkc-sources.tmp");
    std::fs::write(
        &temp,
        serde_json::to_vec_pretty(&s.sources).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(temp, dir.join("fkc-sources.json")).map_err(|e| e.to_string())
}
fn merge(s: &State) -> (Catalog, catalog::Metadata) {
    let mut merged = Catalog::new();
    let mut metadata = catalog::Metadata::default();
    let mut identities:BTreeMap<String,Value>=BTreeMap::new();
    let mut album_identities:BTreeMap<String,Value>=BTreeMap::new();
    let mut collisions=std::collections::BTreeSet::new();
    for source in s.sources.iter().filter(|s| s.enabled) {
        let Some(data) = s.data.get(&source.url) else {
            continue;
        };
        if let Ok(entries) = parse_document(data) {
            for source in data["sources"].as_array().into_iter().flatten() {
                for (id,track) in source["tracks"].as_object().into_iter().flatten() {
                    if !id.parse::<u64>().is_ok_and(|n|n>=500_000_000_000_000) && track.pointer("/__fckCensor/virtual")!=Some(&serde_json::json!(true)){continue;}
                    if let Some(first)=identities.get(id) {
                        let origin=track.pointer("/__fckCensor/origin");let first_origin=first.pointer("/__fckCensor/origin");
                        let different=match (origin,first_origin) {(Some(a),Some(b))=>a!=b,_=>{
                            let title=|t:&Value|t["title"].as_str().unwrap_or("").trim().to_lowercase();
                            let artists=|t:&Value|t["artists"].as_array().into_iter().flatten().filter_map(|a|super::id(&a["id"])).collect::<std::collections::BTreeSet<_>>();
                            !title(first).is_empty() && !title(track).is_empty() && title(first)!=title(track)
                                || !artists(first).is_empty() && !artists(track).is_empty() && artists(first)!=artists(track)
                        }};
                        if different {collisions.insert(format!("track:{id}"));}
                    } else {identities.insert(id.clone(),track.clone());}
                }
                for (id,album) in source["albums"].as_object().into_iter().flatten() {
                    if !id.parse::<u64>().is_ok_and(|n|n>=2_000_000_000) && album.pointer("/__fckCensor/virtual")!=Some(&serde_json::json!(true)){continue;}
                    if let Some(first)=album_identities.get(id) {
                        let title=|a:&Value|a["title"].as_str().unwrap_or("").trim().to_lowercase();
                        let artists=|a:&Value|a["artists"].as_array().into_iter().flatten().filter_map(|a|super::id(&a["id"])).collect::<std::collections::BTreeSet<_>>();
                        if !title(first).is_empty() && !title(album).is_empty() && (title(first)!=title(album)
                            || !artists(first).is_empty() && !artists(album).is_empty() && artists(first)!=artists(album)) {
                            collisions.insert(format!("album:{id}"));
                            for a in [first,album] {for track in a["volumes"].as_array().into_iter().flatten().filter_map(Value::as_array).flatten(){
                                if let Some(id)=super::id(track.get("id").unwrap_or(track)){collisions.insert(format!("track:{id}"));}
                            }}
                        }
                    } else {album_identities.insert(id.clone(),album.clone());}
                }
            }
            for (id, mut r) in entries {
                r.source = source.name.clone();
                merged.entry(id).or_insert(r);
            }
            metadata.merge(data);
        }
    }
    for key in &collisions {if let Some(id)=key.strip_prefix("track:"){merged.remove(id);}}
    catalog::set_source_conflicts(collisions);
    metadata.finish();
    (merged, metadata)
}
fn rebuild(s: &State) {
    let (merged, metadata) = merge(s);
    *CATALOG
        .get_or_init(|| RwLock::new(Catalog::new()))
        .write()
        .unwrap() = merged;
    catalog::set(metadata);
    REV.fetch_add(1, Ordering::Relaxed);
}

fn refresh() -> Res<()> {
    let _io = IO.lock().unwrap();
    let sources = state().lock().unwrap().sources.clone();
    let results = std::thread::scope(|scope| {
        let jobs: Vec<_> = sources
            .iter()
            .filter(|s| s.enabled)
            .map(|s| {
                scope.spawn(move || {
                    (
                        s.url.clone(),
                        download(&s.url).and_then(|v| {
                            parse_document(&v)?;
                            Ok(v)
                        }),
                    )
                })
            })
            .collect();
        jobs.into_iter()
            .filter_map(|j| j.join().ok())
            .collect::<Vec<_>>()
    });
    let mut s = state().lock().unwrap();
    for (url, result) in results {
        match result {
            Ok(v) => {
                s.data.insert(url.clone(), v);
                s.errors.remove(&url);
            }
            Err(e) => {
                s.errors.insert(url, e);
            }
        }
    }
    rebuild(&s);
    let dir = crate::config::cache_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let temp = dir.join("fkc-sources-cache.tmp");
    std::fs::write(
        &temp,
        serde_json::to_vec(&s.data).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(temp, dir.join("fkc-sources-cache.json")).map_err(|e| e.to_string())
}

pub fn init() {
    let config = crate::config::dir().join("fkc-sources.json");
    let mut sources = std::fs::read(config)
        .ok()
        .filter(|b| b.len() < 64 * 1024)
        .and_then(|b| serde_json::from_slice::<Vec<Source>>(&b).ok())
        .filter(|s| {
            s.len() <= 24
                && s.iter()
                    .all(|s| reqwest::Url::parse(&s.url).is_ok_and(|u| valid_raw(&u)))
        })
        .unwrap_or_else(defaults);
    for source in &mut sources { if source.name == "Наша база · malinnary" { source.name = "malinnary/FkCData".into(); } }
    let cache = crate::config::cache_dir().join("fkc-sources-cache.json");
    let data = std::fs::metadata(&cache)
        .ok()
        .filter(|m| m.len() <= LIMIT * 24)
        .and_then(|_| std::fs::read(cache).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut s = State {
        sources,
        data,
        errors: BTreeMap::new(),
    };
    if crate::config::dir().join("fkc-disabled").exists() {
        for x in &mut s.sources {
            x.enabled = false;
        }
    }
    rebuild(&s);
    let empty = count() == 0;
    *state().lock().unwrap() = s;
    if empty {
        let _ = refresh();
    }
    std::thread::spawn(move || loop {
        if empty {
            std::thread::sleep(Duration::from_secs(300));
        }
        if let Err(e) = refresh() {
            crate::config::log(format!("F_ckCensor: {e}"));
        }
        if !empty {
            std::thread::sleep(Duration::from_secs(300));
        }
    });
}

pub fn source_rows() -> Vec<(String, bool, String)> {
    let s = state().lock().unwrap();
    s.sources
        .iter()
        .map(|source| {
            let total = s
                .data
                .get(&source.url)
                .and_then(|v| parse_document(v).ok())
                .map_or(0, |v| v.len());
            let mut status = match s.errors.get(&source.url) {
                Some(e) => format!("{total} замен · {e} · сохранён предыдущий снимок"),
                None => format!("{total} замен"),
            };
            let conflicts=s.data.get(&source.url).into_iter().flat_map(|d|d["sources"].as_array().into_iter().flatten())
                .flat_map(|s|s["tracks"].as_object().into_iter().flatten()).filter(|(id,_)|catalog::blocked("track",id)).count();
            if conflicts>0 {status.push_str(&format!(" · Конфликтов ID: {conflicts}, подмены отключены"));}
            (source.name.clone(), source.enabled, status)
        })
        .collect()
}

/// Вызывается в рабочем потоке. Ошибочная новая база не попадает в настройки.
pub fn change_source(action: &str, index: usize, input: &str) -> Res<()> {
    if action == "refresh" {
        return refresh();
    }
    let _io = IO.lock().unwrap();
    let added = if action == "add" {
        let source = resolve(input)?;
        let value = download(&source.url)?;
        parse_document(&value)?;
        Some((source, value))
    } else {
        None
    };
    let mut s = state().lock().unwrap();
    if let Some((source, value)) = added {
        if s.sources.len() >= 24 {
            return Err("Максимум 24 базы".into());
        }
        if s.sources
            .iter()
            .any(|x| x.url.replace("/refs/heads/", "/") == source.url.replace("/refs/heads/", "/"))
        {
            return Err("Эта база уже добавлена".into());
        }
        s.data.insert(source.url.clone(), value);
        s.sources.push(source);
    } else if index < s.sources.len() {
        match action {
            "toggle" => s.sources[index].enabled = !s.sources[index].enabled,
            "up" if index > 0 => s.sources.swap(index, index - 1),
            "down" if index + 1 < s.sources.len() => s.sources.swap(index, index + 1),
            "remove" => {
                let source = s.sources.remove(index);
                s.data.remove(&source.url);
            }
            _ => return Ok(()),
        }
    } else {
        return Err("База уже удалена".into());
    }
    persist(&s)?;
    rebuild(&s);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_namespace_collision_is_quarantined_until_the_conflicting_source_is_disabled() {
        let id="700000999000101";
        let value=|artist:u64|serde_json::json!({"sources":[{"tracks":{(id):{"title":"Intro","artists":[{"id":artist,"name":"Singer"}]}},
            "tracksStorages":[{"urlTemplate":"https://raw.githubusercontent.com/test/db/main/tracks/%%","trackIds":[{"id":id}]}]}]});
        let mut state=State{sources:vec![Source{url:"a".into(),name:"A".into(),enabled:true},Source{url:"b".into(),name:"B".into(),enabled:true}],..State::default()};
        state.data.insert("a".into(),value(1));state.data.insert("b".into(),value(2));
        assert!(!merge(&state).0.contains_key(id));
        state.sources[1].enabled=false;assert!(merge(&state).0.contains_key(id));
    }
    #[test]
    fn custom_raw_is_public_https_only() {
        for u in [
            "https://127.0.0.1/a/b/c/d",
            "http://raw.githubusercontent.com/a/b/main/list.json",
            "https://user@raw.githubusercontent.com/a/b/main/list.json",
        ] {
            assert!(!valid_raw(&reqwest::Url::parse(u).unwrap()));
        }
        assert!(valid_raw(
            &reqwest::Url::parse("https://raw.githubusercontent.com/custom/db/dev/list.json")
                .unwrap()
        ));
    }
    #[test]
    fn priority_toggle_and_removal_select_one_audio_and_matching_source() {
        let value = |repo: &str| serde_json::json!({"tracks":{"42": format!("https://raw.githubusercontent.com/{repo}/db/main/tracks/42")}});
        let mut s = State {
            sources: vec![
                Source {
                    url: "a".into(),
                    name: "A".into(),
                    enabled: true,
                },
                Source {
                    url: "b".into(),
                    name: "B".into(),
                    enabled: true,
                },
            ],
            ..State::default()
        };
        s.data.insert("a".into(), value("a"));
        s.data.insert("b".into(), value("b"));
        let c = merge(&s).0;
        assert_eq!(c.len(), 1);
        assert_eq!(c["42"].source, "A");
        s.sources.swap(0, 1);
        assert_eq!(merge(&s).0["42"].source, "B");
        s.sources[0].enabled = false;
        assert_eq!(merge(&s).0["42"].source, "A");
        s.sources.pop();
        assert!(merge(&s).0.is_empty());
    }
}
