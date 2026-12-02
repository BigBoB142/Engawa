use crate::database::Db;
use serde::Serialize;
use serde_json::Value;
use tauri::State;
use url::Url;

#[derive(Serialize)]
pub struct Snapshot {
    pub mode: &'static str,
    pub items: Vec<Value>,
    pub sources: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

pub fn validate_server(input: &str) -> Result<String, String> {
    if input.trim().is_empty() {
        return Ok(String::new());
    }
    if input.len() > 2048 || input.chars().any(|c| c.is_control() || c == char::from(92)) {
        return Err("Некорректный адрес сервера.".into());
    }
    let url = Url::parse(input.trim()).map_err(|_| "Укажите полный URL сервера.".to_string())?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if (url.scheme() != "https" && !(local && url.scheme() == "http"))
        || url.host_str().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Используйте HTTPS; HTTP разрешён только для localhost.".into());
    }
    Ok(input.trim().trim_end_matches('/').into())
}

fn fields(value: &Value, names: &[&str]) -> bool {
    names.iter().all(|field| value[*field].is_string())
}

pub fn valid_https(s: &str) -> bool {
    s.len() <= 8192
        && !s
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == char::from(92))
        && Url::parse(s).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host().is_some_and(|host| match host {
                    url::Host::Domain(domain) => {
                        domain.trim_end_matches('.').contains('.')
                            && !domain.trim_end_matches('.').ends_with(".localhost")
                            && !domain.trim_end_matches('.').ends_with(".local")
                    }
                    url::Host::Ipv4(ip) => {
                        !(ip.is_private()
                            || ip.is_loopback()
                            || ip.is_link_local()
                            || ip.is_unspecified()
                            || ip.is_multicast()
                            || ip.is_broadcast())
                    }
                    url::Host::Ipv6(ip) => {
                        !(ip.is_loopback()
                            || ip.is_unspecified()
                            || ip.is_multicast()
                            || ip.is_unique_local()
                            || ip.is_unicast_link_local()
                            || ip.to_ipv4().is_some())
                    }
                })
                && url.fragment().is_none()
                && url.username().is_empty()
                && url.password().is_none()
        })
}

fn validate_entry(item: &Value) -> bool {
    fields(
        item,
        &[
            "id",
            "title",
            "originalTitle",
            "description",
            "type",
            "status",
            "poster",
        ],
    ) && item["year"].as_u64().is_some()
        && item["genres"]
            .as_array()
            .is_some_and(|list| list.iter().all(Value::is_string))
        && ["poster", "banner"].iter().all(|key| {
            item[*key].is_null()
                || item[*key]
                    .as_str()
                    .is_some_and(|s| s.is_empty() || valid_https(s))
        })
        && (item["aliases"].is_null()
            || item["aliases"]
                .as_array()
                .is_some_and(|list| list.iter().all(Value::is_string)))
        && item["seasons"].as_array().is_some_and(|seasons| {
            seasons.iter().all(|season| {
                season["number"].as_u64().is_some()
                    && season["episodes"].as_array().is_some_and(|episodes| {
                        episodes.iter().all(|episode| {
                            fields(episode, &["id", "title"])
                                && episode["number"].as_u64().is_some()
                                && episode["media"].as_array().is_some_and(|options| {
                                    options.iter().all(|media| {
                                        fields(media, &["id", "studio", "source", "quality"])
                                            && (media["version"].is_null()
                                                || media["version"].is_string())
                                            && media["url"].as_str().is_some_and(|u| {
                                                valid_https(u)
                                                    || (u == "engawa:reel"
                                                        && item["id"] == "engawa-reel")
                                            })
                                    })
                                })
                        })
                    })
            })
        })
}

fn decode(body: &str, mode: &'static str) -> Result<Snapshot, String> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| "Сервер вернул некорректный JSON.".to_owned())?;
    let items = value["items"]
        .as_array()
        .ok_or("В ответе сервера отсутствует каталог.")?;
    let sources = value["sources"]
        .as_array()
        .ok_or("В ответе сервера отсутствуют источники.")?;
    if !items.iter().all(validate_entry)
        || !sources
            .iter()
            .all(|s| fields(s, &["id", "name", "type", "status"]))
    {
        return Err("Формат данных каталога не поддерживается.".into());
    }
    Ok(Snapshot {
        mode,
        items: items.clone(),
        sources: sources.clone(),
        warning: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_server_scheme_and_remote_media() {
        assert!(validate_server("http://127.0.0.1:8080").is_ok());
        assert!(validate_server("http://example.invalid").is_err());
        assert!(validate_server("https://name:password@example.invalid").is_err());
        let mut item = json!({"id":"a","title":"Title","originalTitle":"","description":"","year":2020,"type":"TV","status":"","genres":[],"poster":"","seasons":[{"number":1,"episodes":[{"id":"one","number":1,"title":"","media":[{"id":"a","studio":"A","source":"B","quality":"720p","url":"https://example.invalid/video.mp4"}]}]}]});
        assert!(validate_entry(&item));
        item["seasons"][0]["episodes"][0]["media"][0]["url"] = json!(r"C:\\Videos\\private.mp4");
        assert!(!validate_entry(&item));
        assert!(decode(r#"{"items":[null],"sources":[]}"#, "online").is_err());
    }
}

#[tauri::command]
pub async fn catalog_snapshot(db: State<'_, Db>) -> Result<Snapshot, String> {
    let server = db
        .setting("server")
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let server = validate_server(&server)?;
    if server.is_empty() {
        return Ok(local(None));
    }
    let cache = db
        .cached(&server)
        .unwrap_or_else(|_| {
            eprintln!("event=catalog_cache_read_failed");
            None
        })
        .filter(|(_, body)| body.len() <= 16 * 1024 * 1024 && decode(body, "cached").is_ok());
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client.get(format!("{server}/v1/catalog"));
    if let Some((etag, _)) = cache.as_ref().filter(|(tag, _)| !tag.is_empty()) {
        request = request.header("If-None-Match", etag);
    }
    let remote = async {
        let response = request
            .send()
            .await
            .map_err(|_| "Нет связи с сервером каталога.".to_string())?;
        if response.status() == reqwest::StatusCode::NOT_MODIFIED {
            return decode(&cache.as_ref().ok_or("Кэш не найден.")?.1, "online");
        }
        if !response.status().is_success() {
            return Err(format!(
                "Сервер каталога: HTTP {}.",
                response.status().as_u16()
            ));
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let mut response = response;
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "Ответ сервера прерван.")?
        {
            if body.len() + chunk.len() > 16 * 1024 * 1024 {
                return Err("Ответ сервера слишком большой.".into());
            }
            body.extend_from_slice(&chunk);
        }
        let body = std::str::from_utf8(&body).map_err(|_| "Некорректная кодировка каталога.")?;
        let mut result = decode(body, "online")?;
        if db.cache(&server, &etag, body).is_err() {
            eprintln!("event=catalog_cache_write_failed");
            result.warning = Some("Не удалось обновить локальный кэш каталога.".into());
        }
        Ok(result)
    }
    .await;
    Ok(match remote {
        Ok(snapshot) => snapshot,
        Err(error) => {
            eprintln!("event=catalog_fetch_failed");
            if let Some(mut snapshot) = cache.and_then(|(_, body)| decode(&body, "cached").ok()) {
                snapshot.warning = Some(error);
                snapshot
            } else {
                local(Some(error))
            }
        }
    })
}

fn local(warning: Option<String>) -> Snapshot {
    Snapshot {
        mode: "local",
        items: vec![],
        sources: vec![],
        warning,
    }
}
