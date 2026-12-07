//! Durable per-account reactions, including tombstones and an offline outbox.
use super::*;
use serde_json::json;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64,Ordering};
static REV:AtomicU64=AtomicU64::new(1);
pub fn revision()->u64 { REV.load(Ordering::Relaxed) }

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Like {
    pub liked: bool,
    pub changed: i64,
    pub operation: String,
    pub pending: bool,
}
#[derive(Default, Serialize, Deserialize)]
struct Account {
    likes: BTreeMap<String, Like>,
    aliases: BTreeMap<String, String>,
}
#[derive(Default, Serialize, Deserialize)]
struct State { accounts: BTreeMap<String, Account> }
static IO: Mutex<()> = Mutex::new(());

pub(crate) fn nonce() -> Res<String> {
    let mut bytes=[0u8;32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
fn load() -> Res<State> {
    load_at(&crate::config::dir().join("fkc-likes.json"))
}
fn load_at(path:&std::path::Path)->Res<State> {
    match std::fs::read(path) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|_| "Не читается файл локальных лайков; сохранён без изменений".into()),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn save(s: &State) -> Res<()> {
    save_at(&crate::config::dir(),s)?;REV.fetch_add(1,Ordering::Relaxed);Ok(())
}
fn save_at(dir:&std::path::Path,s:&State)->Res<()> {
    std::fs::create_dir_all(dir).map_err(|e|e.to_string())?;
    let tmp=dir.join("fkc-likes.tmp");
    crate::config::write_private(&tmp,&serde_json::to_vec(s).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    std::fs::rename(tmp,dir.join("fkc-likes.json")).map_err(|e|e.to_string())?;
    Ok(())
}
fn canonical(a: &Account,id: &str) -> String { a.aliases.get(id).filter(|sid|!super::id_conflict(sid)).cloned().unwrap_or_else(||id.to_owned()) }
pub fn source_id(uid: &str,id: &str) -> String {
    let _io=IO.lock().unwrap();
    load().ok().and_then(|s|s.accounts.get(uid).map(|a|canonical(a,id))).unwrap_or_else(||id.to_owned())
}
pub fn related(uid: &str,id: &str) -> Vec<String> {
    let _io=IO.lock().unwrap();let Ok(s)=load() else {return vec![id.to_owned()]};
    let Some(a)=s.accounts.get(uid) else {return vec![id.to_owned()]};
    let id=canonical(a,id);let mut ids=vec![id.clone()];
    ids.extend(a.aliases.iter().filter(|(_,source)|**source==id).map(|(alias,_)|alias.clone()));ids
}
pub fn active(uid: &str) -> bool {
    let _io=IO.lock().unwrap();load().ok().is_some_and(|s|s.accounts.get(uid).is_some_and(|a|!a.likes.is_empty()))
}
pub fn expanded(uid: &str,ids: Vec<String>) -> Vec<String> {
    let _io=IO.lock().unwrap();let Ok(s)=load() else {return ids};let Some(a)=s.accounts.get(uid) else {return ids};
    let mut seen:std::collections::BTreeSet<_>=ids.iter().cloned().collect();let mut result=ids;
    for (alias,source) in &a.aliases {if seen.contains(source) && seen.insert(alias.clone()){result.push(alias.clone());}}result
}
pub fn canonical_ids(uid:&str,ids:Vec<String>)->Res<Vec<String>> {
    let _io=IO.lock().unwrap();let s=load()?;let a=s.accounts.get(uid);let mut seen=std::collections::BTreeSet::new();
    Ok(ids.into_iter().map(|id|a.map_or(id.clone(),|a|canonical(a,&id))).filter(|id|seen.insert(id.clone())).collect())
}
pub fn states(uid:&str)->Vec<(String,bool)> {
    let _io=IO.lock().unwrap();let Ok(s)=load() else {return Vec::new()};
    let Some(a)=s.accounts.get(uid) else {return Vec::new()};
    let mut result:Vec<_>=a.likes.iter().filter(|(id,_)|!super::id_conflict(id)).map(|(id,l)|(id.clone(),l.liked)).collect();
    for (alias,id) in &a.aliases {if !super::id_conflict(id){if let Some(l)=a.likes.get(id){result.push((alias.clone(),l.liked));}}}
    result
}
pub fn handles(uid: &str,id: &str) -> bool {
    let canonical=source_id(uid,id);
    if super::id_conflict(&canonical){return false;}
    if super::is_virtual(&canonical) || super::is_unavailable(&canonical){return true;}
    let _io=IO.lock().unwrap();load().ok().is_some_and(|s|s.accounts.get(uid).is_some_and(|a|a.likes.contains_key(&canonical)))
}
pub fn set(uid: &str,id: &str,liked: bool) -> Res<()> {
    if uid.is_empty() {return Err("Нет аккаунта для сохранения лайка".into())}
    let _io=IO.lock().unwrap();let mut s=load()?;let a=s.accounts.entry(uid.to_owned()).or_default();
    let id=canonical(a,id);
    a.likes.insert(id,Like{liked,changed:chrono::Utc::now().timestamp_millis(),operation:nonce()?,pending:true});
    save(&s)
}
pub fn merged(uid: &str,remote: Vec<String>) -> Res<Vec<String>> {
    let _io=IO.lock().unwrap();let s=load()?;
    Ok(s.accounts.get(uid).map_or(remote.clone(),|a|merge(a,remote)))
}
fn merge(a: &Account,remote: Vec<String>) -> Vec<String> {
    let mut local:Vec<_>=a.likes.iter().filter(|(id,l)|l.liked && !super::id_conflict(id)).collect();
    local.sort_by_key(|(_,l)|std::cmp::Reverse(l.changed));
    let mut result:Vec<_>=local.into_iter().map(|(id,_)|id.clone()).collect();
    for id in remote {
        let id=canonical(a,&id);
        if !result.contains(&id) && (super::id_conflict(&id) || a.likes.get(&id).is_none_or(|l|l.liked)) {result.push(id);}
    }
    result
}
pub fn pending(uid: &str) -> Res<Value> {
    let _io=IO.lock().unwrap();let s=load()?;
    let changes:Vec<_>=s.accounts.get(uid).into_iter().flat_map(|a|a.likes.iter()).filter(|(_,l)|l.pending)
        .take(80).map(|(id,l)|json!({"source_id":id,"liked":l.liked,"operation":l.operation,"changed":l.changed})).collect();
    Ok(json!({"uid":uid,"changes":changes}))
}
pub fn accept(uid: &str,response: &Value) -> Res<()> {
    if !response["likes"].is_array() || !response["mappings"].is_array() || !response["acknowledged"].is_array(){return Err("Сайт вернул некорректное состояние лайков".into());}
    let _io=IO.lock().unwrap();let mut s=load()?;let before=serde_json::to_vec(&s).unwrap();let a=s.accounts.entry(uid.to_owned()).or_default();
    let ack:Vec<_>=response["acknowledged"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    for l in a.likes.values_mut() {if ack.contains(&l.operation.as_str()){l.pending=false;}}
    for row in response["likes"].as_array().into_iter().flatten() {
        let Some(id)=row["source_id"].as_str() else {continue};
        if a.likes.get(id).is_some_and(|l|l.pending){continue;}
        a.likes.insert(id.into(),Like{liked:row["liked"].as_bool().unwrap_or_else(||row["liked"].as_i64()==Some(1)),
            changed:(row["updated"].as_f64().unwrap_or(0.0)*1000.0) as i64,..Like::default()});
    }
    a.aliases=response["mappings"].as_array().into_iter().flatten().filter_map(|r|{
        let sid=r["source_id"].as_str()?;
        if !a.likes.contains_key(sid) && !super::is_virtual(sid){return None;}
        Some((r["uploaded_id"].as_str()?.to_owned(),sid.to_owned()))
    }).collect();
    if serde_json::to_vec(&s).unwrap()!=before {save(&s)?;}Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aliases_tombstones_and_account_order_are_preserved() {
        let mut a=Account::default();a.aliases.insert("upload".into(),"virtual".into());
        a.likes.insert("virtual".into(),Like{liked:false,..Like::default()});
        assert_eq!(merge(&a,vec!["upload".into(),"other".into()]),vec!["other"]);
        a.likes.get_mut("virtual").unwrap().liked=true;
        assert_eq!(merge(&a,vec!["upload".into(),"virtual".into(),"other".into()]),vec!["virtual","other"]);
        assert_eq!(merge(&Account::default(),vec!["upload".into()]),vec!["upload"]);
    }
    #[test]
    fn disk_roundtrip_keeps_accounts_outbox_and_unlike_tombstones() {
        let dir=std::env::temp_dir().join(format!("fkc-likes-test-{}",nonce().unwrap()));
        let mut s=State::default();s.accounts.entry("one".into()).or_default().likes.insert("v".into(),Like{
            liked:false,changed:123,operation:"a".repeat(64),pending:true});
        s.accounts.entry("two".into()).or_default().likes.insert("v".into(),Like{liked:true,..Like::default()});
        save_at(&dir,&s).unwrap();let loaded=load_at(&dir.join("fkc-likes.json")).unwrap();
        assert!(loaded.accounts["one"].likes["v"].pending);assert!(!loaded.accounts["one"].likes["v"].liked);
        assert!(loaded.accounts["two"].likes["v"].liked);
        std::fs::write(dir.join("fkc-likes.json"),"broken").unwrap();
        assert!(load_at(&dir.join("fkc-likes.json")).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("fkc-likes.json")).unwrap(),"broken");
        let _=std::fs::remove_dir_all(dir);
    }
}
