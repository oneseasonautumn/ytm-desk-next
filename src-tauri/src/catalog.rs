use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, PartialEq, serde::Deserialize, Serialize)]
pub struct Song {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub(crate) detail: String,
    #[serde(default)]
    pub(crate) cover: String,
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn songs(response: &Value) -> Result<Vec<Song>, String> {
    let sections = response.pointer("/contents/tabbedSearchResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(Value::as_array).ok_or("音乐服务返回了无法识别的搜索结果。")?;
    Ok(read_shelves(sections.iter().filter_map(|s| {
        s.pointer("/musicShelfRenderer/contents")?.as_array()
    })))
}

fn read_shelves<'a>(shelves: impl Iterator<Item = &'a Vec<Value>>) -> Vec<Song> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for items in shelves {
        for item in items {
            let row = &item["musicResponsiveListItemRenderer"];
            let Some(id) = row
                .pointer("/playlistItemData/videoId")
                .and_then(Value::as_str)
                .filter(|id| valid_id(id))
            else {
                continue;
            };
            let text = |column: usize| {
                row["flexColumns"][column]
                    .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|r| r["text"].as_str())
                    .collect::<String>()
            };
            let title = text(0);
            if !title.is_empty() && seen.insert(id) {
                found.push(Song {
                    id: id.to_owned(),
                    title,
                    detail: text(1),
                    cover: row
                        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                        .and_then(Value::as_array)
                        .and_then(|imgs| imgs.last())
                        .and_then(|img| img["url"].as_str())
                        .unwrap_or("")
                        .to_owned(),
                });
            }
        }
    }
    found
}

#[tauri::command]
pub async fn search_music(query: String) -> Result<Vec<Song>, String> {
    let query = query.trim().to_owned();
    if query.is_empty() || query.chars().count() > 200 {
        return Err("请输入 1 至 200 个字符".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into();
        let result = agent.post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
            .send_json(json!({"context":{"client":{"clientName":"WEB_REMIX","clientVersion":"1.20251119.01.00","hl":"en","gl":"US"}},"query":query,"params":"EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D"}))
            .map_err(|e| format!("搜索请求失败 · {e}"))?.body_mut().with_config().limit(4000000).read_json::<Value>().map_err(|e| format!("无法读取搜索结果 · {e}"))?;
        songs(&result)
    }).await.map_err(|e| e.to_string())?
}

type ResolvedTrack = Arc<Mutex<Option<(Instant, crate::audio_source::ResolvedStream)>>>;

pub(crate) const AUDIO_CACHE_LIMIT_BYTES: u64 = 512 * 1024 * 1024;

pub(crate) fn prune_audio_cache(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta
            .modified()
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if path.extension().and_then(|e| e.to_str()) == Some("part") {
            if modified.elapsed().is_ok_and(|age| age > Duration::from_secs(600)) {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        let len = meta.len();
        total = total.saturating_add(len);
        files.push((path, len, modified));
    }
    if total <= AUDIO_CACHE_LIMIT_BYTES {
        return;
    }
    files.sort_by_key(|(_, _, modified)| *modified);
    for (path, len, _) in files {
        if total <= AUDIO_CACHE_LIMIT_BYTES {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

pub struct OnlineCache {
    directory: PathBuf,
    pending:
        std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<std::sync::Mutex<()>>>>,
    prefetching: std::sync::Mutex<()>,
    resolved: Mutex<HashMap<String, ResolvedTrack>>,
    player_agent: std::sync::RwLock<ureq::Agent>,
    disk_links: std::sync::OnceLock<crate::audio_source::DiskLinks>,
    use_mpv: AtomicBool,
}

impl OnlineCache {
    pub fn new(app: &AppHandle) -> std::io::Result<Self> {
        let directory = app
            .path()
            .app_local_data_dir()
            .unwrap_or_else(|_| std::env::temp_dir().join("ytm-desk-next"))
            .join("audio-cache");
        std::fs::create_dir_all(&directory)?;
        let prune_dir = directory.clone();
        std::thread::spawn(move || {
            if let Ok(entries) = std::fs::read_dir(&prune_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("part") {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
            prune_audio_cache(&prune_dir);
        });
        Ok(Self {
            directory,
            pending: Default::default(),
            prefetching: Default::default(),
            resolved: Default::default(),
            player_agent: std::sync::RwLock::new(crate::audio_source::agent()),
            disk_links: std::sync::OnceLock::new(),
            use_mpv: AtomicBool::default(),
        })
    }

    pub(crate) fn refresh_agent(&self) {
        if let Ok(mut guard) = self.player_agent.write() {
            *guard = crate::audio_source::agent();
        }
        crate::audio_relay::refresh_agent();
    }

    pub(crate) fn audio_cache_bytes(&self) -> u64 {
        let dir_bytes = std::fs::read_dir(&self.directory)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.metadata().ok())
            .filter(|meta| meta.is_file())
            .map(|meta| meta.len())
            .sum::<u64>();
        let disk_bytes = self.disk_links.get().map_or(0, |d| d.bytes());
        dir_bytes + disk_bytes
    }

    pub(crate) fn clear_audio_cache(&self) {
        self.reset_stream_links();
        self.remove_audio_files();
    }

    pub(crate) fn reset_stream_links(&self) {
        if let Ok(mut entries) = self.resolved.lock() {
            entries.clear();
        }
        if let Some(disk) = self.disk_links.get() {
            disk.clear();
        }
    }

    fn remove_audio_files(&self) {
        if let Ok(files) = std::fs::read_dir(&self.directory) {
            for entry in files.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let _ = std::fs::remove_file(path);
                } else if path.is_dir() {
                    let _ = std::fs::remove_dir_all(path);
                }
            }
        }
    }

    pub(crate) fn load_engine(&self, app: &AppHandle) {
        if let Ok(path) = app.path().app_local_data_dir() {
            let _ = self.disk_links.set(crate::audio_source::DiskLinks::open(
                path.join("stream-cache.bin"),
            ));
        }
        let enabled = engine_config(app)
            .ok()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map_or_else(
                || mpv_host(app).is_some(),
                |choice| choice.trim() == "libmpv",
            );
        self.use_mpv.store(enabled, Ordering::Relaxed);
    }
}

fn engine_config(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?
        .join("audio-engine"))
}

pub(crate) fn mpv_host(app: &AppHandle) -> Option<PathBuf> {
    let tools = audio_tools(app).ok()?;
    let executable = tools.join("YtmMpv.exe");
    (executable.is_file() && tools.join("libmpv-2.dll").is_file()).then_some(executable)
}

pub(crate) fn mpv_selected(app: &AppHandle) -> bool {
    app.state::<OnlineCache>().use_mpv.load(Ordering::Relaxed)
}

pub(crate) fn preferred_mpv(app: &AppHandle) -> Option<PathBuf> {
    mpv_selected(app).then(|| mpv_host(app)).flatten()
}

pub(crate) fn existing_offline_audio(app: &AppHandle, id: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    let off = offline_path(app, id).ok()?;
    for ext in ["m4a", "webm", "opus", "mp3", "flac"] {
        let p = off.with_extension(ext);
        if p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
            return Some(p);
        }
    }
    None
}

pub(crate) fn cached_disk_audio(app: &AppHandle, id: &str) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    if let Some(p) = existing_offline_audio(app, id) {
        return Some(p);
    }
    let cache = app.state::<OnlineCache>();
    let dir = &cache.directory;
    for ext in ["m4a", "webm"] {
        let p = dir.join(format!("{id}.{ext}"));
        if p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
            return Some(p);
        }
    }
    None
}

pub(crate) fn stream_cache_targets(
    app: &AppHandle,
    id: &str,
    is_opus: bool,
) -> Option<(PathBuf, PathBuf)> {
    if !valid_id(id) {
        return None;
    }
    let ext = if is_opus { "webm" } else { "m4a" };
    let cache = app.state::<OnlineCache>();
    let dir = &cache.directory;
    let staging = dir.join(format!("{id}.{ext}.{}.part", uuid::Uuid::new_v4().simple()));
    let target = dir.join(format!("{id}.{ext}"));
    Some((staging, target))
}

