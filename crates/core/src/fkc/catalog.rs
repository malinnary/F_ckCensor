//! Метаданные list_v2: восстановление отсутствующих треков, альбомов и исполнителей.
use super::*;
use serde_json::json;

#[derive(Default)]
pub(super) struct Metadata {
    tracks: BTreeMap<String, Value>,
    albums: BTreeMap<String, Value>,
    artists: BTreeMap<String, Value>,
    insertions: BTreeMap<String, Value>,
    track_albums: BTreeMap<String, String>,
}
static META: OnceLock<RwLock<Metadata>> = OnceLock::new();
static COLLISIONS:OnceLock<RwLock<std::collections::BTreeSet<String>>>=OnceLock::new();
static SOURCE_COLLISIONS:OnceLock<RwLock<std::collections::BTreeSet<String>>>=OnceLock::new();
pub(super) fn set_source_conflicts(ids:std::collections::BTreeSet<String>) {
    let mut previous=SOURCE_COLLISIONS.get_or_init(RwLock::default).write().unwrap();
    if *previous!=ids {*previous=ids;super::sources::changed();}
}
static UNAVAILABLE:OnceLock<RwLock<std::collections::BTreeSet<String>>>=OnceLock::new();
pub fn unavailable(id:&str)->bool {UNAVAILABLE.get().is_some_and(|s|s.read().unwrap().contains(id))}
pub(super) fn block(kind:&str,id:&str) {
    let inserted=COLLISIONS.get_or_init(RwLock::default).write().unwrap().insert(format!("{kind}:{id}"));
    if inserted {super::sources::changed();}
}
pub fn blocked(kind:&str,id:&str)->bool {
    COLLISIONS.get().is_some_and(|s|s.read().unwrap().contains(&format!("{kind}:{id}")))
        || SOURCE_COLLISIONS.get().is_some_and(|s|s.read().unwrap().contains(&format!("{kind}:{id}")))
}
fn virtual_number(id:&str)->bool {id.parse::<u64>().is_ok_and(|n|n>=500_000_000_000_000)}
pub(super) fn set(m: Metadata) {
    *META
        .get_or_init(|| RwLock::new(Metadata::default()))
        .write()
        .unwrap() = m;
}
fn merge_first(target: &mut BTreeMap<String, Value>, value: Option<&Value>) {
    if let Some(map) = value.and_then(Value::as_object) {
        for (sid, value) in map {
            if id(&json!(sid)).is_some() && value.is_object() {
                target.entry(sid.clone()).or_insert_with(|| value.clone());
            }
        }
    }
}
fn apply(target: &mut Value, patch: &Value) {
    if let (Some(a), Some(b)) = (target.as_object_mut(), patch.as_object()) {
        for (key, value) in b {
            if key != "__fckCensor" {
                a.insert(key.clone(), value.clone());
            }
        }
    }
}
fn sid(v: &Value) -> Option<String> {
    id(v.get("id").unwrap_or(v))
}

impl Metadata {
    pub fn merge(&mut self, data: &Value) {
        if let Some(sources) = data.get("sources").and_then(Value::as_array) {
            for source in sources {
                merge_first(&mut self.tracks, source.get("tracks"));
                merge_first(&mut self.albums, source.get("albums"));
                merge_first(&mut self.artists, source.get("artists"));
                merge_first(&mut self.insertions, source.get("artistsInsertions"));
            }
        }
    }
    pub fn finish(&mut self) {
        for (aid, album) in &mut self.albums {
            let mut candidates: BTreeMap<String, (usize, Value)> = BTreeMap::new();
            for track in album
                .get("volumes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_array)
                .flatten()
            {
                let Some(tid) = sid(track) else { continue };
                self.track_albums
                    .entry(tid.clone())
                    .or_insert_with(|| aid.clone());
                if let Some(t) = self.tracks.get_mut(&tid) {
                    if let Some(artists) = t
                        .get("artists")
                        .filter(|a| a.as_array().is_some_and(|a| !a.is_empty()))
                    {
                        let c = candidates
                            .entry(artists.to_string())
                            .or_insert((0, artists.clone()));
                        c.0 += 1;
                    }
                    if t.get("coverUri").is_none() {
                        if let Some(cover) = album.get("coverUri") {
                            t["coverUri"] = cover.clone();
                        }
                    }
                }
            }
            if album.get("artists").is_none() {
                if let Some((_, (_, artists))) = candidates.into_iter().max_by_key(|(_, (n, _))| *n)
                {
                    album["artists"] = artists;
                }
            }
        }
        for item in self.tracks.values().chain(self.albums.values()) {
            for artist in item
                .get("artists")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(id) = sid(artist) {
                    let a = self.artists.entry(id).or_insert_with(|| json!({}));
                    if a.get("name").is_none() {
                        if let Some(n) = artist.get("name") {
                            a["name"] = n.clone();
                        }
                    }
                }
            }
        }
    }

