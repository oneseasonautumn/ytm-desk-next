use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::RwLock,
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

static PROXY_URL: RwLock<Option<String>> = RwLock::new(None);

fn data_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map_err(|_| "无法定位应用数据目录".into())
}

fn config_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map_err(|_| "无法定位应用配置目录".into())
}

pub(crate) fn current_proxy() -> Option<String> {
    PROXY_URL.read().ok().and_then(|g| g.clone())
}

pub(crate) fn validate_proxy(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| "代理地址格式无效，请使用 http://host:port".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https" | "socks5" | "socks5h")
        || parsed.host_str().is_none_or(str::is_empty)
    {
        return Err("代理地址仅支持 http://、https:// 或 socks5:// 协议并需包含主机地址。".into());
    }
    Ok(Some(trimmed.to_owned()))
}

pub(crate) fn load_proxy(app: &AppHandle) {
    let saved = config_path(app)
        .ok()
        .and_then(|dir| fs::read_to_string(dir.join("http-proxy")).ok())
        .and_then(|raw| validate_proxy(&raw).ok().flatten());
    if let Ok(mut guard) = PROXY_URL.write() {
        *guard = saved;
    }
}

#[tauri::command]
pub(crate) async fn proxy_config(
    app: AppHandle,
    proxy: Option<String>,
) -> Result<String, String> {
    if let Some(raw) = proxy {
        let valid = validate_proxy(&raw)?;
        let path = config_path(&app)?.join("http-proxy");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        match &valid {
            Some(url) => crate::resume::write(&path, url.as_bytes()).map_err(|e| e.to_string())?,
            None => {
                let _ = fs::remove_file(&path);
            }
        }
        if let Ok(mut guard) = PROXY_URL.write() {
            *guard = valid;
        }
        app.state::<crate::catalog::OnlineCache>().refresh_agent();
    }
    Ok(current_proxy().unwrap_or_default())
}

#[derive(Serialize)]
pub(crate) struct Storage {
    tracks: usize,
    bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StorageBreakdown {
    offline_tracks: usize,
    offline_bytes: u64,
    library_bytes: u64,
    audio_cache_bytes: u64,
    web_cache_bytes: u64,
    other_bytes: u64,
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                total = total.saturating_add(dir_size(&p));
            }
        }
    }
    total
}

fn compute_breakdown(app: &AppHandle) -> Result<StorageBreakdown, String> {
    let local_dir = data_path(app)?;
    let cfg_dir = config_path(app)?;

    let mut offline_tracks = 0usize;
    let mut offline_bytes = 0u64;
    if let Ok(files) = fs::read_dir(local_dir.join("offline")) {
        for entry in files.flatten() {
            let path = entry.path();
            let managed_audio = path.extension().is_some_and(|v| v == "m4a")
                && path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .is_some_and(crate::catalog::valid_id);
            if managed_audio
                && let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                offline_tracks += 1;
                offline_bytes = offline_bytes.saturating_add(meta.len());
            }
        }
    }

    let audio_cache_bytes = app.state::<crate::catalog::OnlineCache>().audio_cache_bytes();
    let web_cache_bytes = dir_size(&local_dir.join("EBWebView"));

    let mut library_bytes = offline_bytes.saturating_add(dir_size(&cfg_dir));
    let mut other_bytes = 0u64;
    if let Ok(entries) = fs::read_dir(&local_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str == "offline" || name_str == "EBWebView" || name_str == "stream-cache.bin" {
                continue;
            }
            let p = entry.path();
            let bytes = if p.is_dir() {
                dir_size(&p)
            } else {
                entry.metadata().ok().map_or(0, |m| m.len())
            };
            if matches!(
                name_str.as_ref(),
                "playback-state" | "queue-preferences" | "global-hotkeys" | "local-music"
            ) {
                library_bytes = library_bytes.saturating_add(bytes);
            } else {
                other_bytes = other_bytes.saturating_add(bytes);
            }
        }
    }

    Ok(StorageBreakdown {
        offline_tracks,
        offline_bytes,
        library_bytes,
        audio_cache_bytes,
        web_cache_bytes,
        other_bytes,
    })
}