pub(crate) fn open_online_session(
    app: &AppHandle,
    mpv: Option<&std::path::Path>,
    helper: Option<&std::path::Path>,
    id: &str,
    stream: &crate::audio_source::ResolvedStream,
    position: f64,
    prepare: bool,
) -> Result<crate::native_audio::Session, String> {
    if stream.is_hls {
        if let Some(executable) = mpv {
            return crate::native_audio::Session::mpv_hls(executable, &stream.url, position, prepare);
        }
        return Err("当前音频引擎不支持直播流，请切换为 libmpv".into());
    }
    if let Some(executable) = mpv {
        if position == 0.0
            && let Some((staging, target)) = stream_cache_targets(app, id, stream.is_opus)
        {
            if let Ok(session) = crate::native_audio::Session::mpv_stream_cached(
                executable,
                &stream.url,
                position,
                prepare,
                staging,
                target,
            ) {
                return Ok(session);
            }
        }
        if let Ok(session) =
            crate::native_audio::Session::mpv_stream(executable, &stream.url, position, prepare)
        {
            return Ok(session);
        }
    }
    if let Some(helper) = helper
        && !prepare
        && !stream.is_opus
    {
        return crate::native_audio::Session::stream(helper, &stream.url, position);
    }
    Err("无法启动流式播放".into())
}

pub(crate) fn prepare_next_audio(
    app: &AppHandle,
    path: &std::path::Path,
    song: Option<&Song>,
) -> Option<crate::native_audio::Session> {
    let executable = preferred_mpv(app)?;
    let prepare_file = |disk: &std::path::Path| {
        crate::native_audio::Session::prepare_mpv(&executable, &disk.to_string_lossy(), false).ok()
    };
    if let Some(disk) = song.and_then(|s| cached_disk_audio(app, &s.id)) {
        return prepare_file(&disk);
    }
    if path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        return prepare_file(path);
    }
    let song = song?;
    if let Some(disk) = cached_alternative(app, song)
        && let Some(session) = prepare_file(&disk)
    {
        return Some(session);
    }
    if crate::desktop_settings::is_offline_mode(app) || crate::stream_mode::is_poor_network() {
        return None;
    }

    if let Some(disk)=restore_fallback(app,song) {return prepare_file(&disk);}
    let stream = resolved_audio(app, &song.id);
    if let Some(resolved) = &stream {
        if let Ok(session) =
            open_online_session(app, Some(&executable), None, &song.id, resolved, 0.0, true)
        {
            if !resolved.is_hls {
                remember_audio(app, &song.id, &resolved.url);
            }
            return Some(session);
        }
        clear_resolved_audio(app, &song.id);
    }

    // Prepare a paused file session for queue and radio transitions. Only the
    // audio source changes. Lookahead stays keyed by the original queue path.
    let direct = stream.as_ref()
        .filter(|s| !s.is_hls && !s.is_opus)
        .map(|s| s.url.as_str());
    let disk = download_with_youtube_fallback(app, song, direct).ok()?;
    prepare_file(&disk)
}

#[tauri::command]
pub async fn audio_engine(app: AppHandle, engine: Option<String>) -> Result<Value, String> {
    let cache = app.state::<OnlineCache>();
    let available = mpv_host(&app).is_some();
    if let Some(engine) = engine {
        let enabled = match engine.as_str() {
            "windows" => false,
            "libmpv" if available => true,
            _ => return Err("此播放引擎不可用。".into()),
        };
        let path = engine_config(&app)?;
        let parent = path.parent().ok_or("找不到音频配置目录")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let mut temp =
            tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
        use std::io::Write;
        temp.write_all(engine.as_bytes())
            .map_err(|error| error.to_string())?;
        temp.persist(path).map_err(|error| error.to_string())?;
        cache.use_mpv.store(enabled, Ordering::Relaxed);
    }
    Ok(
        json!({"mpvAvailable": available, "engine": if available && cache.use_mpv.load(Ordering::Relaxed) {"libmpv"} else {"windows"}}),
    )
}

pub(crate) fn audio_tools(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .resource_dir()
        .map_err(|e| e.to_string())?
        .join("tools"))
}

pub(crate) fn audio_host(app: &AppHandle) -> Option<PathBuf> {
    let helper = audio_tools(app).ok()?.join("YtmAudio.exe");
    helper.is_file().then_some(helper)
}

fn run_ytdlp_with_timeout(
    command: std::process::Command,
    timeout: Duration,
) -> Option<std::process::Output> {
    run_ytdlp_limited(command, timeout, 64 * 1024)
}

