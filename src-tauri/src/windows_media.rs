use crate::{catalog::Song, playback::Command};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command as ProcessCommand, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    time::Duration,
};

#[derive(Clone, Default)]
struct ActiveTrackMeta {
    mode: String,
    title: String,
    artist: String,
    cover_url: String,
}

pub(crate) struct MediaBridge {
    child: Child,
    input: Arc<Mutex<ChildStdin>>,
    buttons: Receiver<Command>,
    last: Arc<Mutex<String>>,
    active: Arc<Mutex<ActiveTrackMeta>>,
    cover_cache: Arc<Mutex<HashMap<String, String>>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
}

impl MediaBridge {
    pub(crate) fn open(tools: &Path) -> Option<Self> {
        let mut child = ProcessCommand::new(tools.join("YtmMedia.exe"))
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let input = child.stdin.take()?;
        let output = child.stdout.take()?;
        let (sender, buttons) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let command = match line.as_str() {
                    "play" => Command::Resume,
                    "pause" | "stop" => Command::Pause,
                    "next" => Command::Next,
                    "previous" => Command::Previous,
                    _ => continue,
                };
                if sender.send(command).is_err() {
                    break;
                }
            }
        });
        Some(Self {
            child,
            input: Arc::new(Mutex::new(input)),
            buttons,
            last: Arc::new(Mutex::new(String::new())),
            active: Arc::new(Mutex::new(ActiveTrackMeta::default())),
            cover_cache: Arc::new(Mutex::new(HashMap::new())),
            in_flight: Arc::new(Mutex::new(HashSet::new())),
        })
    }

    pub(crate) fn next_button(&self) -> Option<Command> {
        self.buttons.try_recv().ok()
    }

    pub(crate) fn update(&mut self, song: Option<&Song>, local: Option<&str>, playing: bool) {
        if song.is_none() && local.is_none() {
            if let Ok(mut a) = self.active.lock() {
                *a = ActiveTrackMeta::default();
            }
            send_row(&self.input, &self.last, "closed\t\t\t");
            return;
        }
        let mode = if playing { "playing" } else { "paused" }.to_owned();
        let title = clean(
            song.map(|track| track.title.as_str())
                .or(local)
                .unwrap_or_default(),
        );
        let artist = clean(
            song.map(|track| crate::lyrics::artist_name(&track.detail))
                .unwrap_or_default(),
        );
        let raw_cover = song.map(|track| track.cover.trim()).unwrap_or_default();
        let (cover_url, local_thumb) = resolve_cover_source(raw_cover, &self.cover_cache);
        if let Ok(mut a) = self.active.lock() {
            *a = ActiveTrackMeta {
                mode: mode.clone(),
                title: title.clone(),
                artist: artist.clone(),
                cover_url: cover_url.clone(),
            };
        }
        let row = format!("{mode}\t{title}\t{artist}\t{}", clean_path(&local_thumb));
        send_row(&self.input, &self.last, &row);

        if local_thumb.is_empty() && !cover_url.is_empty() {
            let should_fetch = self
                .in_flight
                .lock()
                .map(|mut set| set.insert(cover_url.clone()))
                .unwrap_or(false);
            if should_fetch {
                let input = Arc::clone(&self.input);
                let last = Arc::clone(&self.last);
                let active = Arc::clone(&self.active);
                let cache = Arc::clone(&self.cover_cache);
                let in_flight = Arc::clone(&self.in_flight);
                let url = cover_url.clone();
                std::thread::spawn(move || {
                    let saved = download_cover_to_disk(&url);
                    if let Ok(mut set) = in_flight.lock() {
                        set.remove(&url);
                    }
                    if let Some(path_str) = saved {
                        if let Ok(mut map) = cache.lock() {
                            if map.len() > 64 {
                                map.clear();
                            }
                            map.insert(url.clone(), path_str.clone());
                        }
                        if let Ok(cur) = active.lock() {
                            if cur.cover_url == url && !cur.mode.is_empty() {
                                let updated = format!(
                                    "{}\t{}\t{}\t{}",
                                    cur.mode,
                                    cur.title,
                                    cur.artist,
                                    clean_path(&path_str)
                                );
                                send_row(&input, &last, &updated);
                            }
                        }
                    }
                });
            }
        }
    }
}

impl Drop for MediaBridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn send_row(input: &Arc<Mutex<ChildStdin>>, last: &Arc<Mutex<String>>, row: &str) {
    let Ok(mut prev) = last.lock() else {
        return;
    };
    if *prev == row {
        return;
    }
    if let Ok(mut stdin) = input.lock() {
        if writeln!(stdin, "{row}").and_then(|()| stdin.flush()).is_ok() {
            *prev = row.to_owned();
        }
    }
}

fn resolve_cover_source(
    raw: &str,
    cache: &Arc<Mutex<HashMap<String, String>>>,
) -> (String, String) {
    if raw.is_empty() {
        return (String::new(), String::new());
    }
    if let Some(local) = raw.strip_prefix("file:///").or_else(|| raw.strip_prefix("file://")) {
        let p = local.replace('/', "\\");
        if Path::new(&p).is_file() {
            return (String::new(), p);
        }
    } else if Path::new(raw).is_absolute() && Path::new(raw).is_file() {
        return (String::new(), raw.to_owned());
    }
    let Some(url) = crate::discord::cover_url(raw) else {
        return (String::new(), String::new());
    };
    if let Ok(map) = cache.lock() {
        if let Some(path) = map.get(&url) {
            if Path::new(path).is_file() {
                return (url, path.clone());
            }
        }
    }
    if let Some(existing) = cached_file_on_disk(&url) {
        if let Ok(mut map) = cache.lock() {
            map.insert(url.clone(), existing.clone());
        }
        return (url, existing);
    }
    (url, String::new())
}

fn smtc_cover_dir() -> PathBuf {
    std::env::temp_dir().join("ytm-desk-smtc-covers")
}

fn cover_hash(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    let digest = hasher.finalize();
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

fn cached_file_on_disk(url: &str) -> Option<String> {
    let dir = smtc_cover_dir();
    let hash = cover_hash(url);
    for ext in ["jpg", "png"] {
        let path = dir.join(format!("{hash}.{ext}"));
        if path.is_file() {
            return Some(path.to_string_lossy().into_owned());
        }
    }
    None
}

fn download_cover_to_disk(url: &str) -> Option<String> {
    let dir = smtc_cover_dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .max_redirects(4);
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    let agent: ureq::Agent = builder.build().into();
    let bytes = agent
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .ok()?;
    if bytes.len() < 16 {
        return None;
    }
    let hash = cover_hash(url);
    let is_jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    let is_png = bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]);
    if is_jpeg || is_png {
        let ext = if is_jpeg { "jpg" } else { "png" };
        let path = dir.join(format!("{hash}.{ext}"));
        std::fs::write(&path, &bytes).ok()?;
        return Some(path.to_string_lossy().into_owned());
    }
    // Convert WebP or other formats to PNG for universal Wallpaper Engine / SMTC compatibility
    let decoded = image::load_from_memory(&bytes).ok()?;
    let path = dir.join(format!("{hash}.png"));
    decoded.save_with_format(&path, image::ImageFormat::Png).ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(250).collect()
}

fn clean_path(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(512).collect()
}
