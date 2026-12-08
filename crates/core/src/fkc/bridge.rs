//! Optional site connection. Never sends the Yandex OAuth token to the bridge.
use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD,Engine};
use serde_json::json;
use sha2::{Digest,Sha256};
use std::sync::{Mutex,Once};

const ORIGIN: &str="https://soundcloudexport.ssq.gripe";
static UID: Mutex<String>=Mutex::new(String::new());
static STATUS: Mutex<String>=Mutex::new(String::new());
static START: Once=Once::new();
static SYNC: Mutex<()>=Mutex::new(());

fn token() -> Option<String> {
    let raw=std::fs::read(crate::config::dir().join("fkc-site.json")).ok()?;
    let d:Value=serde_json::from_slice(&raw).ok()?;
    d["sealed"].as_str().and_then(crate::config::open_service).or_else(||d["private_token"].as_str().map(str::to_owned))
}
fn save_token(token: &str) -> Res<()> {
    let data=match crate::config::seal_service(token) {Some(s)=>json!({"sealed":s}),None=>json!({"private_token":token})};
    let dir=crate::config::dir();std::fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
    let temp=dir.join("fkc-site.tmp");crate::config::write_private(&temp,&serde_json::to_vec(&data).unwrap()).map_err(|e|e.to_string())?;
    std::fs::rename(temp,dir.join("fkc-site.json")).map_err(|e|e.to_string())
}
fn post(path: &str,body: &Value,bearer: Option<&str>) -> Res<Value> {
    let mut request=http().post(format!("{ORIGIN}{path}")).header("X-Bridge-Request","1").json(body);
    if let Some(token)=bearer {request=request.bearer_auth(token);}
    let r=request.send().map_err(|_|"Нет связи с сайтом сервиса".to_owned())?;
    let status=r.status();let value:Value=r.json().map_err(|_|"Сайт вернул некорректный ответ".to_owned())?;
    if !status.is_success(){return Err(value["detail"].as_str().unwrap_or("Не удалось выполнить запрос к сайту").to_owned());}
    Ok(value)
}
fn rpc(op: &str,payload: Value) -> Res<Value> {
    let token=token().ok_or("Подключите сайт в настройках F_ckCensor")?;
    post("/api/extension/rpc",&json!({"operation":op,"payload":payload}),Some(&token))
}
pub fn status() -> String {
    let s=STATUS.lock().unwrap();
    if !s.is_empty(){return s.clone();}
    if token().is_some(){"Сайт подключён".into()}else{"Сайт не подключён. Лайки сохраняются на этом устройстве.".into()}
}
pub fn connected() -> bool { token().is_some() }
pub fn connect(open: impl FnOnce(&str)) -> Res<()> {
    let verifier=URL_SAFE_NO_PAD.encode(Sha256::digest(local_likes::nonce()?.as_bytes()));
    let challenge=URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let start=post("/api/extension/pair/start",&json!({"challenge":challenge,"client":"desktop"}),None)?;
    let path=start["authorize_path"].as_str().filter(|s|s.starts_with("/extension/connect?request=")).ok_or("Некорректная ссылка подключения")?;
    *STATUS.lock().unwrap()=format!("Код подключения: {}. Подтвердите вход на сайте.",start["code"].as_str().unwrap_or(""));
    open(&format!("{ORIGIN}{path}"));
    for _ in 0..120 {
        std::thread::sleep(Duration::from_secs(3));
        let response=post("/api/extension/pair/token",&json!({"request_id":start["request_id"],"verifier":verifier}),None)?;
        if response["pending"]==true {continue;}
        let token=response["token"].as_str().ok_or("Не получен доступ сайта")?;
        save_token(token)?;*STATUS.lock().unwrap()="Сайт подключён".into();
        let uid=UID.lock().unwrap().clone();if !uid.is_empty(){sync(&uid)?;}
        return Ok(());
    }
    Err("Время подключения истекло. Начните вход заново.".into())
}
pub fn disconnect() -> Res<()> {
    if token().is_some(){let _=rpc("logout",json!({}));}
    match std::fs::remove_file(crate::config::dir().join("fkc-site.json")) {Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.to_string())}
    crate::config::forget_service();*STATUS.lock().unwrap()=String::new();Ok(())
}
pub fn activate(uid: &str) {
    *UID.lock().unwrap()=uid.into();
    START.call_once(||{std::thread::spawn(||loop{
        let uid=UID.lock().unwrap().clone();
        if !uid.is_empty() && token().is_some() {
            if let Err(e)=sync(&uid){*STATUS.lock().unwrap()=e;}
        }
        std::thread::sleep(Duration::from_secs(30));
    });});
}
pub fn sync(uid: &str) -> Res<()> {
    let _sync=SYNC.lock().unwrap();
    let response=rpc("desktopSync",local_likes::pending(uid)?)?;
    local_likes::accept(uid,&response)?;*STATUS.lock().unwrap()="Сайт подключён · лайки синхронизированы".into();Ok(())
}
pub fn report(t: &crate::api::Track) -> Res<String> {
    let uid=UID.lock().unwrap().clone();let sid=local_likes::source_id(&uid,&t.id);
    if !sid.chars().all(|c|c.is_ascii_digit()){return Err("Для репорта нужна исходная запись Яндекса. Обновите синхронизацию с сайтом.".into());}
    let bearer=token();
    let r=post("/api/desktop/report",&report_payload(t,&sid),bearer.as_deref())?;
    Ok(r["message"].as_str().unwrap_or("Репорт отправлен").into())
}
pub fn report_label(t:&crate::api::Track) -> &'static str {
    if t.fkc_replacement.is_some(){"Замена содержит цензуру"}else{"Сообщить о цензуре"}
}
fn report_payload(t:&crate::api::Track,sid:&str)->Value {
    let replacement=t.fkc_replacement.as_ref();
    json!({"source_id":sid,"title":t.title,"artist":t.artists,"album_id":t.album_id,
        "kind":if replacement.is_some(){"replacement"}else{"original"},
        "replacement_url":replacement.map(|r|r.url.as_str()),"replacement_source":replacement.map(|r|r.source.as_str())})
}
pub fn report_discography(id:&str,name:&str) -> Res<String> {
    let bearer=token();
    let value=post("/api/desktop/discography",&json!({"artist_id":id,"artist":name}),bearer.as_deref())?;
    Ok(value["message"].as_str().unwrap_or("Заявка на проверку дискографии создана").into())
}
pub fn rebuild(uid: &str) -> Res<String> {
    sync(uid)?;
    let r=rpc("desktopRebuild",json!({"uid":uid}))?;
    Ok(r["message"].as_str().unwrap_or("Пересборка запланирована").into())
}

#[cfg(test)]
mod report_tests {
    use super::*;
    #[test]
    fn replacement_report_keeps_exact_revision_and_original_reports_have_no_source() {
        let mut track=crate::api::parse_track(&json!({"id":42,"title":"Track","artists":[{"id":7,"name":"Artist"}]})).unwrap();
        assert_eq!(report_label(&track),"Сообщить о цензуре");
        assert_eq!(report_payload(&track,"42")["kind"],"original");
        track.fkc_replacement=Some(Box::new(crate::fkc::Replacement{url:"https://example.test/audio?v=old".into(),source:"Chosen base".into(),title:None,duration_ms:None}));
        let payload=report_payload(&track,"42");assert_eq!(payload["kind"],"replacement");
        assert_eq!(payload["replacement_url"],"https://example.test/audio?v=old");
        assert_eq!(payload["replacement_source"],"Chosen base");assert_eq!(report_label(&track),"Замена содержит цензуру");
    }
}