    fn track(&self, seed: &Value) -> Value {
        let Some(tid) = sid(seed) else {
            return seed.clone();
        };
        let virtual_track=self.tracks.get(&tid).is_some_and(|t|t.pointer("/__fckCensor/virtual")==Some(&json!(true)) || virtual_number(&tid));
        if virtual_track && seed.get("title").is_some_and(Value::is_string) && seed.get("_fkcVirtual")!=Some(&json!(true)) {
            block("track",&tid);return seed.clone();
        }
        if blocked("track",&tid){return seed.clone();}
        if !virtual_track && seed["available"]==false && seed["title"].is_string() && replacement(&tid).is_some() {
            UNAVAILABLE.get_or_init(RwLock::default).write().unwrap().insert(tid.clone());
        }
        let mut t = if seed.is_object() {
            seed.clone()
        } else {
            json!({"id":tid,"available":false})
        };
        if let Some(patch) = self.tracks.get(&tid) {
            if patch.get("title").is_some()
                && patch.get("title") != t.get("title")
                && patch.get("version").is_none()
            {
                t["version"] = json!("");
            }
            apply(&mut t, patch);
        }
        t["id"] = json!(tid);
        if virtual_track {t["_fkcVirtual"]=json!(true);}
        if let Some(r) = replacement(&tid) {
            t["available"] = json!(true);
            if let Some(ms) = r.duration_ms {
                t["durationMs"] = json!(ms);
            }
        } else if virtual_track {
            t["available"]=json!(false);
        }
        if let Some(aid) = self.track_albums.get(&tid) {
            let mut a = t
                .get("albums")
                .and_then(Value::as_array)
                .and_then(|a| a.iter().find(|a| sid(a).as_deref() == Some(aid)))
                .cloned()
                .unwrap_or_else(|| json!({"id":aid}));
            if let Some(raw) = self.albums.get(aid) {
                apply(&mut a, raw);
                if raw.pointer("/__fckCensor/virtual")==Some(&json!(true)) || aid.parse::<u64>().is_ok_and(|n|n>=2_000_000_000) {
                    a["_fkcVirtual"]=json!(true);
                }
            }
            if let Some(obj) = a.as_object_mut() {
                obj.remove("volumes");
            }
            if t.get("coverUri").is_none() {
                if let Some(c) = a.get("coverUri") {
                    t["coverUri"] = c.clone();
                }
            }
            if self
                .albums
                .get(aid)
                .and_then(|a| a.pointer("/__fckCensor/replaceArtistsInAlbumVolumes"))
                .and_then(Value::as_bool)
                == Some(true)
                && self
                    .tracks
                    .get(&tid)
                    .and_then(|t| t.get("artists"))
                    .is_none()
            {
                if let Some(artists) = a.get("artists") {
                    t["artists"] = artists.clone();
                }
            }
            if t.get("artists").is_none() {
                if let Some(artists) = a.get("artists") {
                    t["artists"] = artists.clone();
                }
            }
            t["albums"] = json!([a]);
        }
        if self.lyrics(&tid).is_some() {
            t["lyricsInfo"] = json!({"hasAvailableTextLyrics":true,"hasAvailableSyncLyrics":true});
        }
        t
    }

