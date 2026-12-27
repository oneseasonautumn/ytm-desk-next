use crate::catalog::{OfflineSongMeta, valid_id};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, State};

const SNAPSHOT_FILE: &str = "offline_library_cache.json";
const MAX_SNAPSHOT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_COVER_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OfflineLibrarySnapshot {
    pub updated_at: u64,
    pub playlists: Vec<Value>,
    pub playlist_tracks: HashMap<String, Vec<Value>>,
    pub home_shelves: Vec<Value>,
    pub recents: Vec<Value>,
    pub favorites: Vec<Value>,
    pub collections: HashMap<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OfflineLibrarySnapshotPatch {
    pub playlists: Option<Vec<Value>>,
    pub playlist_tracks: Option<HashMap<String, Vec<Value>>>,
    pub home_shelves: Option<Vec<Value>>,
    pub recents: Option<Vec<Value>>,
    pub favorites: Option<Vec<Value>>,
    pub collections: Option<HashMap<String, Value>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineDownloadTrack {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub artwork: String,
    #[serde(default)]
    pub lrc: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineBatchProgress {
    pub done: usize,
    pub total: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current_id: String,
    pub current_title: String,
    pub active: bool,
    pub cancelled: bool,
    pub failed_ids: Vec<String>,
}

#[derive(Default)]
pub struct OfflineBatchState {
    active: AtomicBool,
    cancel_requested: AtomicBool,
    last_progress: Mutex<OfflineBatchProgress>,
    snapshot_lock: Mutex<()>,
}

impl OfflineBatchState {
    fn update_and_emit(&self, app: &AppHandle, progress: &OfflineBatchProgress) {
        if let Ok(mut guard) = self.last_progress.lock() {
            *guard = progress.clone();
        }
        let _ = app.emit("offline-batch-progress", progress);
    }

    pub fn current_progress(&self) -> OfflineBatchProgress {
        self.last_progress
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn snapshot_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|d| d.join(SNAPSHOT_FILE))
        .map_err(|_| "找不到应用数据目录".into())
}

pub(crate) fn offline_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|d| d.join("offline"))
        .map_err(|e| e.to_string())
}

pub(crate) fn offline_cover_path(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    if !valid_id(id) {
        return Err("无效的歌曲 ID".into());
    }
    Ok(offline_dir(app)?.join("covers").join(format!("{id}.jpg")))
}

pub(crate) fn existing_offline_cover(app: &AppHandle, id: &str) -> Option<PathBuf> {
    let path = offline_cover_path(app, id).ok()?;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0)
        .then_some(path)
}

pub(crate) fn download_and_save_offline_cover(
    app: &AppHandle,
    id: &str,
    artwork_url: &str,
) -> Option<PathBuf> {
    if !valid_id(id) {
        return None;
    }
    if let Some(existing) = existing_offline_cover(app, id) {
        return Some(existing);
    }
    let trimmed = artwork_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let target = offline_cover_path(app, id).ok()?;
    let bytes = if trimmed.starts_with("file://") || Path::new(trimmed).is_absolute() {
        let raw_path = trimmed.strip_prefix("file://").unwrap_or(trimmed);
        fs::read(raw_path).ok()?
    } else if let Some(b64) = trimmed
        .strip_prefix("data:image/")
        .and_then(|rest| rest.split_once(";base64,"))
        .map(|(_, data)| data)
    {
        base64::engine::general_purpose::STANDARD.decode(b64).ok()?
    } else {
        if crate::desktop_settings::is_offline_mode(app) {
            return None;
        }
        let url = crate::discord::cover_url(trimmed).filter(|u| u.len() <= 2048)?;
        let mut builder = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(8)))
            .max_redirects(3);
        if let Some(proxy_url) = crate::settings_tools::current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                builder = builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = builder.build().into();
        agent
            .get(&url)
            .call()
            .ok()?
            .body_mut()
            .with_config()
            .limit(MAX_COVER_BYTES)
            .read_to_vec()
            .ok()?
    };
    if bytes.is_empty() || bytes.len() as u64 > MAX_COVER_BYTES {
        return None;
    }
    // Validate & normalize to a compact JPEG (max 512x512) so offline covers load fast and crisp.
    let encoded = normalize_cover_to_jpeg(&bytes).unwrap_or(bytes);
    crate::resume::write(&target, &encoded).ok()?;
    Some(target)
}