fn run_ytdlp_limited(
    mut command: std::process::Command,
    timeout: Duration,
    limit: u64,
) -> Option<std::process::Output> {
    use std::io::Read;
    command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().ok()?;
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = out_pipe {
            let _ = r.by_ref().take(limit + 1).read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = err_pipe {
            let _ = r.by_ref().take(32 * 1024).read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return None;
            }
        }
    };
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Some(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn resolve_url(tools: &std::path::Path, id: &str) -> Option<String> {
    let (ytdlp_bin, qjs_bin) = resolve_ytdlp_command(tools)?;
    let mut command = std::process::Command::new(ytdlp_bin);
    crate::hide_console_window(&mut command).args([
        "--ignore-config",
        "--no-playlist",
        "--no-warnings",
        "--check-formats",
        "--socket-timeout",
        "4",
        "--retries",
        "0",
        "--extractor-retries",
        "0",
        "--extractor-args",
        "youtube:skip=hls,dash",
    ]);
    if let Some(qjs) = qjs_bin {
        command
            .arg("--js-runtimes")
            .arg(format!("quickjs:{}", qjs.display()));
    }
    if let Some(proxy) = crate::settings_tools::current_proxy() {
        command.args(["--proxy", &proxy]);
    }
    command
        .args(["-f", "bestaudio[ext=m4a]/bestaudio", "--get-url", "--"])
        .arg(format!("https://www.youtube.com/watch?v={id}"));
    let output = run_ytdlp_with_timeout(command, Duration::from_secs(5))?;
    if !output.status.success() || output.stdout.len() > 16_000 {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?.trim();
    crate::audio_source::validated_url(text)?;
    Some(text.to_owned())
}

pub(crate) fn resolved_audio(
    app: &AppHandle,
    id: &str,
) -> Option<crate::audio_source::ResolvedStream> {
    resolved_audio_inner(app, id, true)
}

fn resolved_audio_inner(
    app: &AppHandle,
    id: &str,
    allow_slow: bool,
) -> Option<crate::audio_source::ResolvedStream> {
    if crate::desktop_settings::is_offline_mode(app) {
        return None;
    }
    let cache = app.state::<OnlineCache>();
    let track = {
        let mut entries = cache.resolved.lock().ok()?;
        if entries.len() >= 512 {
            entries.retain(|_, track| {
                Arc::strong_count(track) > 1
                    || track.try_lock().is_ok_and(|entry| {
                        entry
                            .as_ref()
                            .is_some_and(|(until, _)| *until > Instant::now())
                    })
            });
        }
        Arc::clone(entries.entry(id.to_owned()).or_default())
    };
    let mut previous = track.lock().ok()?;
    if let Some((_, stream)) = previous
        .as_ref()
        .filter(|(until, _)| *until > Instant::now())
    {
        return Some(stream.clone());
    }
    let agent = cache
        .player_agent
        .read()
        .ok()
        .map(|g| g.clone())
        .unwrap_or_else(crate::audio_source::agent);
    let mpv_active = preferred_mpv(app).is_some();
    let tools = audio_tools(app).ok();
    let stream = (crate::stream_mode::limit() == u64::MAX).then_some(&cache.disk_links)
        .and_then(|links| links.get())
        .and_then(|disk| disk.get(&agent, id))
        .map(|url| crate::audio_source::ResolvedStream {
            is_opus: url.contains("mime=audio%2Fwebm") || url.contains("mime=audio/webm"),
            is_hls: false,
            url,
        })
        .or_else(|| {
            crate::audio_source::direct_audio_stream(
                app,
                tools.as_deref(),
                &agent,
                id,
                mpv_active,
                mpv_active,
                allow_slow,
            )
        })
        .or_else(|| {
            if allow_slow {
                resolve_url(tools.as_deref()?, id).map(|url| crate::audio_source::ResolvedStream {
                    url,
                    is_hls: false,
                    is_opus: false,
                })
            } else {
                None
            }
        })?;
    if !stream.is_hls {
        if let Some(lifetime) = crate::audio_source::lifetime(&stream.url) {
            *previous = Some((Instant::now() + lifetime, stream.clone()));
        }
    }

    Some(stream)
}

pub(crate) fn clear_resolved_audio(app: &AppHandle, id: &str) {
    let cache = app.state::<OnlineCache>();
    if let Ok(mut entries) = cache.resolved.lock() {
        entries.remove(id);
    }
    if let Some(disk) = cache.disk_links.get() {
        disk.remove(id);
    }
}

pub(crate) fn remember_audio(app: &AppHandle, id: &str, url: &str) {
    if crate::stream_mode::limit() != u64::MAX { return; }
    if let Some(cache) = app.state::<OnlineCache>().disk_links.get() {
        cache.save(id, url);
    }
}

pub(crate) fn download_for_playback(
    app: &AppHandle,
    id: &str,
    stream: Option<&str>,
) -> Result<PathBuf, String> {
    let cache = app.state::<OnlineCache>();
    let tools = audio_tools(app)?;
    match prepare_song(&cache, tools.clone(), id, stream) {
        Ok(path) => Ok(path),
        Err(first_err) => {
            // If a cached stream URL went stale (e.g. 403/redirect expiry) and no external
            // yt-dlp binary is available (common on macOS/Linux), clear cache and resolve once fresh.
            if stream.is_some() {
                clear_resolved_audio(app, id);
                if let Some(fresh) = resolved_audio(app, id)
                    .filter(|s| !s.is_hls && !s.is_opus)
                {
                    if let Ok(path) = prepare_song(&cache, tools, id, Some(fresh.url.as_str())) {
                        return Ok(path);
                    }
                }
            }
            crate::logger::log_event(
                app,
                "audio.download_failed",
                json!({ "videoId": id, "hadStream": stream.is_some(), "err": first_err }),
            );
            Err(first_err)
        }
    }
}

// --- Public YouTube alternative fallback ---
// Bindings are stored per application installation and keyed by the original song ID.
use crate::youtube_match;

#[derive(Default)]
struct ChannelWeights(Vec<(String, i32)>);

impl ChannelWeights {
    fn parse(text: &str) -> Result<Self, String> {
        if text.len() > 16384 || text.lines().count() > 100 {
            return Err("Use up to 100 channels".into());
        }
        let mut list = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let error = || {
                format!(
                    "Line {} needs a channel name, @handle or ID and a weight from 0 to 100",
                    i + 1
                )
            };
            let (key, weight) = match line.rsplit_once('=') {
                Some((key, value)) => (
                    key.trim(),
                    value.trim().parse::<i32>().map_err(|_| error())?,
                ),
                None => (line, 40),
            };
            if key.is_empty() || key == "@" || !(0..=100).contains(&weight) {
                return Err(error());
            }
            list.push((key.to_owned(), weight));
        }
        Ok(Self(list))
    }

    fn bonus(&self, entry: &Value) -> i32 {
        let field = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").trim();
        self.0
            .iter()
            .filter_map(|(key, bonus)| {
                let matches = if key.starts_with("UC") && key.len() == 24 {
                    key == field("channel_id") || key == field("uploader_id")
                } else if key.starts_with('@') {
                    ["uploader_id", "channel_url", "uploader_url"]
                        .iter()
                        .any(|k| {
                            let last = field(k)
                                .trim_end_matches('/')
                                .rsplit('/')
                                .next()
                                .unwrap_or("");
                            last.to_lowercase() == key.to_lowercase()
                        })
                } else {
                    ["channel", "uploader"]
                        .iter()
                        .any(|k| field(k).to_lowercase() == key.to_lowercase())
                };
                matches.then_some(*bonus)
            })
            .max()
            .unwrap_or(0)
    }
}

fn channel_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    Ok(dir.join("youtube-channel-weights.txt"))
}
fn read_channels(app: &AppHandle) -> Result<String, String> {
    match std::fs::read_to_string(channel_file(app)?) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub(crate) fn youtube_channel_weights(
    app: AppHandle,
    value: Option<String>,
) -> Result<String, String> {
    let Some(value) = value else {
        return read_channels(&app);
    };
    ChannelWeights::parse(&value)?;
    let path = channel_file(&app)?;
    let dir = path.parent().ok_or("Missing app data directory")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    std::fs::write(temp.path(), &value).map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(value)
}

#[cfg(test)]
mod channel_tests {
    use super::*;
    #[test]
    fn exact_channel_matches() {
        let rules =
            ChannelWeights::parse("Lyrics Hub\n@Words=75\nUC1234567890123456789012=95").unwrap();
        assert_eq!(
            rules.bonus(&serde_json::json!({"channel":"lyrics hub"})),
            40
        );
        assert_eq!(
            rules.bonus(&serde_json::json!({"channel":"lyrics hub covers"})),
            0
        );
        assert_eq!(rules.bonus(&serde_json::json!({"channel":"Lyrics Hub","uploader_url":"https://www.youtube.com/@words/"})),75);
        assert_eq!(
            rules.bonus(&serde_json::json!({"channel_id":"UC1234567890123456789012"})),
            95
        );
        assert!(ChannelWeights::parse("test=110").is_err());
        assert!(ChannelWeights::parse("test=eleven").is_err());
    }
}

fn allowed_metadata(entry: &Value, inspected: bool) -> bool {
    let field = |name: &str| entry.get(name).and_then(Value::as_str).unwrap_or("");
    if !youtube_match::eligible(field("availability"), field("live_status"), inspected)
        || entry["is_live"].as_bool() == Some(true)
        || entry["age_limit"].as_u64().unwrap_or(0) >= 18
    {
        return false;
    }
    true
}

fn alternative_score(plan: &youtube_match::Search, entry: &Value, inspected: bool) -> Option<i32> {
    let field = |name: &str| entry.get(name).and_then(Value::as_str).unwrap_or("");
    if !allowed_metadata(entry, inspected) {
        return None;
    }
    plan.rank(
        field("title"),
        field("channel"),
        field("uploader"),
        field("description"),
    )
}

// Flat search often omits availability and description. Inspect the actual
// video without playing it before handing any new ID to the existing player.
fn inspect_metadata(tools: &std::path::Path, id: &str) -> Result<Value, &'static str> {
    let Some((bin, js)) = resolve_ytdlp_command(tools) else {
        return Err("yt-dlp unavailable");
    };
    let mut cmd = std::process::Command::new(bin);
    crate::hide_console_window(&mut cmd).args([
        "--ignore-config",
        "--no-playlist",
        "--skip-download",
        "--extractor-args",
        "youtube:skip=hls,dash",
        "--print",
        "%(.{id,title,channel,channel_id,uploader,uploader_id,availability,live_status,is_live,age_limit,description})j",
        "--no-warnings",
        "--socket-timeout",
        "12",
        "--retries",
        "0",
    ]);
    if let Some(js) = js {
        cmd.arg("--js-runtimes")
            .arg(format!("quickjs:{}", js.display()));
    }
    if let Some(proxy) = crate::settings_tools::current_proxy() {
        cmd.args(["--proxy", &proxy]);
    }
    cmd.arg("--")
        .arg(format!("https://www.youtube.com/watch?v={id}"));
    let Some(out) = run_ytdlp_limited(cmd, Duration::from_secs(30), 8_000_000) else {
        return Err("verification timeout");
    };
    if !out.status.success() || out.stdout.len() > 8_000_000 {
        return Err("metadata request failed");
    }
    let Ok(entry) = serde_json::from_slice::<Value>(&out.stdout) else {
        return Err("invalid video metadata");
    };
    if entry["id"].as_str() != Some(id) {
        return Err("video ID changed");
    }
    if entry["availability"].as_str() != Some("public") {
        return Err("public status not confirmed");
    }
    Ok(entry)
}

fn inspect_alternative(
    tools: &std::path::Path,
    plan: &youtube_match::Search,
    id: &str,
) -> Result<Value, &'static str> {
    let entry = inspect_metadata(tools, id)?;
    if alternative_score(plan, &entry, true).is_none() {
        return Err("metadata or version mismatch");
    }
    Ok(entry)
}