#[tauri::command]
pub(crate) async fn storage_breakdown(app: AppHandle) -> Result<StorageBreakdown, String> {
    tauri::async_runtime::spawn_blocking(move || compute_breakdown(&app))
        .await
        .map_err(|_| "统计储存空间失败".to_owned())?
}

#[tauri::command]
pub(crate) async fn clear_audio_cache(app: AppHandle) -> Result<StorageBreakdown, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<crate::catalog::OnlineCache>().clear_audio_cache();
        crate::potoken::clear_session(&app);
        compute_breakdown(&app)
    })
    .await
    .map_err(|_| "清除音频缓存失败".to_owned())?
}

#[tauri::command]
pub(crate) async fn clear_web_cache(app: AppHandle) -> Result<StorageBreakdown, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let web_dir = data_path(&app)?.join("EBWebView").join("Default");
        for sub in ["Cache", "Code Cache", "GPUCache"] {
            let target = web_dir.join(sub);
            if target.is_dir() {
                let _ = fs::remove_dir_all(target);
            }
        }
        compute_breakdown(&app)
    })
    .await
    .map_err(|_| "清除网页缓存失败".to_owned())?
}

#[tauri::command]
pub(crate) async fn storage_overview(app: AppHandle) -> Result<Storage, String> {
    let breakdown = tauri::async_runtime::spawn_blocking(move || compute_breakdown(&app))
        .await
        .map_err(|_| "读取离线存储信息失败".to_owned())??;
    Ok(Storage {
        tracks: breakdown.offline_tracks,
        bytes: breakdown.offline_bytes,
    })
}

#[tauri::command]
pub(crate) fn open_offline_folder(app: AppHandle) -> Result<(), String> {
    let folder = data_path(&app)?.join("offline");
    fs::create_dir_all(&folder).map_err(|_| "无法创建离线音乐目录")?;
    open::that(folder).map_err(|_| "无法打开离线音乐目录".into())
}

#[tauri::command]
pub(crate) fn open_lyrics_editor() -> Result<(), String> {
    open::that("https://limusic.app/lyrics/").map_err(|_| "无法打开歌词编辑器".into())
}

#[tauri::command]
pub(crate) async fn export_lrc(app: AppHandle, content: String) -> Result<bool, String> {
    if content.is_empty() || content.len() > 1024 * 1024 {
        return Err("歌词为空或文件过大".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut picker = app
            .dialog()
            .file()
            .add_filter("LRC", &["lrc"])
            .set_file_name("lyrics.lrc");
        if let Some(window) = app.get_webview_window("main") {
            picker = picker.set_parent(&window);
        }
        let Some(path) = picker.blocking_save_file() else {
            return Ok(false);
        };
        let path = path.into_path().map_err(|_| "无法读取所选文件路径")?;
        crate::resume::write(&path, content.as_bytes()).map_err(|_| "无法保存歌词文件")?;
        Ok(true)
    })
    .await
    .map_err(|_| "歌词导出已停止")?
}

#[tauri::command]
pub(crate) async fn save_diagnostics_report(
    app: AppHandle,
    content: String,
    filename: Option<String>,
) -> Result<bool, String> {
    if content.is_empty() || content.len() > 2 * 1024 * 1024 {
        return Err("诊断报告内容无效".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let name = filename
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("ytm-desk-next-diagnostics.txt");
        let mut picker = app
            .dialog()
            .file()
            .add_filter("Text", &["txt"])
            .set_file_name(name);
        if let Some(window) = app.get_webview_window("main") {
            picker = picker.set_parent(&window);
        }
        let Some(path) = picker.blocking_save_file() else {
            return Ok(false);
        };
        let path = path.into_path().map_err(|_| "无法读取所选文件路径")?;
        crate::resume::write(&path, content.as_bytes()).map_err(|_| "无法保存诊断报告")?;
        Ok(true)
    })
    .await
    .map_err(|_| "诊断导出已停止")?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub is_prerelease: bool,
    pub release_url: String,
    pub download_url: String,
    pub notes: String,
}