    fn album(&self, aid: &str, seed: &Value) -> Value {
        let virtual_album=self.albums.get(aid).is_some_and(|a|a.pointer("/__fckCensor/virtual")==Some(&json!(true))
            || aid.parse::<u64>().is_ok_and(|n|n>=2_000_000_000));
        if virtual_album && seed.get("title").is_some_and(Value::is_string) && seed.get("_fkcVirtual")!=Some(&json!(true)) {
            block("album",aid);
            if let Some(a)=self.albums.get(aid) {
                for t in a["volumes"].as_array().into_iter().flatten().filter_map(Value::as_array).flatten() {
                    if let Some(id)=sid(t){block("track",&id);}
                }
            }
            return seed.clone();
        }
        if blocked("album",aid){return seed.clone();}
        let mut album = if seed.is_object() {
            seed.clone()
        } else {
            json!({"id":aid})
        };
        let mut originals = BTreeMap::new();
        for t in seed
            .get("volumes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_array)
            .flatten()
        {
            if let Some(id) = sid(t) {
                originals.insert(id, t.clone());
            }
        }
        if let Some(patch) = self.albums.get(aid) {
            apply(&mut album, patch);
            if album.get("title").is_none() {
                album["title"] = seed
                    .pointer("/customWave/title")
                    .cloned()
                    .unwrap_or_else(|| json!(format!("Альбом {aid}")));
            }
        }
        album["id"] = json!(aid);
        if virtual_album {album["_fkcVirtual"]=json!(true);}
        if let Some(vols) = album.get_mut("volumes").and_then(Value::as_array_mut) {
            for (disk, vol) in vols.iter_mut().enumerate() {
                if let Some(tracks) = vol.as_array_mut() {
                    for (pos, t) in tracks.iter_mut().enumerate() {
                        if let Some(tid) = sid(t) {
                            let mut seed = originals
                                .get(&tid)
                                .cloned()
                                .unwrap_or_else(|| json!({"id":tid,"available":false}));
                            if t.is_object() {
                                apply(&mut seed, t);
                            }
                            *t = self.track(&seed);
                            if let Some(a) = t.pointer_mut("/albums/0") {
                                a["trackPosition"] = json!({"volume":disk+1,"index":pos+1});
                            }
                        }
                    }
                }
            }
        }
        album
    }

    fn releases(&self, aid: &str, kind: &str) -> Vec<(String, Option<i64>)> {
        let mut out = Vec::new();
        // popular задаёт явный порядок у полностью удалённого исполнителя.
        if kind == "tracks" {
            if let Some(p) = self
                .artists
                .get(aid)
                .and_then(|a| a.pointer("/__fckCensor/popular"))
                .and_then(Value::as_array)
            {
                for (i, t) in p.iter().enumerate() {
                    if let Some(id) = sid(t) {
                        out.push((id, Some(i as i64)));
                    }
                }
            }
        }
        if let Some(items) = self
            .insertions
            .get(aid)
            .and_then(|v| v.get(kind))
            .and_then(Value::as_array)
        {
            for item in items {
                if let Some(id) = item.get("releaseId").and_then(id) {
                    out.push((id, item.get("index").and_then(Value::as_i64)));
                }
            }
        }
        let map = if kind == "tracks" {
            &self.tracks
        } else {
            &self.albums
        };
        for (id, item) in map {
            if item.pointer("/__fckCensor/insertionIndex") == Some(&Value::Null) {
                continue;
            }
            if item
                .get("artists")
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|a| sid(a).as_deref() == Some(aid)))
            {
                out.push((
                    id.clone(),
                    item.pointer("/__fckCensor/insertionIndex")
                        .and_then(Value::as_i64),
                ));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        out.retain(|(id, _)| !blocked(if kind=="tracks"{"track"}else{"album"},id) && seen.insert(id.clone()));
        out
    }
    fn lyrics(&self, tid: &str) -> Option<String> {
        let raw = self
            .tracks
            .get(tid)?
            .pointer("/__fckCensor/lyrics")?
            .as_str()?;
        let url = if raw.starts_with("raw.githubusercontent.com/") {
            format!("https://{raw}")
        } else {
            raw.to_owned()
        };
        safe_lyrics_url(&url).then_some(url)
    }
}
fn with_meta<T>(f: impl FnOnce(&Metadata) -> T) -> Option<T> {
    let guard = META.get()?.read().ok()?;
    Some(f(&guard))
}
pub fn patch_track(seed: &Value) -> Value {
    with_meta(|m| m.track(seed)).unwrap_or_else(|| seed.clone())
}
pub fn album_value(id: &str, seed: &Value) -> Value {
    with_meta(|m| m.album(id, seed)).unwrap_or_else(|| seed.clone())
}
pub fn artist_value(id: &str, seed: &Value) -> Value {
    with_meta(|m| {
        let mut a = if seed.is_object() {
            seed.clone()
        } else {
            json!({"id":id})
        };
        if let Some(patch) = m.artists.get(id) {
            apply(&mut a, patch);
        }
        let has_image=[a.pointer("/cover/uri"),a.get("coverUri"),a.get("ogImage")].into_iter().flatten().filter_map(Value::as_str).any(|s|!s.is_empty());
        if !has_image {
            if let Some(cover)=m.albums.values().filter(|album|album["artists"].as_array().is_some_and(|artists|artists.iter().any(|a|sid(a).as_deref()==Some(id))))
                .find_map(|album|album.get("coverUri").filter(|c|c.as_str().is_some_and(|s|!s.is_empty()))) {
                a["cover"]=json!({"uri":cover});a["_fkcCoverFallback"]=json!(true);
            }
        }
        a["id"] = json!(id);
        a
    })
    .unwrap_or_else(|| seed.clone())
}
pub fn artist_releases(id: &str, kind: &str) -> Vec<(String, Option<i64>)> {
    with_meta(|m| m.releases(id, kind)).unwrap_or_default()
}
pub fn virtual_id(id: &str) -> bool {
    if blocked("track",id){return false;}
    with_meta(|m| m.tracks.get(id).is_some_and(|t|
        t.pointer("/__fckCensor/virtual").and_then(Value::as_bool)==Some(true)
        || virtual_number(id))).unwrap_or(false)
}
pub fn search_values(query: &str, kind: &str) -> Vec<Value> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    with_meta(|m| {
        let map = match kind {
            "tracks" => &m.tracks,
            "albums" => &m.albums,
            "artists" => &m.artists,
            _ => return Vec::new(),
        };
        map.iter()
            .filter_map(|(id, raw)| {
                let text = format!(
                    "{} {}",
                    raw.get("title")
                        .or_else(|| raw.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    raw.get("artists").map(Value::to_string).unwrap_or_default()
                )
                .to_lowercase();
                if !words.iter().all(|w| text.contains(w)) {
                    return None;
                }
                let seed = json!({"id":id,"available":false});
                Some(if kind == "tracks" {
                    m.track(&seed)
                } else if kind=="artists" {
                    let mut a=seed;apply(&mut a,raw);
                    if a.pointer("/cover/uri").is_none() && a.get("coverUri").is_none() {
                        if let Some(cover)=m.albums.values().filter(|album|album["artists"].as_array().is_some_and(|artists|artists.iter().any(|a|sid(a).as_deref()==Some(id))))
                            .find_map(|album|album.get("coverUri").filter(|c|c.as_str().is_some_and(|s|!s.is_empty()))) {
                            a["cover"]=json!({"uri":cover});a["_fkcCoverFallback"]=json!(true);
                        }
                    }a
                } else {
                    m.album(id,&seed)
                })
            })
            .take(100)
            .collect()
    })
    .unwrap_or_default()
}
fn safe_lyrics_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str() == Some("raw.githubusercontent.com")
            && u.username().is_empty()
            && u.password().is_none()
            && u.port().is_none()
            && (u.path().ends_with(".lrc") || u.path().ends_with(".txt"))
    })
}
pub fn lyrics(tid: &str) -> Res<Option<String>> {
    let Some(url) = with_meta(|m| m.lyrics(tid)).flatten() else {
        return Ok(None);
    };
    let response = http()
        .get(url)
        .send()
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    response
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 1024 * 1024 {
        return Err("Текст больше 1 МБ".into());
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_album_order_inheritance_artist_catalog_and_keeps_real_metadata() {
        let mut m = Metadata::default();
        m.merge(&json!({"sources":[{"albums":{"9":{"title":"Lost","coverUri":"cover/%%","volumes":[[2,1]],"artists":[{"id":7,"name":"Singer"}]}},"tracks":{"2":{"title":"Restored","artists":[{"id":7,"name":"Singer"}]},"1":{"title":"Corrected"}},"artistsInsertions":{"7":{"tracks":[{"releaseId":2,"index":0}]}}}]}));
        m.finish();
        let a = m.album(
            "9",
            &json!({"id":9,"year":2020,"volumes":[[{"id":1,"title":"Wrong","durationMs":123}]]}),
        );
        assert_eq!(a["year"], 2020);
        assert_eq!(a["volumes"][0][0]["id"], "2");
        assert_eq!(a["volumes"][0][1]["durationMs"], 123);
        assert_eq!(a["volumes"][0][0]["coverUri"], "cover/%%");
        assert_eq!(m.artists["7"]["name"], "Singer");
        assert_eq!(m.releases("7", "tracks")[0], ("2".into(), Some(0)));
        assert_eq!(m.releases("7", "albums")[0].0, "9");
    }
    #[test]
    fn first_enabled_source_metadata_wins_and_no_invented_lyrics() {
        let mut m = Metadata::default();
        m.merge(&json!({"sources":[{"tracks":{"1":{"title":"First"}}}]}));
        m.merge(&json!({"sources":[{"tracks":{"1":{"title":"Second"}}}]}));
        assert_eq!(m.track(&json!({"id":1}))["title"], "First");
        assert!(m.lyrics("1").is_none());
        assert!(!safe_lyrics_url("https://127.0.0.1/lyrics/1.txt"));
    }
    #[test]
    fn virtual_track_never_overwrites_a_real_server_record() {
        let id="700000999000001";let mut m=Metadata::default();
        m.merge(&json!({"sources":[{"tracks":{(id):{"title":"Virtual","artists":[{"id":1,"name":"A"}]}}}]}));
        let restored=m.track(&json!({"id":id,"available":false}));
        assert_eq!(m.track(&restored)["title"],"Virtual");
        let real=json!({"id":id,"title":"Real","available":true,"artists":[{"id":2,"name":"B"}]});
        assert_eq!(m.track(&real),real);assert!(blocked("track",id));
    }
    #[test]
    fn virtual_album_search_can_be_patched_twice_without_a_false_collision() {
        let mut m=Metadata::default();m.merge(&json!({"sources":[{"albums":{"2050000888":{"title":"Lost","volumes":[[]]}}}]}));
        let album=m.album("2050000888",&json!({"id":"2050000888"}));
        assert_eq!(m.album("2050000888",&album)["title"],"Lost");assert!(!blocked("album","2050000888"));
    }
}