fn youtube_alternative_ids(
    app: &AppHandle,
    song: &Song,
    plan: &youtube_match::Search,
) -> Result<Vec<String>, String> {
    let tools = audio_tools(app)?;
    let (ytdlp_bin, qjs_bin) = resolve_ytdlp_command(&tools)
        .ok_or_else(|| "yt-dlp is unavailable; cannot search for an alternative".to_owned())?;
    let weights =
        ChannelWeights::parse(&read_channels(app).unwrap_or_default()).unwrap_or_default();
    let mut ranked: Vec<(i32, String)> = Vec::new();
    let mut seen = HashSet::new();

    for term in &plan.queries {
        let query = format!("ytsearch12:{term}");
        let mut command = std::process::Command::new(&ytdlp_bin);
        crate::hide_console_window(&mut command).args([
            "--ignore-config",
            "--no-warnings",
            "--no-progress",
            "--flat-playlist",
            "--dump-single-json",
            "--skip-download",
            "--socket-timeout",
            "10",
            "--retries",
            "1",
        ]);
        if let Some(qjs) = &qjs_bin {
            command
                .arg("--js-runtimes")
                .arg(format!("quickjs:{}", qjs.display()));
        }
        if let Some(proxy) = crate::settings_tools::current_proxy() {
            command.args(["--proxy", &proxy]);
        }
        command.arg("--").arg(&query);

        let Some(output) = run_ytdlp_limited(command, Duration::from_secs(20), 2_000_000) else {
            continue;
        };
        if !output.status.success() || output.stdout.len() > 2_000_000 {
            continue;
        }
        let Ok(data) = serde_json::from_slice::<Value>(&output.stdout) else {
            continue;
        };
        let entries = data
            .get("entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        for entry in entries {
            let Some(id) = entry
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| valid_id(id))
            else {
                continue;
            };
            if id == song.id {
                continue;
            }
            let Some(score) = alternative_score(plan, &entry, false) else {
                continue;
            };
            // Apply preferences only after the recording passes all search filters.
            let score = score + weights.bonus(&entry);
            if seen.insert(id.to_owned()) {
                ranked.push((score, id.to_owned()));
            } else if let Some(row) = ranked.iter_mut().find(|row| row.1 == id) {
                row.0 = row.0.max(score);
            }
        }
    }

    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    if ranked.is_empty() {
        return Err("No matching public YouTube alternative was found".to_owned());
    }
    Ok(ranked.into_iter().map(|(_, id)| id).collect())
}

fn youtube_binding_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // A changed list should trigger a new selection without deleting old cache files.
    let preferences = read_channels(app).unwrap_or_default();
    if preferences.trim().is_empty() {
        return Ok(dir.join("youtube-fallback-bindings-v3.json"));
    }
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    preferences.hash(&mut hash);
    Ok(dir.join(format!(
        "youtube-fallback-bindings-v3-{:016x}.json",
        hash.finish()
    )))
}

static REVIEW_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(crate) static FALLBACK_REVISION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn review_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(youtube_binding_file(app)?.with_file_name("fallback-songs.json"))
}

