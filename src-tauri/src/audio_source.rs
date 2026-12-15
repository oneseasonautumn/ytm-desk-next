use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug)]
pub(crate) struct ResolvedStream {
    pub(crate) url: String,
    pub(crate) is_hls: bool,
    pub(crate) is_opus: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackQuality {
    pub itag: String,
    pub codec: String,
    pub container: String,
    pub bitrate: u64,
    pub average_bitrate: Option<u64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub quality: String,
    pub content_length: Option<u64>,
}

static QUALITY_CACHE: OnceLock<Mutex<HashMap<String, TrackQuality>>> = OnceLock::new();

fn quality_cache() -> &'static Mutex<HashMap<String, TrackQuality>> {
    QUALITY_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn forget_quality() { if let Ok(mut cache) = quality_cache().lock() { cache.clear(); } }

fn cache_quality(id: &str, info: TrackQuality) {
    if let Ok(mut map) = quality_cache().lock() {
        if map.len() >= 256 {
            map.clear();
        }
        map.insert(id.to_owned(), info);
    }
}

fn extract_quality(format: &Value) -> TrackQuality {
    let mime = format["mimeType"].as_str().unwrap_or_default();
    let container = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .strip_prefix("audio/")
        .unwrap_or("mp4")
        .to_ascii_uppercase();
    let raw_codec = mime
        .split("codecs=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap_or_default()
        .to_owned();
    let codec = if raw_codec.starts_with("mp4a") {
        format!("AAC ({raw_codec})")
    } else if raw_codec.eq_ignore_ascii_case("opus") {
        "Opus".into()
    } else if raw_codec.is_empty() {
        container.clone()
    } else {
        raw_codec
    };
    let bitrate = number(&format["averageBitrate"])
        .or_else(|| number(&format["bitrate"]))
        .unwrap_or(0);
    let average_bitrate = number(&format["averageBitrate"]);
    let sample_rate = number(&format["audioSampleRate"]).and_then(|v| u32::try_from(v).ok());
    let channels = number(&format["audioChannels"]).and_then(|v| u8::try_from(v).ok());
    let itag = number(&format["itag"])
        .map(|v| v.to_string())
        .unwrap_or_default();
    let content_length = number(&format["contentLength"]);
    let quality = match format["audioQuality"].as_str().unwrap_or_default() {
        "AUDIO_QUALITY_HIGH" => "高音质",
        "AUDIO_QUALITY_MEDIUM" => "标准音质",
        "AUDIO_QUALITY_LOW" => "流畅音质",
        _ => "自动",
    }
    .to_owned();
    TrackQuality {
        itag,
        codec,
        container,
        bitrate,
        average_bitrate,
        sample_rate,
        channels,
        quality,
        content_length,
    }
}

const PLAYER: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
struct Client {
    name: &'static str,
    id: &'static str,
    version: &'static str,
    agent: &'static str,
    os: &'static str,
    os_version: &'static str,
    device: &'static str,
    origin: &'static str,
}

const FAST_CLIENTS: [Client; 2] = [
    Client {
        name: "VISIONOS",
        id: "101",
        version: "0.1",
        agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
        os: "visionOS",
        os_version: "1.3.21O771",
        device: "RealityDevice14,1",
        origin: "https://www.youtube.com",
    },
    Client {
        name: "IOS",
        id: "5",
        version: "20.48.5",
        agent: "com.google.ios.youtube/20.48.5 (iPhone16,2; U; CPU iOS 18_6_2 like Mac OS X;)",
        os: "iPhone",
        os_version: "18.6.2.22G100",
        device: "iPhone16,2",
        origin: "https://www.youtube.com",
    },
];

const WEB_CLIENTS: [Client; 3] = [
    Client {
        name: "WEB_REMIX",
        id: "67",
        version: "1.20251119.01.00",
        agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        os: "Windows",
        os_version: "10.0",
        device: "",
        origin: "https://music.youtube.com",
    },
    Client {
        name: "TVHTML5_SIMPLY",
        id: "75",
        version: "1.0",
        agent: "Mozilla/5.0 (SMART-TV; LINUX; Tizen 7.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/94.0.4606.31 Safari/537.36",
        os: "Tizen",
        os_version: "7.0",
        device: "SmartTV",
        origin: "https://www.youtube.com",
    },
    Client {
        name: "WEB_EMBEDDED_PLAYER",
        id: "56",
        version: "1.20251119.01.00",
        agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        os: "Windows",
        os_version: "10.0",
        device: "",
        origin: "https://www.youtube.com",
    },
];

static VISITOR_CACHE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

pub(crate) fn warm_visitor_data() -> String {
    let a = agent();
    current_visitor_data(&a)
}

fn current_visitor_data(agent: &ureq::Agent) -> String {
    let cell = VISITOR_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock() {
        if let Some(v) = guard.as_ref().filter(|s| !s.is_empty()) {
            return v.clone();
        }
    }
    let fetched = agent
        .post("https://music.youtube.com/youtubei/v1/visitor_id?prettyPrint=false")
        .header("Origin", "https://music.youtube.com")
        .send_json(json!({"context":{"client":{"clientName":"WEB_REMIX","clientVersion":"1.20251119.01.00","hl":"en","gl":"US"}}}))
        .ok()
        .and_then(|mut r| r.body_mut().read_json::<Value>().ok())
        .and_then(|v| v.pointer("/responseContext/visitorData").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| "CgtsbG11c2ljX3BjGAA%3D".to_owned());
    if let Ok(mut guard) = cell.lock() {
        *guard = Some(fetched.clone());
    }
    fetched
}

pub(super) fn agent() -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .max_redirects(3)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_recv_response(Some(Duration::from_secs(4)))
        .timeout_global(Some(Duration::from_millis(4500)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    builder.build().into()
}

pub(super) fn validated_url(value: &str) -> Option<url::Url> {
    let url = url::Url::parse(value).ok()?;
    (value.len() <= 16_000
        && !value.chars().any(char::is_whitespace)
        && url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url
            .host_str()
            .is_some_and(|host| host == "googlevideo.com" || host.ends_with(".googlevideo.com")))
    .then_some(url)
}

pub(super) fn lifetime(value: &str) -> Option<Duration> {
    let url = validated_url(value)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let expiry = url.query_pairs().find(|(name, _)| name == "expire");
    match expiry {
        Some((_, time)) => {
            let remaining = time.parse::<u64>().ok()?.checked_sub(now + 60)?;
            Some(Duration::from_secs(remaining.min(14_400)))
        }
        None => Some(Duration::from_secs(900)),
    }
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn is_supported_audio_mime(mime: Option<&str>, allow_opus: bool) -> Option<bool> {
    let base = mime?.split(';').next()?;
    if base == "audio/mp4" {
        Some(false)
    } else if allow_opus && base == "audio/webm" {
        Some(true)
    } else {
        None
    }
}

fn pick_format(value: &Value, allow_opus: bool) -> Option<(&str, u64, bool)> {
    if value.pointer("/playabilityStatus/status")?.as_str()? != "OK" {
        return None;
    }
    value
        .pointer("/streamingData/adaptiveFormats")?
        .as_array()?
        .iter()
        .filter(|format| {
            format["isDrc"].as_bool() != Some(true)
                && (format["audioTrack"].is_null()
                    || format["audioTrack"]["audioIsDefault"].as_bool() == Some(true))
        })
        .filter_map(|format| {
            let is_opus = is_supported_audio_mime(format["mimeType"].as_str(), allow_opus)?;
            let url = format["url"].as_str()?;
            validated_url(url)?;
            let len = number(&format["contentLength"]).filter(|&size| size > 0)?;
            Some((number(&format["bitrate"]).unwrap_or(0), url, len, is_opus))
        })
        .max_by_key(|item| crate::stream_mode::score(item.0,crate::stream_mode::limit()))
        .map(|(_, url, len, is_opus)| (url, len, is_opus))
}

fn validated_hls_url(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    (url.scheme() == "https"
        && raw.len() <= 16_000
        && !raw.chars().any(char::is_whitespace)
        && url.host_str().is_some_and(|h| {
            h == "googlevideo.com"
                || h.ends_with(".googlevideo.com")
                || h == "youtube.com"
                || h.ends_with(".youtube.com")
        }))
    .then(|| raw.to_owned())
}

fn extract_sig_cipher(raw: &str) -> Option<(String, String, String)> {
    let mut s = String::new();
    let mut sp = "signature".to_owned();
    let mut base = String::new();
    for (k, v) in url::form_urlencoded::parse(raw.as_bytes()) {
        match k.as_ref() {
            "s" => s = v.into_owned(),
            "sp" => sp = v.into_owned(),
            "url" => base = v.into_owned(),
            _ => {}
        }
    }
    (!s.is_empty() && !base.is_empty()).then_some((s, sp, base))
}

fn replace_or_append_query(url_str: &str, key: &str, value: &str) -> Option<String> {
    let mut u = url::Url::parse(url_str).ok()?;
    let pairs: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| k != key)
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    {
        let mut qp = u.query_pairs_mut();
        qp.clear();
        for (k, v) in pairs {
            qp.append_pair(&k, &v);
        }
        qp.append_pair(key, value);
    }
    Some(u.into())
}

const PRIMARY_HEAD_START: Duration = Duration::from_millis(700);
const ALTERNATE_BUDGET: Duration = Duration::from_millis(4_800);

struct AudioCandidate {
    stream: ResolvedStream,
    quality: Option<TrackQuality>,
    client: &'static str,
    details: Value,
}

fn prefer_primary<T: Send + 'static>(
    head_start: Duration,
    primary: impl FnOnce() -> Option<T> + Send + 'static,
    alternate: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = mpsc::channel();
    let primary_sender = sender.clone();
    std::thread::spawn(move || {
        let _ = primary_sender.send(primary());
    });
    match receiver.recv_timeout(head_start) {
        Ok(Some(candidate)) => return Some(candidate),
        Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => return alternate(),
        Err(mpsc::RecvTimeoutError::Timeout) => {}
    }
    std::thread::spawn(move || {
        let _ = sender.send(alternate());
    });
    receiver.into_iter().flatten().next()
}

fn pick_fast_alternate(
    agent: ureq::Agent,
    id: String,
    allow_opus: bool,
    allow_hls: bool,
) -> Option<AudioCandidate> {
    let (sender, receiver) = mpsc::channel();
    let deadline = Instant::now() + ALTERNATE_BUDGET;
    for client in &FAST_CLIENTS {
        let sender = sender.clone();
        let agent = agent.clone();
        let id = id.clone();
        std::thread::spawn(move || {
            let _ = sender.send(request_fast_audio(
                &agent, &id, client, allow_opus, allow_hls,
            ));
        });
    }
    drop(sender);
    while let Ok(result) = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        if result.is_some() {
            return result;
        }
    }
    None
}

fn pick_browser_web_remix(
    app: &tauri::AppHandle,
    agent: &ureq::Agent,
    id: &str,
    allow_opus: bool,
    allow_hls: bool,
) -> Option<AudioCandidate> {
    let started = Instant::now();
    let (payload, restored) = crate::potoken::resolve_web_remix_in_browser(app, id, false)?;
    let elapsed = || started.elapsed().as_millis() as u64;
    let candidate = pick_browser_audio(app, agent, id, allow_opus, allow_hls, &payload, elapsed());
    if let Some(mut candidate) = candidate {
        candidate.details["restoredSession"] = json!(restored);
        return Some(candidate);
    }
    if !restored || !should_refresh_browser_session(&payload) {
        return None;
    }
    let (payload, _) = crate::potoken::resolve_web_remix_in_browser(app, id, true)?;
    let mut candidate = pick_browser_audio(app, agent, id, allow_opus, allow_hls, &payload, elapsed())?;
    candidate.details["refreshedSession"] = json!(true);
    Some(candidate)
}

fn should_refresh_browser_session(payload: &Value) -> bool {
    let error = payload["err"].as_str().unwrap_or_default();
    payload["ok"].as_bool() == Some(true)
        || matches!(error, "HTTP 400" | "HTTP 401" | "HTTP 403")
        || error.starts_with("LOGIN_REQUIRED ")
}

fn pick_browser_audio(
    app: &tauri::AppHandle,
    agent: &ureq::Agent,
    id: &str,
    allow_opus: bool,
    allow_hls: bool,
    payload: &Value,
    resolve_ms: u64,
) -> Option<AudioCandidate> {
    if payload["ok"].as_bool() != Some(true) {
        crate::logger::log_event(
            app,
            "audio.web_remix.refused",
            json!({
                "videoId": id,
                "err": payload["err"].as_str().unwrap_or(""),
                "signedIn": payload["signedIn"].as_bool().unwrap_or(false),
                "elapsedMs": resolve_ms,
            }),
        );
        return None;
    }
    if allow_hls && payload["isLive"].as_bool() == Some(true) {
        if let Some(hls) = payload["hlsManifestUrl"]
            .as_str()
            .and_then(validated_hls_url)
        {
            return Some(AudioCandidate {
                stream: ResolvedStream {
                    url: hls,
                    is_hls: true,
                    is_opus: false,
                },
                quality: None,
                client: "WEB_REMIX_HLS",
                details: json!({ "resolveMs": resolve_ms }),
            });
        }
    }
    let rows = payload["formats"].as_array()?;
    let mut candidates: Vec<(u64, u64, bool, &Value, &str)> = rows
        .iter()
        .filter_map(|row| {
            let is_opus = is_supported_audio_mime(row["mimeType"].as_str(), allow_opus)?;
            let url = row["url"].as_str()?;
            validated_url(url)?;
            let len = number(&row["contentLength"]).filter(|&s| s > 0)?;
            let bitrate = number(&row["bitrate"]).unwrap_or(0);
            Some((bitrate, len, is_opus, row, url))
        })
        .collect();
    let ceiling = crate::stream_mode::limit();
    candidates.sort_by_key(|row| std::cmp::Reverse(crate::stream_mode::score(row.0, ceiling)));
    let signed_in = payload["signedIn"].as_bool().unwrap_or(false);
    let has_pot = payload["hasPot"].as_bool().unwrap_or(false);
    let verify_started = std::time::Instant::now();
    for (_bitrate, len, is_opus, row, url) in candidates {
        // Signed-in WEB_REMIX + BotGuard PoToken + Faraday n-transform is authoritative;
        // skip the extra 2s tail-range roundtrip so AudioRelay + libmpv start immediately.
        if (signed_in && has_pot) || range_available(agent, url, len) {
            return Some(AudioCandidate {
                stream: ResolvedStream {
                    url: url.to_owned(),
                    is_hls: false,
                    is_opus,
                },
                quality: Some(extract_quality(row)),
                client: "WEB_REMIX",
                details: json!({
                    "signedIn": signed_in,
                    "hasPot": has_pot,
                    "resolveMs": resolve_ms,
                    "verifyMs": verify_started.elapsed().as_millis() as u64,
                }),
            });
        }
    }
    None
}

pub(super) fn direct_audio_stream(
    app: &tauri::AppHandle,
    tools: Option<&std::path::Path>,
    agent: &ureq::Agent,
    id: &str,
    allow_opus: bool,
    allow_hls: bool,
    allow_web_fallback: bool,
) -> Option<ResolvedStream> {
    let started = Instant::now();
    let browser_app = app.clone();
    let browser_agent = agent.clone();
    let browser_id = id.to_owned();
    let alternate_agent = agent.clone();
    let alternate_id = id.to_owned();

    let candidate = prefer_primary(
        if allow_web_fallback { Duration::from_millis(380) } else { PRIMARY_HEAD_START },
        move || {
            pick_browser_web_remix(
                &browser_app,
                &browser_agent,
                &browser_id,
                allow_opus,
                allow_hls,
            )
        },
        move || pick_fast_alternate(alternate_agent, alternate_id, allow_opus, allow_hls),
    );
    if allow_web_fallback { crate::stream_mode::observe(started.elapsed() > Duration::from_secs(2) || candidate.is_none()); }
    if let Some(mut candidate) = candidate {
        if let Some(quality) = candidate.quality {
            cache_quality(id, quality);
        }
        candidate.details["client"] = json!(candidate.client);
        candidate.details["isOpus"] = json!(candidate.stream.is_opus);
        candidate.details["elapsedMs"] = json!(started.elapsed().as_millis() as u64);
        crate::logger::log_event(app, "audio.resolve", candidate.details);
        return Some(candidate.stream);
    }
    if !allow_web_fallback {
        return None;
    }
    let tools = tools?;
    let cfg = crate::cipher::cached_player_config()?;
    let visitor = current_visitor_data(agent);
    let po = crate::potoken::tokens_if_warm(app, id, &visitor);
    for client in &WEB_CLIENTS {
        if client.name == "TVHTML5_SIMPLY" && po.is_none() {
            continue;
        }
        if let Some(stream) = request_web_audio(
            app,
            tools,
            agent,
            id,
            client,
            &cfg,
            po.as_ref(),
            &visitor,
            allow_opus,
            allow_hls,
        ) {
            crate::logger::log_event(
                app,
                "audio.resolve",
                json!({ "client": client.name, "isOpus": stream.is_opus, "elapsedMs": started.elapsed().as_millis() as u64 }),
            );
            return Some(stream);
        }
    }
    None
}

fn player_payload(
    client: &Client,
    id: &str,
    sts: Option<u64>,
    session_pot: Option<&str>,
    visitor: Option<&str>,
) -> Value {
    let mut client_obj = json!({
        "clientName": client.name,
        "clientVersion": client.version,
        "osName": client.os,
        "osVersion": client.os_version,
        "hl": "en",
        "gl": "US"
    });
    if !client.device.is_empty() {
        client_obj["deviceMake"] = json!("Apple");
        client_obj["deviceModel"] = json!(client.device);
    }
    if let Some(v) = visitor.filter(|s| !s.is_empty()) {
        client_obj["visitorData"] = json!(v);
    }
    let mut body = json!({
        "context": { "client": client_obj },
        "videoId": id
    });
    if let Some(sts) = sts {
        body["playbackContext"] = json!({
            "contentPlaybackContext": {
                "html5Preference": "HTML5_PREF_WANTS",
                "signatureTimestamp": sts
            }
        });
    }
    if let Some(pot) = session_pot {
        body["serviceIntegrityDimensions"] = json!({ "poToken": pot });
    }
    body
}

fn fetch_player_json(
    agent: &ureq::Agent,
    client: &Client,
    id: &str,
    sts: Option<u64>,
    session_pot: Option<&str>,
    visitor: Option<&str>,
) -> Option<Value> {
    let endpoint = if client.name == "WEB_REMIX" {
        "https://music.youtube.com/youtubei/v1/player?prettyPrint=false"
    } else {
        PLAYER
    };
    let mut req = agent
        .post(endpoint)
        .header("Origin", client.origin)
        .header("User-Agent", client.agent)
        .header("X-YouTube-Client-Name", client.id)
        .header("X-YouTube-Client-Version", client.version);
    if let Some(v) = visitor.filter(|s| !s.is_empty()) {
        req = req.header("X-Goog-Visitor-Id", v);
    }
    req.send_json(player_payload(client, id, sts, session_pot, visitor))
        .ok()?
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_json::<Value>()
        .ok()
}

fn request_fast_audio(
    agent: &ureq::Agent,
    id: &str,
    client: &'static Client,
    allow_opus: bool,
    allow_hls: bool,
) -> Option<AudioCandidate> {
    let result = fetch_player_json(agent, client, id, None, None, None)?;
    if allow_hls
        && result
            .pointer("/videoDetails/isLive")
            .and_then(Value::as_bool)
            == Some(true)
    {
        if let Some(hls) = result
            .pointer("/streamingData/hlsManifestUrl")
            .and_then(Value::as_str)
            .and_then(validated_hls_url)
        {
            return Some(AudioCandidate {
                stream: ResolvedStream {
                    url: hls,
                    is_hls: true,
                    is_opus: false,
                },
                quality: None,
                client: client.name,
                details: json!({}),
            });
        }
    }
    let (url, length, is_opus) = pick_format(&result, allow_opus)?;
    if !range_available(agent, url, length) {
        return None;
    }
    let quality = result
        .pointer("/streamingData/adaptiveFormats")
        .and_then(Value::as_array)
        .and_then(|rows| rows.iter().find(|row| row["url"].as_str() == Some(url)))
        .map(extract_quality);
    Some(AudioCandidate {
        stream: ResolvedStream {
            url: url.to_owned(),
            is_hls: false,
            is_opus,
        },
        quality,
        client: client.name,
        details: json!({}),
    })
}

fn request_web_audio(
    app: &tauri::AppHandle,
    tools: &std::path::Path,
    agent: &ureq::Agent,
    id: &str,
    client: &Client,
    cfg: &crate::cipher::PlayerConfig,
    po: Option<&crate::potoken::PoTokens>,
    visitor: &str,
    allow_opus: bool,
    allow_hls: bool,
) -> Option<ResolvedStream> {
    let result = fetch_player_json(
        agent,
        client,
        id,
        Some(cfg.sts),
        po.map(|p| p.session.as_str()),
        Some(visitor),
    )?;
    if result
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        != Some("OK")
    {
        return None;
    }
    if allow_hls
        && result
            .pointer("/videoDetails/isLive")
            .and_then(Value::as_bool)
            == Some(true)
    {
        if let Some(hls) = result
            .pointer("/streamingData/hlsManifestUrl")
            .and_then(Value::as_str)
            .and_then(validated_hls_url)
        {
            return Some(ResolvedStream {
                url: hls,
                is_hls: true,
                is_opus: false,
            });
        }
    }
    let rows = result
        .pointer("/streamingData/adaptiveFormats")
        .and_then(Value::as_array)?;
    let mut candidates = Vec::new();
    let mut sigs = Vec::new();
    let mut n_list = Vec::new();
    for row in rows {
        if row["isDrc"].as_bool() == Some(true)
            || (!row["audioTrack"].is_null()
                && row["audioTrack"]["audioIsDefault"].as_bool() != Some(true))
        {
            continue;
        }
        let Some(is_opus) = is_supported_audio_mime(row["mimeType"].as_str(), allow_opus) else {
            continue;
        };
        let Some(len) = number(&row["contentLength"]).filter(|&s| s > 0) else {
            continue;
        };
        let bitrate = number(&row["bitrate"]).unwrap_or(0);
        let parsed = if let Some(u) = row["url"].as_str() {
            (None, "signature".to_owned(), u.to_owned())
        } else if let Some(sc) = row["signatureCipher"].as_str().and_then(extract_sig_cipher) {
            sigs.push(sc.0.clone());
            (Some(sc.0), sc.1, sc.2)
        } else {
            continue;
        };
        if let Ok(u) = url::Url::parse(&parsed.2) {
            if let Some((_, nv)) = u.query_pairs().find(|(k, _)| k == "n") {
                n_list.push(nv.into_owned());
            }
        }
        candidates.push((bitrate, len, is_opus, row, parsed));
    }
    if candidates.is_empty() {
        return None;
    }
    let ceiling = crate::stream_mode::limit();
    candidates.sort_by_key(|row| std::cmp::Reverse(crate::stream_mode::score(row.0, ceiling)));
    let decoded = if !sigs.is_empty() || !n_list.is_empty() {
        crate::cipher::decode_with_qjs(app, tools, cfg, &sigs, &n_list).unwrap_or_default()
    } else {
        crate::cipher::DecodeResult::default()
    };
    for (_bitrate, len, is_opus, row, (sig_opt, sp, base)) in candidates {
        let mut final_url = if let Some(raw_s) = sig_opt {
            let solved_s = decoded.signatures.get(&raw_s)?;
            replace_or_append_query(&base, &sp, solved_s)?
        } else {
            base
        };
        if let Ok(parsed) = url::Url::parse(&final_url) {
            if let Some(nv) = parsed
                .query_pairs()
                .find(|(k, _)| k == "n")
                .map(|(_, v)| v.into_owned())
            {
                if let Some(solved_n) = decoded.n_params.get(&nv) {
                    final_url = replace_or_append_query(&final_url, "n", solved_n)?;
                }
            }
        }
        if let Some(p) = po {
            final_url = replace_or_append_query(&final_url, "pot", &p.video)?;
        }
        if validated_url(&final_url).is_none() {
            continue;
        }
        if range_available(agent, &final_url, len) {
            cache_quality(id, extract_quality(row));
            return Some(ResolvedStream {
                url: final_url,
                is_hls: false,
                is_opus,
            });
        }
    }
    None
}

#[tauri::command]
pub async fn track_quality(id: String) -> Result<Option<TrackQuality>, String> {
    if !crate::catalog::valid_id(&id) {
        return Ok(None);
    }
    if let Ok(map) = quality_cache().lock() {
        if let Some(cached) = map.get(&id).cloned() {
            return Ok(Some(cached));
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        let agent = agent();
        for client in &FAST_CLIENTS {
            let Some(val) = fetch_player_json(&agent, client, &id, None, None, None) else {
                continue;
            };
            if let Some(rows) = val
                .pointer("/streamingData/adaptiveFormats")
                .and_then(Value::as_array)
            {
                if let Some(best) = rows
                    .iter()
                    .filter(|f| {
                        f["mimeType"]
                            .as_str()
                            .is_some_and(|m| m.starts_with("audio/"))
                    })
                    .max_by_key(|f| crate::stream_mode::score(number(&f["bitrate"]).unwrap_or(0),crate::stream_mode::limit()))
                {
                    let q = extract_quality(best);
                    cache_quality(&id, q.clone());
                    return Ok(Some(q));
                }
            }
        }
        Ok(None)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn range_available(agent: &ureq::Agent, url: &str, length: u64) -> bool {
    read_tail(agent, url, length).is_some()
}

fn read_tail(agent: &ureq::Agent, url: &str, length: u64) -> Option<()> {
    let last = length.checked_sub(1)?;
    let start = length.saturating_sub(256);
    let mut response = agent
        .get(url)
        .header("Range", &format!("bytes={start}-{last}"))
        .header("Accept-Encoding", "identity")
        .call()
        .ok()?;
    let range = format!("bytes {start}-{last}/{length}");
    if response.status() != 206 || response.headers().get("content-range")?.to_str().ok()? != range
    {
        return None;
    }
    let mut bytes = [0u8; 256];
    std::io::Read::read_exact(
        &mut response.body_mut().as_reader(),
        &mut bytes[..(length - start) as usize],
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_session_on_an_unplayable_response_only_retries_when_revalidation_can_help() {
        assert!(should_refresh_browser_session(&json!({ "ok": true, "formats": [] })));
        for err in ["HTTP 400", "HTTP 401", "HTTP 403", "LOGIN_REQUIRED Sign in"] {
            assert!(should_refresh_browser_session(&json!({ "ok": false, "err": err })));
        }
        for err in ["HTTP 404", "HTTP 429", "HTTP 503", "UNPLAYABLE Video unavailable"] {
            assert!(!should_refresh_browser_session(&json!({ "ok": false, "err": err })));
        }
    }

    #[test]
    fn prompt_primary_resolution_skips_the_alternate() {
        let chosen = prefer_primary(
            Duration::from_secs(1),
            || Some("primary"),
            || panic!("an alternate request should not start after a primary hit"),
        );
        assert_eq!(chosen, Some("primary"));
    }

    #[test]
    fn slow_primary_does_not_hold_up_a_ready_alternate() {
        let (unblock, blocked) = mpsc::channel();
        let chosen = prefer_primary(
            Duration::from_millis(5),
            move || {
                let _ = blocked.recv();
                Some("primary")
            },
            || Some("alternate"),
        );
        let _ = unblock.send(());
        assert_eq!(chosen, Some("alternate"));
    }

    #[test]
    fn alternate_miss_keeps_waiting_for_the_primary() {
        let (unblock, blocked) = mpsc::channel();
        let chosen = prefer_primary(
            Duration::from_millis(5),
            move || {
                blocked.recv().ok()?;
                Some("primary")
            },
            move || {
                let _ = unblock.send(());
                None
            },
        );
        assert_eq!(chosen, Some("primary"));
    }

    #[test]
    fn selects_the_best_public_default_aac_format() {
        let supported = "https://r1.googlevideo.com/videoplayback";
        let row = |url: &str, mime: &str, bitrate: u32, track: Value| json!({"url":url,"mimeType":mime,"bitrate":bitrate,"contentLength":"2000","audioTrack":track});
        let report = json!({"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[
            row(supported, "audio/mp4; codecs=\"mp4a.40.2\"", 128000, Value::Null),
            row("https://example.org/a", "audio/mp4", 320000, Value::Null),
            row("https://r1.googlevideo.com/alt", "audio/mp4", 192000, json!({"audioIsDefault":false})),
            row("https://r1.googlevideo.com/video", "video/mp4", 900000, Value::Null)
        ]}});
        assert_eq!(pick_format(&report, false), Some((supported, 2000, false)));
        let with_opus = json!({"playabilityStatus":{"status":"OK"},"streamingData":{"adaptiveFormats":[
            row(supported, "audio/mp4; codecs=\"mp4a.40.2\"", 128000, Value::Null),
            row("https://r1.googlevideo.com/opus", "audio/webm; codecs=\"opus\"", 160000, Value::Null)
        ]}});
        assert_eq!(
            pick_format(&with_opus, false),
            Some((supported, 2000, false))
        );
        assert_eq!(
            pick_format(&with_opus, true),
            Some(("https://r1.googlevideo.com/opus", 2000, true))
        );
        let mut declined = report;
        declined["playabilityStatus"]["status"] = serde_json::json!("LOGIN_REQUIRED");
        assert!(pick_format(&declined, true).is_none());
        assert!(validated_url("https://login@r1.googlevideo.com/play").is_none());
        assert!(lifetime("https://r1.googlevideo.com/play?expire=1").is_none());
    }
}

pub(super) struct DiskLinks {
    path: std::path::PathBuf,
    links: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl DiskLinks {
    const MAX_BYTES: u64 = 1024 * 1024;

    pub(super) fn open(path: std::path::PathBuf) -> Self {
        use std::io::Read;
        let links = (|| {
            let mut content = Vec::new();
            std::fs::File::open(&path)
                .ok()?
                .take(Self::MAX_BYTES + 1)
                .read_to_end(&mut content)
                .ok()?;
            if content.len() as u64 > Self::MAX_BYTES {
                return None;
            }
            let data = crypt(&mut content, false)?;
            let mut links: std::collections::HashMap<String, String> =
                serde_json::from_slice(&data).ok()?;
            links.retain(|id, url| super::catalog::valid_id(id) && lifetime(url).is_some());
            Some(links)
        })()
        .unwrap_or_default();
        Self {
            path,
            links: links.into(),
        }
    }

    pub(super) fn get(&self, _agent: &ureq::Agent, id: &str) -> Option<String> {
        let link = self.links.lock().ok()?.get(id)?.clone();
        // Skip blocking 2s tail-probe when link has >= 5m remaining; stale links auto-purge on open failure.
        let rem = lifetime(&link)?;
        if rem < Duration::from_secs(300) {
            return None;
        }
        validated_url(&link)?;
        Some(link)
    }

    pub(super) fn remove(&self, id: &str) {
        if let Ok(mut links) = self.links.lock() {
            if links.remove(id).is_some() {
                if let Ok(mut data) = serde_json::to_vec(&*links) {
                    if let Some(encrypted) = crypt(&mut data, true) {
                        let _ = crate::resume::write(&self.path, &encrypted);
                    }
                }
            }
        }
    }

    pub(super) fn save(&self, id: &str, link: &str) {
        if !super::catalog::valid_id(id) || lifetime(link).is_none() {
            return;
        }
        let Some(parsed) = validated_url(link) else {
            return;
        };
        let valid_at_restart = parsed
            .query_pairs()
            .any(|(name, value)| name == "clen" && value.parse::<u64>().is_ok_and(|n| n > 0))
            && parsed.query_pairs().any(|(name, _)| name == "expire");
        if !valid_at_restart {
            return;
        }
        let Ok(mut links) = self.links.lock() else {
            return;
        };
        if links.get(id).is_some_and(|previous| previous == link) {
            return;
        }
        links.retain(|_, url| lifetime(url).is_some());
        if links.len() >= 128 {
            if let Some(expiring) = links
                .iter()
                .min_by_key(|(_, url)| lifetime(url))
                .map(|(key, _)| key.clone())
            {
                links.remove(&expiring);
            }
        }
        links.insert(id.to_owned(), link.to_owned());
        if let Ok(mut data) = serde_json::to_vec(&*links) {
            if (data.len() as u64) < Self::MAX_BYTES - 4096 {
                if let Some(sealed) = crypt(&mut data, true) {
                    let _ = crate::resume::write(&self.path, &sealed);
                }
            }
        }
    }

    pub(super) fn bytes(&self) -> u64 {
        std::fs::metadata(&self.path)
            .ok()
            .filter(|m| m.is_file())
            .map_or(0, |m| m.len())
    }

    pub(super) fn clear(&self) {
        if let Ok(mut links) = self.links.lock() {
            links.clear();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(crate) fn crypt(bytes: &mut [u8], encrypt: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().ok()?,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI allocates the output and ties encrypted data to the current Windows account.
    unsafe {
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        let result = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), flags, &mut output)
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                flags,
                &mut output,
            )
        };
        if result == 0 || output.pbData.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Some(data)
    }
}
