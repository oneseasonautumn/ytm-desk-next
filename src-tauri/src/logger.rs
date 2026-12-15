use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};

const MAX_BYTES: u64 = 512 * 1024;
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn logs_dir(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("logs"))
}

fn timestamp_iso_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn scrub(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|key, _| {
                let key = key.to_ascii_lowercase().replace(['_', '-'], "");
                !["token","apikey","cookie","authorization","password","secret","credential",
                  "bearer","sessionid","headers","signature","privatekey","accesskey"]
                    .iter().any(|word| key.contains(word))
                    && !matches!(key.as_str(), "key" | "lyrics" | "text" | "title" | "url" |
                        "artist" | "translation" | "romanization" | "lines" | "path" | "body" | "email")
            });
            for item in fields.values_mut() { scrub(item); }
        }
        Value::Array(items) => items.iter_mut().for_each(scrub),
        Value::String(text) => {
            let lower = text.to_ascii_lowercase();
            if ["https://", "http://", "bearer ", "authorization", "cookie", "token=", "api_key",
                "apikey", "api-key", "key=", "aiza", "sk-", "password", "secret=", "users\\"]
                .iter().any(|pattern| lower.contains(pattern)) {
                *text = "[redacted]".into();
            } else if text.len() > 512 { *text = text.chars().take(256).collect(); }
        }
        _ => {}
    }
}

pub(crate) fn log_event(app: &AppHandle, event: &str, details: Value) {
    let Some(dir) = logs_dir(app) else {
        return;
    };
    let _guard = LOG_LOCK.lock().ok();
    let _ = fs::create_dir_all(&dir);
    let active = dir.join("ytm-desk.log");
    if let Ok(meta) = fs::metadata(&active) {
        if meta.len() >= MAX_BYTES {
            let p2 = dir.join("ytm-desk.log.2");
            let p1 = dir.join("ytm-desk.log.1");
            let _ = fs::remove_file(&p2);
            if p1.exists() {
                let _ = fs::rename(&p1, &p2);
            }
            let _ = fs::rename(&active, &p1);
        }
    }
    let mut entry = json!({
        "at": timestamp_iso_secs(),
        "event": event,
    });
    let mut clean = details;
    scrub(&mut clean);
    if let (Some(dst), Value::Object(mut src)) = (entry.as_object_mut(), clean) {
        src.remove("at");
        src.remove("event");
        dst.extend(src);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&active) {
        let _ = writeln!(file, "{entry}");
    }
}

#[test]
fn sanitizes_nested_and_legacy_diagnostics() {
    let mut value = json!({"items":[{"api_key":"test","AccessToken":"test","cookie":"a","ms":32}],
        "error":"https://example.com/?q=test","details":"Bearer test","http":403});
    scrub(&mut value);
    assert_eq!(value, json!({"items":[{"ms":32}],"error":"[redacted]","details":"[redacted]","http":403}));
}

#[tauri::command]
pub fn open_logs_folder(app: AppHandle) -> Result<(), String> {
    let dir = logs_dir(&app).ok_or("无法定位日志目录")?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    open::that(dir).map_err(|e| format!("无法打开日志目录：{e}"))
}

#[tauri::command]
pub fn read_recent_logs(app: AppHandle) -> Result<String, String> {
    let dir = logs_dir(&app).ok_or("无法定位日志目录")?;
    let mut lines = Vec::new();
    for name in ["ytm-desk.log.1", "ytm-desk.log"] {
        let path = dir.join(name);
        if let Ok(content) = fs::read_to_string(path) {
            for line in content.lines() {
                if let Ok(mut entry) = serde_json::from_str::<Value>(line) {
                    scrub(&mut entry);
                    lines.push(entry.to_string());
                }
            }
        }
    }
    let start = lines.len().saturating_sub(150);
    Ok(lines[start..].join("\n"))
}
