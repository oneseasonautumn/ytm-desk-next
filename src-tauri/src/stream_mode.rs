use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const MODES: [&str; 4] = ["auto", "high", "balanced", "data"];
static MODE: AtomicU8 = AtomicU8::new(0);
static NETWORK: Mutex<(u8, Option<Instant>)> = Mutex::new((0,None));

pub(crate) fn init(app: &AppHandle) {
    if let Ok(base) = app.path().app_local_data_dir() {
        if let Ok(s) = std::fs::read_to_string(base.join("stream-mode.txt")) {
            if let Some(index) = MODES.iter().position(|m| *m == s.trim()) {
                MODE.store(index as u8, Ordering::Release);
            }
        }
    }
}

#[tauri::command]
pub fn stream_mode() -> &'static str {
    MODES[MODE.load(Ordering::Acquire) as usize]
}

#[tauri::command]
pub async fn set_stream_mode(app: AppHandle, mode: String) -> Result<(), String> {
    let index = MODES.iter().position(|m| *m == mode).ok_or("无效音质")?;
    let path = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("stream-mode.txt");
    crate::resume::write(&path,mode.as_bytes()).map_err(|e|e.to_string())?;
    MODE.store(index as u8, Ordering::Release);
    app.state::<crate::catalog::OnlineCache>().reset_stream_links();
    crate::audio_source::forget_quality();
    app.state::<crate::playback::Playback>().post(crate::playback::Command::ResetLookahead);
    Ok(())
}

pub(crate) fn observe(slow: bool) {
    if let Ok(mut network) = NETWORK.lock() {
        network.0 = if slow { network.0.saturating_add(1) } else { 0 };
        if network.0 >= 2 {
            network.1 = Some(Instant::now() + Duration::from_secs(90));
            network.0 = 0;
        }
    }
}

pub(crate) fn limit() -> u64 {
    match stream_mode() {
        "data" => 80_000,
        "balanced" => 160_000,
        "auto" if NETWORK.lock().is_ok_and(|s|s.1.is_some_and(|d| d > Instant::now())) => 160_000,
        _ => u64::MAX
    }
}

// Prefer the highest rate within budget. Fall back to the lowest excess before unknown formats.
pub(crate) fn score(bitrate: u64, ceiling: u64) -> (u8,u64) {
    match bitrate {
        0 => (0,0),
        b if b <= ceiling => (2,b),
        b => (1,u64::MAX - b)
    }
}

#[test]
fn quality_budget_orders_fallbacks() {
    let rates = [0,256000,128000,64000];
    let pick = |cap| rates.into_iter().max_by_key(|&b| score(b,cap)).unwrap();
    assert_eq!(pick(u64::MAX),256000);
    assert_eq!(pick(160000),128000);
    assert_eq!(pick(80000),64000);
    assert_eq!(pick(32000),64000);
}
