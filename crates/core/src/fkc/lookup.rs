//! Яндекс отвергает пакет с виртуальными ID каталога кодом 400. Сохраняем
//! восстановленные записи и отдельно запрашиваем оставшиеся настоящие ID.
use serde_json::Value;

pub fn values(
    ids: &[String],
    local: &[Value],
    mut fetch: impl FnMut(&[String]) -> Result<Value, String>,
) -> Result<Vec<Value>, String> {
    let response = match fetch(ids) {
        Ok(v) => v,
        Err(e) if e.starts_with("HTTP 404") => Value::Array(Vec::new()),
        Err(e) if e.starts_with("HTTP 400") => {
            let missing: Vec<_> = ids
                .iter()
                .zip(local)
                .filter(|(_, t)| !complete(t))
                .map(|(id, _)| id.clone())
                .collect();
            if missing.len() == ids.len() {
                return Err(e);
            }
            if missing.is_empty() {
                Value::Array(Vec::new())
            } else {
                fetch(&missing)?
            }
        }
        Err(e) => return Err(e),
    };
    let found = response.as_array().cloned().unwrap_or_default();
    Ok(ids
        .iter()
        .zip(local)
        .map(|(id, fallback)| {
            let id = id.split(':').next().unwrap_or(id);
            found
                .iter()
                .find(|t| {
                    t.get("id").is_some_and(|v| {
                        v.as_str().is_some_and(|v| v == id)
                            || v.as_u64().is_some_and(|v| v.to_string() == id)
                    })
                })
                .cloned()
                .unwrap_or_else(|| fallback.clone())
        })
        .collect())
}
fn complete(t: &Value) -> bool {
    t.get("available").and_then(Value::as_bool) == Some(true)
        && t.get("title")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        && t.get("artists")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn virtual_ids_do_not_hide_normal_tracks_or_change_the_requested_order() {
        let ids = vec!["600000001000087".into(), "7:9".into()];
        let local = vec![
            json!({"id":"600000001000087","title":"Гоша рубчинский","artists":[{"id":5330511,"name":"FACE"}],"available":true}),
            json!({"id":"7","available":false}),
        ];
        let mut calls = Vec::new();
        let tracks = values(&ids, &local, |ids| {
            calls.push(ids.to_vec());
            if ids.len() == 2 {
                Err("HTTP 400 Bad Request: Parameters requirements are not met".into())
            } else {
                Ok(json!([{"id":7,"title":"Server track","available":true}]))
            }
        })
        .unwrap();
        assert_eq!(calls, vec![ids, vec!["7:9".to_string()]]);
        assert_eq!(tracks[0]["title"], "Гоша рубчинский");
        assert_eq!(tracks[1]["title"], "Server track");
    }
    #[test]
    fn authentication_and_network_errors_are_never_hidden() {
        let ids = vec!["1".into()];
        let local = vec![json!({"id":"1","title":"Local","artists":[{}],"available":true})];
        for error in ["HTTP 401 Unauthorized", "сеть: timeout"] {
            assert_eq!(
                values(&ids, &local, |_| Err(error.into())).unwrap_err(),
                error
            );
        }
    }
}