// Migrate existing ID pairs on first edit. A missing file and a damaged file
// must not be treated alike: never overwrite unreadable user decisions.
fn read_reviews(app: &AppHandle) -> Result<Value, String> {
    match std::fs::read(review_path(app)?) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
            .map_err(|e| e.to_string())
            .and_then(|v| {
                if v.is_object() {
                    Ok(v)
                } else {
                    Err("Invalid fallback list".into())
                }
            }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut rows = serde_json::json!({});
            if let Ok(bytes) = std::fs::read(youtube_binding_file(app)?) {
                let old: HashMap<String, String> =
                    serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                for (id, video) in old {
                    if valid_id(&id) && valid_id(&video) && id != video {
                        rows[&id] = serde_json::json!({"id":id,"title":id,"detail":"","video":video,"status":"pending"});
                    }
                }
            }
            Ok(rows)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn update_review(
    app: &AppHandle,
    id: &str,
    change: impl FnOnce(&mut Value) -> Result<(), String>,
) -> Result<(), String> {
    if !valid_id(id) {
        return Err("Invalid original song ID".into());
    }
    let _lock = REVIEW_LOCK.lock().map_err(|_| "Fallback list busy")?;
    let mut rows = read_reviews(app)?;
    change(&mut rows[id])?;
    let path = review_path(app)?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_vec(&rows).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    std::fs::rename(temp, path).map_err(|e| e.to_string())
}

fn load_youtube_binding(app: &AppHandle, song_id: &str) -> Option<String> {
    let rows = read_reviews(app).ok()?;
    rows[song_id]["video"]
        .as_str()
        .filter(|id| valid_id(id) && *id != song_id)
        .map(str::to_owned)
}

fn remember_request(app: &AppHandle, song: &Song) -> Result<(), String> {
    update_review(app, &song.id, |row| {
        row["id"] = Value::String(song.id.clone());
        row["title"] = Value::String(song.title.clone());
        row["detail"] = Value::String(song.detail.clone());
        if row["status"].is_null() {
            row["status"] = Value::String("unmatched".into());
        }
        Ok(())
    })
}

fn rejected(row: &Value, id: &str) -> bool {
    row["rejected"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|v| v.as_str() == Some(id)))
}

fn set_match(row: &mut Value, id: &str, metadata: &Value, status: &str) {
    row["video"] = Value::String(id.into());
    row["videoTitle"] = metadata["title"].clone();
    row["channel"] = metadata["channel"]
        .as_str()
        .map(|v| Value::String(v.to_owned()))
        .unwrap_or_else(|| metadata["uploader"].clone());
    row["status"] = Value::String(status.into());
}

fn decide(row: &mut Value, video: &str, action: &str) -> Result<(), String> {
    if !valid_id(video) || row["video"].as_str() != Some(video) {
        return Err("Match changed. Refresh the list.".into());
    }
    match action {
        "confirm" => row["status"] = Value::String("confirmed".into()),
        "reject" => {
            let mut ids = row["rejected"].as_array().cloned().unwrap_or_default();
            if !rejected(row, video) {
                ids.push(Value::String(video.into()));
            }
            row["rejected"] = Value::Array(ids);
            set_match(row, "", &Value::Null, "unmatched");
        }
        _ => return Err("Unknown fallback action".into()),
    }
    Ok(())
}

#[cfg(test)]
mod review_tests {
    use super::*;
    #[test]
    fn approval_rejection_and_stale_responses() {
        let mut row = serde_json::json!({});
        set_match(
            &mut row,
            "video000001",
            &serde_json::json!({"title":"First"}),
            "pending",
        );
        decide(&mut row, "video000001", "confirm").unwrap();
        assert_eq!(row["status"], "confirmed");
        decide(&mut row, "video000001", "reject").unwrap();
        assert!(rejected(&row, "video000001"));
        assert_eq!(row["video"], "");
        set_match(&mut row, "video000002", &Value::Null, "manual");
        assert!(decide(&mut row, "video000001", "confirm").is_err());
        assert_eq!(row["video"], "video000002");
    }
}

pub(crate) fn download_youtube_alternative(
    app: &AppHandle,
    song: &Song,
) -> Result<PathBuf, String> {
    if crate::desktop_settings::is_offline_mode(app) {
        return Err("Offline mode cannot search for a new YouTube alternative".to_owned());
    }
    // Carry the actual failed song through both command errors and autoplay
    // snapshots. Lookahead discards errors, so prefetch cannot open a dialog.
    static ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    find_alternative(app, song).map_err(|reason| {
        let attempt = ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("{reason} [manual-fallback:{}:{attempt}]", song.id)
    })
}

fn find_alternative(app: &AppHandle, song: &Song) -> Result<PathBuf, String> {
    let cache = app.state::<OnlineCache>();
    // Autoplay can reach the same song while its background search is still
    // running. Use a distinct key so preparing the actual video cannot deadlock.
    let selection = cache
        .pending
        .lock()
        .map_err(|_| "Fallback cache unavailable")?
        .entry(format!("fallback:{}", song.id))
        .or_default()
        .clone();
    let _guard = selection
        .lock()
        .map_err(|_| "Fallback selection unavailable")?;
    if let Some(path) = cached_alternative(app, song) {
        return Ok(path);
    }

    remember_request(app, song)?;
    let tools = audio_tools(app)?;
    let rows = read_reviews(app)?;
    let row = &rows[&song.id];
    let saved = load_youtube_binding(app, &song.id);
    if let Some(id) = saved.as_deref() {
        if let Ok(path) = prepare_song(&cache, tools.clone(), id, None) {
            return Ok(path);
        }
        if matches!(row["status"].as_str(), Some("manual" | "confirmed")) {
            return Err("Saved video unavailable. Replace it in Fallback Songs.".into());
        }
    }
    let artist = youtube_match::artist(&song.detail);
    if artist.is_empty() || song.title.trim().is_empty() {
        return Err("Cannot confidently match a song without its title and artist".into());
    }
    let plan = youtube_match::Search::new(
        &song.title,
        artist,
        crate::lyrics_extra::romanize_search_field,
    );
    let candidates = youtube_alternative_ids(app, song, &plan)?;
    let mut failures = Vec::new();
    for alternative_id in candidates
        .into_iter()
        .filter(|id| !rejected(row, id) && saved.as_ref() != Some(id))
        .take(4)
    {
        let entry = match inspect_alternative(&tools, &plan, &alternative_id) {
            Ok(entry) => entry,
            Err(reason) => {
                failures.push(format!("{alternative_id}: {reason}"));
                continue;
            }
        };
        match prepare_song(&cache, tools.clone(), &alternative_id, None) {
            Ok(path) => {
                update_review(app, &song.id, |current| {
                    if rejected(current, &alternative_id)
                        || current["video"] != row["video"]
                        || current["status"] != row["status"]
                    {
                        return Err("Fallback changed during search. Retry playback.".into());
                    }
                    set_match(current, &alternative_id, &entry, "pending");
                    Ok(())
                })?;
                return Ok(path);
            }
            Err(error) => failures.push(format!("{alternative_id}: {error}")),
        }
    }
    if failures.is_empty() {
        return Err("No remaining matches. Add a video in Fallback Songs.".into());
    }
    Err(format!(
        "All matching public YouTube alternatives failed: {}",
        failures.join(" | ")
    ))
}

// Resolve only the audio path. Queue keys and Song metadata stay original.
pub(crate) fn cached_alternative(app: &AppHandle, song: &Song) -> Option<PathBuf> {
    let id = load_youtube_binding(app, &song.id)?;
    if id == song.id {
        return None;
    }
    let path = app
        .state::<OnlineCache>()
        .directory
        .join(format!("{id}.m4a"));
    path.metadata()
        .ok()
        .filter(|m| m.is_file() && m.len() > 0)
        .map(|_| path)
}

// Reuse an accepted source after cache eviction. Keep its ID separate from the queue.
pub(crate) fn restore_fallback(app: &AppHandle, song: &Song) -> Option<PathBuf> {
    let id = load_youtube_binding(app, &song.id)?;
    if crate::desktop_settings::is_offline_mode(app) {
        return cached_alternative(app, song);
    }
    prepare_song(
        &app.state::<OnlineCache>(),
        audio_tools(app).ok()?,
        &id,
        None,
    )
    .ok()
}

pub(crate) fn download_with_youtube_fallback(
    app: &AppHandle,
    song: &Song,
    direct_url: Option<&str>,
) -> Result<PathBuf, String> {
    match download_for_playback(app, &song.id, direct_url) {
        Ok(path) => Ok(path),
        Err(original_error) if !youtube_match::allow_search(&original_error) => Err(original_error),
        Err(original_error) => download_youtube_alternative(app, song).map_err(|fallback_error| {
            format!("{original_error} · YouTube fallback failed: {fallback_error}")
        }),
    }
}

#[tauri::command]
pub(crate) async fn fallback_songs(
    app: AppHandle,
    action: String,
    song: Option<Song>,
    video: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if action == "list" {
            return read_reviews(&app);
        }
        let song = song.ok_or("Choose a song")?;
        check_song(&song)?;
        let video = video.unwrap_or_default();
        if !valid_id(&video) || video == song.id {
            return Err("Choose a different YouTube video".into());
        }
        if action == "manual" {
            if crate::desktop_settings::is_offline_mode(&app) {
                return Err("Go online to verify this video".into());
            }
            let entry = inspect_metadata(&audio_tools(&app)?, &video)?;
            if entry["title"].as_str().unwrap_or("").is_empty()
                || !allowed_metadata(&entry, true)
                || !youtube_match::allowed_version(
                    entry["title"].as_str().unwrap_or(""),
                    entry["channel"].as_str().unwrap_or(""),
                    entry["uploader"].as_str().unwrap_or(""),
                    entry["description"].as_str().unwrap_or(""),
                )
            {
                return Err("Choose a public, non-cover recording".into());
            }
            update_review(&app, &song.id, |row| {
                row["id"] = Value::String(song.id.clone());
                row["title"] = Value::String(song.title.clone());
                row["detail"] = Value::String(song.detail.clone());
                if let Some(ids) = row["rejected"].as_array_mut() {
                    ids.retain(|v| v.as_str() != Some(video.as_str()));
                }
                set_match(row, &video, &entry, "manual");
                Ok(())
            })?;
        } else {
            update_review(&app, &song.id, |row| decide(row, &video, &action))?;
        }
        FALLBACK_REVISION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        read_reviews(&app)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn prefetch_online_song(app: AppHandle, id: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("无效的歌曲编号".into());
    }
    if crate::desktop_settings::is_offline_mode(&app) || crate::stream_mode::is_poor_network() {
        return Ok(());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let cache = app.state::<OnlineCache>();
        let Ok(_slot) = cache.prefetching.try_lock() else {
            return Ok(());
        };
        if cached_disk_audio(&app, &id).is_none() {
            let _ = resolved_audio_inner(&app, &id, false);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn prefetch_track_url_async(app: &AppHandle, id: String) {
    if !valid_id(&id)
        || crate::desktop_settings::is_offline_mode(app)
        || crate::stream_mode::is_poor_network()
        || cached_disk_audio(app, &id).is_some()
    {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _ = resolved_audio_inner(&app, &id, false);
    });
}

fn resolve_ytdlp_command(tools: &std::path::Path) -> Option<(PathBuf, Option<PathBuf>)> {
    #[cfg(target_os = "windows")]
    {
        let exe = tools.join("yt-dlp.exe");
        let qjs = tools.join("qjs.exe");
        exe.is_file().then_some((exe, qjs.is_file().then_some(qjs)))
    }
    #[cfg(not(target_os = "windows"))]
    {
        for candidate in [
            tools.join("yt-dlp"),
            PathBuf::from("/opt/homebrew/bin/yt-dlp"),
            PathBuf::from("/usr/local/bin/yt-dlp"),
            PathBuf::from("/usr/bin/yt-dlp"),
        ] {
            if candidate.is_file() {
                return Some((candidate, None));
            }
        }
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("yt-dlp"))
                .find(|p| p.is_file())
                .map(|p| (p, None))
        })
    }
}