fn parse_release_update(
    val: &serde_json::Value,
    current: &str,
) -> Option<UpdateCheckResult> {
    let tag = val["tag_name"]
        .as_str()?
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    if tag.is_empty() {
        return None;
    }
    let is_prerelease = val["prerelease"].as_bool().unwrap_or(false);
    semver::Version::parse(&tag).ok()?;
    let url = format!("https://github.com/zuucha-gg/ytm-desk-next/releases/tag/{}", val["tag_name"].as_str()?);
    let download_url = val["assets"].as_array()
        .and_then(|assets| crate::update_verify::signed_asset(assets, &tag))
        .unwrap_or_default().to_owned();
    let notes = val["body"].as_str().unwrap_or("").chars().take(1000).collect();
    let has_update = crate::update_verify::newer(&tag, current);
    Some(UpdateCheckResult {
        current_version: current.to_owned(),
        latest_version: tag,
        has_update,
        is_prerelease,
        release_url: url,
        download_url,
        notes,
    })
}

#[tauri::command]
pub async fn check_app_update(
    app: AppHandle,
    include_prerelease: Option<bool>,
) -> Result<UpdateCheckResult, String> {
    let current = app.package_info().version.to_string();
    let include_pre = include_prerelease.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        let mut agent_builder =
            ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(10)));
        if let Some(proxy_url) = current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                agent_builder = agent_builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = agent_builder.build().into();
        if let Ok(mut r) = agent
            .get("https://api.github.com/repos/zuucha-gg/ytm-desk-next/releases?per_page=15")
            .header("User-Agent", "YTM-Desk-Next")
            .header("Accept", "application/vnd.github+json")
            .call()
        {
            if r.status().is_success() {
                if let Ok(arr) = r.body_mut().read_json::<Vec<serde_json::Value>>() {
                    let eligible: Vec<&serde_json::Value> = arr
                        .iter()
                        .filter(|v| {
                            !v["draft"].as_bool().unwrap_or(false)
                                && (include_pre || !v["prerelease"].as_bool().unwrap_or(false))
                        })
                        .collect();
                    // 1. Prefer any strictly higher SemVer release from /releases
                    for rel in &eligible {
                        if let Some(parsed) = parse_release_update(rel, &current) {
                            if parsed.has_update {
                                return Ok(parsed);
                            }
                        }
                    }
                    // 2. Fallback to /releases/latest in case GitHub /releases list index lags behind
                    if let Ok(mut lr) = agent
                        .get("https://api.github.com/repos/zuucha-gg/ytm-desk-next/releases/latest")
                        .header("User-Agent", "YTM-Desk-Next")
                        .header("Accept", "application/vnd.github+json")
                        .call()
                    {
                        if lr.status().is_success() {
                            if let Ok(val) = lr.body_mut().read_json::<serde_json::Value>() {
                                if let Some(parsed) = parse_release_update(&val, &current) {
                                    if parsed.has_update {
                                        return Ok(parsed);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(first) = eligible.first() {
                        if let Some(parsed) = parse_release_update(first, &current) {
                            return Ok(parsed);
                        }
                    }
                }
            }
        }
        if let Ok(mut r) = agent
            .get("https://api.github.com/repos/zuucha-gg/ytm-desk-next/releases/latest")
            .header("User-Agent", "YTM-Desk-Next")
            .header("Accept", "application/vnd.github+json")
            .call()
        {
            if r.status().is_success() {
                if let Ok(val) = r.body_mut().read_json::<serde_json::Value>() {
                    if let Some(parsed) = parse_release_update(&val, &current) {
                        return Ok(parsed);
                    }
                }
            }
        }
        Ok(UpdateCheckResult {
            current_version: current.clone(),
            latest_version: current,
            has_update: false,
            is_prerelease: false,
            release_url: String::new(),
            download_url: String::new(),
            notes: String::new(),
        })
    })
    .await
    .map_err(|_| "检查更新任务已停止".to_string())?
}

#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    url: String,
) -> Result<String, String> {
    static INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering;
    let trimmed = url.trim().to_string();
    let version = crate::update_verify::installer_version(&trimmed)
        .filter(|v| crate::update_verify::newer(v, env!("CARGO_PKG_VERSION")))
        .ok_or("更新来源或版本不受信任")?.to_owned();
    if INSTALLING.swap(true, Ordering::AcqRel) { return Err("更新正在进行中".into()); }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) { INSTALLING.store(false, Ordering::Release); }
    }
    let reset = Reset;
    let app_data_for_update = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("updates");
    let target_version = version.clone();
    let (dir, installer_path, hash) = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(300)));
        if let Some(proxy_url) = current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                builder = builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = builder.build().into();
        let mut signature = agent.get(format!("{trimmed}.sig")).header("User-Agent", "YTM-Desk-Next/1.1")
            .call().map_err(|_| "无法下载更新签名")?;
        let signature = signature.body_mut().with_config().limit(65).read_to_vec().map_err(|_| "更新签名无效")?;
        if signature.len() != 64 { return Err("更新签名无效".into()); }
        let mut resp = agent
            .get(&trimmed)
            .header("User-Agent", "YTM-Desk-Next/1.1")
            .call()
            .map_err(|e| format!("下载更新包失败: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("更新服务器返回 HTTP {}", resp.status()));
        }
        let base = app_data_for_update;
        std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
        let dir = tempfile::Builder::new().prefix("ytm-update-").tempdir_in(base).map_err(|e| e.to_string())?;
        let dest = dir.path().join("setup.exe");
        let file = std::fs::File::create_new(&dest).map_err(|e| e.to_string())?;
        let hash = crate::update_verify::verified_copy(resp.body_mut().as_reader(), file, &version, &signature)?;
        Ok::<_, String>((dir, dest, hash))
    }).await.map_err(|_| "下载更新任务异常中止".to_string())??;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let current_exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let pid = std::process::id();
        let script_path = dir.path().join("update.ps1");
        let ps_body = include_str!("../../platform/windows/Apply-Update.ps1");
        std::fs::write(&script_path, ps_body)
            .map_err(|e| format!("无法写入自动升级脚本: {e}"))?;
        let shell = PathBuf::from(std::env::var_os("SystemRoot").ok_or("无法定位 Windows")?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        std::process::Command::new(shell)
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
                &script_path.to_string_lossy(),
                "-OldPid",
                &pid.to_string(),
                "-Installer",
                &installer_path.to_string_lossy(),
                "-Digest",
                &hash,
                "-TargetVersion",
                &target_version,
                "-ExePath",
                &current_exe,
            ])
            .spawn()
            .map_err(|e| format!("无法启动静默更新进程: {e}"))?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::process::Command::new(&installer_path)
            .spawn()
            .map_err(|e| format!("无法启动安装程序: {e}"))?;
    }
    let _ = dir.keep();
    std::mem::forget(reset);
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(450));
        handle.exit(0);
    });
    Ok("正在后台静默升级，完成后将自动重启进入新版本…".into())
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoEqEntry {
    pub name: String,
    pub source: String,
    pub path: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoEqProfile {
    pub name: String,
    pub preamp: f64,
    pub gains: Vec<f64>,
}

static AUTOEQ_INDEX: std::sync::OnceLock<std::sync::Mutex<Vec<AutoEqEntry>>> =
    std::sync::OnceLock::new();

#[tauri::command]
pub async fn autoeq_search(query: String) -> Result<Vec<AutoEqEntry>, String> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Ok(vec![]);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let lock = AUTOEQ_INDEX.get_or_init(|| std::sync::Mutex::new(Vec::new()));
        let mut entries = lock.lock().map_err(|_| "AutoEQ 索引锁失败")?;
        if entries.is_empty() {
            let mut agent_builder = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(12)));
            if let Some(proxy_url) = current_proxy() {
                if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                    agent_builder = agent_builder.proxy(Some(proxy));
                }
            }
            let agent: ureq::Agent = agent_builder.build().into();
            let mut resp = agent
                .get("https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results/INDEX.md")
                .header("User-Agent", "YTM-Desk-Next")
                .call()
                .map_err(|_| "无法连接 GitHub AutoEQ 数据库")?;
            let text = resp
                .body_mut()
                .with_config()
                .limit(4_000_000)
                .read_to_string()
                .map_err(|_| "读取 AutoEQ 索引失败")?;
            for line in text.lines() {
                // Format: - [Model Name](./path/to/folder) by Source
                if let (Some(lb), Some(rb)) = (line.find('['), line.find("](")) {
                    let name = line[lb + 1..rb].trim();
                    let rest = &line[rb + 2..];
                    if let Some(rp) = rest.find(')') {
                        let rel = rest[..rp].trim().trim_start_matches("./");
                        let source = rest[rp + 1..]
                            .trim()
                            .trim_start_matches("by ")
                            .trim()
                            .to_owned();
                        if !name.is_empty() && !rel.is_empty() {
                            entries.push(AutoEqEntry {
                                name: name.to_owned(),
                                source,
                                path: rel.to_owned(),
                            });
                        }
                    }
                }
            }
        }
        let terms: Vec<&str> = q.split_whitespace().collect();
        let matched = entries
            .iter()
            .filter(|e| {
                let hay = format!("{} {}", e.name, e.source).to_ascii_lowercase();
                terms.iter().all(|t| hay.contains(t))
            })
            .take(25)
            .cloned()
            .collect();
        Ok(matched)
    })
    .await
    .map_err(|_| "AutoEQ 搜索已中断".to_string())?
}

