use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

#[derive(Serialize)]
pub struct Item {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) cover: String,
    #[serde(rename = "coverAlternatives", skip_serializing_if = "Vec::is_empty")]
    cover_alternatives: Vec<String>,
    kind: &'static str,
    #[serde(rename = "artistId", skip_serializing_if = "Option::is_none")]
    artist_id: Option<String>,
}

#[derive(Serialize)]
pub struct CollectionDetails {
    cover: String,
    #[serde(rename = "coverAlternatives", skip_serializing_if = "Vec::is_empty")]
    cover_alternatives: Vec<String>,
    tracks: Vec<Item>,
}

#[derive(Serialize)]
pub struct ArtistSection {
    title: String,
    kind: &'static str,
    items: Vec<Item>,
    #[serde(rename = "browseId", skip_serializing_if = "Option::is_none")]
    browse_id: Option<String>,
    #[serde(rename = "browseParams", skip_serializing_if = "Option::is_none")]
    browse_params: Option<String>,
    #[serde(rename = "playPlaylistId", skip_serializing_if = "Option::is_none")]
    play_playlist_id: Option<String>,
}

#[derive(Serialize)]
pub struct ArtistPage {
    id: String,
    name: String,
    banner: String,
    subscribers: String,
    #[serde(rename = "monthlyListeners")]
    monthly_listeners: String,
    #[serde(rename = "shufflePlaylistId", skip_serializing_if = "Option::is_none")]
    shuffle_playlist_id: Option<String>,
    #[serde(rename = "radioPlaylistId", skip_serializing_if = "Option::is_none")]
    radio_playlist_id: Option<String>,
    sections: Vec<ArtistSection>,
}

fn artwork(value: &Value) -> (String, Vec<String>) {
    fn collect(node: &Value, urls: &mut Vec<(u64, String)>) {
        if let Some(items) = node.as_array() {
            for item in items {
                collect(item, urls);
            }
            return;
        }
        let Some(object) = node.as_object() else { return };
        if let Some(raw) = object.get("url").and_then(Value::as_str) {
            let url = if raw.starts_with("//") { format!("https:{raw}") } else { raw.to_owned() };
            if url.starts_with("https://") && url.len() <= 4096 {
                urls.push((node["width"].as_u64().unwrap_or(0), url));
            }
        }
        for (key, child) in object {
            if matches!(key.as_str(), "thumbnail" | "thumbnails" | "sources" | "image")
                || (key.ends_with("Renderer") && key.to_ascii_lowercase().contains("thumbnail"))
            {
                collect(child, urls);
            }
        }
    }

    let mut urls = Vec::new();
    for key in ["thumbnailRenderer", "thumbnail", "thumbnails", "image"] {
        collect(&value[key], &mut urls);
    }
    // Pick a thumbnail large enough for the shelf without downloading the full-size header.
    urls.sort_by_key(|(width, _)| {
        if *width >= 220 { (0, *width) } else if *width > 0 { (1, 220 - width) } else { (2, 0) }
    });
    let mut seen = HashSet::new();
    let mut urls = urls.into_iter().map(|(_, url)| url).filter(|url| seen.insert(url.clone())).take(3);
    (urls.next().unwrap_or_default(), urls.collect())
}

#[derive(Serialize)]
pub struct Shelf {
    title: String,
    pub(crate) items: Vec<Item>,
}

fn sha1_hex(input: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (input.len() as u64) * 8;
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    format!("{:08x}{:08x}{:08x}{:08x}{:08x}", h[0], h[1], h[2], h[3], h[4])
}

#[derive(Clone, Default)]
struct YtmSessionMeta {
    auth_user: String,
    page_id: Option<String>,
    visitor_data: Option<String>,
    api_key: Option<String>,
    client_version: String,
}

#[derive(Clone)]
struct YtmCookies {
    cookie: String,
    sapisid: Option<String>,
    sapisid_1p: Option<String>,
    sapisid_3p: Option<String>,
    meta: YtmSessionMeta,
}

enum CachedYtmAuth {
    Found(YtmCookies, std::time::Instant),
    Empty(std::time::Instant),
}

static YTM_AUTH_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<CachedYtmAuth>>> =
    std::sync::OnceLock::new();
static YTM_AUTH_PROBE_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> =
    std::sync::OnceLock::new();

pub(crate) fn clear_auth_cache() {
    if let Some(cache) = YTM_AUTH_CACHE.get() {
        if let Ok(mut guard) = cache.lock() {
            *guard = None;
        }
    }
}

fn extract_ytcfg_str(html: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":\"");
    let start = html.find(&needle)? + needle.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    let val = rest[..end].trim();
    if val.is_empty() { None } else { Some(val.to_owned()) }
}

fn fetch_ytm_session_meta(cookie: &str) -> YtmSessionMeta {
    let mut meta = YtmSessionMeta {
        auth_user: "0".into(),
        page_id: None,
        visitor_data: None,
        api_key: None,
        client_version: "1.20251119.01.00".into(),
    };
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false);
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    let agent: ureq::Agent = builder.build().into();
    let Ok(mut resp) = agent
        .get("https://music.youtube.com/")
        .header("Cookie", cookie)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .call()
    else {
        return meta;
    };
    let Ok(html) = resp.body_mut().with_config().limit(2_500_000).read_to_string() else {
        return meta;
    };
    if let Some(v) = extract_ytcfg_str(&html, "SESSION_INDEX") {
        meta.auth_user = v;
    }
    if let Some(v) = extract_ytcfg_str(&html, "DELEGATED_SESSION_ID") {
        meta.page_id = Some(v);
    }
    if let Some(v) = extract_ytcfg_str(&html, "VISITOR_DATA") {
        meta.visitor_data = Some(v);
    }
    if let Some(v) = extract_ytcfg_str(&html, "INNERTUBE_API_KEY") {
        meta.api_key = Some(v);
    }
    if let Some(v) = extract_ytcfg_str(&html, "INNERTUBE_CLIENT_VERSION") {
        meta.client_version = v;
    }
    meta
}

fn build_sapisid_auth(c: &YtmCookies) -> Option<(String, String)> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let origin = "https://music.youtube.com";
    let mut parts = Vec::new();
    if let Some(sid) = c.sapisid.as_deref().or(c.sapisid_3p.as_deref()) {
        let h = sha1_hex(format!("{ts} {sid} {origin}").as_bytes());
        parts.push(format!("SAPISIDHASH {ts}_{h}"));
    }
    if let Some(sid1) = c.sapisid_1p.as_deref() {
        let h1 = sha1_hex(format!("{ts} {sid1} {origin}").as_bytes());
        parts.push(format!("SAPISID1PHASH {ts}_{h1}"));
    }
    if let Some(sid3) = c.sapisid_3p.as_deref() {
        let h3 = sha1_hex(format!("{ts} {sid3} {origin}").as_bytes());
        parts.push(format!("SAPISID3PHASH {ts}_{h3}"));
    }
    if parts.is_empty() {
        return None;
    }
    Some((c.cookie.clone(), parts.join(" ")))
}

fn extract_cookies_from_window(win: &tauri::WebviewWindow) -> Option<YtmCookies> {
    let cookies = win
        .cookies_for_url("https://music.youtube.com/".parse().ok()?)
        .ok()?;
    let mut sapisid: Option<String> = None;
    let mut sapisid_1p: Option<String> = None;
    let mut sapisid_3p: Option<String> = None;
    let mut pairs = Vec::new();
    for c in &cookies {
        let name = c.name();
        let val = c.value();
        if !name.is_empty() && !val.is_empty() {
            match name {
                "SAPISID" => sapisid = Some(val.to_owned()),
                "__Secure-1PAPISID" => sapisid_1p = Some(val.to_owned()),
                "__Secure-3PAPISID" => sapisid_3p = Some(val.to_owned()),
                _ => {}
            }
            pairs.push(format!("{name}={val}"));
        }
    }
    if pairs.is_empty() || (sapisid.is_none() && sapisid_3p.is_none() && sapisid_1p.is_none()) {
        return None;
    }
    let cookie = pairs.join("; ");
    Some(YtmCookies {
        cookie,
        sapisid,
        sapisid_1p,
        sapisid_3p,
        meta: YtmSessionMeta {
            auth_user: "0".into(),
            page_id: None,
            visitor_data: None,
            api_key: None,
            client_version: "1.20251119.01.00".into(),
        },
    })
}

/// True when the shared (default) cookie store still holds a signed-in YouTube/Google session.
/// Only meaningful on macOS/Linux-style shared stores where account webviews reuse `main`'s cookies.
pub(crate) fn shared_store_has_session(app: &tauri::AppHandle) -> bool {
    use tauri::Manager;
    app.get_webview_window("main")
        .and_then(|win| extract_cookies_from_window(&win))
        .is_some()
}

fn has_open_account_window(app: &tauri::AppHandle) -> bool {
    use tauri::Manager;
    ["music-account", "account-home", "ytm-web", "account-collection"]
        .iter()
        .any(|label| app.get_webview_window(label).is_some())
}

fn check_cached_ytm_auth(
    app: &tauri::AppHandle,
    with_meta: bool,
) -> Option<Option<(String, String, YtmSessionMeta)>> {
    let cache = YTM_AUTH_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    let mut cached_found = None;
    if let Ok(guard) = cache.lock() {
        match guard.as_ref() {
            Some(CachedYtmAuth::Found(cookies, fetched_at))
                if fetched_at.elapsed() < Duration::from_secs(900) =>
            {
                cached_found = Some(cookies.clone());
            }
            Some(CachedYtmAuth::Empty(checked_at))
                if checked_at.elapsed() < Duration::from_secs(15)
                    && !has_open_account_window(app) =>
            {
                return Some(None);
            }
            _ => {}
        }
    }
    if let Some(mut cookies) = cached_found {
        if with_meta && cookies.meta.visitor_data.is_none() && cookies.meta.page_id.is_none() {
            cookies.meta = fetch_ytm_session_meta(&cookies.cookie);
            if let Ok(mut guard) = cache.lock() {
                if let Some(CachedYtmAuth::Found(existing, _)) = guard.as_mut() {
                    existing.meta = cookies.meta.clone();
                }
            }
        }
        return Some(build_sapisid_auth(&cookies).map(|(c, a)| (c, a, cookies.meta)));
    }
    None
}