fn prepare_song(
    cache: &OnlineCache,
    tools: PathBuf,
    id: &str,
    stream: Option<&str>,
) -> Result<PathBuf, String> {
    let track = cache
        .pending
        .lock()
        .map_err(|_| "音频缓存不可用")?
        .entry(id.to_owned())
        .or_default()
        .clone();
    let _guard = track.lock().map_err(|_| "音频缓存不可用")?;
    let path = cache.directory.join(format!("{id}.m4a"));
    if path.is_file() {
        return Ok(path);
    }
    if stream.is_some_and(|url| save_resolved_audio(url, &path).is_some()) {
        prune_audio_cache(&cache.directory);
        return Ok(path);
    }
    let Some((ytdlp_bin, qjs_bin)) = resolve_ytdlp_command(&tools) else {
        return Err(if stream.is_some() {
            "音频流下载失败，请检查网络或代理设置后重试".into()
        } else {
            "未能解析音频播放地址，请检查网络或代理设置后重试".into()
        });
    };
    let attempt = |retry| {
        // A refreshed URL must never resume bytes from the rejected transfer.
        let staging = tempfile::tempdir_in(&cache.directory).map_err(|e| e.to_string())?;
        let mut command = std::process::Command::new(&ytdlp_bin);
        crate::hide_console_window(&mut command)
            .current_dir(staging.path())
            .args([
                "--ignore-config",
                "--no-playlist",
                "--no-progress",
                "--no-warnings",
                "--socket-timeout",
                "12",
                "--retries",
                "2",
            ]);
        if let Some(qjs) = &qjs_bin {
            command
                .arg("--js-runtimes")
                .arg(format!("quickjs:{}", qjs.display()));
        }
        if retry {
            command.arg("--check-formats");
        }
        if let Some(proxy) = crate::settings_tools::current_proxy() {
            command.args(["--proxy", &proxy]);
        }
        command
            .args(["-f", "bestaudio[ext=m4a]", "-o", "audio.m4a", "--"])
            .arg(format!("https://www.youtube.com/watch?v={id}"));
        let result = run_ytdlp_with_timeout(command, Duration::from_secs(35))
            .ok_or_else(|| "音频获取超时，请检查网络后重试".to_owned())?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr).into_owned());
        }
        let file = staging.path().join("audio.m4a");
        if !file.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
            return Err("没有收到音频数据".into());
        }
        std::fs::rename(file, &path).map_err(|e| e.to_string())
    };
    let downloaded = refresh_media_link(attempt);
    if let Err(detail) = downloaded {
        let last = detail
            .lines()
            .filter(|l| !l.trim().is_empty())
            .next_back()
            .unwrap_or("请稍后重试");
        return Err(format!(
            "无法加载音频 · {}",
            last.chars().take(240).collect::<String>()
        ));
    }
    Ok(path)
}

fn save_resolved_audio(url: &str, path: &std::path::Path) -> Option<()> {
    use std::io::{Read, Write};
    const CHUNK_SIZE: u64 = 4 * 1024 * 1024;
    const MAX_AUDIO_BYTES: u64 = 128 * 1024 * 1024;

    let original_url = crate::audio_relay::strip_range_param(url);
    crate::audio_source::validated_url(&original_url)?;

    let mut builder = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(6)))
        .timeout_recv_response(Some(Duration::from_secs(10)))
        .timeout_recv_body(Some(Duration::from_secs(30)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    let agent: ureq::Agent = builder.build().into();
    let mut effective_url = original_url.clone();

    let mut fetch_range = |first: u64, last: u64| -> Option<(u64, Vec<u8>)> {
        let delays_ms = [0u64, 200, 600];
        for (attempt, delay) in delays_ms.into_iter().enumerate() {
            if delay > 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
            if attempt >= 2 {
                effective_url = original_url.clone();
            }
            let mut current = effective_url.clone();
            let mut resp_opt = None;
            for _ in 0..5 {
                let Ok(resp) = agent
                    .get(&current)
                    .header("Range", &format!("bytes={first}-{last}"))
                    .header("Accept-Encoding", "identity")
                    .call()
                else {
                    break;
                };
                let status = resp.status().as_u16();
                if matches!(status, 301 | 302 | 303 | 307 | 308) {
                    let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok()) else {
                        break;
                    };
                    let next = crate::audio_relay::strip_range_param(loc.trim());
                    if crate::audio_source::validated_url(&next).is_none() {
                        break;
                    }
                    effective_url = next.clone();
                    current = next;
                    continue;
                }
                resp_opt = Some(resp);
                break;
            }
            let Some(mut resp) = resp_opt else {
                continue;
            };
            let status = resp.status().as_u16();
            let Some(mime) = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.split(';').next())
            else {
                continue;
            };
            if !mime.eq_ignore_ascii_case("audio/mp4")
                && !mime.eq_ignore_ascii_case("application/octet-stream")
            {
                continue;
            }
            let (total_len, expected_bytes) = if status == 206 {
                let Some(range) = resp
                    .headers()
                    .get("content-range")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.strip_prefix("bytes "))
                else {
                    continue;
                };
                let Some((span, total_str)) = range.split_once('/') else {
                    continue;
                };
                let Some((start_str, end_str)) = span.split_once('-') else {
                    continue;
                };
                let (Ok(total), Ok(r_start), Ok(r_end)) = (
                    total_str.parse::<u64>(),
                    start_str.parse::<u64>(),
                    end_str.parse::<u64>(),
                ) else {
                    continue;
                };
                if !(12..=MAX_AUDIO_BYTES).contains(&total)
                    || r_start != first
                    || r_end < r_start
                    || r_end >= total
                {
                    continue;
                }
                (total, Some(r_end - r_start + 1))
            } else if status == 200 && first == 0 {
                let declared = resp
                    .headers()
                    .get("content-length")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok());
                if let Some(total) = declared {
                    if !(12..=MAX_AUDIO_BYTES).contains(&total) {
                        continue;
                    }
                    (total, Some(total))
                } else {
                    (0, None)
                }
            } else {
                continue;
            };
            if let Some(expected) = expected_bytes {
                let mut buf = Vec::with_capacity((expected as usize).min(CHUNK_SIZE as usize));
                if resp
                    .body_mut()
                    .as_reader()
                    .take(expected + 1)
                    .read_to_end(&mut buf)
                    .is_ok()
                    && buf.len() as u64 == expected
                {
                    return Some((total_len, buf));
                }
            } else {
                let mut buf = Vec::new();
                if resp
                    .body_mut()
                    .as_reader()
                    .take(MAX_AUDIO_BYTES + 1)
                    .read_to_end(&mut buf)
                    .is_ok()
                    && (12..=MAX_AUDIO_BYTES).contains(&(buf.len() as u64))
                {
                    let actual_len = buf.len() as u64;
                    return Some((actual_len, buf));
                }
            }
        }
        None
    };

    let (total_len, first_chunk) = fetch_range(0, CHUNK_SIZE - 1)?;
    if first_chunk.len() < 12 || &first_chunk[4..8] != b"ftyp" {
        return None;
    }
    let mut temp = tempfile::NamedTempFile::new_in(path.parent()?).ok()?;
    temp.write_all(&first_chunk).ok()?;
    let mut offset = first_chunk.len() as u64;
    while offset < total_len {
        let last = (offset + CHUNK_SIZE - 1).min(total_len - 1);
        let (chunk_total, chunk) = fetch_range(offset, last)?;
        if chunk_total != total_len || chunk.is_empty() {
            return None;
        }
        temp.write_all(&chunk).ok()?;
        offset += chunk.len() as u64;
    }
    temp.flush().ok()?;
    temp.persist(path).ok()?;
    Some(())
}

fn refresh_media_link(mut attempt: impl FnMut(bool) -> Result<(), String>) -> Result<(), String> {
    match attempt(false) {
        Err(first) if first.lines().any(|line| line.contains("unable to download video data") && line.contains("HTTP Error 403")) => {
            attempt(true).map_err(|second| {
                if second.contains("HTTP Error 403") || second.contains("Requested format is not available") {
                    "音频地址已刷新，服务仍未提供可用的 M4A 音频（首次请求返回 403）。请稍后重新播放。".into()
                } else {second}
            })
        }
        other => other,
    }
}

fn offline_path(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("offline")
        .join(format!("{id}.m4a")))
}

