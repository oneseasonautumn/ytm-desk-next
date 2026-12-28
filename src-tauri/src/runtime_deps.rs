use serde::Serialize;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const FALLBACK_NODE_VERSION: &str = "v22.14.0";

fn node_install_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn vc_install_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub vc_redist_x64: bool,
    pub node_available: bool,
    pub node_path: Option<String>,
    pub libmpv_available: bool,
    pub yt_dlp_available: bool,
}

pub fn has_vc_redist_x64() -> bool {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for sub in [
        r"SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64",
        r"SOFTWARE\WOW6432Node\Microsoft\VisualStudio\14.0\VC\Runtimes\x64",
    ] {
        if let Ok(key) = hklm.open_subkey(sub) {
            let installed: u32 = key.get_value("Installed").unwrap_or(0);
            if installed == 1 {
                return true;
            }
        }
    }

    if let Ok(windir) = std::env::var("WINDIR") {
        let sys32 = PathBuf::from(windir).join("System32");
        if sys32.join("vcruntime140.dll").is_file() && sys32.join("vcruntime140_1.dll").is_file() {
            return true;
        }
    }
    false
}

fn portable_node_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_local_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("runtime")
        .join("node.exe")
}

pub fn resolve_node_exe(app: &AppHandle) -> Option<PathBuf> {
    if let Ok(res_dir) = app.path().resource_dir() {
        let p = res_dir.join("tools").join("node.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("tools").join("node.exe");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let portable = portable_node_path(app);
    if portable.is_file() {
        return Some(portable);
    }

    let mut standard_paths = vec![
        PathBuf::from(r"C:\Program Files\nodejs\node.exe"),
        PathBuf::from(r"C:\Program Files (x86)\nodejs\node.exe"),
    ];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        standard_paths.push(PathBuf::from(local).join("Programs").join("nodejs").join("node.exe"));
    }
    for cand in standard_paths {
        if cand.is_file() {
            return Some(cand);
        }
    }

    if let Ok(out) = Command::new("where.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("node.exe")
        .output()
    {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for line in stdout.lines() {
                let p = PathBuf::from(line.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn build_http_agent() -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .timeout_connect(Some(Duration::from_secs(20)));
    if let Some(proxy_url) = crate::settings_tools::current_proxy() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) {
            builder = builder.proxy(Some(proxy));
        }
    }
    builder.build().into()
}

fn fetch_latest_node_lts(agent: &ureq::Agent) -> String {
    let resp = match agent.get("https://nodejs.org/dist/index.json").call() {
        Ok(r) => r,
        Err(_) => return FALLBACK_NODE_VERSION.to_owned(),
    };
    let text = match resp.into_body().read_to_string() {
        Ok(s) => s,
        Err(_) => return FALLBACK_NODE_VERSION.to_owned(),
    };
    let list: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return FALLBACK_NODE_VERSION.to_owned(),
    };
    if let Some(arr) = list.as_array() {
        for item in arr {
            let is_lts = item
                .get("lts")
                .map(|v| v.is_string() || v.as_bool() == Some(true))
                .unwrap_or(false);
            if !is_lts {
                continue;
            }
            let has_win_x64 = item
                .get("files")
                .and_then(|f| f.as_array())
                .map(|fs| fs.iter().any(|x| x.as_str() == Some("win-x64-zip")))
                .unwrap_or(false);
            if has_win_x64 {
                if let Some(ver) = item.get("version").and_then(|v| v.as_str()) {
                    if ver.starts_with('v') {
                        return ver.to_owned();
                    }
                }
            }
        }
    }
    FALLBACK_NODE_VERSION.to_owned()
}

fn download_to_file(agent: &ureq::Agent, url: &str, dest: &Path) -> Result<(), String> {
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("下载失败 ({url}): {e}"))?;
    let mut reader = resp.into_body().into_reader();
    let mut file = std::fs::File::create(dest).map_err(|e| format!("无法创建临时文件: {e}"))?;
    std::io::copy(&mut reader, &mut file).map_err(|e| format!("写入下载文件失败: {e}"))?;
    file.flush().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn ensure_node_exe(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(found) = resolve_node_exe(app) {
        return Ok(found);
    }

    let _guard = node_install_lock().lock().map_err(|e| e.to_string())?;
    if let Some(found) = resolve_node_exe(app) {
        return Ok(found);
    }

    let target = portable_node_path(app);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建运行库目录: {e}"))?;
    }

    crate::logger::log_event(
        app,
        "runtime.node.install_start",
        serde_json::json!({ "target": target.to_string_lossy() }),
    );

    let agent = build_http_agent();
    let version = fetch_latest_node_lts(&agent);
    let zip_name = format!("node-{version}-win-x64.zip");
    let url = format!("https://nodejs.org/dist/{version}/{zip_name}");

    let tmp_dir = tempfile::tempdir().map_err(|e| format!("无法创建临时目录: {e}"))?;
    let zip_path = tmp_dir.path().join(&zip_name);
    download_to_file(&agent, &url, &zip_path)?;

    let inner_node = format!("node-{version}-win-x64/node.exe");
    let extract_dir = tmp_dir.path().join("out");
    std::fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;

    // Try built-in Windows tar.exe first (fast, extracts only node.exe), fallback to PowerShell Expand-Archive
    let tar_ok = Command::new("tar.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-xf",
            &zip_path.to_string_lossy(),
            "-C",
            &extract_dir.to_string_lossy(),
            &inner_node,
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let extracted = extract_dir.join(format!("node-{version}-win-x64")).join("node.exe");
    if !tar_ok || !extracted.is_file() {
        let ps_cmd = format!(
            "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
            zip_path.to_string_lossy().replace('\'', "''"),
            extract_dir.to_string_lossy().replace('\'', "''"),
        );
        let ps_ok = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_cmd])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ps_ok || !extracted.is_file() {
            return Err("自动解压 Node.js 运行库失败，请手动安装 Node.js。".into());
        }
    }

    let tmp_target = target.with_extension("exe.tmp");
    std::fs::copy(&extracted, &tmp_target).map_err(|e| format!("复制 Node.js 运行库失败: {e}"))?;
    let _ = std::fs::remove_file(&target);
    std::fs::rename(&tmp_target, &target).map_err(|e| format!("保存 Node.js 运行库失败: {e}"))?;

    crate::logger::log_event(
        app,
        "runtime.node.install_done",
        serde_json::json!({ "version": version, "path": target.to_string_lossy() }),
    );
    Ok(target)
}