fn ytm_auth_session(app: &tauri::AppHandle, with_meta: bool) -> Option<(String, String, YtmSessionMeta)> {
    use tauri::Manager;
    if let Some(cached) = check_cached_ytm_auth(app, with_meta) {
        return cached;
    }

    // Serialize probing so concurrent callers cannot close an in-flight `ytm-auth-probe`
    // webview while another thread is calling `cookies_for_url()` on it.
    let _probe_guard = YTM_AUTH_PROBE_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .ok()?;
    if let Some(cached) = check_cached_ytm_auth(app, with_meta) {
        return cached;
    }

    let cache = YTM_AUTH_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    for label in ["music-account", "account-home", "ytm-web", "account-collection", "main"] {
        if let Some(win) = app.get_webview_window(label) {
            if let Some(mut cookies) = extract_cookies_from_window(&win) {
                if with_meta {
                    cookies.meta = fetch_ytm_session_meta(&cookies.cookie);
                }
                let (c, a) = build_sapisid_auth(&cookies)?;
                let meta = cookies.meta.clone();
                if let Ok(mut guard) = cache.lock() {
                    *guard = Some(CachedYtmAuth::Found(cookies, std::time::Instant::now()));
                }
                return Some((c, a, meta));
            }
        }
    }

    // Probe persisted WebView2/WebKitGTK `music-account` profile when no account window is open.
    // On macOS, WKWebView ignores `.data_directory()` and shares the default cookie store
    // already checked above via `"main"`.
    #[cfg(not(target_os = "macos"))]
    {
        use tauri::{WebviewUrl, WebviewWindowBuilder};
        if let Some(dir) = app.path().app_local_data_dir().ok().map(|d| d.join("music-account")) {
            if dir.is_dir() {
                if let Some(old) = app.get_webview_window("ytm-auth-probe") {
                    let _ = old.close();
                    std::thread::sleep(Duration::from_millis(60));
                }
                if let Ok(url) = "https://music.youtube.com/robots.txt".parse() {
                    if let Ok(win) = WebviewWindowBuilder::new(app, "ytm-auth-probe", WebviewUrl::External(url))
                        .visible(false)
                        .focused(false)
                        .data_directory(dir)
                        .on_navigation(|u| {
                            u.scheme() == "https"
                                && u.host_str()
                                    .is_some_and(|h| h == "music.youtube.com" || h.ends_with(".youtube.com"))
                        })
                        .build()
                    {
                        let mut found = None;
                        for _ in 0..15 {
                            if let Some(cookies) = extract_cookies_from_window(&win) {
                                found = Some(cookies);
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        let _ = win.close();
                        if let Some(mut cookies) = found {
                            if with_meta {
                                cookies.meta = fetch_ytm_session_meta(&cookies.cookie);
                            }
                            let (c, a) = build_sapisid_auth(&cookies)?;
                            let meta = cookies.meta.clone();
                            if let Ok(mut guard) = cache.lock() {
                                *guard = Some(CachedYtmAuth::Found(cookies, std::time::Instant::now()));
                            }
                            return Some((c, a, meta));
                        }
                    }
                }
            }
        }
    }

    if let Ok(mut guard) = cache.lock() {
        *guard = Some(CachedYtmAuth::Empty(std::time::Instant::now()));
    }
    None
}

pub(crate) fn ytm_auth_headers(app: &tauri::AppHandle) -> Option<(String, String)> {
    ytm_auth_session(app, false).map(|(c, a, _)| (c, a))
}

fn request_ytm_authed_strict(
    endpoint: &str,
    mut body: Value,
    hl: &str,
    cookie: &str,
    auth_hdr: &str,
    meta: &YtmSessionMeta,
) -> Result<Value, String> {
    let lang = if hl.trim().is_empty() { "en" } else { hl.trim() };
    let mut ctx = json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": meta.client_version,
            "hl": lang
        }
    });
    if let Some(ref pid) = meta.page_id {
        ctx["user"] = json!({ "onBehalfOfUser": pid });
    }
    body["context"] = ctx;
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false);
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    let agent: ureq::Agent = builder.build().into();
    let url = match meta.api_key.as_deref() {
        Some(key) if !key.is_empty() => {
            format!("https://music.youtube.com/youtubei/v1/{endpoint}?key={key}&prettyPrint=false")
        }
        _ => format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false"),
    };
    let mut req = agent
        .post(&url)
        .header("Cookie", cookie)
        .header("Authorization", auth_hdr)
        .header("Origin", "https://music.youtube.com")
        .header("Referer", "https://music.youtube.com/")
        .header("X-Origin", "https://music.youtube.com")
        .header("X-Goog-AuthUser", &meta.auth_user)
        .header("X-YouTube-Client-Name", "67")
        .header("X-YouTube-Client-Version", &meta.client_version)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36");
    if let Some(ref pid) = meta.page_id {
        req = req.header("X-Goog-PageId", pid);
    }
    if let Some(ref vd) = meta.visitor_data {
        req = req.header("X-Goog-Visitor-Id", vd);
    }
    let started = std::time::Instant::now();
    let mut resp = match req.send_json(body) {
        Ok(r) => {
            crate::stream_mode::record_sample(started.elapsed(), true);
            r
        }
        Err(e) => {
            crate::stream_mode::record_sample(started.elapsed(), false);
            return Err(format!("无法连接 YouTube Music · {e}"));
        }
    };
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let msg = json
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("请求被拒绝");
        return Err(format!("YouTube Music 接口错误（HTTP {status}）：{msg}"));
    }
    Ok(json)
}

pub(crate) fn request_hl_authed(
    endpoint: &str,
    body: Value,
    hl: &str,
    auth: Option<&(String, String)>,
) -> Result<Value, String> {
    if let Some((cookie, auth_hdr)) = auth {
        let lang = if hl.trim().is_empty() { "en" } else { hl.trim() };
        let mut req_body = body.clone();
        req_body["context"] =
            json!({"client":{"clientName":"WEB_REMIX","clientVersion":"1.20251119.01.00","hl":lang}});
        let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15)));
        if let Some(proxy_url) = crate::settings_tools::current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                builder = builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = builder.build().into();
        if let Ok(mut resp) = agent
            .post(format!("https://music.youtube.com/youtubei/v1/{endpoint}"))
            .header("Cookie", cookie)
            .header("Authorization", auth_hdr)
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .header("X-Origin", "https://music.youtube.com")
            .header("X-Goog-AuthUser", "0")
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .send_json(req_body)
        {
            if let Ok(val) = resp.body_mut().with_config().limit(8_000_000).read_json::<Value>() {
                return Ok(val);
            }
        }
    }
    request_hl(endpoint, body, hl)
}

pub(crate) fn request_hl(endpoint: &str, mut body: Value, hl: &str) -> Result<Value, String> {
    let lang = if hl.trim().is_empty() { "en" } else { hl.trim() };
    body["context"] =
        json!({"client":{"clientName":"WEB_REMIX","clientVersion":"1.20251119.01.00","hl":lang}});
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    let agent: ureq::Agent = builder.build().into();
    agent
        .post(format!("https://music.youtube.com/youtubei/v1/{endpoint}"))
        .send_json(body)
        .map_err(|e| format!("音乐服务请求失败 · {e}"))?
        .body_mut()
        .with_config()
        .limit(8_000_000)
        .read_json()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn report_ytm_playback(app: tauri::AppHandle, video_id: String) -> Result<bool, String> {
    if crate::desktop_settings::is_offline_mode(&app) {
        return Ok(false);
    }
    let vid = video_id.trim().to_owned();
    if vid.len() != 11 || !vid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Ok(false);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Some((cookie, auth_hdr)) = ytm_auth_headers(&app) else {
            return Ok(false);
        };
        let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(12)));
        if let Some(proxy_url) = crate::settings_tools::current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                builder = builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = builder.build().into();
        let body = json!({
            "videoId": vid,
            "context": {
                "client": {
                    "clientName": "WEB_REMIX",
                    "clientVersion": "1.20251119.01.00",
                    "hl": "en"
                }
            }
        });
        let mut resp = agent
            .post("https://music.youtube.com/youtubei/v1/player?prettyPrint=false")
            .header("Cookie", &cookie)
            .header("Authorization", &auth_hdr)
            .header("Origin", "https://music.youtube.com")
            .header("X-Origin", "https://music.youtube.com")
            .header("X-Goog-AuthUser", "0")
            .send_json(body)
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Ok(false);
        }
        let val: Value = resp
            .body_mut()
            .with_config()
            .limit(4_000_000)
            .read_json()
            .map_err(|e| e.to_string())?;
        let Some(base_url) = val["playbackTracking"]["videostatsPlaybackUrl"]["baseUrl"].as_str() else {
            return Ok(false);
        };
        let Ok(mut parsed) = url::Url::parse(base_url) else {
            return Ok(false);
        };
        let host = parsed.host_str().unwrap_or_default();
        if parsed.scheme() != "https"
            || !matches!(host, "s.youtube.com" | "www.youtube.com" | "music.youtube.com")
            || parsed.path() != "/api/stats/playback"
        {
            return Ok(false);
        }
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let cpn = &sha1_hex(format!("{nanos}:{vid}").as_bytes())[..16];
        parsed
            .query_pairs_mut()
            .append_pair("cpn", cpn)
            .append_pair("ver", "2")
            .append_pair("c", "WEB_REMIX")
            .append_pair("cver", "1.20251119.01.00");
        let ping = agent
            .get(parsed.as_str())
            .header("Cookie", &cookie)
            .header("Authorization", &auth_hdr)
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .header("X-Goog-AuthUser", "0")
            .call()
            .map_err(|e| e.to_string())?;
        Ok(ping.status().is_success())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn request(endpoint: &str, body: Value) -> Result<Value, String> {
    request_hl(endpoint, body, "en")
}