fn normalize_cover_to_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(20 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let resized = if img.width() > 512 || img.height() > 512 {
        img.thumbnail(512, 512)
    } else {
        img
    };
    let rgb = resized.to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    rgb.write_to(&mut out, image::ImageFormat::Jpeg).ok()?;
    Some(out.into_inner())
}

#[tauri::command]
pub async fn get_offline_cover_data_url(
    app: AppHandle,
    id: String,
) -> Result<Option<String>, String> {
    if !valid_id(&id) {
        return Err("无效的歌曲 ID".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = existing_offline_cover(&app, &id) else {
            return Ok(None);
        };
        let bytes = fs::read(&path).map_err(|e| e.to_string())?;
        if bytes.is_empty() || bytes.len() as u64 > MAX_COVER_BYTES {
            return Ok(None);
        }
        let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else {
            "image/jpeg"
        };
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Ok(Some(format!("data:{mime};base64,{encoded}")))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn load_snapshot_from_path(path: &Path) -> OfflineLibrarySnapshot {
    let Ok(meta) = fs::metadata(path) else {
        return OfflineLibrarySnapshot::default();
    };
    if !meta.is_file() || meta.len() > MAX_SNAPSHOT_BYTES {
        return OfflineLibrarySnapshot::default();
    }
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<OfflineLibrarySnapshot>(&bytes).ok())
        .unwrap_or_default()
}

fn save_snapshot_to_path(path: &Path, snapshot: &OfflineLibrarySnapshot) -> Result<(), String> {
    let bytes = serde_json::to_vec(snapshot).map_err(|e| e.to_string())?;
    crate::resume::write(path, &bytes)
}

fn apply_patch(
    snapshot: &mut OfflineLibrarySnapshot,
    patch: OfflineLibrarySnapshotPatch,
) {
    if let Some(playlists) = patch.playlists {
        snapshot.playlists = playlists;
    }
    if let Some(playlist_tracks) = patch.playlist_tracks {
        for (k, v) in playlist_tracks {
            snapshot.playlist_tracks.insert(k, v);
        }
    }
    if let Some(home_shelves) = patch.home_shelves {
        snapshot.home_shelves = home_shelves;
    }
    if let Some(recents) = patch.recents {
        snapshot.recents = recents;
    }
    if let Some(favorites) = patch.favorites {
        snapshot.favorites = favorites;
    }
    if let Some(collections) = patch.collections {
        for (k, v) in collections {
            snapshot.collections.insert(k, v);
        }
    }
    snapshot.updated_at = now_secs();
}

pub(crate) fn update_snapshot_blocking(
    app: &AppHandle,
    mutator: impl FnOnce(&mut OfflineLibrarySnapshot),
) -> Result<OfflineLibrarySnapshot, String> {
    let path = snapshot_path(app)?;
    let state = app.try_state::<OfflineBatchState>();
    let _guard = state.as_ref().and_then(|s| s.snapshot_lock.lock().ok());
    let mut snapshot = load_snapshot_from_path(&path);
    mutator(&mut snapshot);
    snapshot.updated_at = now_secs();
    save_snapshot_to_path(&path, &snapshot)?;
    Ok(snapshot)
}

pub(crate) fn load_snapshot_blocking(app: &AppHandle) -> OfflineLibrarySnapshot {
    let Ok(path) = snapshot_path(app) else {
        return OfflineLibrarySnapshot::default();
    };
    let state = app.try_state::<OfflineBatchState>();
    let _guard = state.as_ref().and_then(|s| s.snapshot_lock.lock().ok());
    load_snapshot_from_path(&path)
}

pub(crate) fn clear_account_scoped_fields(snapshot: &mut OfflineLibrarySnapshot) {
    snapshot.playlists.clear();
    snapshot.playlist_tracks.clear();
    snapshot.home_shelves.clear();
    snapshot.recents.clear();
    snapshot.collections.clear();
    // Strictly preserve `snapshot.favorites` (local favorites) and never touch `offline/` audio/covers/lyrics.
    snapshot.updated_at = now_secs();
}

pub(crate) fn clear_account_scoped_snapshot(app: &AppHandle) {
    let _ = update_snapshot_blocking(app, clear_account_scoped_fields);
}

#[tauri::command]
pub async fn load_offline_library_snapshot(
    app: AppHandle,
) -> Result<OfflineLibrarySnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || Ok(load_snapshot_blocking(&app)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_offline_library_snapshot(
    app: AppHandle,
    snapshot: OfflineLibrarySnapshotPatch,
) -> Result<OfflineLibrarySnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        update_snapshot_blocking(&app, |current| apply_patch(current, snapshot))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_offline_playlist_tracks(
    app: AppHandle,
    playlist_id: String,
    tracks: Vec<Value>,
    collection: Option<Value>,
) -> Result<(), String> {
    let pid = playlist_id.trim().to_owned();
    if pid.is_empty() || pid.len() > 180 {
        return Err("无效的歌单编号".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        update_snapshot_blocking(&app, |current| {
            current.playlist_tracks.insert(pid.clone(), tracks);
            if let Some(col) = collection {
                current.collections.insert(pid, col);
            }
        })?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(crate) fn dedupe_download_tracks(
    tracks: Vec<OfflineDownloadTrack>,
) -> Vec<OfflineDownloadTrack> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(tracks.len());
    for track in tracks {
        if valid_id(&track.id) && seen.insert(track.id.clone()) {
            out.push(track);
        }
    }
    out
}

pub(crate) fn retry_transient_with_cancel<T, F>(
    max_retries: usize,
    backoff_ms: &[u64],
    is_cancelled: impl Fn() -> bool,
    mut op: F,
) -> Result<T, String>
where
    F: FnMut(usize) -> Result<T, String>,
{
    let mut attempt = 0usize;
    loop {
        if is_cancelled() {
            return Err("下载已取消".into());
        }
        match op(attempt) {
            Ok(val) => return Ok(val),
            Err(err) => {
                if attempt >= max_retries || is_cancelled() {
                    return Err(err);
                }
                let delay = backoff_ms
                    .get(attempt)
                    .copied()
                    .or_else(|| backoff_ms.last().copied())
                    .unwrap_or(0);
                if delay > 0 {
                    std::thread::sleep(Duration::from_millis(delay));
                }
                attempt += 1;
            }
        }
    }
}

#[tauri::command]
pub async fn download_tracks_offline(
    app: AppHandle,
    tracks: Vec<OfflineDownloadTrack>,
    state: State<'_, OfflineBatchState>,
) -> Result<OfflineBatchProgress, String> {
    if crate::desktop_settings::is_offline_mode(&app) {
        return Err("离线模式下无法下载新歌曲".into());
    }
    let unique = dedupe_download_tracks(tracks);
    if unique.is_empty() {
        return Err("没有可下载的有效歌曲".into());
    }
    if state
        .active
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("已有批量离线下载任务正在进行".into());
    }
    state.cancel_requested.store(false, Ordering::SeqCst);

    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let batch_state = app_handle.state::<OfflineBatchState>();
        let total = unique.len();
        let mut progress = OfflineBatchProgress {
            done: 0,
            total,
            skipped: 0,
            failed: 0,
            current_id: String::new(),
            current_title: String::new(),
            active: true,
            cancelled: false,
            failed_ids: Vec::new(),
        };
        batch_state.update_and_emit(&app_handle, &progress);

        for track in unique {
            if batch_state.cancel_requested.load(Ordering::SeqCst) {
                progress.cancelled = true;
                break;
            }
            progress.current_id = track.id.clone();
            progress.current_title = if track.title.trim().is_empty() {
                track.id.clone()
            } else {
                track.title.clone()
            };
            let already_saved = crate::catalog::existing_offline_audio(&app_handle, &track.id).is_some();
            batch_state.update_and_emit(&app_handle, &progress);

            let res = retry_transient_with_cancel(
                2,
                &[400, 1000],
                || batch_state.cancel_requested.load(Ordering::SeqCst),
                |_| {
                    crate::catalog::save_offline_song_blocking(
                        &app_handle,
                        track.id.clone(),
                        (!track.title.trim().is_empty()).then_some(track.title.clone()),
                        (!track.artist.trim().is_empty()).then_some(track.artist.clone()),
                        (!track.album.trim().is_empty()).then_some(track.album.clone()),
                        (!track.artwork.trim().is_empty()).then_some(track.artwork.clone()),
                        track.lrc.clone(),
                    )
                },
            );
            match res {
                Ok(_) => {
                    progress.done += 1;
                    if already_saved {
                        progress.skipped += 1;
                    }
                }
                Err(_) => {
                    progress.failed += 1;
                    progress.failed_ids.push(track.id);
                }
            }
            batch_state.update_and_emit(&app_handle, &progress);
        }

        progress.active = false;
        progress.current_id.clear();
        progress.current_title.clear();
        batch_state.active.store(false, Ordering::SeqCst);
        batch_state.cancel_requested.store(false, Ordering::SeqCst);
        batch_state.update_and_emit(&app_handle, &progress);
        Ok(progress)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cancel_offline_batch(state: State<'_, OfflineBatchState>) -> Result<bool, String> {
    let was_active = state.active.load(Ordering::SeqCst);
    if was_active {
        state.cancel_requested.store(true, Ordering::SeqCst);
    }
    Ok(was_active)
}

#[tauri::command]
pub async fn offline_batch_status(
    state: State<'_, OfflineBatchState>,
) -> Result<OfflineBatchProgress, String> {
    Ok(state.current_progress())
}

#[tauri::command]
pub async fn backfill_offline_assets(app: AppHandle) -> Result<usize, String> {
    if crate::desktop_settings::is_offline_mode(&app) {
        return Err("离线模式下无法补全封面与歌词".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let dir = offline_dir(&app)?;
        if !dir.is_dir() {
            return Ok(0);
        }
        let mut updated = 0usize;
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !valid_id(stem) {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(mut meta) = serde_json::from_str::<OfflineSongMeta>(&raw) else {
                    continue;
                };
                let mut changed = false;
                if existing_offline_cover(&app, stem).is_none() && !meta.artwork.trim().is_empty() {
                    if let Some(cover_path) =
                        download_and_save_offline_cover(&app, stem, &meta.artwork)
                    {
                        meta.local_cover_path = cover_path.to_string_lossy().into_owned();
                        meta.has_local_cover = true;
                        changed = true;
                    }
                }
                let has_disk_lyrics = !crate::lyrics::load_disk_versions(&app, stem).is_empty();
                let has_lrc_file = path.with_extension("lrc").is_file();
                if !has_disk_lyrics && !has_lrc_file && !meta.title.trim().is_empty() {
                    let song = crate::catalog::Song {
                        id: stem.to_owned(),
                        title: meta.title.clone(),
                        detail: meta.artist.clone(),
                        cover: meta.artwork.clone(),
                    };
                    if crate::lyrics::prefetch_and_cache_lyrics_blocking(&app, &song) {
                        meta.has_lrc = true;
                        changed = true;
                    }
                }
                if changed {
                    if let Ok(bytes) = serde_json::to_vec_pretty(&meta) {
                        let _ = crate::resume::write(&path, &bytes);
                    }
                    updated += 1;
                }
            }
        }
        Ok(updated)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn snapshot_roundtrip_and_patch_merge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SNAPSHOT_FILE);

        let mut snap = load_snapshot_from_path(&path);
        assert!(snap.playlists.is_empty());

        apply_patch(
            &mut snap,
            OfflineLibrarySnapshotPatch {
                playlists: Some(vec![json!({"id": "VLLM", "title": "Liked Music"})]),
                playlist_tracks: Some(HashMap::from([(
                    "VLLM".to_string(),
                    vec![json!({"id": "dQw4w9WgXcQ", "title": "Track 1"})],
                )])),
                ..Default::default()
            },
        );
        save_snapshot_to_path(&path, &snap).unwrap();

        let mut loaded = load_snapshot_from_path(&path);
        assert_eq!(loaded.playlists.len(), 1);
        assert_eq!(loaded.playlist_tracks["VLLM"].len(), 1);
        assert!(loaded.updated_at > 0);

        // Patching recents must preserve existing playlists & playlist_tracks
        apply_patch(
            &mut loaded,
            OfflineLibrarySnapshotPatch {
                recents: Some(vec![json!({"id": "wR5qHgv-Of4", "title": "Recent 1"})]),
                playlist_tracks: Some(HashMap::from([(
                    "VLPL123".to_string(),
                    vec![json!({"id": "wR5qHgv-Of4", "title": "Track 2"})],
                )])),
                ..Default::default()
            },
        );
        save_snapshot_to_path(&path, &loaded).unwrap();

        let reloaded = load_snapshot_from_path(&path);
        assert_eq!(reloaded.playlists.len(), 1);
        assert_eq!(reloaded.playlist_tracks.len(), 2);
        assert_eq!(reloaded.recents.len(), 1);
    }

    #[test]
    fn dedupes_and_validates_batch_tracks() {
        let input = vec![
            OfflineDownloadTrack {
                id: "wR5qHgv-Of4".into(),
                title: "A".into(),
                artist: String::new(),
                album: String::new(),
                artwork: String::new(),
                lrc: None,
            },
            OfflineDownloadTrack {
                id: "wR5qHgv-Of4".into(),
                title: "A duplicate".into(),
                artist: String::new(),
                album: String::new(),
                artwork: String::new(),
                lrc: None,
            },
            OfflineDownloadTrack {
                id: "bad?id!".into(),
                title: "Invalid".into(),
                artist: String::new(),
                album: String::new(),
                artwork: String::new(),
                lrc: None,
            },
            OfflineDownloadTrack {
                id: "dQw4w9WgXcQ".into(),
                title: "B".into(),
                artist: String::new(),
                album: String::new(),
                artwork: String::new(),
                lrc: None,
            },
        ];
        let out = dedupe_download_tracks(input);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].id, "wR5qHgv-Of4");
        assert_eq!(out[1].id, "dQw4w9WgXcQ");
    }

    #[test]
    fn retries_transient_errors_and_respects_cancel() {
        let mut attempts = 0usize;
        let ok = retry_transient_with_cancel(
            2,
            &[0, 0],
            || false,
            |_| {
                attempts += 1;
                if attempts < 3 {
                    Err("timeout".into())
                } else {
                    Ok("saved")
                }
            },
        );
        assert_eq!(ok.unwrap(), "saved");
        assert_eq!(attempts, 3);

        let mut fail_attempts = 0usize;
        let err = retry_transient_with_cancel(
            2,
            &[0, 0],
            || false,
            |_| {
                fail_attempts += 1;
                Err::<(), String>("network down".into())
            },
        );
        assert!(err.is_err());
        assert_eq!(fail_attempts, 3);

        let cancelled = AtomicBool::new(false);
        let mut cancel_attempts = 0usize;
        let cancelled_res = retry_transient_with_cancel(
            2,
            &[0, 0],
            || cancelled.load(Ordering::SeqCst),
            |_| {
                cancel_attempts += 1;
                cancelled.store(true, Ordering::SeqCst);
                Err::<(), String>("timeout".into())
            },
        );
        assert!(cancelled_res.is_err());
        assert_eq!(cancel_attempts, 1);
    }

    #[test]
    fn clears_account_scoped_snapshot_preserving_local_favorites_and_offline_files() {
        let dir = tempfile::tempdir().unwrap();
        let snap_path = dir.path().join(SNAPSHOT_FILE);
        let offline_audio = dir.path().join("offline").join("wR5qHgv-Of4.m4a");
        fs::create_dir_all(offline_audio.parent().unwrap()).unwrap();
        fs::write(&offline_audio, b"fake-m4a-data").unwrap();

        let mut snap = OfflineLibrarySnapshot::default();
        apply_patch(
            &mut snap,
            OfflineLibrarySnapshotPatch {
                playlists: Some(vec![json!({"id": "VLLM", "title": "Liked"})]),
                playlist_tracks: Some(HashMap::from([(
                    "VLLM".to_string(),
                    vec![json!({"id": "wR5qHgv-Of4"})],
                )])),
                home_shelves: Some(vec![json!({"title": "Home"})]),
                recents: Some(vec![json!({"id": "wR5qHgv-Of4"})]),
                favorites: Some(vec![json!({"id": "local-fav-1", "title": "My Local Fav"})]),
                collections: Some(HashMap::from([("VLLM".to_string(), json!({"cover": "x"}))])),
            },
        );
        save_snapshot_to_path(&snap_path, &snap).unwrap();

        let mut loaded = load_snapshot_from_path(&snap_path);
        clear_account_scoped_fields(&mut loaded);
        save_snapshot_to_path(&snap_path, &loaded).unwrap();

        let after = load_snapshot_from_path(&snap_path);
        assert!(after.playlists.is_empty());
        assert!(after.playlist_tracks.is_empty());
        assert!(after.home_shelves.is_empty());
        assert!(after.recents.is_empty());
        assert!(after.collections.is_empty());
        assert_eq!(after.favorites.len(), 1);
        assert_eq!(after.favorites[0]["id"], "local-fav-1");
        assert!(offline_audio.is_file());
    }
}