pub(crate) fn ensure_song_file_for_karaoke(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("无效的歌曲 ID".into());
    }
    if let Ok(off) = offline_path(app, id) {
        for ext in ["m4a", "webm", "mp3", "flac", "opus"] {
            let p = off.with_extension(ext);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    if let Some(cached) = cached_disk_audio(app, id) {
        return Ok(cached);
    }
    let cache = app.state::<OnlineCache>();
    let stream_url = resolved_audio(app, id)
        .filter(|s| !s.is_hls && !s.is_opus)
        .map(|s| s.url);
    prepare_song(&cache, audio_tools(app)?, id, stream_url.as_deref())
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineSongMeta {
    pub id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub artwork: String,
    #[serde(default)]
    pub local_cover_path: String,
    #[serde(default)]
    pub has_local_cover: bool,
    #[serde(default)]
    pub saved_at: u64,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub has_lrc: bool,
}

pub(crate) fn load_offline_meta(app: &AppHandle, id: &str) -> Option<OfflineSongMeta> {
    if !valid_id(id) {
        return None;
    }
    let meta_path = offline_path(app, id).ok()?.with_extension("json");
    std::fs::read_to_string(meta_path)
        .ok()
        .and_then(|s| serde_json::from_str::<OfflineSongMeta>(&s).ok())
}

pub(crate) fn save_offline_song_blocking(
    app: &AppHandle,
    id: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    artwork: Option<String>,
    lrc: Option<String>,
) -> Result<OfflineSongMeta, String> {
    if !valid_id(&id) {
        return Err("无效的歌曲".into());
    }
    let cache = app.state::<OnlineCache>();
    let offline = offline_path(app, &id)?;
    let dir = offline.parent().ok_or("离线目录不可用")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let existing_audio = existing_offline_audio(app, &id);
    let final_audio = if let Some(existing) = existing_audio {
        existing
    } else {
        let source = if let Some(cached) = cached_disk_audio(app, &id) {
            cached
        } else {
            if crate::desktop_settings::is_offline_mode(app) {
                return Err("离线模式下无法下载新歌曲".into());
            }
            let stream_url = resolved_audio(app, &id)
                .filter(|s| !s.is_hls && !s.is_opus)
                .map(|s| s.url);
            prepare_song(&cache, audio_tools(app)?, &id, stream_url.as_deref())?
        };
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("m4a");
        let target = offline.with_extension(ext);
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        std::io::copy(
            &mut std::fs::File::open(source).map_err(|e| e.to_string())?,
            &mut temp,
        )
        .map_err(|e| e.to_string())?;
        match temp.persist_noclobber(&target) {
            Ok(_) => target,
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => target,
            Err(e) => return Err(e.to_string()),
        }
    };
    if let Some(lrc_text) = lrc.filter(|s| !s.trim().is_empty()) {
        let _ = crate::resume::write(&offline.with_extension("lrc"), lrc_text.as_bytes());
    }
    let prev_meta = load_offline_meta(app, &id);
    let resolved_title = title
        .filter(|s| !s.trim().is_empty())
        .or_else(|| prev_meta.as_ref().map(|m| m.title.clone()).filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| id.clone());
    let resolved_artist = artist
        .filter(|s| !s.trim().is_empty())
        .or_else(|| prev_meta.as_ref().map(|m| m.artist.clone()))
        .unwrap_or_default();
    let resolved_album = album
        .filter(|s| !s.trim().is_empty())
        .or_else(|| prev_meta.as_ref().map(|m| m.album.clone()))
        .unwrap_or_default();
    let resolved_artwork = artwork
        .filter(|s| !s.trim().is_empty())
        .or_else(|| prev_meta.as_ref().map(|m| m.artwork.clone()))
        .unwrap_or_default();

    // Cache cover art locally in <offline_dir>/covers/<id>.jpg
    let local_cover = if !resolved_artwork.trim().is_empty() {
        crate::offline::download_and_save_offline_cover(app, &id, &resolved_artwork)
    } else {
        crate::offline::existing_offline_cover(app, &id)
    };
    let local_cover_path = local_cover
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let has_local_cover = local_cover.is_some();

    // Pre-fetch and persist synced lyrics to disk cache if missing
    let mut has_lrc = offline.with_extension("lrc").is_file()
        || !crate::lyrics::load_disk_versions(app, &id).is_empty();
    if !has_lrc && !resolved_title.trim().is_empty() && resolved_title != id {
        let song_for_lyrics = Song {
            id: id.clone(),
            title: resolved_title.clone(),
            detail: resolved_artist.clone(),
            cover: resolved_artwork.clone(),
        };
        if crate::lyrics::prefetch_and_cache_lyrics_blocking(app, &song_for_lyrics) {
            has_lrc = true;
        }
    }

    let bytes = std::fs::metadata(&final_audio).map(|m| m.len()).unwrap_or(0);
    let saved_at = prev_meta
        .as_ref()
        .map(|m| m.saved_at)
        .filter(|&t| t > 0)
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        });
    let meta = OfflineSongMeta {
        id: id.clone(),
        title: resolved_title,
        artist: resolved_artist,
        album: resolved_album,
        artwork: resolved_artwork,
        local_cover_path,
        has_local_cover,
        saved_at,
        bytes,
        has_lrc,
    };
    if let Ok(json) = serde_json::to_vec_pretty(&meta) {
        let _ = crate::resume::write(&offline.with_extension("json"), &json);
    }
    Ok(meta)
}