#[tauri::command]
pub async fn autoeq_fetch(name: String, path: String) -> Result<AutoEqProfile, String> {
    let clean_path = path.trim().trim_start_matches("./").trim_start_matches('/').to_owned();
    if clean_path.is_empty() || clean_path.contains("..") {
        return Err("无效的 AutoEQ 路径".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut agent_builder = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(10)));
        if let Some(proxy_url) = current_proxy() {
            if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
                agent_builder = agent_builder.proxy(Some(proxy));
            }
        }
        let agent: ureq::Agent = agent_builder.build().into();
        let encoded_path: String = clean_path
            .split('/')
            .map(|seg| url::form_urlencoded::byte_serialize(seg.as_bytes()).collect::<String>())
            .collect::<Vec<_>>()
            .join("/");
        let folder_name = clean_path.rsplit('/').next().unwrap_or(&name);
        let file_name = format!("{folder_name} FixedBandEQ.txt");
        let encoded_file: String = url::form_urlencoded::byte_serialize(file_name.as_bytes()).collect();
        let url = format!(
            "https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results/{encoded_path}/{encoded_file}"
        );
        let mut resp = agent
            .get(&url)
            .header("User-Agent", "YTM-Desk-Next")
            .call()
            .map_err(|_| "未能下载该耳机的 FixedBandEQ 配置")?;
        let text = resp
            .body_mut()
            .with_config()
            .limit(200_000)
            .read_to_string()
            .map_err(|_| "读取 AutoEQ 曲线失败")?;
        let mut preamp = 0.0_f64;
        let mut gains = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("Preamp:") {
                if let Some(val) = rest.trim().split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) {
                    preamp = val.clamp(-12.0, 12.0);
                }
            } else if trimmed.starts_with("Filter ") {
                if let Some(g_pos) = trimmed.find("Gain ") {
                    let after = &trimmed[g_pos + 5..];
                    if let Some(val) = after.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) {
                        gains.push(val.clamp(-12.0, 12.0));
                    }
                }
            }
        }
        if gains.len() != 10 {
            return Err("该耳机配置缺少标准 10 段均衡参数".into());
        }
        Ok(AutoEqProfile {
            name,
            preamp,
            gains,
        })
    })
    .await
    .map_err(|_| "AutoEQ 加载已中断".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_proxy_urls() {
        assert_eq!(validate_proxy("").unwrap(), None);
        assert_eq!(
            validate_proxy("  http://127.0.0.1:7890 ").unwrap().as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert!(validate_proxy("socks5://127.0.0.1:1080").is_ok());
        assert!(validate_proxy("ftp://127.0.0.1:21").is_err());
        assert!(validate_proxy("not a url").is_err());
    }
}
