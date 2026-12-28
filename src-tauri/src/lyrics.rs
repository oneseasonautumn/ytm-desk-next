#[path = "connect_sync.rs"]
pub(crate) mod connect_sync;
use crate::{
    catalog::Song,
    discovery,
    playback::{Lyric, TimedWord, finalize_line_word_ends, parse_lyrics},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::{AppHandle, Manager};

#[derive(Clone, Deserialize, Serialize)]
pub struct Version {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) synced: bool,
    pub(crate) lines: Vec<Lyric>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsCacheStats {
    pub tracks: usize,
    pub bytes: u64,
    pub electron_tracks: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub copied_files: usize,
    pub imported_links: usize,
}

fn cache_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("lyrics-cache"))
}

fn electron_roaming_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("YTM Desk"))
}

pub(crate) fn lyrics_http_agent(timeout_secs: u64) -> ureq::Agent {
    let mut builder =
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(timeout_secs)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    builder.build().into()
}

fn video_hash(video_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(video_id.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn perform_electron_migration(app: &AppHandle, force: bool) -> MigrationReport {
    let Some(dest_cache) = cache_dir(app) else {
        return MigrationReport {
            copied_files: 0,
            imported_links: 0,
        };
    };
    let Ok(local_root) = app.path().app_local_data_dir() else {
        return MigrationReport {
            copied_files: 0,
            imported_links: 0,
        };
    };
    let marker = local_root.join(".electron-lyrics-migrated");
    if !force && marker.exists() {
        return MigrationReport {
            copied_files: 0,
            imported_links: 0,
        };
    }

    let mut copied_files = 0usize;
    let mut imported_links = 0usize;
    let _ = fs::create_dir_all(&dest_cache);

    if let Some(old_root) = electron_roaming_dir() {
        // 1. Copy YTM Desk\lyrics-cache\* into app_local_data_dir\lyrics-cache\
        let old_cache = old_root.join("lyrics-cache");
        if old_cache.is_dir() {
            if let Ok(entries) = fs::read_dir(&old_cache) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if !name.ends_with(".json") {
                        continue;
                    }
                    let dest = dest_cache.join(name);
                    if name == "index.json" {
                        if let Some(old_idx) = read_json(&path, 15_000_000) {
                            let mut merged = read_json(&dest, 15_000_000)
                                .unwrap_or_else(|| json!({ "schema": 1, "entries": {} }));
                            if let (Some(src_map), Some(dst_map)) = (
                                old_idx["entries"].as_object(),
                                merged["entries"].as_object_mut(),
                            ) {
                                for (k, v) in src_map {
                                    dst_map.entry(k.clone()).or_insert_with(|| v.clone());
                                }
                            }
                            if let Ok(bytes) = serde_json::to_vec(&merged) {
                                let _ = crate::resume::write(&dest, &bytes);
                            }
                        }
                        continue;
                    }
                    if !dest.exists() {
                        if fs::copy(&path, &dest).is_ok() {
                            copied_files += 1;
                        }
                    }
                }
            }
        }

        // 2. Import NetEase links and manual source/original bindings from lyric-links.json
        let links_path = old_root.join("lyric-links.json");
        if let Some(links_json) = read_json(&links_path, 2_000_000) {
            if let Some(netease_src) = links_json["netease"].as_object() {
                let netease_dest_path = local_root.join("netease-links.json");
                let mut current_map: HashMap<String, String> = fs::read(&netease_dest_path)
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default();
                for (vid, nid) in netease_src {
                    if let Some(val) = nid.as_str().filter(|s| !s.is_empty()) {
                        if !current_map.contains_key(vid) {
                            current_map.insert(vid.clone(), val.to_owned());
                            imported_links += 1;
                        }
                    }
                }
                if let Ok(bytes) = serde_json::to_vec(&current_map) {
                    let _ = crate::resume::write(&netease_dest_path, &bytes);
                }
            }
            let electron_links_dest = local_root.join("electron-lyric-links.json");
            if let Ok(bytes) = serde_json::to_vec(&links_json) {
                let _ = crate::resume::write(&electron_links_dest, &bytes);
            }
        }
    }

    let _ = fs::write(marker, b"1");
    MigrationReport {
        copied_files,
        imported_links,
    }
}

fn save_queried_versions(app: &AppHandle, song: &Song, versions: &[Version], providers: &[String], complete: bool) {
    if versions.is_empty() { return; }
    let Some(dir) = cache_dir(app) else { return; };
    let _ = fs::create_dir_all(&dir);
    let path = dir.join(format!("next_{}.json", video_hash(&song.id)));
    let payload = json!({
        "schema": 2,
        "queried": providers,
        "complete": complete,
        "videoId": song.id,
        "title": song.title,
        "detail": song.detail,
        "savedAtMs": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
        "versions": versions.iter().filter(|v|v.id!="mobile:cache").collect::<Vec<_>>(),
    });
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        if crate::resume::write(&path, &bytes).is_ok() { connect_sync::changed(); }
    }
}

pub(crate) fn load_disk_versions(app: &AppHandle, video_id: &str) -> Vec<Version> {
    let Some(dir) = cache_dir(app) else {
        return vec![];
    };
    let path = dir.join(format!("next_{}.json", video_hash(video_id)));
    let mut versions:Vec<Version>=read_json(&path,8_000_000)
        .and_then(|v|serde_json::from_value(v["versions"].clone()).ok()).unwrap_or_default();
    versions.retain(|v| v.id!="mobile:cache");
    versions.extend(connect_sync::mobile(&dir,video_id));
    versions
}

pub(crate) fn save_disk_enriched(
    app: &AppHandle,
    video_id: &str,
    version_id: &str,
    translation: bool,
    romanization: bool,
    language: &str,
    lines: &[Lyric],
) {
    if video_id.trim().is_empty() || lines.is_empty() {
        return;
    }
    let Some(dir) = cache_dir(app) else {
        return;
    };
    let _ = fs::create_dir_all(&dir);
    let key = format!("{video_id}:{version_id}:{translation}:{romanization}:{language}");
    let path = dir.join(format!("enriched_{}.json", video_hash(&key)));
    let payload = json!({
        "schema": 1,
        "videoId": video_id,
        "versionId": version_id,
        "translation": translation,
        "romanization": romanization,
        "language": language,
        "lines": lines,
    });
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        if crate::resume::write(&path, &bytes).is_ok() { connect_sync::changed(); }
    }
}

pub(crate) fn load_disk_enriched(
    app: &AppHandle,
    video_id: &str,
    version_id: &str,
    translation: bool,
    romanization: bool,
    language: &str,
) -> Option<Vec<Lyric>> {
    let dir = cache_dir(app)?;
    let key = format!("{video_id}:{version_id}:{translation}:{romanization}:{language}");
    let path = dir.join(format!("enriched_{}.json", video_hash(&key)));
    let val = read_json(&path, 6_000_000)?;
    let mut lines: Vec<Lyric> = serde_json::from_value(val["lines"].clone()).ok()?;
    if lines.iter().any(|l| crate::lyrics_extra::has_kana(&l.text)) {
        for line in &mut lines {
            if crate::lyrics_extra::has_pinyin_tone_marks(&line.romanization) {
                line.romanization.clear();
                line.romanization_words.clear();
            }
        }
    }
    finalize_line_word_ends(&mut lines);
    Some(lines)
}