fn runs(value: &Value) -> String {
    if let Some(text) = value.as_str().or_else(|| value["simpleText"].as_str()) {
        return text.to_owned();
    }
    value["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["text"].as_str())
        .collect()
}

fn card(raw: &Value) -> Option<Item> {
    let row = raw
        .get("musicTwoRowItemRenderer")
        .or_else(|| raw.get("musicResponsiveListItemRenderer"))
        .or_else(|| raw.get("musicMultiRowListItemRenderer"))
        .or_else(|| raw.get("playlistPanelVideoRenderer"))
        .or_else(|| raw.get("musicCardShelfRenderer"))
        .or_else(|| raw.get("musicNavigationButtonRenderer"))?;
    let cols = &row["flexColumns"];
    let text = |i: usize| &cols[i]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let title_field = row
        .get("title")
        .or_else(|| row.get("buttonText"))
        .unwrap_or_else(|| text(0));
    let title = runs(title_field);
    if title.is_empty() {
        return None;
    }
    let endpoints = [
        &row["navigationEndpoint"],
        &title_field["runs"][0]["navigationEndpoint"],
        &row["overlay"],
        &row["thumbnailOverlay"],
        &row["onTap"],
        &row["clickCommand"],
    ];
    let direct_video = row
        .pointer("/playlistItemData/videoId")
        .or_else(|| row.get("videoId"))
        .and_then(Value::as_str)
        .filter(|id| crate::catalog::valid_id(id));
    let browse = endpoints.iter().find_map(|node| {
        find_text(node, "browseId")
            .filter(|id| id.starts_with("MPRE") || id.starts_with("VL") || id.starts_with("UC"))
    });
    let video = endpoints
        .iter()
        .find_map(|node| find_text(node, "videoId").filter(|id| crate::catalog::valid_id(id)));
    let playlist = endpoints
        .iter()
        .find_map(|node| find_text(node, "playlistId"));
    let is_video = row
        .get("aspectRatio")
        .and_then(Value::as_str)
        .is_some_and(|r| r.contains("RECTANGLE"))
        || find_text(row, "musicVideoType").is_some_and(|t| t == "MUSIC_VIDEO_TYPE_OMV" || t == "MUSIC_VIDEO_TYPE_UGC");
    let (id, kind) = match (direct_video, browse, video, playlist) {
        (Some(id), _, _, _) | (_, None, Some(id), _) => {
            (id.to_owned(), if is_video { "video" } else { "song" })
        }
        (_, Some(id), _, _) => (
            id.to_owned(),
            if id.starts_with("UC") {
                "artist"
            } else if id.starts_with("MPRE") {
                "album"
            } else {
                "playlist"
            },
        ),
        (_, _, _, Some(id)) => (
            if id.starts_with("VL") {
                id.to_owned()
            } else {
                format!("VL{id}")
            },
            "playlist",
        ),
        _ => return None,
    };
    let artist_id = if kind == "artist" {
        Some(id.clone())
    } else {
        extract_artist_browse_id(row)
    };
    let (cover, cover_alternatives) = artwork(row);
    let detail_candidates = [
        row.get("subtitle").map(runs).unwrap_or_default(),
        runs(text(1)),
        row.get("shortBylineText").map(runs).unwrap_or_default(),
        row.get("longBylineText").map(runs).unwrap_or_default(),
        row.get("secondTitle").map(runs).unwrap_or_default(),
        runs(text(2)),
    ];
    let detail = detail_candidates
        .into_iter()
        .map(|s| s.trim().to_owned())
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    Some(Item {
        id,
        title,
        detail,
        cover,
        cover_alternatives,
        kind,
        artist_id,
    })
}

fn valid_channel_id(id: &str) -> bool {
    id.starts_with("UC")
        && id.len() >= 10
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn extract_artist_browse_id(node: &Value) -> Option<String> {
    let mut found = None;
    visit(node, "browseEndpoint", &mut |ep| {
        if found.is_some() {
            return;
        }
        let page_type = ep["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"]
            .as_str()
            .unwrap_or_default();
        if let Some(bid) = ep["browseId"].as_str().filter(|id| valid_channel_id(id)) {
            if page_type.is_empty() || page_type == "MUSIC_PAGE_TYPE_ARTIST" || page_type == "MUSIC_PAGE_TYPE_USER_CHANNEL" {
                found = Some(bid.to_owned());
            }
        }
    });
    found
}

fn find_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    if let Some(obj) = value.as_object() {
        return obj
            .get(key)
            .and_then(Value::as_str)
            .or_else(|| obj.values().find_map(|v| find_text(v, key)));
    }
    value.as_array()?.iter().find_map(|v| find_text(v, key))
}

fn items(rows: &Value) -> Vec<Item> {
    let mut seen = HashSet::new();
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(card)
        .filter(|i| seen.insert(i.id.clone()))
        .collect()
}

pub(crate) fn visit(value: &Value, key: &str, f: &mut impl FnMut(&Value)) {
    match value {
        Value::Object(map) => {
            if let Some(v) = map.get(key) {
                f(v)
            } else {
                for v in map.values() {
                    visit(v, key, f)
                }
            }
        }
        Value::Array(list) => {
            for v in list {
                visit(v, key, f)
            }
        }
        _ => {}
    }
}

#[tauri::command]
pub async fn radio_tracks(id: String) -> Result<Vec<Item>, String> {
    if !crate::catalog::valid_id(&id) {
        return Err("无效的歌曲编号".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let response = request("next", json!({"videoId": id, "playlistId": format!("RDAMVM{id}")}))?;
        let mut tracks = Vec::new();
        let mut seen = HashSet::from([id]);
        visit(&response, "playlistPanelVideoRenderer", &mut |row| {
            if tracks.len() < 25 {
                let raw = json!({"playlistPanelVideoRenderer": row});
                if let Some(item) = card(&raw).filter(|item| item.kind == "song" && seen.insert(item.id.clone())) {
                    tracks.push(item);
                }
            }
        });
        Ok(tracks)
    }).await.map_err(|error| error.to_string())?
}

pub(crate) fn home_shelves(j: &Value) -> Vec<Shelf> {
    let mut shelves = Vec::new();
    walk_shelves(j, &mut shelves);
    shelves
}

fn walk_shelves(value: &Value, shelves: &mut Vec<Shelf>) {
    if let Some(list) = value.as_array() {
        for child in list {
            walk_shelves(child, shelves);
        }
        return;
    }
    let Some(map) = value.as_object() else { return };
    for (key, child) in map {
        let (title, rows) = match key.as_str() {
            "musicCarouselShelfRenderer" => (
                runs(&child["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]),
                &child["contents"],
            ),
            "musicImmersiveCarouselShelfRenderer" => (
                {
                    let t1 = runs(&child["header"]["musicImmersiveCarouselShelfBasicHeaderRenderer"]["title"]);
                    if !t1.is_empty() {
                        t1
                    } else {
                        let t2 = runs(&child["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]);
                        if !t2.is_empty() { t2 } else { runs(&child["title"]) }
                    }
                },
                &child["contents"],
            ),
            "musicShelfRenderer" | "musicPlaylistShelfRenderer" => (runs(&child["title"]), &child["contents"]),
            "gridRenderer" => (
                runs(&child["header"]["gridHeaderRenderer"]["title"]),
                &child["items"],
            ),
            _ => {
                walk_shelves(child, shelves);
                continue;
            }
        };
        let cards = items(rows);
        if !cards.is_empty() {
            shelves.push(Shelf {
                title: if title.is_empty() {
                    "推荐".into()
                } else {
                    title
                },
                items: cards,
            });
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RichSuggestions {
    pub queries: Vec<String>,
    pub items: Vec<Item>,
}

#[tauri::command]
pub async fn search_suggestions(app: tauri::AppHandle, query: String) -> Result<Vec<String>, String> {
    Ok(search_suggestions_rich(app, query).await?.queries)
}

#[tauri::command]
pub async fn search_suggestions_rich(app: tauri::AppHandle, query: String) -> Result<RichSuggestions, String> {
    let query = query.trim().to_owned();
    if query.is_empty() || query.chars().count() > 160 {
        return Ok(RichSuggestions {
            queries: vec![],
            items: vec![],
        });
    }
    tauri::async_runtime::spawn_blocking(move || {
        let auth = ytm_auth_headers(&app);
        let payload = request_hl_authed("music/get_search_suggestions", json!({"input":query}), "en", auth.as_ref())?;
        let mut queries = Vec::new();
        visit(&payload, "searchSuggestionRenderer", &mut |row| {
            let text = runs(&row["suggestion"]);
            if !text.is_empty() && queries.len() < 8 && !queries.contains(&text) {
                queries.push(text)
            }
        });
        let mut entity_items = Vec::new();
        let mut seen_ids = HashSet::new();
        visit(&payload, "musicResponsiveListItemRenderer", &mut |row| {
            if entity_items.len() >= 6 {
                return;
            }
            let wrapped = Value::Array(vec![json!({ "musicResponsiveListItemRenderer": row })]);
            for item in items(&wrapped) {
                if !item.id.is_empty() && seen_ids.insert(item.id.clone()) {
                    entity_items.push(item);
                }
            }
        });
        Ok(RichSuggestions {
            queries,
            items: entity_items,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn browse_shelves(explore: bool, releases: Option<bool>) -> Result<Vec<Shelf>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let j = request(
            "browse",
            json!({"browseId":if releases.unwrap_or(false) {"FEmusic_new_releases_albums"} else if explore {"FEmusic_explore"} else {"FEmusic_home"}}),
        )?;
        let out = home_shelves(&j);
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn browse_explore_section(section: String) -> Result<Vec<Shelf>, String> {
    let browse_id = match section.as_str() {
        "explore" => "FEmusic_explore",
        "charts" => "FEmusic_charts",
        "moods" => "FEmusic_moods_and_genres",
        "releases" => "FEmusic_new_releases_albums",
        _ => return Err("未知的探索栏目".into()),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let j = request("browse", json!({"browseId": browse_id}))?;
        Ok(home_shelves(&j))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SearchPageResult {
    pub top_result: Option<Item>,
    pub songs: Vec<Item>,
    pub videos: Vec<Item>,
    pub albums: Vec<Item>,
    pub artists: Vec<Item>,
    pub playlists: Vec<Item>,
    pub podcasts: Vec<Item>,
    pub did_you_mean: Option<String>,
    pub continuation: Option<String>,
    pub items: Vec<Item>,
}

fn find_search_continuation(root: &Value) -> Option<String> {
    let mut found = None;
    visit(root, "nextContinuationData", &mut |d| {
        if found.is_none() {
            if let Some(tok) = d["continuation"].as_str().filter(|s| !s.is_empty()) {
                found = Some(tok.to_owned());
            }
        }
    });
    if found.is_some() {
        return found;
    }
    visit(root, "continuationCommand", &mut |c| {
        if found.is_none() {
            if let Some(tok) = c["token"].as_str().filter(|s| !s.is_empty()) {
                found = Some(tok.to_owned());
            }
        }
    });
    found
}

fn find_did_you_mean(root: &Value) -> Option<String> {
    let mut corrected = None;
    for key in ["didYouMeanRenderer", "showingResultsForRenderer"] {
        visit(root, key, &mut |r| {
            if corrected.is_none() {
                let q = find_text(&r["correctedQueryEndpoint"], "query")
                    .map(str::to_owned)
                    .or_else(|| {
                        let t = runs(&r["correctedQuery"]);
                        if t.is_empty() { None } else { Some(t) }
                    });
                if let Some(val) = q.filter(|s| !s.trim().is_empty()) {
                    corrected = Some(val.trim().to_owned());
                }
            }
        });
    }
    corrected
}

#[tauri::command]
pub async fn search_unified(
    app: tauri::AppHandle,
    query: String,
    kind: Option<String>,
    continuation: Option<String>,
    hl: Option<String>,
) -> Result<SearchPageResult, String> {
    let q = query.trim().to_owned();
    let cont = continuation.filter(|s| !s.trim().is_empty());
    if cont.is_none() && (q.is_empty() || q.chars().count() > 200) {
        return Err("无效的查询".into());
    }
    let k = kind.unwrap_or_else(|| "all".into());
    let lang = hl.unwrap_or_else(|| "zh-CN".into());

    tauri::async_runtime::spawn_blocking(move || {
        let auth = ytm_auth_headers(&app);
        let mut out = SearchPageResult::default();
        if let Some(token) = cont {
            let j = request_hl_authed("search", json!({"continuation": token}), &lang, auth.as_ref())?;
            let mut seen = HashSet::new();
            for shelf_key in ["musicShelfContinuation", "musicShelfRenderer"] {
                visit(&j, shelf_key, &mut |s| {
                    for mut item in items(&s["contents"]) {
                        if !item.id.is_empty() && seen.insert(item.id.clone()) {
                            if k == "video" {
                                item.kind = "video".into();
                            } else if k == "song" {
                                item.kind = "song".into();
                            }
                            out.items.push(item);
                        }
                    }
                });
            }
            out.continuation = find_search_continuation(&j);
            return Ok(out);
        }

        if k == "all" {
            let j = request_hl_authed("search", json!({"query": &q}), &lang, auth.as_ref())?;
            out.did_you_mean = find_did_you_mean(&j);
            let mut seen_song = HashSet::new();
            let mut seen_video = HashSet::new();
            let mut seen_album = HashSet::new();
            let mut seen_artist = HashSet::new();
            let mut seen_pl = HashSet::new();
            let mut seen_pod = HashSet::new();

            // 1. Parse official Top Result (musicCardShelfRenderer)
            visit(&j, "musicCardShelfRenderer", &mut |card_shelf| {
                if out.top_result.is_none() {
                    let wrapped = json!({ "musicCardShelfRenderer": card_shelf });
                    if let Some(top) = card(&wrapped) {
                        out.top_result = Some(top);
                    }
                }
                for sub in items(&card_shelf["contents"]) {
                    if !sub.id.is_empty() {
                        match sub.kind {
                            "song" if seen_song.insert(sub.id.clone()) => out.songs.push(sub),
                            "video" if seen_video.insert(sub.id.clone()) => out.videos.push(sub),
                            "album" if seen_album.insert(sub.id.clone()) => out.albums.push(sub),
                            "artist" if seen_artist.insert(sub.id.clone()) => out.artists.push(sub),
                            "playlist" if seen_pl.insert(sub.id.clone()) => out.playlists.push(sub),
                            _ => {}
                        }
                    }
                }
            });

            // 2. Parse categorized musicShelfRenderers
            visit(&j, "musicShelfRenderer", &mut |s| {
                let heading = runs(&s["title"]).to_lowercase();
                let shelf_items = items(&s["contents"]);
                for mut item in shelf_items {
                    if item.id.is_empty() {
                        continue;
                    }
                    let is_pod_shelf = heading.contains("podcast") || heading.contains("播客") || heading.contains("episode") || heading.contains("单集");
                    if is_pod_shelf {
                        if seen_pod.insert(item.id.clone()) {
                            out.podcasts.push(item);
                        }
                        continue;
                    }
                    let is_vid_shelf = heading.contains("video") || heading.contains("影片") || heading.contains("视频");
                    if is_vid_shelf {
                        item.kind = "video".into();
                        if seen_video.insert(item.id.clone()) {
                            out.videos.push(item);
                        }
                        continue;
                    }
                    match item.kind {
                        "song" if seen_song.insert(item.id.clone()) => out.songs.push(item),
                        "video" if seen_video.insert(item.id.clone()) => out.videos.push(item),
                        "album" if seen_album.insert(item.id.clone()) => out.albums.push(item),
                        "artist" if seen_artist.insert(item.id.clone()) => out.artists.push(item),
                        "playlist" if seen_pl.insert(item.id.clone()) => out.playlists.push(item),
                        _ => {}
                    }
                }
            });
            out.continuation = find_search_continuation(&j);
            return Ok(out);
        }

        let params = match k.as_str() {
            "song" => "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
            "video" => "EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D",
            "album" => "EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D",
            "artist" => "EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D",
            "playlist" => "EgeKAQQoAEABagoQAxAEEAoQCRAF",
            "podcast" => "EgWKAQJQAWoKEAkQChAFEAMQBA%3D%3D",
            _ => return Err("未知的搜索分类".into()),
        };
        let j = request_hl_authed("search", json!({"query": &q, "params": params}), &lang, auth.as_ref())?;
        out.did_you_mean = find_did_you_mean(&j);
        let mut seen = HashSet::new();
        visit(&j, "musicShelfRenderer", &mut |s| {
            for mut item in items(&s["contents"]) {
                if !item.id.is_empty() && seen.insert(item.id.clone()) {
                    if k == "video" {
                        item.kind = "video".into();
                    } else if k == "song" {
                        item.kind = "song".into();
                    }
                    out.items.push(item);
                }
            }
        });
        out.continuation = find_search_continuation(&j);
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn discover_cards(query: String, kind: String) -> Result<Vec<Item>, String> {
    if query.trim().is_empty() || query.chars().count() > 200 {
        return Err("无效的查询".into());
    }
    if kind == "playlist" {
        return tauri::async_runtime::spawn_blocking(move || {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for p in [
                "EgeKAQQoAEABagoQAxAEEAoQCRAF",
                "EgeKAQQoADgBagwQDhAKEAMQBRAJEAQ%3D",
            ] {
                if let Ok(j) = request("search", json!({"query": &query, "params": p})) {
                    visit(&j, "musicShelfRenderer", &mut |s| {
                        for item in items(&s["contents"]) {
                            if !item.id.is_empty() && seen.insert(item.id.clone()) {
                                out.push(item);
                            }
                        }
                    });
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    let params = match kind.as_str() {
        "song" => "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D",
        "video" => "EgWKAQIQAWoKEAkQChAFEAMQBA%3D%3D",
        "album" => "EgWKAQIYAWoKEAkQChAFEAMQBA%3D%3D",
        "community" => "EgeKAQQoAEABagoQAxAEEAoQCRAF",
        "artist" => "EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D",
        _ => return Err("未知的栏目类型".into()),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let j = request("search", json!({"query":query,"params":params}))?;
        let mut out = Vec::new();
        visit(&j, "musicShelfRenderer", &mut |s| {
            out.extend(items(&s["contents"]))
        });
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn static_kind(s: &str) -> &'static str {
    match s {
        "song" => "song",
        "video" => "video",
        "playlist" => "playlist",
        "album" => "album",
        "artist" => "artist",
        "podcast" => "podcast",
        "episode" => "episode",
        _ => "song",
    }
}

fn item_from_value(v: &Value) -> Option<Item> {
    let id = v.get("id")?.as_str()?.to_owned();
    let title = v.get("title")?.as_str()?.to_owned();
    let detail = v.get("detail").and_then(Value::as_str).unwrap_or("").to_owned();
    let cover = v.get("cover").and_then(Value::as_str).unwrap_or("").to_owned();
    let cover_alternatives = v
        .get("coverAlternatives")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let kind = static_kind(v.get("kind").and_then(Value::as_str).unwrap_or("song"));
    let artist_id = v
        .get("artistId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(Item {
        id,
        title,
        detail,
        cover,
        cover_alternatives,
        kind,
        artist_id,
    })
}

fn collection_page_from_value(v: &Value) -> Option<CollectionPage> {
    let tracks: Vec<Item> = v
        .get("tracks")?
        .as_array()?
        .iter()
        .filter_map(item_from_value)
        .collect();
    if tracks.is_empty() {
        return None;
    }
    let cover = v.get("cover").and_then(Value::as_str).unwrap_or("").to_owned();
    let cover_alternatives = v
        .get("coverAlternatives")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let header_artist = v
        .get("headerArtist")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    Some(CollectionPage {
        cover,
        cover_alternatives,
        header_artist,
        tracks,
        continuation: None,
    })
}

#[tauri::command]
pub async fn account_history(app: tauri::AppHandle) -> Result<Vec<Item>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cached_recents = || -> Option<Vec<Item>> {
            let snap = crate::offline::load_snapshot_blocking(&app);
            let items: Vec<Item> = snap
                .recents
                .iter()
                .filter_map(item_from_value)
                .collect();
            (!items.is_empty()).then_some(items)
        };
        if crate::desktop_settings::is_offline_mode(&app) {
            return Ok(cached_recents().unwrap_or_default());
        }
        let Some(auth) = ytm_auth_headers(&app) else {
            if let Some(items) = cached_recents() {
                return Ok(items);
            }
            return Err("请先登录 YouTube Music 账号以查看云端播放记录".to_string());
        };
        let j = match request_hl_authed(
            "browse",
            json!({"browseId": "FEmusic_history"}),
            "zh-CN",
            Some(&auth),
        ) {
            Ok(v) => v,
            Err(err) => {
                if let Some(items) = cached_recents() {
                    return Ok(items);
                }
                return Err(err);
            }
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for track in extract_collection_tracks(&j, "") {
            if !track.id.is_empty() && seen.insert(track.id.clone()) {
                out.push(track);
            }
        }
        if let Some(tok) = find_collection_continuation(&j) {
            if let Ok(page) = request_hl_authed(
                "browse",
                json!({"continuation": tok}),
                "zh-CN",
                Some(&auth),
            ) {
                for track in extract_collection_tracks(&page, "") {
                    if !track.id.is_empty() && seen.insert(track.id.clone()) {
                        out.push(track);
                    }
                }
            }
        }
        if !out.is_empty() {
            let cached_vals: Vec<Value> = out
                .iter()
                .filter_map(|item| serde_json::to_value(item).ok())
                .collect();
            let _ = crate::offline::update_snapshot_blocking(&app, |snap| {
                snap.recents = cached_vals;
            });
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn collect_playlist_items(node: &Value, out: &mut Vec<Item>, seen: &mut HashSet<String>) {
    if let Some(obj) = node.as_object() {
        if obj.contains_key("musicTwoRowItemRenderer") || obj.contains_key("musicResponsiveListItemRenderer") {
            if let Some(mut item) = card(node) {
                if item.kind == "playlist" && !item.id.is_empty() {
                    if item.id.starts_with("PL") || item.id == "LM" {
                        item.id = format!("VL{}", item.id);
                    }
                    if item.id.starts_with("VL") && seen.insert(item.id.clone()) {
                        out.push(item);
                    }
                }
            }
        }
        for value in obj.values() {
            collect_playlist_items(value, out, seen);
        }
    } else if let Some(arr) = node.as_array() {
        for value in arr {
            collect_playlist_items(value, out, seen);
        }
    }
}

#[tauri::command]
pub async fn account_playlists(app: tauri::AppHandle) -> Result<Vec<Item>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cached_playlists = || -> Option<Vec<Item>> {
            let snap = crate::offline::load_snapshot_blocking(&app);
            let items: Vec<Item> = snap
                .playlists
                .iter()
                .filter_map(item_from_value)
                .collect();
            (!items.is_empty()).then_some(items)
        };
        if crate::desktop_settings::is_offline_mode(&app) {
            return Ok(cached_playlists().unwrap_or_default());
        }
        let Some((cookie, auth_hdr, meta)) = ytm_auth_session(&app, true) else {
            if let Some(items) = cached_playlists() {
                return Ok(items);
            }
            return Err("请先登录 YouTube Music 账号以同步歌单".to_string());
        };
        let j = match request_ytm_authed_strict(
            "browse",
            json!({"browseId": "FEmusic_liked_playlists"}),
            "zh-CN",
            &cookie,
            &auth_hdr,
            &meta,
        ) {
            Ok(v) => v,
            Err(err) => {
                if let Some(items) = cached_playlists() {
                    return Ok(items);
                }
                return Err(err);
            }
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        collect_playlist_items(&j, &mut out, &mut seen);
        let mut next_token = find_collection_continuation(&j);
        let mut seen_tokens = HashSet::new();
        let mut pages = 0usize;
        while let Some(tok) = next_token.take() {
            if pages >= 5 || !seen_tokens.insert(tok.clone()) {
                break;
            }
            let Ok(page) = request_ytm_authed_strict(
                "browse",
                json!({"continuation": tok}),
                "zh-CN",
                &cookie,
                &auth_hdr,
                &meta,
            ) else {
                break;
            };
            let before = out.len();
            collect_playlist_items(&page, &mut out, &mut seen);
            if out.len() == before {
                break;
            }
            next_token = find_collection_continuation(&page);
            pages += 1;
        }
        if !out.is_empty() {
            let cached_vals: Vec<Value> = out
                .iter()
                .filter_map(|item| serde_json::to_value(item).ok())
                .collect();
            let _ = crate::offline::update_snapshot_blocking(&app, |snap| {
                snap.playlists = cached_vals;
            });
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn account_playlist_add_song(
    app: tauri::AppHandle,
    playlist_id: String,
    video_id: String,
) -> Result<(), String> {
    let vid = video_id.trim().to_owned();
    if !crate::catalog::valid_id(&vid) {
        return Err("无效的歌曲 ID".into());
    }
    let mut raw_pl = playlist_id.trim();
    while let Some(rest) = raw_pl.strip_prefix("VL") {
        raw_pl = rest;
    }
    let bare_pl = raw_pl.to_owned();
    if bare_pl.eq_ignore_ascii_case("LM") {
        return Err("「赞过的音乐」请直接使用收藏功能".into());
    }
    if bare_pl.is_empty()
        || bare_pl.len() > 160
        || !bare_pl
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("无效的歌单 ID".into());
    }
    let bare_for_ytm = bare_pl.clone();
    let vid_for_ytm = vid.clone();
    let ytm_res = tauri::async_runtime::spawn_blocking(move || -> Result<Option<()>, String> {
        use tauri::Manager;
        let log_line = |msg: &str| {
            if let Ok(dir) = app.path().app_local_data_dir() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(dir.join("playlist-add.log"), msg);
            }
        };
        let Some((cookie, auth_hdr, meta)) = ytm_auth_session(&app, true) else {
            log_line(&format!("no_ytm_auth pl={bare_for_ytm} vid={vid_for_ytm}"));
            return Ok(None);
        };
        let resp = match request_ytm_authed_strict(
            "browse/edit_playlist",
            json!({
                "playlistId": bare_for_ytm,
                "actions": [{
                    "action": "ACTION_ADD_VIDEO",
                    "addedVideoId": vid_for_ytm,
                    "dedupeOption": "DEDUPE_OPTION_CHECK"
                }]
            }),
            "zh-CN",
            &cookie,
            &auth_hdr,
            &meta,
        ) {
            Ok(v) => v,
            Err(e) => {
                log_line(&format!(
                    "err pl={bare_for_ytm} vid={vid_for_ytm} auth_user={} has_page={} has_key={} err={e}",
                    meta.auth_user,
                    meta.page_id.is_some(),
                    meta.api_key.is_some()
                ));
                return Err(e);
            }
        };
        let preview: String = resp.to_string().chars().take(400).collect();
        log_line(&format!(
            "ok pl={bare_for_ytm} vid={vid_for_ytm} auth_user={} has_page={} has_key={} resp={preview}",
            meta.auth_user,
            meta.page_id.is_some(),
            meta.api_key.is_some()
        ));
        let has_confirm = resp
            .get("actions")
            .and_then(Value::as_array)
            .is_some_and(|arr| arr.iter().any(|a| a.get("confirmDialogAction").is_some()));
        if has_confirm {
            return Err("该歌曲已在此歌单中".into());
        }
        let added_set_id = resp
            .pointer("/playlistEditResults/0/playlistEditVideoAddedResultData/setVideoId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let status = resp["status"].as_str().unwrap_or("");
        if added_set_id.is_some() || status == "STATUS_SUCCEEDED" {
            Ok(Some(()))
        } else if status == "STATUS_FAILED" {
            if let Some(reason) = resp
                .pointer("/actions/0/addToToastAction/item/notificationActionRenderer/responseText/runs/0/text")
                .or_else(|| resp.pointer("/actions/0/addToToastAction/item/notificationTextRenderer/text/runs/0/text"))
                .and_then(Value::as_str)
            {
                Err(reason.to_owned())
            } else {
                Err("加入歌单失败（该歌曲可能已在歌单中或无编辑权限）".into())
            }
        } else if let Some(msg) = resp.pointer("/error/message").and_then(Value::as_str) {
            Err(format!("加入歌单失败：{msg}"))
        } else {
            let short_preview: String = resp.to_string().chars().take(160).collect();
            Err(format!("加入歌单未确认成功（{status}）：{short_preview}"))
        }
    })
    .await
    .map_err(|e| e.to_string())??;

    if ytm_res.is_some() {
        return Ok(());
    }
    crate::account::cloud_playlist_add_item(bare_pl, vid).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionPage {
    cover: String,
    cover_alternatives: Vec<String>,
    header_artist: String,
    tracks: Vec<Item>,
    continuation: Option<String>,
}

#[tauri::command]
pub async fn collection_page(
    app: tauri::AppHandle,
    id: String,
    continuation: Option<String>,
    header_artist: Option<String>,
) -> Result<CollectionPage, String> {
    let trimmed = id.trim();
    let browse_id = if trimmed == "LM" {
        "VLLM".to_owned()
    } else if trimmed.starts_with("PL") || trimmed.starts_with("OLAK") || trimmed.starts_with("RD") {
        format!("VL{trimmed}")
    } else {
        trimmed.to_owned()
    };
    let cont = continuation.filter(|s| !s.trim().is_empty());
    if cont.is_none()
        && (!(browse_id.starts_with("VL") || browse_id.starts_with("MPRE"))
            || browse_id.len() > 180
            || !browse_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    {
        return Err("无效的合辑".into());
    }
    let artist_hint = header_artist.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let cached_collection = || -> Option<CollectionPage> {
            let snap = crate::offline::load_snapshot_blocking(&app);
            if let Some(col_val) = snap.collections.get(&browse_id) {
                if let Some(page) = collection_page_from_value(col_val) {
                    return Some(page);
                }
            }
            let tracks_val = snap.playlist_tracks.get(&browse_id)?;
            let tracks: Vec<Item> = tracks_val
                .iter()
                .filter_map(item_from_value)
                .collect();
            if tracks.is_empty() {
                return None;
            }
            Some(CollectionPage {
                cover: tracks.first().map(|t| t.cover.clone()).unwrap_or_default(),
                cover_alternatives: Vec::new(),
                header_artist: artist_hint.clone(),
                tracks,
                continuation: None,
            })
        };
        if let Some(tok) = cont {
            if crate::desktop_settings::is_offline_mode(&app) {
                return Ok(CollectionPage {
                    cover: String::new(),
                    cover_alternatives: Vec::new(),
                    header_artist: artist_hint,
                    tracks: Vec::new(),
                    continuation: None,
                });
            }
            let auth = ytm_auth_headers(&app);
            let page = request_hl_authed("browse", json!({"continuation": tok}), "zh-CN", auth.as_ref())
                .or_else(|_| request("browse", json!({"continuation": tok})))?;
            let tracks = extract_collection_tracks(&page, &artist_hint);
            let next = if tracks.is_empty() { None } else { find_collection_continuation(&page) };
            return Ok(CollectionPage {
                cover: String::new(),
                cover_alternatives: Vec::new(),
                header_artist: artist_hint,
                tracks,
                continuation: next,
            });
        }
        if crate::desktop_settings::is_offline_mode(&app) {
            return cached_collection().ok_or_else(|| "离线模式下未找到该歌单的本地缓存".into());
        }
        let auth = ytm_auth_headers(&app);
        let j = match request_hl_authed("browse", json!({"browseId": &browse_id}), "zh-CN", auth.as_ref())
            .or_else(|_| request("browse", json!({"browseId": &browse_id})))
        {
            Ok(v) => v,
            Err(err) => {
                if let Some(cached) = cached_collection() {
                    return Ok(cached);
                }
                return Err(err);
            }
        };
        let (details, ha) = collection_from_response_with_artist(&j);
        let next = find_collection_continuation(&j);
        let result = CollectionPage {
            cover: details.cover,
            cover_alternatives: details.cover_alternatives,
            header_artist: ha,
            tracks: details.tracks,
            continuation: next,
        };
        if !result.tracks.is_empty() {
            let tracks_vals: Vec<Value> = result
                .tracks
                .iter()
                .filter_map(|item| serde_json::to_value(item).ok())
                .collect();
            let col_val = serde_json::to_value(&result).ok();
            let bid = browse_id.clone();
            let _ = crate::offline::update_snapshot_blocking(&app, |snap| {
                snap.playlist_tracks.insert(bid.clone(), tracks_vals);
                if let Some(cv) = col_val {
                    snap.collections.insert(bid, cv);
                }
            });
        }
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn collection_tracks(app: tauri::AppHandle, id: String) -> Result<Vec<Item>, String> {
    Ok(collection_details(app, id).await?.tracks)
}

#[tauri::command]
pub async fn collection_details(
    app: tauri::AppHandle,
    id: String,
) -> Result<CollectionDetails, String> {
    let trimmed = id.trim();
    let browse_id = if trimmed == "LM" {
        "VLLM".to_owned()
    } else if trimmed.starts_with("PL") || trimmed.starts_with("OLAK") || trimmed.starts_with("RD") {
        format!("VL{trimmed}")
    } else {
        trimmed.to_owned()
    };
    if !(browse_id.starts_with("VL") || browse_id.starts_with("MPRE"))
        || browse_id.len() > 180
        || !browse_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("无效的合辑".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let auth = ytm_auth_headers(&app);
        let j = request_hl_authed("browse", json!({"browseId": &browse_id}), "zh-CN", auth.as_ref())
            .or_else(|_| request("browse", json!({"browseId": &browse_id})))?;
        let (mut details, header_artist) = collection_from_response_with_artist(&j);
        let mut next_token = find_collection_continuation(&j);
        let mut seen_tokens = std::collections::HashSet::new();
        let mut pages = 0usize;
        while let Some(tok) = next_token.take() {
            if pages >= 25 || !seen_tokens.insert(tok.clone()) {
                break;
            }
            let Ok(page) = request_hl_authed(
                "browse",
                json!({"continuation": tok}),
                "zh-CN",
                auth.as_ref(),
            ) else {
                break;
            };
            let more = extract_collection_tracks(&page, &header_artist);
            if more.is_empty() {
                break;
            }
            details.tracks.extend(more);
            next_token = find_collection_continuation(&page);
            pages += 1;
        }
        Ok(details)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn find_token_in_node(node: &Value) -> Option<String> {
    let mut found = None;
    visit(node, "continuationCommand", &mut |c| {
        if found.is_none() {
            if let Some(tok) = c["token"].as_str().filter(|s| !s.is_empty()) {
                found = Some(tok.to_owned());
            }
        }
    });
    if found.is_some() {
        return found;
    }
    visit(node, "nextContinuationData", &mut |d| {
        if found.is_none() {
            if let Some(tok) = d["continuation"].as_str().filter(|s| !s.is_empty()) {
                found = Some(tok.to_owned());
            }
        }
    });
    found
}

fn find_collection_continuation(root: &Value) -> Option<String> {
    let mut found = None;
    for key in [
        "musicPlaylistShelfRenderer",
        "musicShelfRenderer",
        "musicPlaylistShelfContinuation",
        "musicShelfContinuation",
        "appendContinuationItemsAction",
    ] {
        visit(root, key, &mut |s| {
            if found.is_none() {
                found = find_token_in_node(s);
            }
        });
        if found.is_some() {
            return found;
        }
    }
    visit(root, "continuationItemRenderer", &mut |r| {
        if found.is_none() {
            found = find_token_in_node(r);
        }
    });
    found
}

fn extract_collection_tracks(j: &Value, header_artist: &str) -> Vec<Item> {
    let mut tracks = Vec::new();
    let mut push_rows = |rows: &Value| {
        for mut track in items(rows)
            .into_iter()
            .filter(|i| i.kind == "song" || i.kind == "video")
        {
            if !header_artist.is_empty()
                && (track.detail.trim().is_empty()
                    || track.detail.trim().ends_with("次播放")
                    || track.detail.trim().ends_with("plays")
                    || track.detail.trim().contains(':'))
            {
                if track.detail.trim().is_empty() {
                    track.detail = header_artist.to_owned();
                } else if !track.detail.contains(header_artist) {
                    track.detail = format!("{header_artist} • {}", track.detail.trim());
                }
            }
            tracks.push(track);
        }
    };
    for key in [
        "musicPlaylistShelfRenderer",
        "musicShelfRenderer",
        "musicPlaylistShelfContinuation",
        "musicShelfContinuation",
    ] {
        visit(j, key, &mut |s| push_rows(&s["contents"]));
    }
    visit(j, "appendContinuationItemsAction", &mut |a| {
        push_rows(&a["continuationItems"])
    });
    tracks
}

fn collection_from_response_with_artist(j: &Value) -> (CollectionDetails, String) {
    let (mut cover, mut cover_alternatives) = (String::new(), Vec::new());
    let mut header_artist = String::new();
    for key in [
        "musicResponsiveHeaderRenderer",
        "musicDetailHeaderRenderer",
        "musicImmersiveHeaderRenderer",
        "musicEditablePlaylistDetailHeaderRenderer",
    ] {
        visit(j, key, &mut |header| {
            let h = if key == "musicEditablePlaylistDetailHeaderRenderer"
                && header.get("header").is_some()
            {
                &header["header"]["musicDetailHeaderRenderer"]
            } else {
                header
            };
            if cover.is_empty() {
                (cover, cover_alternatives) = artwork(header);
                if cover.is_empty() && key == "musicEditablePlaylistDetailHeaderRenderer" {
                    (cover, cover_alternatives) = artwork(h);
                }
            }
            if header_artist.is_empty() {
                let candidate = runs(&h["straplineTextOne"]);
                if !candidate.trim().is_empty() {
                    header_artist = candidate.trim().to_owned();
                } else {
                    let sub = runs(&h["subtitle"]);
                    let parts: Vec<&str> = sub
                        .split(['•', '·'])
                        .map(str::trim)
                        .filter(|p| {
                            !p.is_empty()
                                && !matches!(
                                    *p,
                                    "Album"
                                        | "EP"
                                        | "Single"
                                        | "Playlist"
                                        | "专辑"
                                        | "单曲"
                                        | "播放列表"
                                        | "合辑"
                                )
                                && !p.ends_with("年")
                                && !p.chars().all(|c| c.is_ascii_digit())
                        })
                        .collect();
                    if let Some(first) = parts.first() {
                        header_artist = (*first).to_owned();
                    }
                }
            }
        });
    }
    let tracks = extract_collection_tracks(j, &header_artist);
    (
        CollectionDetails {
            cover,
            cover_alternatives,
            tracks,
        },
        header_artist,
    )
}

#[allow(dead_code)]
pub(crate) fn song_artist_fallback(video_id: &str) -> Option<String> {
    let next = request("next", json!({ "videoId": video_id })).ok()?;
    let mut found = None;
    visit(&next, "playlistPanelVideoRenderer", &mut |node| {
        if found.is_none() && node["videoId"].as_str() == Some(video_id) {
            let candidate = runs(&node["shortBylineText"]);
            if !candidate.trim().is_empty() {
                found = Some(candidate.trim().to_owned());
            }
        }
    });
    found
}

#[derive(Serialize)]
pub struct CommentItem {
    id: String,
    author: String,
    avatar: String,
    text: String,
    published: String,
    likes: String,
}

#[derive(Serialize)]
pub struct CommentsResult {
    total: String,
    comments: Vec<CommentItem>,
}

fn youtube_web_next(body: Value) -> Result<Value, String> {
    let mut payload = body;
    payload["context"] = json!({
        "client": {
            "clientName": "WEB",
            "clientVersion": "2.20250101.00.00",
            "hl": "zh-CN",
            "gl": "JP"
        }
    });
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    agent
        .post("https://www.youtube.com/youtubei/v1/next")
        .send_json(payload)
        .map_err(|e| format!("留言服务请求失败 · {e}"))?
        .body_mut()
        .with_config()
        .limit(8_000_000)
        .read_json()
        .map_err(|e| e.to_string())
}

fn find_comments_continuation(next_json: &Value, newest_first: bool) -> Option<String> {
    let panels = next_json["engagementPanels"].as_array()?;
    let mut fallback = None;
    for panel in panels {
        let renderer = &panel["engagementPanelSectionListRenderer"];
        let id = renderer["panelIdentifier"].as_str().unwrap_or_default();
        if !id.contains("comment") {
            continue;
        }
        if newest_first {
            let mut sort_token = None;
            visit(renderer, "sortFilterSubMenuRenderer", &mut |menu| {
                if sort_token.is_none() {
                    if let Some(items) = menu["subMenuItems"].as_array() {
                        if let Some(second) = items.get(1) {
                            sort_token = second["serviceEndpoint"]["continuationCommand"]["token"]
                                .as_str()
                                .map(str::to_owned);
                        }
                    }
                }
            });
            if sort_token.is_some() {
                return sort_token;
            }
        }
        if fallback.is_none() {
            fallback = find_text(renderer, "token").map(str::to_owned);
        }
    }
    fallback
}

fn parse_comments_response(payload: &Value) -> CommentsResult {
    let mut total = String::new();
    visit(payload, "commentsHeaderRenderer", &mut |header| {
        if total.is_empty() {
            total = runs(&header["countText"]);
            if total.is_empty() {
                total = runs(&header["commentsCount"]);
            }
        }
    });

    let mut likes_by_key = std::collections::HashMap::<String, String>::new();
    visit(payload, "engagementToolbarStateEntityPayload", &mut |node| {
        if let Some(key) = node["key"].as_str() {
            let count = node["likeCountNotliked"]
                .as_str()
                .or_else(|| node["likeCount"].as_str())
                .unwrap_or_default()
                .trim();
            if !count.is_empty() && count != "0" {
                likes_by_key.insert(key.to_owned(), count.to_owned());
            }
        }
    });

    let mut comments = Vec::new();
    let mut seen = HashSet::new();

    // Modern YouTube Web comment entity payloads
    visit(payload, "commentEntityPayload", &mut |node| {
        if comments.len() >= 40 {
            return;
        }
        let id = node["properties"]["commentId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let text = node["properties"]["content"]["content"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if text.is_empty() || (!id.is_empty() && !seen.insert(id.clone())) {
            return;
        }
        let author = node["author"]["displayName"]
            .as_str()
            .unwrap_or("听众")
            .trim()
            .to_owned();
        let avatar = node["author"]["avatarThumbnailUrl"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let published = node["properties"]["publishedTime"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let toolbar_key = node["properties"]["toolbarStateKey"].as_str().unwrap_or_default();
        let likes = likes_by_key
            .get(toolbar_key)
            .cloned()
            .or_else(|| {
                node["toolbar"]["likeCountNotliked"]
                    .as_str()
                    .filter(|s| !s.is_empty() && *s != "0")
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        comments.push(CommentItem {
            id: if id.is_empty() { format!("c-{}", comments.len()) } else { id },
            author,
            avatar,
            text,
            published,
            likes,
        });
    });

    // Legacy commentRenderer fallback
    if comments.is_empty() {
        visit(payload, "commentRenderer", &mut |node| {
            if comments.len() >= 40 {
                return;
            }
            let id = node["commentId"].as_str().unwrap_or_default().to_owned();
            let text = runs(&node["contentText"]).trim().to_owned();
            if text.is_empty() || (!id.is_empty() && !seen.insert(id.clone())) {
                return;
            }
            let author = runs(&node["authorText"]).trim().to_owned();
            let (avatar, _) = artwork(&node["authorThumbnail"]);
            let published = runs(&node["publishedTimeText"]).trim().to_owned();
            let likes = runs(&node["voteCount"]).trim().to_owned();
            comments.push(CommentItem {
                id: if id.is_empty() { format!("c-{}", comments.len()) } else { id },
                author: if author.is_empty() { "听众".into() } else { author },
                avatar,
                text,
                published,
                likes,
            });
        });
    }

    CommentsResult { total, comments }
}

#[tauri::command]
pub async fn track_comments(id: String, sort: Option<String>) -> Result<CommentsResult, String> {
    if !crate::catalog::valid_id(&id) {
        return Err("当前曲目暂不支持留言加载".into());
    }
    let newest = sort.as_deref() == Some("newest");
    tauri::async_runtime::spawn_blocking(move || {
        let initial = youtube_web_next(json!({ "videoId": id }))?;
        let Some(token) = find_comments_continuation(&initial, newest) else {
            return Ok(CommentsResult {
                total: String::new(),
                comments: vec![],
            });
        };
        let page = youtube_web_next(json!({ "continuation": token }))?;
        Ok(parse_comments_response(&page))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod artwork_tests {
    use super::*;

    #[test]
    fn reads_nested_playlist_and_modern_image_sources() {
        let row = json!({
            "thumbnailRenderer": {},
            "thumbnail": {"croppedSquareThumbnailRenderer": {"thumbnail": {"thumbnails": [
                {"url": "//yt3.googleusercontent.com/small", "width": 120},
                {"url": "https://yt3.googleusercontent.com/large", "width": 360}
            ]}}},
            "image": {"sources": [
                {"url": "https://i.ytimg.com/medium", "width": 240},
                {"url": "https://i.ytimg.com/medium", "width": 240},
                {"url": "javascript:bad", "width": 240}
            ]}
        });
        let (cover, alternatives) = artwork(&row);
        assert_eq!(cover, "https://i.ytimg.com/medium");
        assert_eq!(alternatives, ["https://yt3.googleusercontent.com/large", "https://yt3.googleusercontent.com/small"]);
    }

    #[test]
    fn retrieves_the_album_header_and_tracks_together() {
        let response = json!({"header":{"musicResponsiveHeaderRenderer":{"thumbnail":{
            "musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":"https://yt3.googleusercontent.com/album","width":240}]}}
        }}}, "contents":{"musicPlaylistShelfRenderer":{"contents":[{
            "musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"12345678901"},"title":{"simpleText":"A song"}}
        }]}}});
        let (details, _) = collection_from_response_with_artist(&response);
        assert_eq!(details.cover, "https://yt3.googleusercontent.com/album");
        assert_eq!(details.tracks[0].title, "A song");
    }

    #[test]
    fn parses_artist_page_header_and_sections() {
        let response = json!({
            "header": {
                "musicImmersiveHeaderRenderer": {
                    "title": {"runs": [{"text": "millsage"}]},
                    "monthlyListenerCount": {"runs": [{"text": "37.3万位每月观众"}]},
                    "subscriptionButton": {
                        "subscribeButtonRenderer": {
                            "subscriberCountText": {"runs": [{"text": "6.37万位订阅者"}]}
                        }
                    },
                    "playButton": {
                        "buttonRenderer": {
                            "navigationEndpoint": {"watchEndpoint": {"playlistId": "OLAK5uy_shuffle"}}
                        }
                    },
                    "startRadioButton": {
                        "buttonRenderer": {
                            "navigationEndpoint": {"watchEndpoint": {"playlistId": "RDAMPL_radio"}}
                        }
                    },
                    "thumbnail": {
                        "musicThumbnailRenderer": {
                            "thumbnail": {
                                "thumbnails": [
                                    {"url": "https://yt3.googleusercontent.com/small", "width": 200},
                                    {"url": "https://yt3.googleusercontent.com/banner", "width": 1440}
                                ]
                            }
                        }
                    }
                }
            },
            "contents": {
                "singleColumnBrowseResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [
                                        {
                                            "musicShelfRenderer": {
                                                "title": {"runs": [{"text": "Top songs"}]},
                                                "bottomEndpoint": {"browseEndpoint": {"browseId": "VLOLAK_top", "params": "gg%3D"}},
                                                "contents": [
                                                    {"musicResponsiveListItemRenderer": {
                                                        "playlistItemData": {"videoId": "abcdefghijk"},
                                                        "title": {"runs": [{"text": "Odd Dice"}]},
                                                        "flexColumns": []
                                                    }}
                                                ]
                                            }
                                        },
                                        {
                                            "musicCarouselShelfRenderer": {
                                                "header": {"musicCarouselShelfBasicHeaderRenderer": {
                                                    "title": {"runs": [{"text": "Featured on"}]}
                                                }},
                                                "contents": [
                                                    {"musicTwoRowItemRenderer": {
                                                        "title": {"runs": [{"text": "QUEENS OF J-ROCK"}]},
                                                        "subtitle": {"runs": [{"text": "Playlist • YouTube Music"}]},
                                                        "navigationEndpoint": {"browseEndpoint": {"browseId": "VLRDCLAK5uy_123"}}
                                                    }}
                                                ]
                                            }
                                        },
                                        {
                                            "musicCarouselShelfRenderer": {
                                                "header": {"musicCarouselShelfBasicHeaderRenderer": {
                                                    "title": {"runs": [{"text": "Fans might also like"}]}
                                                }},
                                                "contents": [
                                                    {"musicTwoRowItemRenderer": {
                                                        "title": {"runs": [{"text": "MyGO!!!!!"}]},
                                                        "subtitle": {"runs": [{"text": "64.8万位每月观众"}]},
                                                        "navigationEndpoint": {"browseEndpoint": {"browseId": "UC_mygo_channel_1"}}
                                                    }}
                                                ]
                                            }
                                        }
                                    ]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let page = artist_page_from_response("UC_millsage_01", &response);
        assert_eq!(page.name, "millsage");
        assert_eq!(page.banner, "https://yt3.googleusercontent.com/banner");
        assert_eq!(page.subscribers, "6.37万位订阅者");
        assert_eq!(page.monthly_listeners, "37.3万位每月观众");
        assert_eq!(page.shuffle_playlist_id.as_deref(), Some("OLAK5uy_shuffle"));
        assert_eq!(page.radio_playlist_id.as_deref(), Some("RDAMPL_radio"));
        assert_eq!(page.sections.len(), 3);
        assert_eq!(page.sections[0].kind, "songs");
        assert_eq!(page.sections[0].browse_id.as_deref(), Some("VLOLAK_top"));
        assert_eq!(page.sections[1].kind, "playlists");
        assert_eq!(page.sections[2].kind, "artists");
        assert_eq!(page.sections[2].items[0].kind, "artist");
    }
}

fn best_large_artwork(node: &Value) -> String {
    let mut urls = Vec::<(u64, String)>::new();
    fn collect_all(v: &Value, urls: &mut Vec<(u64, String)>) {
        if let Some(arr) = v.as_array() {
            for c in arr {
                collect_all(c, urls);
            }
            return;
        }
        let Some(obj) = v.as_object() else { return };
        if let Some(raw) = obj.get("url").and_then(Value::as_str) {
            let url = if raw.starts_with("//") { format!("https:{raw}") } else { raw.to_owned() };
            if url.starts_with("https://") && url.len() <= 4096 {
                let w = obj.get("width").and_then(Value::as_u64).unwrap_or(0);
                urls.push((w, url));
            }
        }
        for child in obj.values() {
            collect_all(child, urls);
        }
    }
    collect_all(node, &mut urls);
    urls.sort_by(|a, b| b.0.cmp(&a.0));
    urls.into_iter().next().map(|(_, u)| u).unwrap_or_default()
}

fn artist_section_kind(title: &str, items: &[Item]) -> &'static str {
    let lower = title.to_lowercase();
    if lower.contains("fans might also like")
        || lower.contains("similar")
        || lower.contains("粉絲")
        || lower.contains("粉丝")
        || items.first().is_some_and(|i| i.kind == "artist")
    {
        "artists"
    } else if lower.contains("video")
        || lower.contains("影片")
        || lower.contains("视频")
        || lower.contains("live")
        || lower.contains("現場")
        || lower.contains("现场")
    {
        "videos"
    } else if lower.contains("featured on")
        || lower.contains("playlist")
        || lower.contains("播放清單")
        || lower.contains("播放列表")
        || lower.contains("精选收录")
        || lower.contains("精選收錄")
        || (!items.is_empty() && items.iter().all(|i| i.kind == "playlist"))
    {
        "playlists"
    } else if lower.contains("album")
        || lower.contains("single")
        || lower.contains("專輯")
        || lower.contains("专辑")
        || lower.contains("單曲")
        || lower.contains("单曲")
        || (!items.is_empty() && items.iter().all(|i| i.kind == "album"))
    {
        "albums"
    } else {
        "songs"
    }
}

fn artist_page_from_response(channel_id: &str, j: &Value) -> ArtistPage {
    let mut name = String::new();
    let mut banner = String::new();
    let mut subscribers = String::new();
    let mut monthly_listeners = String::new();
    let mut shuffle_playlist_id = None;
    let mut radio_playlist_id = None;

    for key in [
        "musicImmersiveHeaderRenderer",
        "musicVisualHeaderRenderer",
        "musicResponsiveHeaderRenderer",
        "musicDetailHeaderRenderer",
    ] {
        visit(j, key, &mut |h| {
            if name.is_empty() {
                name = runs(&h["title"]).trim().to_owned();
            }
            if banner.is_empty() {
                banner = best_large_artwork(&h["thumbnail"]);
                if banner.is_empty() {
                    banner = best_large_artwork(&h["foregroundThumbnail"]);
                }
            }
            if subscribers.is_empty() {
                subscribers = runs(&h["subscriptionButton"]["subscribeButtonRenderer"]["subscriberCountText"]).trim().to_owned();
                if subscribers.is_empty() {
                    subscribers = runs(&h["subscriptionButton"]["subscribeButtonRenderer"]["longSubscriberCountText"]).trim().to_owned();
                }
            }
            if monthly_listeners.is_empty() {
                monthly_listeners = runs(&h["monthlyListenerCount"]).trim().to_owned();
                if monthly_listeners.is_empty() {
                    let sub = runs(&h["subtitle"]).trim().to_owned();
                    if !sub.is_empty() {
                        monthly_listeners = sub;
                    }
                }
            }
            if shuffle_playlist_id.is_none() {
                shuffle_playlist_id = find_text(&h["playButton"], "playlistId").map(str::to_owned);
            }
            if radio_playlist_id.is_none() {
                radio_playlist_id = find_text(&h["startRadioButton"], "playlistId").map(str::to_owned);
            }
        });
    }

    let mut sections = Vec::new();
    fn collect_section(node: &Value, sections: &mut Vec<ArtistSection>) {
        if let Some(shelf) = node.get("musicShelfRenderer") {
            let title = runs(&shelf["title"]).trim().to_owned();
            let list = items(&shelf["contents"]);
            if !list.is_empty() {
                let browse_id = find_text(&shelf["bottomEndpoint"], "browseId").map(str::to_owned);
                let browse_params = find_text(&shelf["bottomEndpoint"], "params").map(str::to_owned);
                let kind = artist_section_kind(&title, &list);
                sections.push(ArtistSection {
                    title: if title.is_empty() { "热门歌曲".into() } else { title },
                    kind,
                    items: list,
                    browse_id,
                    browse_params,
                    play_playlist_id: None,
                });
            }
        } else if let Some(carousel) = node.get("musicCarouselShelfRenderer") {
            let header = &carousel["header"]["musicCarouselShelfBasicHeaderRenderer"];
            let title = runs(&header["title"]).trim().to_owned();
            let list = items(&carousel["contents"]);
            if !list.is_empty() {
                let more_ep = &header["moreContentButton"]["buttonRenderer"]["navigationEndpoint"];
                let browse_id = find_text(more_ep, "browseId")
                    .or_else(|| find_text(&header["title"], "browseId"))
                    .map(str::to_owned);
                let browse_params = find_text(more_ep, "params")
                    .or_else(|| find_text(&header["title"], "params"))
                    .map(str::to_owned);
                let play_playlist_id = find_text(more_ep, "playlistId").map(str::to_owned);
                let kind = artist_section_kind(&title, &list);
                sections.push(ArtistSection {
                    title: if title.is_empty() { "更多内容".into() } else { title },
                    kind,
                    items: list,
                    browse_id,
                    browse_params,
                    play_playlist_id,
                });
            }
        }
    }

    if let Some(tabs) = j["contents"]["singleColumnBrowseResultsRenderer"]["tabs"].as_array() {
        for tab in tabs {
            if let Some(contents) = tab["tabRenderer"]["content"]["sectionListRenderer"]["contents"].as_array() {
                for node in contents {
                    collect_section(node, &mut sections);
                }
            }
        }
    }
    if sections.is_empty() {
        visit(j, "sectionListRenderer", &mut |sl| {
            if let Some(contents) = sl["contents"].as_array() {
                for node in contents {
                    collect_section(node, &mut sections);
                }
            }
        });
    }

    ArtistPage {
        id: channel_id.to_owned(),
        name: if name.is_empty() { channel_id.to_owned() } else { name },
        banner,
        subscribers,
        monthly_listeners,
        shuffle_playlist_id,
        radio_playlist_id,
        sections,
    }
}

#[tauri::command]
pub async fn discover_artist(
    id_or_name: String,
    is_id: Option<bool>,
    video_id: Option<String>,
) -> Result<ArtistPage, String> {
    let input = id_or_name.trim().to_owned();
    if input.is_empty() || input.chars().count() > 200 {
        return Err("无效的艺人信息".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut channel_id = if is_id.unwrap_or_else(|| valid_channel_id(&input)) && valid_channel_id(&input) {
            input.clone()
        } else {
            String::new()
        };

        if channel_id.is_empty() {
            if let Some(vid) = video_id.as_deref().filter(|id| crate::catalog::valid_id(id)) {
                if let Ok(next_json) = request("next", json!({ "videoId": vid })) {
                    if let Some(cid) = extract_artist_browse_id(&next_json) {
                        channel_id = cid;
                    }
                }
            }
        }

        if channel_id.is_empty() {
            let search_json = request(
                "search",
                json!({ "query": input, "params": "EgWKAQIgAWoKEAkQChAFEAMQBA%3D%3D" }),
            )?;
            if let Some(cid) = extract_artist_browse_id(&search_json) {
                channel_id = cid;
            }
        }

        if !valid_channel_id(&channel_id) {
            return Err("未找到该艺人的主页".into());
        }

        let j = request("browse", json!({ "browseId": channel_id }))?;
        Ok(artist_page_from_response(&channel_id, &j))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn browse_section_more(browse_id: String, params: Option<String>) -> Result<Vec<Item>, String> {
    let bid = browse_id.trim().to_owned();
    if bid.is_empty()
        || bid.len() > 180
        || !bid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("无效的浏览编号".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut payload = json!({ "browseId": bid });
        if let Some(p) = params.filter(|s| !s.is_empty() && s.len() <= 200) {
            payload["params"] = json!(p);
        }
        let j = request("browse", payload)?;
        let mut out = Vec::new();
        for key in ["musicShelfRenderer", "musicPlaylistShelfRenderer", "gridRenderer"] {
            visit(&j, key, &mut |node| {
                if let Some(c) = node.get("contents").or_else(|| node.get("items")) {
                    out.extend(items(c));
                }
            });
        }
        let mut seen = HashSet::new();
        out.retain(|i| seen.insert(i.id.clone()));
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}