pub fn ensure_vc_redist_if_missing(app: &AppHandle) {
    if has_vc_redist_x64() {
        return;
    }
    let Ok(_guard) = vc_install_lock().try_lock() else {
        return;
    };
    if has_vc_redist_x64() {
        return;
    }

    crate::logger::log_event(app, "runtime.vcredist.install_start", serde_json::json!({}));
    let agent = build_http_agent();
    let installer = std::env::temp_dir().join("ytm-vc_redist.x64.exe");
    if download_to_file(&agent, "https://aka.ms/vs/17/release/vc_redist.x64.exe", &installer).is_ok() {
        let status = Command::new(&installer)
            .args(["/install", "/passive", "/norestart"])
            .status();
        let ok = status.map(|s| s.success()).unwrap_or(false);
        let _ = std::fs::remove_file(&installer);
        crate::logger::log_event(
            app,
            "runtime.vcredist.install_done",
            serde_json::json!({ "ok": ok }),
        );
    }
}

fn tool_exists(app: &AppHandle, rel: &str) -> bool {
    if let Ok(res) = app.path().resource_dir() {
        if res.join(rel).is_file() {
            return true;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join(rel).is_file() {
                return true;
            }
        }
    }
    false
}

pub fn inspect(app: &AppHandle) -> RuntimeStatus {
    let node = resolve_node_exe(app);
    RuntimeStatus {
        vc_redist_x64: has_vc_redist_x64(),
        node_available: node.is_some(),
        node_path: node.map(|p| p.to_string_lossy().into_owned()),
        libmpv_available: tool_exists(app, r"tools\libmpv-2.dll"),
        yt_dlp_available: tool_exists(app, r"tools\yt-dlp.exe"),
    }
}

pub fn warm_async(app: AppHandle) {
    std::thread::spawn(move || {
        let initial = inspect(&app);
        crate::logger::log_event(
            &app,
            "runtime.check",
            serde_json::json!({
                "vcRedistX64": initial.vc_redist_x64,
                "nodeAvailable": initial.node_available,
                "libmpvAvailable": initial.libmpv_available,
                "ytDlpAvailable": initial.yt_dlp_available,
            }),
        );
        if !initial.vc_redist_x64 {
            ensure_vc_redist_if_missing(&app);
        }
        if !initial.node_available {
            let _ = ensure_node_exe(&app);
        }
    });
}

#[tauri::command]
pub async fn check_runtime_dependencies(
    app: AppHandle,
    auto_install: Option<bool>,
) -> Result<RuntimeStatus, String> {
    let install = auto_install.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        if install {
            if !has_vc_redist_x64() {
                ensure_vc_redist_if_missing(&app);
            }
            if resolve_node_exe(&app).is_none() {
                let _ = ensure_node_exe(&app);
            }
        }
        Ok(inspect(&app))
    })
    .await
    .map_err(|e| e.to_string())?
}