#[tauri::command]
pub async fn lyrics_cache_info(app: AppHandle) -> Result<LyricsCacheStats, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _ = perform_electron_migration(&app, false);
        let mut tracks = HashSet::new();
        let mut bytes = 0u64;
        if let Some(dir) = cache_dir(&app) {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if !name.ends_with(".json") || name == "index.json" {
                        continue;
                    }
                    if let Ok(meta) = entry.metadata() {
                        bytes += meta.len();
                    }
                    if !name.starts_with("enriched_") {
                        tracks.insert(name.to_owned());
                    }
                }
            }
        }
        let electron_tracks = electron_roaming_dir()
            .map(|d| d.join("lyrics-cache"))
            .and_then(|d| fs::read_dir(d).ok())
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        let n = e.file_name();
                        let s = n.to_string_lossy();
                        s.ends_with(".json") && s != "index.json"
                    })
                    .count()
            })
            .unwrap_or(0);
        LyricsCacheStats {
            tracks: tracks.len(),
            bytes,
            electron_tracks,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn migrate_electron_cache(app: AppHandle) -> Result<MigrationReport, String> {
    tauri::async_runtime::spawn_blocking(move || perform_electron_migration(&app, true))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn clear_disk_lyrics_cache(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut writers = WRITERS.lock().map_err(|_| "缓存繁忙")?;
        writers.clear();
        if let Some(dir) = cache_dir(&app) {
            if dir.exists() {
                let _ = fs::remove_dir_all(&dir);
            }
            let _ = fs::create_dir_all(&dir);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedLyricEntry {
    pub key: String,
    pub storage_type: String,
    pub video_id: String,
    pub title: String,
    pub detail: String,
    pub saved_at_ms: u64,
    pub versions_count: usize,
    pub has_synced: bool,
    pub has_word_synced: bool,
    pub source_names: Vec<String>,
}

fn legacy_entry(path: &Path, file: &str) -> Option<Version> {
    let record = read_json(path, 3_000_000)?;
    legacy_version(file, &record)
}

fn load_legacy_versions_for_id(app: &AppHandle, id: &str) -> Vec<Version> {
    let mut versions = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut scan_dir = |directory: &Path| {
        let Some(index) = read_json(&directory.join("index.json"), 15_000_000) else {
            return;
        };
        let Some(entries) = index["entries"].as_object() else {
            return;
        };
        let mut matches: Vec<_> = entries
            .iter()
            .filter(|(file, row)| {
                file.len() == 64
                    && file.bytes().all(|c| c.is_ascii_hexdigit())
                    && row["entry"]["videoId"] == id
            })
            .collect();
        matches.sort_by(|(_, a), (_, b)| {
            b["entry"]["updatedAt"]
                .as_str()
                .cmp(&a["entry"]["updatedAt"].as_str())
        });
        for (file, _) in matches.into_iter().take(12) {
            if !seen_ids.insert(format!("legacy:{file}")) {
                continue;
            }
            if let Some(version) = legacy_entry(&directory.join(format!("{file}.json")), file) {
                versions.push(version);
            }
        }
    };
    if let Some(local_cache) = cache_dir(app) {
        scan_dir(&local_cache);
    }
    if let Some(old_root) = electron_roaming_dir() {
        scan_dir(&old_root.join("lyrics-cache"));
    }
    versions
}

#[tauri::command]
pub async fn list_cached_lyrics(app: AppHandle) -> Result<Vec<CachedLyricEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _ = perform_electron_migration(&app, false);
        let Some(dir) = cache_dir(&app) else {
            return Ok(vec![]);
        };
        let mut entries = Vec::new();
        if let Ok(read) = fs::read_dir(&dir) {
            for item in read.flatten() {
                let path = item.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if !name.starts_with("next_") || !name.ends_with(".json") {
                    continue;
                }
                let Some(val) = read_json(&path, 8_000_000) else {
                    continue;
                };
                let video_id = val["videoId"].as_str().unwrap_or_default().to_owned();
                if video_id.is_empty() {
                    continue;
                }
                let versions: Vec<Version> =
                    serde_json::from_value(val["versions"].clone()).unwrap_or_default();
                let has_synced = versions.iter().any(|v| v.synced);
                let has_word_synced = versions
                    .iter()
                    .any(|v| v.lines.iter().any(|l| !l.words.is_empty()));
                let source_names = versions.iter().map(|v| v.name.clone()).collect();
                entries.push(CachedLyricEntry {
                    key: name.to_owned(),
                    storage_type: "next".into(),
                    video_id,
                    title: val["title"].as_str().unwrap_or("未知歌曲").to_owned(),
                    detail: val["detail"].as_str().unwrap_or_default().to_owned(),
                    saved_at_ms: val["savedAtMs"].as_u64().unwrap_or(0),
                    versions_count: versions.len(),
                    has_synced,
                    has_word_synced,
                    source_names,
                });
            }
        }
        if let Some(index) = read_json(&dir.join("index.json"), 15_000_000) {
            if let Some(map) = index["entries"].as_object() {
                for (file, row) in map {
                    if file.len() != 64 || !file.bytes().all(|c| c.is_ascii_hexdigit()) {
                        continue;
                    }
                    let entry = &row["entry"];
                    let video_id = entry["videoId"].as_str().unwrap_or_default().to_owned();
                    let title = entry["title"]
                        .as_str()
                        .or_else(|| entry["song"].as_str())
                        .unwrap_or(&video_id)
                        .to_owned();
                    let detail = entry["artist"].as_str().unwrap_or_default().to_owned();
                    let source_name = entry["source"]
                        .as_str()
                        .unwrap_or("Electron 缓存")
                        .to_owned();
                    let updated_ms = entry["updatedAtMs"].as_u64().unwrap_or(0);
                    entries.push(CachedLyricEntry {
                        key: file.clone(),
                        storage_type: "electron".into(),
                        video_id,
                        title,
                        detail,
                        saved_at_ms: updated_ms,
                        versions_count: 1,
                        has_synced: true,
                        has_word_synced: false,
                        source_names: vec![source_name],
                    });
                }
            }
        }
        entries.sort_by(|a, b| b.saved_at_ms.cmp(&a.saved_at_ms));
        Ok(entries)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_cached_lyric_detail(
    app: AppHandle,
    key: String,
    storage_type: String,
) -> Result<Vec<Version>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(dir) = cache_dir(&app) else {
            return Ok(vec![]);
        };
        if storage_type == "next" {
            if !key.starts_with("next_")
                || !key.ends_with(".json")
                || key.contains(['/', '\\', '.']) && key.matches('.').count() > 1
            {
                return Err("无效的缓存键".into());
            }
            let Some(val) = read_json(&dir.join(&key), 8_000_000) else {
                return Ok(vec![]);
            };
            Ok(serde_json::from_value(val["versions"].clone()).unwrap_or_default())
        } else if storage_type == "electron" {
            if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err("无效的缓存键".into());
            }
            Ok(legacy_entry(&dir.join(format!("{key}.json")), &key)
                .into_iter()
                .collect())
        } else {
            Err("未知缓存类型".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_cached_lyric(
    app: AppHandle,
    key: String,
    storage_type: String,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(dir) = cache_dir(&app) else {
            return Ok(());
        };
        if storage_type == "next" {
            if !key.starts_with("next_")
                || !key.ends_with(".json")
                || key.contains(['/', '\\'])
                || key.matches('.').count() > 1
            {
                return Err("无效的缓存键".into());
            }
            let path = dir.join(&key);
            if path.is_file() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
            Ok(())
        } else if storage_type == "electron" {
            if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err("无效的缓存键".into());
            }
            let file_path = dir.join(format!("{key}.json"));
            if file_path.is_file() {
                let _ = fs::remove_file(file_path);
            }
            let idx_path = dir.join("index.json");
            if let Some(mut idx) = read_json(&idx_path, 15_000_000) {
                if let Some(map) = idx["entries"].as_object_mut() {
                    if map.remove(&key).is_some() {
                        if let Ok(bytes) = serde_json::to_vec(&idx) {
                            let _ = crate::resume::write(&idx_path, &bytes);
                        }
                    }
                }
            }
            Ok(())
        } else {
            Err("未知缓存类型".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

static WRITERS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, uuid::Uuid>>> =
    std::sync::LazyLock::new(Default::default);

#[derive(Serialize)]
pub struct LyricsFetch {
    versions: Vec<Version>,
    cacheable: bool,
}

// Only back off repeated slow empty responses. Normal misses and manual retries stay independent.
#[derive(Default)]
struct SourceHealth {
    slow_misses: u8,
    retry_at: Option<std::time::Instant>,
}
impl SourceHealth {
    fn record(&mut self, found: bool, elapsed: Duration, source: &str) {
        let threshold = if source == "kugou" { Duration::from_millis(2200) } else { Duration::from_secs(5) };
        if found || elapsed < threshold {
            *self = Self::default();
        } else {
            self.slow_misses = self.slow_misses.saturating_add(1);
            if self.slow_misses >= 2 {
                self.retry_at = Some(std::time::Instant::now() + Duration::from_secs(30));
            }
        }
    }
    fn cooling(&self) -> bool {
        self.retry_at.is_some_and(|deadline| deadline > std::time::Instant::now())
    }
}

fn cache_covers(disk: &Value, providers: &[String]) -> bool {
    if disk["complete"] == false { return false; }
    let Some(queried) = disk["queried"].as_array() else { return false; };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default().as_millis() as u64;
    let saved = disk["savedAtMs"].as_u64().unwrap_or_default();
    saved <= now && now - saved < 7 * 86_400_000 &&
        (queried.is_empty() || (!providers.is_empty() &&
        providers.iter().all(|p| queried.iter().any(|v| v.as_str() == Some(p.as_str())))))
}

#[test]
fn provider_cache_never_hides_new_sources() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();
    let mut disk = json!({"savedAtMs":now,"queried":["lrclib_line"]});
    assert!(cache_covers(&disk, &["lrclib_line".into()]));
    assert!(!cache_covers(&disk, &["better_syllable".into()]));
    assert!(!cache_covers(&disk, &[]));
    disk["complete"] = json!(false);
    assert!(!cache_covers(&disk, &["lrclib_line".into()]));
    disk["complete"] = json!(true);
    disk["savedAtMs"] = json!(1);
    assert!(!cache_covers(&disk, &["lrclib_line".into()]));
}

#[test]
fn source_cooldown_only_after_repeated_slow_misses() {
    let mut health = SourceHealth::default();
    for _ in 0..5 { health.record(false, Duration::from_millis(250), "test"); }
    assert!(!health.cooling());
    health.record(false, Duration::from_secs(6), "test");
    assert!(!health.cooling());
    health.record(false, Duration::from_secs(6), "test");
    assert!(health.cooling());
    health.record(true, Duration::from_secs(6), "test");
    assert!(!health.cooling());
}

fn load_offline_lrc_version(app: &AppHandle, video_id: &str) -> Option<Version> {
    let dir = crate::offline::offline_dir(app).ok()?;
    let path = dir.join(format!("{video_id}.lrc"));
    let text = fs::read_to_string(path).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    let synced = parse_lyrics(&text);
    if !synced.is_empty() {
        return Some(Version {
            id: "offline:lrc".into(),
            name: "离线歌词 · LRC".into(),
            synced: true,
            lines: synced,
        });
    }
    let plain = plain_lines(&text);
    if !plain.is_empty() {
        return Some(Version {
            id: "offline:text".into(),
            name: "离线歌词 · 文本".into(),
            synced: false,
            lines: plain,
        });
    }
    None
}

pub(crate) fn prefetch_and_cache_lyrics_blocking(app: &AppHandle, song: &Song) -> bool {
    if !crate::catalog::valid_id(&song.id)
        || song.title.trim().is_empty()
        || crate::desktop_settings::is_offline_mode(app)
    {
        return false;
    }
    if !load_disk_versions(app, &song.id).is_empty() {
        return true;
    }
    let versions = std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let spawn = |idx: usize, work: Box<dyn FnOnce() -> Vec<Version> + Send>| {
            let sender = tx.clone();
            scope.spawn(move || {
                let mut batch = work();
                batch.retain(|v| !v.lines.is_empty());
                let _ = sender.send((idx, batch));
            });
        };
        let s1 = song.clone();
        spawn(0, Box::new(move || unison_lyrics(&s1, None)));
        let s2 = song.clone();
        spawn(1, Box::new(move || lyricsplus_lyrics(&s2, None)));
        let s3 = song.clone();
        spawn(2, Box::new(move || lrclib(&s3, None)));
        let s4 = song.clone();
        spawn(3, Box::new(move || kugou_lyrics(&s4, None)));
        drop(tx);

        let mut batches = std::collections::BTreeMap::new();
        for (idx, batch) in rx {
            if !batch.is_empty() {
                batches.insert(idx, batch);
            }
        }
        let mut seen = HashSet::new();
        batches
            .into_values()
            .flatten()
            .filter(|v| seen.insert(v.id.clone()))
            .collect::<Vec<_>>()
    });
    if versions.is_empty() {
        return false;
    }
    save_queried_versions(app, song, &versions, &[], false);
    true
}

#[tauri::command]
pub async fn song_lyrics(
    app: AppHandle,
    song: Song,
    duration: Option<f64>,
    providers: Option<Vec<String>>,
    force_refresh: Option<bool>,
    offline_only: Option<bool>,
    on_progress: tauri::ipc::Channel<Vec<Version>>,
) -> Result<LyricsFetch, String> {
    if !crate::catalog::valid_id(&song.id)
        || song.title.is_empty()
        || song.title.chars().count() > 240
    {
        return Err("无效的歌曲".into());
    }

    let req_providers = providers.unwrap_or_default();
    let want = |key: &str| req_providers.is_empty() || req_providers.iter()
        .any(|p| p.split('_').next() == Some(key));
    let want_better = want("better") || want("portato") || want("legato") || want("musixmatch") || want("binilyrics");
    let want_amll = want("amll");
    let want_lyricsplus = want("lyricsplus");
    let want_unison = want("unison");
    let want_lrc = want("lrclib");
    let want_kugou = want("kugou");
    let want_zemer = want("zemer");
    let want_youtube = want("youtube") || want("captions");

    tauri::async_runtime::spawn_blocking(move || {
        let started = std::time::Instant::now();
        let _ = perform_electron_migration(&app, false);
        let preferred_source = load_source_choice(&app, &song.id);
        let force = force_refresh.unwrap_or(false);
        let offline_fast = offline_only.unwrap_or(false) || crate::desktop_settings::is_offline_mode(&app);
        let mut legacy_versions = load_legacy_versions_for_id(&app, &song.id);
        if let Some(dir) = cache_dir(&app) { legacy_versions.extend(connect_sync::mobile(&dir,&song.id)); }
        if let Some(off_lrc) = load_offline_lrc_version(&app, &song.id) {
            legacy_versions.push(off_lrc);
        }
        let disk = cache_dir(&app).and_then(|dir| read_json(
            &dir.join(format!("next_{}.json", video_hash(&song.id))), 8_000_000
        )).unwrap_or_default();
        let disk_versions = serde_json::from_value::<Vec<Version>>(disk["versions"].clone()).unwrap_or_default();
        if offline_fast || (!force && !disk_versions.is_empty() && cache_covers(&disk, &req_providers)) {
            let mut cached_versions = Vec::new();
            let mut seen_cached = HashSet::new();
            for v in disk_versions.into_iter().chain(legacy_versions.into_iter()) {
                if seen_cached.insert(v.id.clone()) {
                    cached_versions.push(v);
                }
            }
            if let Some(ref pref) = preferred_source {
                let target_id = map_source_key_to_version_id(pref);
                if let Some(pos) = cached_versions.iter().position(|v| v.id == target_id || v.id == *pref) {
                    let item = cached_versions.remove(pos);
                    cached_versions.insert(0, item);
                }
            }
            if !cached_versions.is_empty() {
                let _ = on_progress.send(cached_versions.clone());
            }
            crate::logger::log_event(
                &app,
                "lyrics.fetch",
                json!({
                    "idLen": song.id.len(),
                    "versions": cached_versions.len(),
                    "cacheHit": true,
                    "offlineFast": offline_fast,
                    "elapsedMs": started.elapsed().as_millis() as u64,
                }),
            );
            return LyricsFetch { versions: cached_versions, cacheable: false };
        }
        // Refreshes may overlap prefetches. Only the newest request may commit to disk.
        static HEALTH: std::sync::LazyLock<std::sync::Mutex<HashMap<&'static str, SourceHealth>>> =
            std::sync::LazyLock::new(Default::default);
        let mut cacheable = true;
        let ticket = uuid::Uuid::new_v4();
        if let Ok(mut writers) = WRITERS.lock() { writers.insert(song.id.clone(), ticket); }
        let mut first_ms = None;
        let result = std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            macro_rules! query {
                ($index:expr, $name:literal, $fetch:expr) => {{
                    let skip = !force && HEALTH.lock().ok().is_some_and(|map|
                        map.get($name).is_some_and(SourceHealth::cooling));
                    if skip {
                        cacheable = false;
                        crate::logger::log_event(&app, "lyrics.backoff", json!({"source":$name}));
                    } else {
                        let sender = tx.clone();
                        let work = $fetch;
                        scope.spawn(move || {
                            let start = std::time::Instant::now();
                            let batch: Vec<Version> = work();
                            let _ = sender.send(($index, $name, batch, start.elapsed(), true));
                        });
                    }
                }};
            }
            if want_unison {
                if let Some(uid) = preferred_source.as_deref().and_then(|k| k.strip_prefix("unison:")) {
                    query!(0, "pinned", move || unison_lyrics_by_id(uid).into_iter().collect());
                }
                query!(4, "unison", || unison_lyrics(&song, duration));
            }
            if want_better {
                let sender = tx.clone();
                let early = move |batch: &[Version]| {
                    if !batch.is_empty() { let _ = sender.send((1, "better", batch.to_vec(), started.elapsed(), false)); }
                };
                query!(1, "better", || better_lyrics_progress(&song, duration, early));
            }
            if want_amll {
                query!(2, "amll", || amll_lyrics(&app, &song));
            }
            if want_lyricsplus { query!(3, "lyricsplus", || lyricsplus_lyrics(&song, duration)); }
            if want_lrc { query!(5, "lrclib", || lrclib(&song, duration)); }
            if want_kugou { query!(6, "kugou", || kugou_lyrics(&song, duration)); }
            if want_zemer { query!(7, "zemer", || zemer_lyrics(&song)); }
            if want_youtube {
                query!(8, "youtube", || {
                    let lines = native_lyrics(&song.id);
                    if lines.is_empty() { vec![] } else {
                        vec![Version { id: "youtube:text".into(), name: "YouTube Music · 文本".into(), synced: false, lines }]
                    }
                });
            }
            drop(tx);
            let mut batches = std::collections::BTreeMap::new();
            let mut backup = disk_versions;
            backup.extend(legacy_versions);
            if !backup.is_empty() { let _ = on_progress.send(backup.clone()); }
            for (index, name, mut batch, elapsed, complete) in rx {
                batch.retain(|v| !v.lines.is_empty());
                if !complete {
                    first_ms.get_or_insert_with(|| started.elapsed().as_millis());
                    let _ = on_progress.send(batch);
                    continue;
                }
                if let Ok(mut health) = HEALTH.lock() {
                    health.entry(name).or_default().record(!batch.is_empty(), elapsed, name);
                }
                if batch.is_empty() && (elapsed >= Duration::from_secs(5) || (name == "kugou" && elapsed >= Duration::from_millis(2200))) { cacheable = false; }
                crate::logger::log_event(&app, "lyrics.source", json!({
                    "source": name, "versions":batch.len(), "elapsedMs":elapsed.as_millis()
                }));
                if !batch.is_empty() {
                    first_ms.get_or_insert_with(|| started.elapsed().as_millis());
                    let _ = on_progress.send(batch.clone());
                    batches.insert(index, batch);
                }
            }
            let has_online = !batches.is_empty();
            cacheable &= has_online;
            let mut seen = HashSet::new();
            let mut versions: Vec<_> = batches.into_values().flatten().chain(backup)
                .filter(|v| seen.insert(v.id.clone())).collect();
            if let Some(ref pref) = preferred_source {
                let target_id = map_source_key_to_version_id(pref);
                if let Some(pos) = versions.iter().position(|v| v.id == target_id || v.id == *pref) {
                    let item = versions.remove(pos);
                    versions.insert(0, item);
                }
            }
            if let Ok(mut writers) = WRITERS.lock() {
                if writers.get(&song.id) == Some(&ticket) {
                    writers.remove(&song.id);
                    if has_online { save_queried_versions(&app, &song, &versions, &req_providers, cacheable); }
                } else {
                    cacheable = false;
                }
            }
            versions
        });
        crate::logger::log_event(
            &app,
            "lyrics.fetch",
            json!({
                "idLen": song.id.len(),
                "versions": result.len(),
                "firstOnlineMs": first_ms,
                "elapsedMs": started.elapsed().as_millis() as u64,
            }),
        );
        LyricsFetch { versions: result, cacheable }
    })
    .await
    .map_err(|error| error.to_string())
}

pub(crate) fn artist_name(detail: &str) -> &str {
    detail
        .split(['•', '·'])
        .map(str::trim)
        .find(|part| {
            !part.is_empty() && !matches!(*part, "Song" | "Video" | "歌曲" | "音乐视频" | "影片")
        })
        .unwrap_or_default()
}

pub(crate) fn clean_song_title(raw: &str) -> String {
    // If formatted as "(原曲名) - 英文/中文曲名", use the original title for accurate lyrics search.
    let trimmed = raw.trim();
    let base = if trimmed.starts_with('(') {
        if let Some(sep) = trimmed.find(") - ") {
            let orig = trimmed[1..sep].trim();
            if !orig.is_empty() { orig } else { trimmed }
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    let mut s = base
        .replace("&amp;", "&")
        .replace("&nbsp;", " ")
        .replace("&#x20;", " ");
    // Strip bracketed MV / Official / Cover tags like Electron metadata.cjs
    for (open, close) in [('(', ')'), ('[', ']'), ('（', '）'), ('【', '】')] {
        let mut out = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(start) = rest.find(open) {
            out.push_str(&rest[..start]);
            let after_open = &rest[start + open.len_utf8()..];
            if let Some(end) = after_open.find(close) {
                let inside = &after_open[..end];
                let lower = inside.to_ascii_lowercase();
                let noisy = ["official", "music video", "lyrics", "lyric", "audio", "video", "mv", "pv", "hd", "4k", "cover"]
                    .iter()
                    .any(|kw| lower.contains(kw))
                    || ["歌詞", "歌词", "公式", "カバー"].iter().any(|kw| inside.contains(kw));
                if noisy {
                    out.push(' ');
                } else {
                    out.push(open);
                    out.push_str(inside);
                    out.push(close);
                }
                rest = &after_open[end + close.len_utf8()..];
            } else {
                out.push_str(&rest[start..]);
                rest = "";
                break;
            }
        }
        out.push_str(rest);
        s = out;
    }
    for sep in [" - Official", " - Music Video", " - Lyrics", " - Audio", " - MV", " - PV", " | Official"] {
        if let Some(idx) = s.to_ascii_lowercase().find(&sep.to_ascii_lowercase()) {
            s.truncate(idx);
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn clean_song_artist(raw: &str) -> String {
    raw.trim()
        .trim_end_matches(" - Topic")
        .trim_end_matches("VEVO")
        .trim()
        .to_owned()
}

fn parse_time_str(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(ms) = s.strip_suffix("ms") {
        if let Ok(v) = ms.trim().parse::<f64>() {
            return Some(v / 1000.0);
        }
    }
    if let Some(sec) = s.strip_suffix('s') {
        if let Ok(v) = sec.trim().parse::<f64>() {
            return Some(v);
        }
    }
    if let Ok(v) = s.parse::<f64>() {
        return Some(v);
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() >= 2 {
        let mut total = 0.0;
        for part in parts {
            let v: f64 = part.parse().ok()?;
            total = total * 60.0 + v;
        }
        return Some(total);
    }
    None
}

fn extract_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let key = format!("{name}={quote}");
        if let Some(pos) = attrs.find(&key) {
            let start = pos + key.len();
            let rest = &attrs[start..];
            if let Some(end) = rest.find(quote) {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

fn clean_xml_text(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    clean_xml_text(&out)
}

fn format_lrc_stamp(ms: u64) -> String {
    let mins = ms / 60000;
    let rem_ms = ms % 60000;
    let secs = rem_ms as f64 / 1000.0;
    format!("{mins:02}:{secs:06.3}")
}

pub(crate) fn qrc_to_lrc(raw_in: &str) -> String {
    let decoded = serde_json::from_str::<Value>(raw_in)
        .ok()
        .and_then(|v| {
            v["lyrics"]
                .as_str()
                .or_else(|| v["ttml"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| raw_in.to_owned());

    let content = if let Some(idx) = decoded.to_ascii_lowercase().find("lyriccontent=\"") {
        let after = &decoded[idx + "lyriccontent=\"".len()..];
        let body = after.split('"').next().unwrap_or(&decoded);
        clean_xml_text(body)
    } else if let Some(idx) = decoded.to_ascii_lowercase().find("lyriccontent='") {
        let after = &decoded[idx + "lyriccontent='".len()..];
        let body = after.split('\'').next().unwrap_or(&decoded);
        clean_xml_text(body)
    } else {
        decoded
    };

    let mut out_lines = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('[') {
            if let Some(close) = rest.find(']') {
                let header = &rest[..close];
                if let Some((ms_str, _dur_str)) = header.split_once(',') {
                    if let Ok(line_ms) = ms_str.trim().parse::<u64>() {
                        let body = &rest[close + 1..];
                        let mut line_out = format!("[{}]", format_lrc_stamp(line_ms));
                        let mut rem = body;
                        while let Some(paren) = rem.find('(') {
                            let word = &rem[..paren];
                            let after_paren = &rem[paren + 1..];
                            if let Some(end_paren) = after_paren.find(')') {
                                let timing = &after_paren[..end_paren];
                                let mut parts = timing.split(',');
                                if let (Some(start_s), Some(_dur_s), None) =
                                    (parts.next(), parts.next(), parts.next())
                                {
                                    if let Ok(start_ms) = start_s.trim().parse::<u64>() {
                                        if !word.is_empty() {
                                            line_out.push_str(&format!(
                                                "<{}>{word}",
                                                format_lrc_stamp(start_ms)
                                            ));
                                        }
                                        rem = &after_paren[end_paren + 1..];
                                        continue;
                                    }
                                }
                            }
                            line_out.push_str(&rem[..paren + 1]);
                            rem = &rem[paren + 1..];
                        }
                        line_out.push_str(rem);
                        out_lines.push(line_out);
                        continue;
                    }
                }
            }
        }
        out_lines.push(line.to_owned());
    }
    out_lines.join("\n")
}

pub(crate) fn parse_ttml(raw: &str) -> Vec<Lyric> {
    // Extract <iTunesMetadata> translations & transliterations keyed by `for="..."`
    let mut embedded_romaji: HashMap<String, (String, Vec<TimedWord>)> = HashMap::new();
    let mut embedded_trans: HashMap<String, String> = HashMap::new();

    if let Some(meta_start) = raw.find("<iTunesMetadata") {
        let meta = &raw[meta_start..];
        let mut tr_rest = meta;
        while let Some(idx) = tr_rest.find("<transliteration") {
            tr_rest = &tr_rest[idx..];
            let Some(end) = tr_rest.find("</transliteration>") else {
                break;
            };
            let block = &tr_rest[..end];
            tr_rest = &tr_rest[end..];
            let mut tx_rest = block;
            while let Some(t_start) = tx_rest.find("<text ") {
                tx_rest = &tx_rest[t_start..];
                let Some(t_end) = tx_rest.find("</text>") else {
                    break;
                };
                let item = &tx_rest[..t_end + 7];
                tx_rest = &tx_rest[t_end + 7..];
                let Some(tag_end) = item.find('>') else {
                    continue;
                };
                let t_attrs = &item[6..tag_end];
                let t_inner = &item[tag_end + 1..item.len() - 7];
                let Some(key) = extract_attr(t_attrs, "for").map(str::to_owned) else {
                    continue;
                };
                let mut rom_words = Vec::new();
                let mut rom_text = String::new();
                let mut s_rest = t_inner;
                while let Some(ss) = s_rest.find("<span ") {
                    let pre = strip_tags(&s_rest[..ss]);
                    rom_text.push_str(&pre);
                    s_rest = &s_rest[ss..];
                    let Some(se) = s_rest.find("</span>") else {
                        break;
                    };
                    let sc = &s_rest[..se + 7];
                    s_rest = &s_rest[se + 7..];
                    if let Some(st_end) = sc.find('>') {
                        let s_attrs = &sc[6..st_end];
                        let s_val = strip_tags(&sc[st_end + 1..sc.len() - 7]);
                        if let Some(wb) = extract_attr(s_attrs, "begin").and_then(parse_time_str) {
                            let we = extract_attr(s_attrs, "end")
                                .and_then(parse_time_str)
                                .unwrap_or(wb + 0.35);
                            if !s_val.is_empty() {
                                rom_words.push(TimedWord {
                                    text: s_val.clone(),
                                    start: wb,
                                    end: we,
                                });
                            }
                        }
                        if !rom_text.is_empty()
                            && !rom_text.ends_with(' ')
                            && !s_val.starts_with(' ')
                        {
                            rom_text.push(' ');
                        }
                        rom_text.push_str(&s_val);
                    }
                }
                rom_text.push_str(&strip_tags(s_rest));
                let clean = rom_text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !clean.is_empty() {
                    embedded_romaji.insert(key, (clean, rom_words));
                }
            }
        }

        let mut tl_rest = meta;
        while let Some(idx) = tl_rest.find("<translation") {
            tl_rest = &tl_rest[idx..];
            let Some(end) = tl_rest.find("</translation>") else {
                break;
            };
            let block = &tl_rest[..end];
            tl_rest = &tl_rest[end..];
            let tag_end = block.find('>').unwrap_or(block.len());
            let lang = extract_attr(&block[..tag_end], "xml:lang")
                .or_else(|| extract_attr(&block[..tag_end], "lang"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            let preferred_zh = lang.starts_with("zh");
            let mut tx_rest = block;
            while let Some(t_start) = tx_rest.find("<text ") {
                tx_rest = &tx_rest[t_start..];
                let Some(t_end) = tx_rest.find("</text>") else {
                    break;
                };
                let item = &tx_rest[..t_end + 7];
                tx_rest = &tx_rest[t_end + 7..];
                let Some(tag_end) = item.find('>') else {
                    continue;
                };
                let t_attrs = &item[6..tag_end];
                let t_val = strip_tags(&item[tag_end + 1..item.len() - 7])
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Some(key) = extract_attr(t_attrs, "for") {
                    if !t_val.is_empty() && (preferred_zh || !embedded_trans.contains_key(key)) {
                        embedded_trans.insert(key.to_owned(), t_val);
                    }
                }
            }
        }
    }

    let body_raw = if let Some(b_start) = raw.find("<body") {
        &raw[b_start..]
    } else {
        raw
    };
    let mut lines = Vec::new();
    let mut rest = body_raw;
    while let Some(p_start) = rest.find("<p ") {
        rest = &rest[p_start..];
        let Some(p_end) = rest.find("</p>") else {
            break;
        };
        let p_content = &rest[..p_end + 4];
        rest = &rest[p_end + 4..];

        let Some(tag_end) = p_content.find('>') else {
            continue;
        };
        let attrs = &p_content[3..tag_end];
        let p_role = extract_attr(attrs, "ttm:role")
            .or_else(|| extract_attr(attrs, "role"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        if p_role.contains("translation") || p_role.contains("romanization") {
            continue;
        }
        let p_background = p_role.contains("x-bg") || p_role.contains("background");
        let p_agent = extract_attr(attrs, "ttm:agent")
            .or_else(|| extract_attr(attrs, "agent"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        let p_voice = if p_agent == "v2" || p_agent.ends_with("2") || p_agent == "female" {
            "v2".to_owned()
        } else if !p_agent.is_empty() {
            "v1".to_owned()
        } else {
            String::new()
        };
        let inner = &p_content[tag_end + 1..p_content.len() - 4];

        let begin = extract_attr(attrs, "begin").and_then(parse_time_str);
        let p_end_time = extract_attr(attrs, "end").and_then(parse_time_str);
        let itunes_key = extract_attr(attrs, "itunes:key")
            .or_else(|| extract_attr(attrs, "key"))
            .unwrap_or_default();

        let mut words: Vec<TimedWord> = Vec::new();
        let mut full_text = String::new();
        let mut inline_romaji = String::new();
        let mut inline_trans = String::new();

        let mut inner_rest = inner;
        while let Some(s_start) = inner_rest.find("<span ") {
            let before = strip_tags(&inner_rest[..s_start]);
            if !before.is_empty() {
                if !words.is_empty() && before.trim().is_empty() {
                    if let Some(last) = words.last_mut() {
                        last.text.push_str(&before);
                    }
                }
                full_text.push_str(&before);
            }
            inner_rest = &inner_rest[s_start..];
            let Some(s_end) = inner_rest.find("</span>") else {
                break;
            };
            let span_content = &inner_rest[..s_end + 7];
            inner_rest = &inner_rest[s_end + 7..];

            let Some(s_tag_end) = span_content.find('>') else {
                continue;
            };
            let s_attrs = &span_content[6..s_tag_end];
            let s_text = strip_tags(&span_content[s_tag_end + 1..span_content.len() - 7]);
            let role = extract_attr(s_attrs, "ttm:role")
                .or_else(|| extract_attr(s_attrs, "role"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            if role.contains("romanization") || role.contains("transliteration") || role.contains("x-roman") {
                if !s_text.trim().is_empty() {
                    if !inline_romaji.is_empty() {
                        inline_romaji.push(' ');
                    }
                    inline_romaji.push_str(s_text.trim());
                }
                continue;
            }
            if role.contains("translation") || role.contains("x-translation") {
                if !s_text.trim().is_empty() {
                    if !inline_trans.is_empty() {
                        inline_trans.push(' ');
                    }
                    inline_trans.push_str(s_text.trim());
                }
                continue;
            }

            if let Some(w_begin) = extract_attr(s_attrs, "begin").and_then(parse_time_str) {
                let w_end = extract_attr(s_attrs, "end")
                    .and_then(parse_time_str)
                    .unwrap_or(w_begin);
                if !s_text.is_empty() {
                    words.push(TimedWord {
                        text: s_text.clone(),
                        start: w_begin,
                        end: w_end,
                    });
                }
            }
            full_text.push_str(&s_text);
        }
        full_text.push_str(&strip_tags(inner_rest));
        let trimmed_text = full_text.split_whitespace().collect::<Vec<_>>().join(" ");
        let line_start = begin
            .or_else(|| words.first().map(|w| w.start))
            .unwrap_or(0.0);

        if !trimmed_text.is_empty() {
            let (romaji, rom_words) = if let Some((r, rw)) = embedded_romaji.get(itunes_key) {
                (r.clone(), rw.clone())
            } else {
                (inline_romaji, Vec::new())
            };
            let translation = embedded_trans
                .get(itunes_key)
                .cloned()
                .unwrap_or(inline_trans);

            if let Some(last) = words.last_mut() {
                if let Some(pe) = p_end_time.filter(|pe| *pe > last.start && last.end <= last.start) {
                    last.end = pe;
                }
            }
            lines.push(Lyric {
                time: line_start,
                text: trimmed_text,
                translation,
                romanization: romaji,
                words,
                romanization_words: rom_words,
                background: p_background,
                voice: p_voice,
            });
        } else if begin.is_some() {
            lines.push(Lyric {
                time: line_start,
                text: String::new(),
                ..Default::default()
            });
        }
    }
    if !lines.iter().any(|l| !l.text.is_empty()) {
        return Vec::new();
    }
    lines.sort_by(|a, b| a.time.total_cmp(&b.time));
    finalize_line_word_ends(&mut lines);
    lines
}

fn push_ttml_versions(
    versions: &mut Vec<Version>,
    seen: &mut HashSet<String>,
    syllable_id: &str,
    syllable_name: &str,
    line_id: &str,
    line_name: &str,
    lines: Vec<Lyric>,
) {
    if lines.is_empty() {
        return;
    }
    let has_words = lines.iter().any(|l| !l.words.is_empty());
    if has_words && seen.insert(syllable_id.to_owned()) {
        versions.push(Version {
            id: syllable_id.to_owned(),
            name: syllable_name.to_owned(),
            synced: true,
            lines: lines.clone(),
        });
    }
    if seen.insert(line_id.to_owned()) {
        let line_only: Vec<Lyric> = lines
            .into_iter()
            .map(|l| Lyric {
                time: l.time,
                text: l.text,
                translation: l.translation,
                romanization: l.romanization,
                background: l.background,
                voice: l.voice,
                ..Default::default()
            })
            .collect();
        versions.push(Version {
            id: line_id.to_owned(),
            name: line_name.to_owned(),
            synced: true,
            lines: line_only,
        });
    }
}

fn decode_better_payload(raw: &str) -> String {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| {
            v["lyrics"]
                .as_str()
                .or_else(|| v["ttml"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| raw.to_owned())
}

fn better_v2_lyrics(
    agent: &ureq::Agent,
    song: &Song,
    title: &str,
    artist: &str,
    duration: Option<f64>,
    versions: &mut Vec<Version>,
    seen: &mut HashSet<String>,
) {
    let Some(jwt) = crate::lyrics_extra::load_valid_better_jwt() else {
        return;
    };
    let mut params = vec![
        ("videoId", song.id.clone()),
        ("alwaysFetchMetadata", "true".to_owned()),
        ("token", jwt),
    ];
    if !title.is_empty() {
        params.push(("song", title.to_owned()));
    }
    if !artist.is_empty() {
        params.push(("artist", artist.to_owned()));
    }
    if let Some(d) = duration.filter(|d| d.is_finite() && *d > 0.0) {
        params.push(("duration", d.round().to_string()));
    }
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(params.iter().map(|(k, v)| (*k, v.as_str())))
        .finish();

    let Ok(mut resp) = agent
        .post("https://lyrics.api.dacubeking.com/v2/lyrics")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("User-Agent", "YTM Desk Next/0.9.2")
        .send(body.as_bytes())
    else {
        return;
    };
    if resp.status().as_u16() == 403 || resp.status().as_u16() == 401 {
        crate::lyrics_extra::clear_better_jwt();
        return;
    }
    if !resp.status().is_success() {
        return;
    }
    let Ok(text) = resp.body_mut().with_config().limit(4_000_000).read_to_string() else {
        return;
    };
    for block in text.split("\n\n").flat_map(|b| b.split("\r\n\r\n")) {
        let mut is_provider = false;
        let mut data_buf = String::new();
        for line in block.lines() {
            if let Some(ev) = line.strip_prefix("event:") {
                is_provider = ev.trim() == "provider";
            } else if let Some(dt) = line.strip_prefix("data:") {
                data_buf.push_str(dt.trim());
            }
        }
        if !is_provider || data_buf.is_empty() || data_buf == "[DONE]" {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<Value>(&data_buf) else {
            continue;
        };
        let provider = payload["provider"].as_str().unwrap_or_default();
        let results = &payload["results"];
        match provider {
            "golyrics" => {
                if let Some(raw) = results["lyrics"].as_str() {
                    let ttml = decode_better_payload(raw);
                    push_ttml_versions(
                        versions,
                        seen,
                        "better:syllable",
                        "Better Lyrics · 音节",
                        "better:line",
                        "Better Lyrics · 逐行",
                        parse_ttml(&ttml),
                    );
                }
            }
            "binimum" => {
                if let Some(raw) = results["lyrics"].as_str() {
                    let ttml = decode_better_payload(raw);
                    push_ttml_versions(
                        versions,
                        seen,
                        "binilyrics:syllable",
                        "BiniLyrics · 音节",
                        "binilyrics:line",
                        "BiniLyrics · 逐行",
                        parse_ttml(&ttml),
                    );
                }
            }
            "qq" => {
                if let Some(raw) = results["lyrics"].as_str() {
                    let lines = parse_lyrics(&qrc_to_lrc(raw));
                    if !lines.is_empty() && seen.insert("better_portato:word".into()) {
                        versions.push(Version {
                            id: "better_portato:word".into(),
                            name: "Better Lyrics Portato · 逐字".into(),
                            synced: true,
                            lines,
                        });
                    }
                }
            }
            "musixmatch" => {
                if let Some(raw) = results["wordByWord"].as_str() {
                    let lines = parse_lyrics(&decode_better_payload(raw));
                    if !lines.is_empty() && seen.insert("musixmatch:word".into()) {
                        versions.push(Version {
                            id: "musixmatch:word".into(),
                            name: "Musixmatch · 逐字".into(),
                            synced: true,
                            lines,
                        });
                    }
                }
                if let Some(raw) = results["synced"].as_str() {
                    let lines = parse_lyrics(&decode_better_payload(raw));
                    if !lines.is_empty() && seen.insert("musixmatch:line".into()) {
                        versions.push(Version {
                            id: "musixmatch:line".into(),
                            name: "Musixmatch · 逐行".into(),
                            synced: true,
                            lines,
                        });
                    }
                }
            }
            "kugou" => {
                if let Some(raw) = results["lyrics"].as_str() {
                    let lines = parse_lyrics(&decode_better_payload(raw));
                    if !lines.is_empty() && seen.insert("better_legato:line".into()) {
                        versions.push(Version {
                            id: "better_legato:line".into(),
                            name: "Better Lyrics Legato · 逐行".into(),
                            synced: true,
                            lines,
                        });
                    }
                }
            }
            "lrclib" => {
                if let Some(raw) = results["synced"].as_str() {
                    let lines = parse_lyrics(&decode_better_payload(raw));
                    if !lines.is_empty() && seen.insert("lrclib:line".into()) {
                        versions.push(Version {
                            id: "lrclib:line".into(),
                            name: "LRCLIB · 逐行".into(),
                            synced: true,
                            lines,
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn better_lyrics(song: &Song, duration: Option<f64>) -> Vec<Version> {
    better_lyrics_progress(song, duration, |_| {})
}

fn better_lyrics_progress(song: &Song, duration: Option<f64>, progress: impl Fn(&[Version])) -> Vec<Version> {
    let title = clean_song_title(&song.title);
    let artist = clean_song_artist(artist_name(&song.detail));
    let mut versions = Vec::new();
    let mut seen = HashSet::new();

    // 1. Authorized Better Unified multi-provider stream (GoLyrics, BiniLyrics, Portato QQ, Musixmatch, Legato)
    let v2_agent = lyrics_http_agent(14);
    better_v2_lyrics(&v2_agent, song, &title, &artist, duration, &mut versions, &mut seen);

    progress(&versions);
    let old_len = versions.len();
    let agent = lyrics_http_agent(6);
    // 2. Direct Better Lyrics public endpoints (QQ Portato, Kugou Legato, public TTML)
    if !seen.contains("better_portato:word") {
        if let Ok(mut addr) = url::Url::parse("https://api.betterlyrics.org/qq/getLyrics") {
            {
                let mut qp = addr.query_pairs_mut();
                qp.append_pair("s", &title).append_pair("a", &artist);
                if let Some(d) = duration.filter(|d| d.is_finite() && *d > 0.0) {
                    qp.append_pair("d", &d.round().to_string());
                }
            }
            if let Ok(mut resp) = agent.get(addr.as_str()).header("User-Agent", "YTM Desk Next/0.9.2").call() {
                if let Ok(val) = resp.body_mut().with_config().limit(1_500_000).read_json::<Value>() {
                    if let Some(raw) = val["lyrics"].as_str().filter(|s| !s.is_empty()) {
                        let lines = parse_lyrics(&qrc_to_lrc(raw));
                        if !lines.is_empty() && seen.insert("better_portato:word".into()) {
                            versions.push(Version {
                                id: "better_portato:word".into(),
                                name: "Better Lyrics Portato · 逐字".into(),
                                synced: true,
                                lines,
                            });
                        }
                    }
                }
            }
        }
    }

    progress(&versions[old_len..]);
    let old_len = versions.len();
    if !seen.contains("better_legato:line") {
        if let Ok(mut addr) = url::Url::parse("https://api.betterlyrics.org/kugou/getLyrics") {
            {
                let mut qp = addr.query_pairs_mut();
                qp.append_pair("s", &title).append_pair("a", &artist);
                if let Some(d) = duration.filter(|d| d.is_finite() && *d > 0.0) {
                    qp.append_pair("d", &d.round().to_string());
                }
            }
            if let Ok(mut resp) = agent.get(addr.as_str()).header("User-Agent", "YTM Desk Next/0.9.2").call() {
                if let Ok(val) = resp.body_mut().with_config().limit(1_500_000).read_json::<Value>() {
                    if let Some(raw) = val["lyrics"].as_str().filter(|s| !s.is_empty()) {
                        let lines = parse_lyrics(raw);
                        if !lines.is_empty() && seen.insert("better_legato:line".into()) {
                            versions.push(Version {
                                id: "better_legato:line".into(),
                                name: "Better Lyrics Legato · 逐行".into(),
                                synced: true,
                                lines,
                            });
                        }
                    }
                }
            }
        }
    }

    progress(&versions[old_len..]);
    for base in [
        "https://api.betterlyrics.org/getLyrics",
        "https://lyrics-api.boidu.dev/getLyrics",
    ] {
        if seen.contains("better:syllable") && seen.contains("better:line") {
            break;
        }
        if let Ok(mut address) = url::Url::parse(base) {
            {
                let mut qp = address.query_pairs_mut();
                qp.append_pair("s", &title).append_pair("a", &artist);
                if let Some(d) = duration.filter(|d| d.is_finite() && *d > 0.0) {
                    qp.append_pair("d", &d.round().to_string());
                }
            }
            if let Ok(mut resp) = agent
                .get(address.as_str())
                .header(
                    "User-Agent",
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
                )
                .header("Accept", "application/json")
                .call()
            {
                if let Ok(val) = resp.body_mut().with_config().limit(2_000_000).read_json::<Value>() {
                    if let Some(ttml) = val["ttml"].as_str() {
                        push_ttml_versions(
                            &mut versions,
                            &mut seen,
                            "better:syllable",
                            "Better Lyrics · 音节",
                            "better:line",
                            "Better Lyrics · 逐行",
                            parse_ttml(ttml),
                        );
                    }
                }
            }
        }
    }

    versions
}

pub(crate) fn lyricsplus_lyrics(song: &Song, duration: Option<f64>) -> Vec<Version> {
    let title = clean_song_title(&song.title);
    let artist = clean_song_artist(artist_name(&song.detail));
    if title.is_empty() || artist.is_empty() {
        return Vec::new();
    }
    let agent = lyrics_http_agent(6);
    let servers = [
        "https://lyricsplus.binimum.org/v2/lyrics/get",
        "https://lyricsplus.atomix.one/v2/lyrics/get",
        "https://lyricsplus.prjktla.my.id/v2/lyrics/get",
        "https://lyricsplus-seven.vercel.app/v2/lyrics/get",
    ];
    for base in servers {
        let Ok(mut addr) = url::Url::parse(base) else {
            continue;
        };
        {
            let mut qp = addr.query_pairs_mut();
            qp.append_pair("title", &title).append_pair("artist", &artist);
            if let Some(d) = duration.filter(|d| d.is_finite() && *d > 0.0) {
                qp.append_pair("duration", &d.round().to_string());
            }
        }
        let Ok(mut resp) = agent
            .get(addr.as_str())
            .header("Accept", "application/json")
            .call()
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(val) = resp.body_mut().with_config().limit(2_000_000).read_json::<Value>() else {
            continue;
        };
        let Some(arr) = val["lyrics"].as_array() else {
            continue;
        };
        if arr.is_empty() {
            continue;
        }
        let is_word_type = val["type"]
            .as_str()
            .map(|t| t.eq_ignore_ascii_case("word"))
            .unwrap_or(false);
        let mut word_lines = Vec::new();
        let mut plain_lines = Vec::new();
        for item in arr {
            let text = item["text"].as_str().unwrap_or_default().trim().to_owned();
            if text.is_empty() {
                continue;
            }
            let time = item["time"].as_f64().unwrap_or(0.0) / 1000.0;
            let voice = item["element"]["singer"]
                .as_str()
                .map(str::trim)
                .unwrap_or_default()
                .to_owned();
            let mut words = Vec::new();
            let mut is_bg = false;
            if is_word_type {
                if let Some(syl) = item["syllabus"].as_array() {
                    for w in syl {
                        let wtext = w["text"].as_str().unwrap_or_default();
                        if wtext.is_empty() {
                            continue;
                        }
                        if w["isBackground"].as_bool().unwrap_or(false) {
                            is_bg = true;
                        }
                        let wstart = w["time"].as_f64().unwrap_or(0.0) / 1000.0;
                        let wdur = w["duration"].as_f64().unwrap_or(0.0) / 1000.0;
                        words.push(TimedWord {
                            text: wtext.to_owned(),
                            start: wstart,
                            end: (wstart + wdur).max(wstart),
                        });
                    }
                }
            }
            plain_lines.push(Lyric {
                time,
                text: text.clone(),
                background: is_bg,
                voice: voice.clone(),
                ..Default::default()
            });
            word_lines.push(Lyric {
                time,
                text,
                words,
                background: is_bg,
                voice,
                ..Default::default()
            });
        }
        if plain_lines.is_empty() {
            continue;
        }
        let mut out = Vec::new();
        if word_lines.iter().any(|l| !l.words.is_empty()) {
            out.push(Version {
                id: "lyricsplus:syllable".into(),
                name: "LyricsPlus · 音节".into(),
                synced: true,
                lines: word_lines,
            });
        }
        out.push(Version {
            id: "lyricsplus:line".into(),
            name: "LyricsPlus · 逐行".into(),
            synced: true,
            lines: plain_lines,
        });
        return out;
    }
    Vec::new()
}

const KRC_XOR_KEY: [u8; 16] = [
    64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105,
];

const AMLL_INDEX_URLS: [&str; 2] = [
    "https://cdn.jsdelivr.net/gh/Steve-xmh/amll-ttml-db@main/metadata/raw-lyrics-index.jsonl",
    "https://raw.githubusercontent.com/Steve-xmh/amll-ttml-db/main/metadata/raw-lyrics-index.jsonl",
];
const AMLL_RAW_BASES: [&str; 2] = [
    "https://cdn.jsdelivr.net/gh/Steve-xmh/amll-ttml-db@main/raw-lyrics/",
    "https://raw.githubusercontent.com/Steve-xmh/amll-ttml-db/main/raw-lyrics/",
];
const AMLL_INDEX_TTL_SECS: u64 = 24 * 60 * 60;

#[derive(Clone, Debug)]
pub(crate) struct AmllIndexEntry {
    pub raw_lyric_file: String,
    pub titles: Vec<String>,
    pub artists: Vec<String>,
}

static AMLL_INDEX_CACHE: std::sync::LazyLock<
    std::sync::Mutex<Option<(std::time::Instant, Vec<AmllIndexEntry>)>>,
> = std::sync::LazyLock::new(Default::default);

fn valid_amll_filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 240
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('?')
        && !name.contains('#')
}

pub(crate) fn parse_amll_jsonl(raw: &str) -> Vec<AmllIndexEntry> {
    let mut entries = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(file) = val["rawLyricFile"]
            .as_str()
            .map(str::trim)
            .filter(|s| valid_amll_filename(s))
        else {
            continue;
        };
        let mut titles = Vec::new();
        let mut artists = Vec::new();
        if let Some(meta) = val["metadata"].as_array() {
            for pair in meta {
                let Some(arr) = pair.as_array() else {
                    continue;
                };
                if arr.len() < 2 {
                    continue;
                }
                let key = arr[0].as_str().unwrap_or_default();
                let vals = arr[1].as_array();
                match key {
                    "musicName" => {
                        if let Some(list) = vals {
                            for v in list {
                                if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                    titles.push(s.to_owned());
                                }
                            }
                        }
                    }
                    "artists" => {
                        if let Some(list) = vals {
                            for v in list {
                                if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                    artists.push(s.to_owned());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if !titles.is_empty() {
            entries.push(AmllIndexEntry {
                raw_lyric_file: file.to_owned(),
                titles,
                artists,
            });
        }
    }
    entries
}

pub(crate) fn match_amll_index<'a>(
    entries: &'a [AmllIndexEntry],
    title: &str,
    artist: &str,
    limit: usize,
) -> Vec<(f64, &'a AmllIndexEntry)> {
    let clean_t = clean_song_title(title);
    let clean_a = clean_song_artist(artist);
    if clean_t.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(f64, &'a AmllIndexEntry)> = Vec::new();
    for entry in entries {
        let best_t = entry
            .titles
            .iter()
            .map(|et| text_similarity(&clean_t, &clean_song_title(et)))
            .fold(0.0_f64, f64::max);
        if best_t < 0.62 {
            continue;
        }
        let score = if clean_a.is_empty() {
            if best_t < 0.78 {
                continue;
            }
            best_t
        } else {
            let best_a = entry
                .artists
                .iter()
                .map(|ea| text_similarity(&clean_a, &clean_song_artist(ea)))
                .fold(0.0_f64, f64::max);
            let combined = best_t * 0.70 + best_a * 0.30;
            if combined < 0.62 || (best_t < 0.90 && best_a < 0.25) {
                continue;
            }
            combined
        };
        scored.push((score, entry));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.truncate(limit);
    scored
}

fn load_amll_index(app: &AppHandle) -> Vec<AmllIndexEntry> {
    if let Ok(guard) = AMLL_INDEX_CACHE.lock() {
        if let Some((loaded_at, ref entries)) = *guard {
            if loaded_at.elapsed().as_secs() < AMLL_INDEX_TTL_SECS && !entries.is_empty() {
                return entries.clone();
            }
        }
    }

    let disk_path = app
        .path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("amll-ttml-index.jsonl"));

    let mut disk_fresh = false;
    let mut disk_raw: Option<String> = None;
    if let Some(ref p) = disk_path {
        if let Ok(meta) = fs::metadata(p) {
            if meta.is_file() && meta.len() > 0 && meta.len() <= 32 * 1024 * 1024 {
                disk_fresh = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.elapsed().ok())
                    .is_some_and(|age| age.as_secs() < AMLL_INDEX_TTL_SECS);
                if disk_fresh || crate::desktop_settings::is_offline_mode(app) {
                    disk_raw = fs::read_to_string(p).ok();
                }
            }
        }
    }

    let raw = if disk_fresh {
        disk_raw
    } else if crate::desktop_settings::is_offline_mode(app) {
        disk_raw
    } else {
        let agent = lyrics_http_agent(8);
        let mut fetched: Option<String> = None;
        for url in AMLL_INDEX_URLS {
            if let Ok(mut resp) = agent
                .get(url)
                .header("User-Agent", "YTM Desk Next/1.1.8")
                .call()
            {
                if resp.status().as_u16() == 200 {
                    if let Ok(text) = resp
                        .body_mut()
                        .with_config()
                        .limit(24 * 1024 * 1024)
                        .read_to_string()
                    {
                        if !text.trim().is_empty() {
                            if let Some(ref p) = disk_path {
                                let _ = crate::resume::write(p, text.as_bytes());
                            }
                            fetched = Some(text);
                            break;
                        }
                    }
                }
            }
        }
        fetched.or_else(|| {
            disk_raw.or_else(|| disk_path.as_ref().and_then(|p| fs::read_to_string(p).ok()))
        })
    };

    let entries = raw.map(|s| parse_amll_jsonl(&s)).unwrap_or_default();
    if !entries.is_empty() {
        if let Ok(mut guard) = AMLL_INDEX_CACHE.lock() {
            *guard = Some((std::time::Instant::now(), entries.clone()));
        }
    }
    entries
}

pub(crate) fn amll_fetch_by_file(raw_file: &str) -> Result<Version, String> {
    let trimmed = raw_file.trim();
    if !valid_amll_filename(trimmed) {
        return Err("无效的 AMLL 歌词文件名".into());
    }
    let agent = lyrics_http_agent(6);
    for base in AMLL_RAW_BASES {
        let url = format!("{base}{trimmed}");
        if let Ok(mut resp) = agent
            .get(&url)
            .header("User-Agent", "YTM Desk Next/1.1.8")
            .call()
        {
            if resp.status().as_u16() == 200 {
                if let Ok(ttml) = resp
                    .body_mut()
                    .with_config()
                    .limit(4 * 1024 * 1024)
                    .read_to_string()
                {
                    let lines = parse_ttml(&ttml);
                    if !lines.is_empty() {
                        return Ok(Version {
                            id: "amll:ttml".into(),
                            name: "AMLL TTML".into(),
                            synced: true,
                            lines,
                        });
                    }
                }
            }
        }
    }
    Err("未能从 AMLL TTML DB 获取歌词".into())
}

pub(crate) fn amll_lyrics(app: &AppHandle, song: &Song) -> Vec<Version> {
    if crate::desktop_settings::is_offline_mode(app) {
        return Vec::new();
    }
    let title = clean_song_title(&song.title);
    let artist = clean_song_artist(artist_name(&song.detail));
    if title.is_empty() {
        return Vec::new();
    }
    let entries = load_amll_index(app);
    let matches = match_amll_index(&entries, &title, &artist, 2);
    for (_, entry) in matches {
        if let Ok(ver) = amll_fetch_by_file(&entry.raw_lyric_file) {
            return vec![ver];
        }
    }
    Vec::new()
}

pub(crate) fn amll_search_candidates(
    app: &AppHandle,
    title: &str,
    artist: &str,
) -> Vec<(String, String, String)> {
    let entries = load_amll_index(app);
    match_amll_index(&entries, title, artist, 8)
        .into_iter()
        .map(|(_, e)| {
            (
                e.raw_lyric_file.clone(),
                e.titles.first().cloned().unwrap_or_default(),
                e.artists.join(" / "),
            )
        })
        .collect()
}

pub(crate) fn decode_krc_bytes(raw: &[u8]) -> Option<String> {
    use std::io::Read as _;
    if raw.len() <= 4 || &raw[..4] != b"krc1" {
        return None;
    }
    let decrypted: Vec<u8> = raw[4..]
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ KRC_XOR_KEY[i % KRC_XOR_KEY.len()])
        .collect();
    let decoder = flate2::read::ZlibDecoder::new(&decrypted[..]);
    let mut out = Vec::new();
    decoder.take(4 * 1024 * 1024).read_to_end(&mut out).ok()?;
    let text = String::from_utf8(out).ok()?;
    Some(text.trim_start_matches('\u{feff}').to_owned())
}

fn parse_krc_language_translations(krc_text: &str) -> Vec<String> {
    use base64::Engine as _;
    for line in krc_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("[language:") {
            let b64 = rest.trim_end_matches(']').trim();
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
                continue;
            };
            let Ok(val) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            if let Some(contents) = val["content"].as_array() {
                for item in contents {
                    if item["type"].as_i64() == Some(1) {
                        if let Some(arr) = item["lyricContent"].as_array() {
                            return arr
                                .iter()
                                .map(|row| {
                                    row.as_array()
                                        .map(|parts| {
                                            parts
                                                .iter()
                                                .filter_map(Value::as_str)
                                                .collect::<String>()
                                                .trim()
                                                .to_owned()
                                        })
                                        .unwrap_or_default()
                                })
                                .collect();
                        }
                    }
                }
            }
        }
    }
    Vec::new()
}

pub(crate) fn parse_krc(krc_text: &str) -> Vec<Lyric> {
    let translations = parse_krc_language_translations(krc_text);
    let mut lines: Vec<Lyric> = Vec::new();
    let mut lyric_row_idx = 0usize;

    for raw_line in krc_text.lines() {
        let line = raw_line.trim();
        if !line.starts_with('[') {
            continue;
        }
        let Some(close_bracket) = line.find(']') else {
            continue;
        };
        let header = &line[1..close_bracket];
        let Some((start_str, dur_str)) = header.split_once(',') else {
            continue;
        };
        let (Ok(line_start_ms), Ok(line_dur_ms)) =
            (start_str.trim().parse::<u64>(), dur_str.trim().parse::<u64>())
        else {
            continue;
        };
        let body = &line[close_bracket + 1..];
        let mut words: Vec<TimedWord> = Vec::new();
        let mut full_text = String::new();
        let mut rest = body;
        while let Some(lt) = rest.find('<') {
            let prefix = &rest[..lt];
            if !prefix.is_empty() {
                full_text.push_str(prefix);
            }
            rest = &rest[lt + 1..];
            let Some(gt) = rest.find('>') else {
                break;
            };
            let tag = &rest[..gt];
            rest = &rest[gt + 1..];
            let next_lt = rest.find('<').unwrap_or(rest.len());
            let word_text = &rest[..next_lt];
            rest = &rest[next_lt..];

            let mut parts = tag.split(',');
            let offset_ms = parts.next().and_then(|s| s.trim().parse::<u64>().ok());
            let w_dur_ms = parts.next().and_then(|s| s.trim().parse::<u64>().ok());
            if let (Some(off), Some(dur)) = (offset_ms, w_dur_ms) {
                let start = (line_start_ms + off) as f64 / 1000.0;
                let end = (line_start_ms + off + dur) as f64 / 1000.0;
                if !word_text.is_empty() {
                    words.push(TimedWord {
                        text: word_text.to_owned(),
                        start,
                        end: end.max(start),
                    });
                }
            }
            full_text.push_str(word_text);
        }
        if !rest.is_empty() {
            full_text.push_str(rest);
        }
        let trimmed_text = full_text.trim();
        let tr = translations
            .get(lyric_row_idx)
            .cloned()
            .unwrap_or_default();
        lyric_row_idx += 1;
        if trimmed_text.is_empty() {
            continue;
        }
        let line_start = line_start_ms as f64 / 1000.0;
        let _line_end = (line_start_ms + line_dur_ms) as f64 / 1000.0;
        lines.push(Lyric {
            time: line_start,
            text: trimmed_text.to_owned(),
            translation: tr,
            romanization: String::new(),
            words,
            romanization_words: Vec::new(),
            voice: String::new(),
            background: false,
        });
    }
    finalize_line_word_ends(&mut lines);
    lines
}

fn search_kugou_krc_candidates(
    agent: &ureq::Agent,
    title: &str,
    artist: &str,
    duration: Option<f64>,
    timeout: Duration,
) -> Vec<(String, String, String, String, f64, f64)> {
    let keyword = if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{title} - {artist}")
    };
    let Ok(mut addr) = url::Url::parse("https://krcs.kugou.com/search") else {
        return Vec::new();
    };
    {
        let mut qp = addr.query_pairs_mut();
        qp.append_pair("ver", "1")
            .append_pair("man", "yes")
            .append_pair("client", "mobi")
            .append_pair("keyword", &keyword);
        if let Some(d) = duration.filter(|d| d.is_finite() && *d > 0.0) {
            qp.append_pair("duration", &((d * 1000.0).round() as i64).to_string());
        }
    }
    let Ok(mut resp) = agent
        .get(addr.as_str())
        .config()
        .timeout_global(Some(timeout))
        .build()
        .call()
    else {
        return Vec::new();
    };
    let Ok(val) = resp
        .body_mut()
        .with_config()
        .limit(1_000_000)
        .read_json::<Value>()
    else {
        return Vec::new();
    };
    let Some(arr) = val["candidates"].as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let id = item["id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| item["id"].as_i64().map(|n| n.to_string()))
            .unwrap_or_default();
        let accesskey = item["accesskey"].as_str().unwrap_or_default().to_owned();
        if id.is_empty() || accesskey.is_empty() {
            continue;
        }
        let song_name = item["song"].as_str().unwrap_or_default().to_owned();
        let singer = item["singer"].as_str().unwrap_or_default().to_owned();
        let dur_sec = item["duration"].as_f64().unwrap_or(0.0) / 1000.0;
        let t_sim = text_similarity(title, &clean_song_title(&song_name));
        let a_sim = if artist.is_empty() {
            0.5
        } else {
            text_similarity(artist, &clean_song_artist(&singer))
        };
        let dur_bonus = match duration.filter(|d| *d > 0.0) {
            Some(d) if dur_sec > 0.0 => {
                let diff = (dur_sec - d).abs();
                if diff <= 3.0 {
                    0.2
                } else if diff <= 8.0 {
                    0.05
                } else {
                    -0.3
                }
            }
            _ => 0.0,
        };
        let score = t_sim * 0.65 + a_sim * 0.35 + dur_bonus;
        out.push((id, accesskey, song_name, singer, dur_sec, score));
    }
    out.sort_by(|a, b| b.5.total_cmp(&a.5));
    out
}

fn download_kugou_krc(
    agent: &ureq::Agent,
    id: &str,
    accesskey: &str,
    timeout: Duration,
) -> Option<Version> {
    use base64::Engine as _;
    let mut daddr = url::Url::parse("https://krcs.kugou.com/download").ok()?;
    daddr
        .query_pairs_mut()
        .append_pair("ver", "1")
        .append_pair("client", "pc")
        .append_pair("id", id)
        .append_pair("accesskey", accesskey)
        .append_pair("fmt", "krc")
        .append_pair("charset", "utf8");
    let mut resp = agent
        .get(daddr.as_str())
        .config()
        .timeout_global(Some(timeout))
        .build()
        .call()
        .ok()?;
    let val = resp
        .body_mut()
        .with_config()
        .limit(2_000_000)
        .read_json::<Value>()
        .ok()?;
    let encoded = val["content"].as_str().filter(|s| !s.is_empty())?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let krc_text = decode_krc_bytes(&raw)?;
    let lines = parse_krc(&krc_text);
    if lines.is_empty() {
        return None;
    }
    Some(Version {
        id: "kugou:krc".into(),
        name: "酷狗 KRC".into(),
        synced: true,
        lines,
    })
}

pub(crate) fn kugou_search_candidates(
    title: &str,
    artist: &str,
) -> Vec<(String, String, String, f64)> {
    let t = clean_song_title(title);
    let a = clean_song_artist(artist);
    if t.is_empty() {
        return Vec::new();
    }
    let agent = lyrics_http_agent(6);
    search_kugou_krc_candidates(&agent, &t, &a, None, Duration::from_secs(5))
        .into_iter()
        .take(8)
        .map(|(id, key, song, singer, dur, _)| (format!("{id}:{key}"), song, singer, dur))
        .collect()
}

pub(crate) fn kugou_fetch_krc_by_id(id_and_key: &str) -> Result<Version, String> {
    let Some((id, key)) = id_and_key.split_once(':') else {
        return Err("无效的酷狗歌词编号".into());
    };
    if id.is_empty()
        || key.is_empty()
        || !id.chars().all(|c| c.is_ascii_digit())
        || !key.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Err("无效的酷狗歌词编号".into());
    }
    let agent = lyrics_http_agent(6);
    download_kugou_krc(&agent, id, key, Duration::from_secs(6))
        .ok_or_else(|| "未能解析酷狗 KRC 歌词".into())
}

pub(crate) fn kugou_lyrics(song: &Song, duration: Option<f64>) -> Vec<Version> {
    use base64::Engine as _;
    let title = clean_song_title(&song.title);
    let artist = clean_song_artist(artist_name(&song.detail));
    if title.is_empty() {
        return Vec::new();
    }
    let started = std::time::Instant::now();
    let remaining = || {
        Duration::from_millis(3200)
            .saturating_sub(started.elapsed())
            .clamp(Duration::from_millis(1), Duration::from_millis(1600))
    };
    let agent = lyrics_http_agent(5);
    let mut versions = Vec::new();

    // 1. Primary: KuGou KRC word-by-word search & download
    let krc_candidates = search_kugou_krc_candidates(&agent, &title, &artist, duration, remaining());
    for (id, accesskey, _, _, _, score) in krc_candidates.iter().take(2) {
        if *score < 0.35 && krc_candidates.len() > 1 {
            continue;
        }
        if let Some(ver) = download_kugou_krc(&agent, id, accesskey, remaining()) {
            versions.push(ver);
            break;
        }
    }
    if !versions.is_empty() {
        return versions;
    }

    // 2. Fallback: plain LRC from lyrics.kugou.com
    let Some((id, accesskey, _, _, _, _)) = krc_candidates.into_iter().next() else {
        return Vec::new();
    };
    let Ok(mut daddr) = url::Url::parse("https://lyrics.kugou.com/download") else {
        return Vec::new();
    };
    daddr
        .query_pairs_mut()
        .append_pair("fmt", "lrc")
        .append_pair("charset", "utf8")
        .append_pair("client", "pc")
        .append_pair("ver", "1")
        .append_pair("id", &id)
        .append_pair("accesskey", &accesskey);
    let Ok(mut resp) = agent
        .get(daddr.as_str())
        .config()
        .timeout_global(Some(remaining()))
        .build()
        .call()
    else {
        return Vec::new();
    };
    let Ok(val) = resp
        .body_mut()
        .with_config()
        .limit(1_000_000)
        .read_json::<Value>()
    else {
        return Vec::new();
    };
    let Some(encoded) = val["content"].as_str().filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(encoded.trim()) else {
        return Vec::new();
    };
    let Ok(lrc_text) = String::from_utf8(bytes) else {
        return Vec::new();
    };
    let lines = parse_lyrics(&lrc_text);
    if lines.is_empty() {
        return Vec::new();
    }
    vec![Version {
        id: "kugou:line".into(),
        name: "酷狗 · 逐行".into(),
        synced: true,
        lines,
    }]
}

pub(crate) fn zemer_lyrics(song: &Song) -> Vec<Version> {
    let agent = lyrics_http_agent(3);
    let Ok(mut addr) = url::Url::parse("https://search.zemer.io/lyrics/resolve") else {
        return Vec::new();
    };
    addr.query_pairs_mut().append_pair("videoId", &song.id);
    let Ok(mut resp) = agent
        .get(addr.as_str())
        .header("Accept", "application/json")
        .call()
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(val) = resp.body_mut().with_config().limit(1_000_000).read_json::<Value>() else {
        return Vec::new();
    };
    let Some(sources) = val["sources"].as_array() else {
        return Vec::new();
    };
    for src in sources {
        if let Some(synced_lrc) = src["syncedLrc"].as_str().filter(|s| !s.trim().is_empty()) {
            let lines = parse_lyrics(synced_lrc);
            if !lines.is_empty() {
                return vec![Version {
                    id: "zemer:line".into(),
                    name: "Zemer · 逐行".into(),
                    synced: true,
                    lines,
                }];
            }
        }
        if src["type"].as_str() == Some("lrclib") {
            if let Some(tid) = src["trackId"].as_i64() {
                if let Ok(mut lr) = agent.get(&format!("https://lrclib.net/api/get/{tid}")).call() {
                    if let Ok(lv) = lr.body_mut().with_config().limit(1_000_000).read_json::<Value>() {
                        if let Some(s) = lv["syncedLyrics"].as_str().filter(|s| !s.trim().is_empty()) {
                            let lines = parse_lyrics(s);
                            if !lines.is_empty() {
                                return vec![Version {
                                    id: "zemer:line".into(),
                                    name: "Zemer · 逐行".into(),
                                    synced: true,
                                    lines,
                                }];
                            }
                        }
                    }
                }
            }
        }
        if let Some(plain) = src["plain"].as_str().filter(|s| !s.trim().is_empty()) {
            let lines: Vec<Lyric> = plain
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| Lyric {
                    time: 0.0,
                    text: s.to_owned(),
                    ..Default::default()
                })
                .collect();
            if !lines.is_empty() {
                return vec![Version {
                    id: "zemer:text".into(),
                    name: "Zemer · 文本".into(),
                    synced: false,
                    lines,
                }];
            }
        }
    }
    Vec::new()
}

pub(crate) fn map_source_key_to_version_id(key: &str) -> &str {
    match key {
        "qq:lyrics" => "better_portato:word",
        "kugou:lyrics" => "better_legato:line",
        "golyrics:lyrics" | "better:public" => "better:syllable",
        "binimum:lyrics" => "binilyrics:syllable",
        "musixmatch:wordByWord" => "musixmatch:word",
        "musixmatch:synced" => "musixmatch:line",
        "lrclib:synced" | "lrclib:direct" => "lrclib:line",
        "lrclib:plain" => "lrclib:text",
        "amll" | "amll:ttml" => "amll:ttml",
        "kugou" | "kugou:krc" => "kugou:krc",
        "youtube:native" => "youtube:text",
        other => other,
    }
}

pub(crate) fn load_source_choice(app: &AppHandle, video_id: &str) -> Option<String> {
    let local = app.path().app_local_data_dir().ok()?;
    for name in ["lyric-source-links.json", "electron-lyric-links.json"] {
        if let Some(val) = read_json(&local.join(name), 2_000_000) {
            let map = val.get("source").unwrap_or(&val);
            if let Some(s) = map[video_id].as_str().filter(|s| !s.is_empty()) {
                return Some(s.to_owned());
            }
        }
    }
    None
}

pub(crate) fn save_source_choice(app: &AppHandle, video_id: &str, key: Option<&str>) {
    let Ok(local) = app.path().app_local_data_dir() else {
        return;
    };
    let path = local.join("lyric-source-links.json");
    let mut map: HashMap<String, String> = read_json(&path, 2_000_000)
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    match key.filter(|s| !s.is_empty()) {
        Some(k) => {
            map.insert(video_id.to_owned(), k.to_owned());
        }
        None => {
            map.remove(video_id);
        }
    }
    if let Ok(bytes) = serde_json::to_vec(&map) {
        let _ = crate::resume::write(&path, &bytes);
    }
}

pub(crate) fn unison_lyrics_by_id(id: &str) -> Option<Version> {
    if id.trim().is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let agent = lyrics_http_agent(7);
    let url = format!("https://unison.boidu.dev/lyrics/{id}");
    let val: Value = agent
        .get(&url)
        .header("User-Agent", "YTM Desk Next/0.9.3")
        .call()
        .ok()?
        .body_mut()
        .with_config()
        .limit(1_500_000)
        .read_json()
        .ok()?;
    if val["success"].as_bool() == Some(false) {
        return None;
    }
    let data = &val["data"];
    let raw = data["lyrics"].as_str().or_else(|| data["ttml"].as_str())?;
    let sync_type = data["syncType"].as_str().unwrap_or_default();
    let lines = if raw.contains("<p ") {
        parse_ttml(raw)
    } else {
        parse_lyrics(raw)
    };
    if lines.is_empty() {
        return None;
    }
    let kind_label = match sync_type {
        "richsync" => "音节",
        "wordsync" => "逐字",
        "linesync" => "逐行",
        _ => "文本",
    };
    Some(Version {
        id: format!("unison:{id}"),
        name: format!("Unison · {kind_label} · #{id}"),
        synced: lines.iter().any(|l| l.time > 0.0 || !l.words.is_empty()) || sync_type != "plain",
        lines,
    })
}

pub(crate) fn unison_lyrics(song: &Song, duration: Option<f64>) -> Vec<Version> {
    let title = clean_song_title(&song.title);
    let artist = clean_song_artist(artist_name(&song.detail));
    let agent = lyrics_http_agent(7);
    // Primary: Electron-style videoId-aware best match at https://unison.boidu.dev/lyrics
    let mut address = match url::Url::parse("https://unison.boidu.dev/lyrics") {
        Ok(a) => a,
        Err(_) => return vec![],
    };
    {
        let mut qp = address.query_pairs_mut();
        qp.append_pair("v", &song.id)
            .append_pair("song", &title)
            .append_pair("artist", &artist);
        if let Some(d) = duration.filter(|d| d.is_finite() && *d > 0.0) {
            qp.append_pair("duration", &d.round().to_string());
        }
    }

    let detail_val = agent
        .get(address.as_str())
        .header("User-Agent", "YTM Desk Next/0.9.2")
        .call()
        .ok()
        .and_then(|mut resp| resp.body_mut().with_config().limit(1_500_000).read_json::<Value>().ok())
        .filter(|v| v["success"].as_bool() != Some(false) && !v["data"].is_null());

    let Some(detail_val) = detail_val else {
        return vec![];
    };
    let Some(raw_lyrics) = detail_val["data"]["lyrics"]
        .as_str()
        .or_else(|| detail_val["data"]["ttml"].as_str())
    else {
        return vec![];
    };

    let lines = if raw_lyrics.contains("<p ") {
        parse_ttml(raw_lyrics)
    } else {
        parse_lyrics(raw_lyrics)
    };
    if lines.is_empty() {
        return vec![];
    }

    let has_words = lines.iter().any(|l| !l.words.is_empty());
    let mut versions = Vec::new();
    if has_words {
        versions.push(Version {
            id: "unison:syllable".into(),
            name: "Unison · 音节".into(),
            synced: true,
            lines: lines.clone(),
        });
        versions.push(Version {
            id: "unison:word".into(),
            name: "Unison · 逐字".into(),
            synced: true,
            lines: lines.clone(),
        });
    }
    versions.push(Version {
        id: "unison:line".into(),
        name: "Unison · 逐行".into(),
        synced: true,
        lines,
    });
    versions
}

pub(crate) fn lrclib(song: &Song, duration: Option<f64>) -> Vec<Version> {
    let title = clean_song_title(&song.title);
    let artist = clean_song_artist(artist_name(&song.detail));
    if title.is_empty() {
        return vec![];
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let fetch = |endpoint: &str, with_artist: bool| -> Option<Value> {
        let mut address = url::Url::parse(&format!("https://lrclib.net/api/{endpoint}")).ok()?;
        let mut query = address.query_pairs_mut();
        query.append_pair("track_name", &title);
        if with_artist && !artist.is_empty() {
            query.append_pair("artist_name", &artist);
        }
        if endpoint == "get" {
            if let Some(time) = duration.filter(|time| time.is_finite() && *time > 0.0) {
                query.append_pair("duration", &time.round().to_string());
            }
        }
        drop(query);
        agent
            .get(address.as_str())
            .header("User-Agent", "YTM Desk Next/0.9.1")
            .call()
            .ok()?
            .body_mut()
            .with_config()
            .limit(1_048_576)
            .read_json()
            .ok()
    };
    let exact = (!artist.is_empty())
        .then(|| fetch("get", true))
        .flatten()
        .filter(|item| matches_record(item, &title, &artist, duration));
    let result = exact.or_else(|| {
        let mut rows = (!artist.is_empty())
            .then(|| fetch("search", true))
            .flatten()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        if rows.is_empty() {
            rows = fetch("search", false)
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
        }
        rows.into_iter()
            .filter(|item| matches_record(item, &title, &artist, duration))
            .max_by(|a, b| {
                let sa = a["syncedLyrics"].as_str().is_some_and(|t| !t.is_empty());
                let sb = b["syncedLyrics"].as_str().is_some_and(|t| !t.is_empty());
                sa.cmp(&sb).then_with(|| {
                    score_record(a, &title, &artist, duration).total_cmp(&score_record(b, &title, &artist, duration))
                })
            })
    });
    let Some(record) = result else {
        return vec![];
    };
    let synced = record["syncedLyrics"]
        .as_str()
        .map(parse_lyrics)
        .unwrap_or_default();
    let plain = record["plainLyrics"]
        .as_str()
        .map(plain_lines)
        .unwrap_or_default();
    let mut versions = Vec::new();
    if !synced.is_empty() {
        versions.push(Version {
            id: "lrclib:line".into(),
            name: "LRCLIB · 逐行".into(),
            synced: true,
            lines: synced,
        });
    }
    if !plain.is_empty() {
        versions.push(Version {
            id: "lrclib:text".into(),
            name: "LRCLIB · 文本".into(),
            synced: false,
            lines: plain,
        });
    }
    versions
}

pub(crate) fn text_similarity(a: &str, b: &str) -> f64 {
    fn norm(v: &str) -> Vec<char> {
        v.chars()
            .flat_map(char::to_lowercase)
            .filter(|c| c.is_alphanumeric())
            .collect()
    }
    let ca = norm(a);
    let cb = norm(b);
    if ca.is_empty() || cb.is_empty() {
        return 0.0;
    }
    if ca == cb {
        return 1.0;
    }
    if ca.len() == 1 || cb.len() == 1 {
        let sa: String = ca.iter().collect();
        let sb: String = cb.iter().collect();
        return if sa.contains(&sb) || sb.contains(&sa) { 0.85 } else { 0.0 };
    }
    let mut map: std::collections::HashMap<(char, char), usize> = std::collections::HashMap::new();
    for w in ca.windows(2) {
        *map.entry((w[0], w[1])).or_default() += 1;
    }
    let mut overlap = 0usize;
    for w in cb.windows(2) {
        if let Some(cnt) = map.get_mut(&(w[0], w[1])) {
            if *cnt > 0 {
                *cnt -= 1;
                overlap += 1;
            }
        }
    }
    (2.0 * overlap as f64) / ((ca.len() - 1 + cb.len() - 1) as f64)
}

fn score_record(value: &Value, title: &str, artist: &str, duration: Option<f64>) -> f64 {
    let cand_title = clean_song_title(value["trackName"].as_str().unwrap_or_default());
    let cand_artist = clean_song_artist(value["artistName"].as_str().unwrap_or_default());
    let t_sim = text_similarity(title, &cand_title);
    let a_sim = if artist.is_empty() { 0.75 } else { text_similarity(artist, &cand_artist) };
    let delta = match (
        duration.filter(|time| time.is_finite() && *time > 0.0),
        value["duration"].as_f64(),
    ) {
        (Some(source), Some(record)) => (source - record).abs(),
        _ => 0.0,
    };
    t_sim * 60.0 + a_sim * 30.0 + (10.0 - delta).max(0.0)
}

fn matches_record(value: &Value, title: &str, artist: &str, duration: Option<f64>) -> bool {
    let cand_title = clean_song_title(value["trackName"].as_str().unwrap_or_default());
    let cand_artist = clean_song_artist(value["artistName"].as_str().unwrap_or_default());
    let t_sim = text_similarity(title, &cand_title);
    let a_sim = if artist.is_empty() { 1.0 } else { text_similarity(artist, &cand_artist) };
    let dur_ok = match (
        duration.filter(|time| time.is_finite() && *time > 0.0),
        value["duration"].as_f64(),
    ) {
        (Some(source), Some(record)) => (source - record).abs() <= 14.0,
        _ => true,
    };
    t_sim >= 0.85 && a_sim >= 0.55 && dur_ok
}

pub(crate) fn native_lyrics(id: &str) -> Vec<Lyric> {
    let Ok(next) = discovery::request("next", json!({"videoId":id})) else {
        return vec![];
    };
    let mut browse = None;
    discovery::visit(&next, "browseEndpoint", &mut |node| {
        if browse.is_none() {
            browse = node["browseId"]
                .as_str()
                .filter(|id| id.starts_with("MPLY"))
                .map(str::to_owned);
        }
    });
    let Some(browse) = browse else { return vec![] };
    let Ok(page) = discovery::request("browse", json!({"browseId":browse})) else {
        return vec![];
    };
    let mut lines = Vec::new();
    discovery::visit(&page, "musicDescriptionShelfRenderer", &mut |node| {
        if lines.is_empty() {
            let lyrics: String = node["description"]["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|run| run["text"].as_str())
                .collect();
            lines = plain_lines(&lyrics);
        }
    });
    lines
}

fn plain_lines(text: &str) -> Vec<Lyric> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(700)
        .map(|line| Lyric {
            text: line.to_owned(),
            ..Default::default()
        })
        .collect()
}

#[tauri::command]
pub async fn legacy_lyrics(app: AppHandle, id: String) -> Result<Vec<Version>, String> {
    if !crate::catalog::valid_id(&id) {
        return Err("无效歌曲".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _ = perform_electron_migration(&app, false);
        let mut versions = Vec::new();
        let mut seen_ids = HashSet::new();

        let scan_dir = |directory: &Path, out: &mut Vec<Version>, seen: &mut HashSet<String>| {
            let Some(index) = read_json(&directory.join("index.json"), 15_000_000) else {
                return;
            };
            let Some(entries) = index["entries"].as_object() else {
                return;
            };
            let mut matches: Vec<_> = entries
                .iter()
                .filter(|(file, row)| {
                    file.len() == 64
                        && file.bytes().all(|c| c.is_ascii_hexdigit())
                        && row["entry"]["videoId"] == id
                })
                .collect();
            matches.sort_by(|(_, a), (_, b)| {
                b["entry"]["updatedAt"]
                    .as_str()
                    .cmp(&a["entry"]["updatedAt"].as_str())
            });
            for (file, _) in matches.into_iter().take(12) {
                if !seen.insert(format!("legacy:{file}")) {
                    continue;
                }
                if let Some(record) = read_json(&directory.join(format!("{file}.json")), 3_000_000) {
                    if record["track"]["id"] == id {
                        if let Some(ver) = legacy_version(file, &record) {
                            out.push(ver);
                        }
                    }
                }
            }
        };

        if let Some(local_cache) = cache_dir(&app) {
            scan_dir(&local_cache, &mut versions, &mut seen_ids);
            for v in load_disk_versions(&app, &id) {
                if seen_ids.insert(v.id.clone()) {
                    versions.push(v);
                }
            }
        }
        if let Some(old_root) = electron_roaming_dir() {
            scan_dir(&old_root.join("lyrics-cache"), &mut versions, &mut seen_ids);
        }
        versions
    })
    .await
    .map_err(|e| e.to_string())
}

fn read_json(path: &std::path::Path, limit: u64) -> Option<Value> {
    let mut file = std::fs::File::open(path).ok()?.take(limit + 1);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn legacy_version(file: &str, record: &Value) -> Option<Version> {
    let version = record
        .get("enriched")
        .filter(|v| v["lines"].is_array())
        .unwrap_or(&record["original"]);
    let source = version["source"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("本地歌词");
    let input = version["lines"].as_array()?;
    let synced = input.iter().any(|row| row["start"].is_number());
    let mut lines: Vec<_> = input
        .iter()
        .take(1500)
        .filter_map(|row| {
            let text = row["text"].as_str()?.trim();
            if text.is_empty() || text.chars().count() > 8000 {
                return None;
            }
            let time = if synced {
                row["start"].as_f64()?.max(0.0)
            } else {
                0.0
            };
            // Electron stores `end: null` in many syllable/word caches; accept missing/null `end` and infer later!
            let words = |key: &str| -> Vec<TimedWord> {
                row[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(500)
                    .filter_map(|word| {
                        let w_text = word["text"].as_str()?.to_owned();
                        let start = word["start"].as_f64().filter(|s| s.is_finite() && *s >= 0.0)?;
                        let end = word["end"]
                            .as_f64()
                            .filter(|e| e.is_finite() && *e > start)
                            .unwrap_or(start);
                        Some(TimedWord {
                            text: w_text,
                            start,
                            end,
                        })
                    })
                    .collect()
            };
            Some(Lyric {
                text: text.to_owned(),
                time,
                words: words("words"),
                romanization_words: words("romanizationWords"),
                translation: row["translation"].as_str().unwrap_or_default().to_owned(),
                romanization: row["romanization"].as_str().unwrap_or_default().to_owned(),
                background: row["background"].as_bool().unwrap_or(false),
                voice: row["voice"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    if synced {
        lines.sort_by(|a, b| a.time.total_cmp(&b.time));
    }
    finalize_line_word_ends(&mut lines);
    Some(Version {
        id: format!("legacy:{file}"),
        name: format!("{} · Electron 缓存", source.chars().take(72).collect::<String>()),
        synced,
        lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_qrc_and_parses_enhanced_words() {
        let qrc = r#"LyricContent="[1000,2000]夢(1000,300)見(1300,400)る(1700,300)""#;
        let lrc = qrc_to_lrc(qrc);
        let parsed = parse_lyrics(&lrc);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].text, "夢見る");
        assert_eq!(parsed[0].words.len(), 3);
        assert!((parsed[0].words[0].start - 1.0).abs() < 0.01);
        assert!(parsed[0].words[0].end > parsed[0].words[0].start);
    }

    #[test]
    fn parses_ttml_metadata_and_inline_romaji() {
        let ttml = r#"
        <tt><head><metadata><iTunesMetadata>
          <translations><translation xml:lang="zh-CN"><text for="L1">晚安</text></translation></translations>
          <transliterations><transliteration xml:lang="ja-Latn"><text for="L1"><span begin="1.0s" end="1.4s">o</span><span begin="1.4s" end="2.0s">yasumi</span></text></transliteration></transliterations>
        </iTunesMetadata></metadata></head>
        <body><div><p begin="1.0s" end="2.2s" itunes:key="L1"><span begin="1.0s" end="1.5s">お</span><span begin="1.5s" end="2.2s">やすみ</span><span ttm:role="x-roman">oyasumi</span></p></div></body></tt>
        "#;
        let parsed = parse_ttml(ttml);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].text, "おやすみ");
        assert_eq!(parsed[0].translation, "晚安");
        assert_eq!(parsed[0].romanization, "o yasumi");
        assert_eq!(parsed[0].words.len(), 2);
        assert_eq!(parsed[0].romanization_words.len(), 2);
    }

    #[test]
    fn loads_electron_cache_with_null_word_ends() {
        let rec = json!({
            "enriched": {
                "source": "Better Lyrics Portato",
                "lines": [{
                    "text": "夢限大",
                    "start": 0.7,
                    "end": null,
                    "translation": "梦无限",
                    "romanization": "Mugendai",
                    "words": [
                        { "text": "夢", "start": 0.7, "end": null },
                        { "text": "限", "start": 0.9, "end": null },
                        { "text": "大", "start": 1.15, "end": null }
                    ]
                }]
            }
        });
        let ver = legacy_version("abc", &rec).unwrap();
        assert_eq!(ver.lines[0].words.len(), 3);
        assert!(ver.lines[0].words[0].end > ver.lines[0].words[0].start);
        assert_eq!(ver.lines[0].romanization, "Mugendai");
    }

    #[test]
    fn decrypts_krc_zlib_and_parses_words_and_translation() {
        use base64::Engine as _;
        use flate2::{Compression, write::ZlibEncoder};
        use std::io::Write as _;

        let lang_json = json!({
            "content": [
                { "type": 1, "lyricContent": [["你好世界"], ["再见"]] }
            ]
        });
        let lang_b64 = base64::engine::general_purpose::STANDARD
            .encode(serde_json::to_vec(&lang_json).unwrap());
        let plain_krc = format!(
            "[ti:Test]\n[language:{lang_b64}]\n[1000,1500]<0,500,0>Hel<500,1000,0>lo\n[3000,1200]<0,1200,0>Bye\n"
        );
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(plain_krc.as_bytes()).unwrap();
        let compressed = encoder.finish().unwrap();

        let mut krc_buf = Vec::with_capacity(4 + compressed.len());
        krc_buf.extend_from_slice(b"krc1");
        for (i, b) in compressed.into_iter().enumerate() {
            krc_buf.push(b ^ KRC_XOR_KEY[i % KRC_XOR_KEY.len()]);
        }

        let decoded = decode_krc_bytes(&krc_buf).unwrap();
        let parsed = parse_krc(&decoded);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].text, "Hello");
        assert_eq!(parsed[0].translation, "你好世界");
        assert_eq!(parsed[0].words.len(), 2);
        assert!((parsed[0].words[0].start - 1.0).abs() < 0.01);
        assert!((parsed[0].words[1].start - 1.5).abs() < 0.01);
        assert_eq!(parsed[1].text, "Bye");
        assert_eq!(parsed[1].translation, "再见");
    }

    #[test]
    fn matches_amll_jsonl_index_and_parses_inline_x_translation_and_x_roman() {
        let jsonl = concat!(
            r#"{"metadata":[["musicName",["夜に駆ける"]],["artists",["YOASOBI"]]],"rawLyricFile":"1001.ttml"}"#,
            "\n",
            r#"{"metadata":[["musicName",["Lemon"]],["artists",["米津玄師"]]],"rawLyricFile":"1002.ttml"}"#,
            "\n"
        );
        let entries = parse_amll_jsonl(jsonl);
        assert_eq!(entries.len(), 2);
        let hits = match_amll_index(&entries, "夜に駆ける (Official Video)", "YOASOBI", 3);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1.raw_lyric_file, "1001.ttml");

        let ttml = r#"
        <tt><body><div>
          <p begin="2.0s" end="5.0s"><span begin="2.0s" end="3.5s">夜に</span><span begin="3.5s" end="5.0s">駆ける</span><span ttm:role="x-translation">奔向夜晚</span><span ttm:role="x-roman">yoru ni kakeru</span></p>
        </div></body></tt>
        "#;
        let parsed = parse_ttml(ttml);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].text, "夜に駆ける");
        assert_eq!(parsed[0].translation, "奔向夜晚");
        assert_eq!(parsed[0].romanization, "yoru ni kakeru");
        assert_eq!(parsed[0].words.len(), 2);
    }
}