#[tauri::command]
pub async fn save_offline_song(
    app: AppHandle,
    id: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    artwork: Option<String>,
    lrc: Option<String>,
) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("无效的歌曲".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        save_offline_song_blocking(&app, id, title, artist, album, artwork, lrc)?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_offline_songs(app: AppHandle) -> Result<Vec<OfflineSongMeta>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = app
            .path()
            .app_local_data_dir()
            .map_err(|e| e.to_string())?
            .join("offline");
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut by_id: std::collections::HashMap<String, OfflineSongMeta> =
            std::collections::HashMap::new();
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if !matches!(ext, "m4a" | "webm" | "opus" | "mp3" | "flac") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !valid_id(stem) {
                    continue;
                }
                let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                if bytes == 0 {
                    continue;
                }
                let has_lrc = path.with_extension("lrc").is_file()
                    || !crate::lyrics::load_disk_versions(&app, stem).is_empty();
                let local_cover = crate::offline::existing_offline_cover(&app, stem);
                let local_cover_path = local_cover
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let has_local_cover = local_cover.is_some();
                let meta_path = path.with_extension("json");
                let meta = std::fs::read_to_string(&meta_path)
                    .ok()
                    .and_then(|s| serde_json::from_str::<OfflineSongMeta>(&s).ok())
                    .map(|mut m| {
                        m.bytes = bytes;
                        m.has_lrc = has_lrc;
                        m.local_cover_path = local_cover_path.clone();
                        m.has_local_cover = has_local_cover;
                        m
                    })
                    .unwrap_or_else(|| OfflineSongMeta {
                        id: stem.to_string(),
                        title: stem.to_string(),
                        artist: String::new(),
                        album: String::new(),
                        artwork: String::new(),
                        local_cover_path,
                        has_local_cover,
                        saved_at: 0,
                        bytes,
                        has_lrc,
                    });
                by_id.insert(stem.to_string(), meta);
            }
        }
        let mut rows: Vec<OfflineSongMeta> = by_id.into_values().collect();
        rows.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        Ok(rows)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn remove_offline_song(app: AppHandle, id: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("无效的歌曲 ID".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let base = offline_path(&app, &id)?;
        for ext in ["m4a", "webm", "opus", "mp3", "flac", "json", "lrc", "jpg"] {
            let p = base.with_extension(ext);
            if p.exists() {
                let _ = std::fs::remove_file(p);
            }
        }
        if let Ok(cover) = crate::offline::offline_cover_path(&app, &id) {
            if cover.exists() {
                let _ = std::fs::remove_file(cover);
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn play_online_song(
    app: AppHandle,
    song: Song,
    playback: tauri::State<'_, crate::playback::Playback>,
) -> Result<crate::playback::Snapshot, String> {
    play_song(app, song, playback.inner().clone()).await
}

fn check_song(song: &Song) -> Result<(), String> {
    if valid_id(&song.id) && !song.title.trim().is_empty() {
        Ok(())
    } else {
        Err("无效的歌曲".into())
    }
}

pub(crate) fn queue_path(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    if let Some(p) = existing_offline_audio(app, id) {
        return Ok(p);
    }
    if let Some(p) = cached_disk_audio(app, id) {
        return Ok(p);
    }
    Ok(app
        .state::<OnlineCache>()
        .directory
        .join(format!("{id}.m4a")))
}

fn prepare_playback(
    app: &AppHandle,
    song: &Song,
    path: &std::path::Path,
    reuse_resident_mpv: bool,
) -> Result<Option<crate::native_audio::Session>, String> {
    let id = song.id.as_str();
    let has_local = path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
        || cached_disk_audio(app, id).is_some();
    if has_local {
        return Ok(None);
    }
    if crate::desktop_settings::is_offline_mode(app) {
        return Err("离线模式下仅可播放已下载或已缓存的本地歌曲".into());
    }
    if restore_fallback(app,song).is_some(){return Ok(None);}
    let helper = audio_host(app);
    let mpv = preferred_mpv(app);
    let stream = resolved_audio(app, id);
    if helper.is_some() || mpv.is_some() {
        if let Some(resolved) = &stream {
            if reuse_resident_mpv && mpv.is_some() {
                // Stream URL is now hot in OnlineCache.resolved; let playback::open_track
                // hot-swap inside the resident YtmMpv.exe with zero process spawn!
                return Ok(None);
            }
            if let Ok(session) =
                open_online_session(app, mpv.as_deref(), helper.as_deref(), id, resolved, 0.0, false)
            {
                if !resolved.is_hls {
                    remember_audio(app, id, &resolved.url);
                }
                return Ok(Some(session));
            }
            clear_resolved_audio(app, id);
        }
    }
    let direct_url = stream
        .as_ref()
        .filter(|s| !s.is_hls && !s.is_opus)
        .map(|s| s.url.as_str());
    // Route failed online downloads through the YouTube fallback handler.
    download_with_youtube_fallback(app, song, direct_url)?;
    Ok(None)
}

#[tauri::command]
pub(crate) fn prepare_radio_song(
    seed: String,
    song: Option<Song>,
    playback: tauri::State<'_, crate::playback::Playback>,
) -> Result<(), String> {
    if !valid_id(&seed) {
        return Err("无效的歌曲编号".into());
    }
    if let Some(song) = &song {
        check_song(song)?;
    }
    playback.post(crate::playback::Command::RadioCandidate(seed, song));
    Ok(())
}

#[tauri::command]
pub(crate) async fn queue_collection(
    app: AppHandle,
    songs: Vec<Song>,
    mode: crate::playback::QueueMode,
    index: Option<usize>,
    shuffle: Option<bool>,
    playback: tauri::State<'_, crate::playback::Playback>,
) -> Result<crate::playback::Snapshot, String> {
    if songs.is_empty() {
        return Err("队列需要至少 1 首有效歌曲".into());
    }
    let selection = matches!(mode, crate::playback::QueueMode::Play).then(|| playback.begin_selection());
    let requested_start = index.unwrap_or_default().min(songs.len().saturating_sub(1));
    let mut filtered = Vec::with_capacity(songs.len().min(2000));
    let mut start = 0usize;
    let mut start_set = false;
    for (i, mut song) in songs.into_iter().enumerate() {
        if filtered.len() >= 2000 {
            break;
        }
        if !valid_id(&song.id) {
            continue;
        }
        if song.title.trim().is_empty() {
            song.title = song.id.clone();
        }
        crate::phone::apply_cached_bilingual_title(&app, &mut song);
        if i == requested_start || (!start_set && i > requested_start) {
            start = filtered.len();
            start_set = true;
        }
        filtered.push(song);
    }
    if filtered.is_empty() {
        return Err("没有可加入队列的有效歌曲".into());
    }
    let enrich_list: Vec<Song> = filtered
        .iter()
        .skip(start)
        .take(12)
        .cloned()
        .collect();
    let app_for_enrich = app.clone();
    let pb_for_enrich = playback.inner().clone();
    let player = playback.inner().clone();
    let (entries, session) = tauri::async_runtime::spawn_blocking(move || {
        let entries: Vec<_> = filtered
            .into_iter()
            .map(|song| Ok((queue_path(&app, &song.id)?, song)))
            .collect::<Result<_, String>>()?;
        let session = if matches!(mode, crate::playback::QueueMode::Play) {
            let (path, song) = &entries[start];
            if let Some(prepared) = player.claim_prepared(path) {
                Some(prepared)
            } else {
                prepare_playback(&app, song, path, player.has_resident_mpv())?
            }
        } else {
            None
        };
        Ok::<_, String>((entries, session))
    })
    .await
    .map_err(|error| error.to_string())??;
    let command = crate::playback::Command::QueueOnline(
        entries, mode, start, shuffle.unwrap_or_default(), session,
    );
    let command = match selection {
        Some(ticket) => ticket.ready(command),
        None => command,
    };
    let snap = playback.request(command).await?;
    if !crate::desktop_settings::is_offline_mode(&app_for_enrich) {
        crate::phone::spawn_title_enrichment(app_for_enrich, pb_for_enrich, enrich_list);
    }
    Ok(snap)
}

pub(crate) async fn play_song(
    app: AppHandle,
    mut song: Song,
    playback: crate::playback::Playback,
) -> Result<crate::playback::Snapshot, String> {
    check_song(&song)?;
    let selection = playback.begin_selection();
    let offline_mode = crate::desktop_settings::is_offline_mode(&app);
    if song.title.trim().is_empty() || song.title.trim() == song.id {
        if let Some(meta) = load_offline_meta(&app, &song.id) {
            if !meta.title.trim().is_empty() {
                song.title = meta.title;
            }
            if song.detail.trim().is_empty() && !meta.artist.trim().is_empty() {
                song.detail = meta.artist;
            }
            if song.cover.trim().is_empty() && !meta.artwork.trim().is_empty() {
                song.cover = meta.artwork;
            }
        } else if !offline_mode {
            let looked = crate::phone::lookup_song(song.id.clone()).await;
            if !looked.title.is_empty() {
                song.title = looked.title;
            }
            if song.detail.trim().is_empty() && !looked.detail.is_empty() {
                song.detail = looked.detail;
            }
        }
    }
    selection.check()?;
    let title_cached = crate::phone::apply_cached_bilingual_title(&app, &mut song);
    let enrich_song = if title_cached || offline_mode {
        None
    } else {
        Some(song.clone())
    };
    let app_for_enrich = app.clone();
    let id = song.id.clone();
    let prep_song = song.clone();
    let player = playback.clone();
    let (path, session) = tauri::async_runtime::spawn_blocking(move || {
        let path = queue_path(&app, &id)?;
        let session = if let Some(prepared) = player.claim_prepared(&path) {
            Some(prepared)
        } else {
            prepare_playback(&app, &prep_song, &path, player.has_resident_mpv())?
        };
        Ok::<_, String>((path, session))
    })
    .await
    .map_err(|e| e.to_string())??;
    let snap = playback
        .request(selection.ready(crate::playback::Command::PlayOnline(path, song, session)))
        .await?;
    if let Some(s) = enrich_song {
        crate::phone::spawn_title_enrichment(app_for_enrich, playback, vec![s]);
    }
    Ok(snap)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fallback_requires_public_metadata_after_inspection() {
        let song = Song {
            id: "original000".into(),
            title: "Blue".into(),
            detail: "Song • A Star • Album".into(),
            cover: "old".into(),
        };
        let plan = youtube_match::Search::new(
            &song.title,
            youtube_match::artist(&song.detail),
            |_, _| unreachable!(),
        );
        let mut video = json!({"title": "A Star - Blue (Lyrics)", "channel": "Channel"});
        assert_eq!(alternative_score(&plan, &video, false), Some(600));
        assert_eq!(alternative_score(&plan, &video, true), None);
        video["availability"] = json!("public");
        assert_eq!(alternative_score(&plan, &video, true), Some(600));
        video["description"] = json!("My cover of the original");
        assert_eq!(alternative_score(&plan, &video, true), None);
    }

    #[test]
    fn refreshes_only_after_a_media_403() {
        let mut attempts = Vec::new();
        let result = refresh_media_link(|retry| {
            attempts.push(retry);
            if retry {
                Ok(())
            } else {
                Err("ERROR: unable to download video data: HTTP Error 403: Forbidden".into())
            }
        });
        assert!(result.is_ok());
        assert_eq!(attempts, [false, true]);
        assert!(
            refresh_media_link(|retry| {
                assert!(!retry);
                Err("Private video".into())
            })
            .is_err()
        );
        let msg =
            refresh_media_link(|_| Err("unable to download video data: HTTP Error 403".into()))
                .unwrap_err();
        assert!(msg.contains("403"));
    }
    #[test]
    fn rejects_invalid_ids_and_non_catalog_responses() {
        assert!(valid_id("wR5qHgv-Of4"));
        assert!(!valid_id("invalid?id!"));
        assert!(songs(&json!({"error": 400})).is_err());
    }
}
