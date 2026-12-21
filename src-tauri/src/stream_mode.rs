use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU8, Ordering},
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const MODES: [&str; 4] = ["auto", "high", "balanced", "data"];
const SLOW_LATENCY_MS: u64 = 3_500;
const FAST_RECOVERY_MS: u64 = 1_500;
const POOR_COOLDOWN: Duration = Duration::from_secs(45);
pub(crate) const AUTO_POOR_LIMIT_BPS: u64 = 72_000;

static MODE: AtomicU8 = AtomicU8::new(0);
static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static HEALTH: Mutex<NetworkHealth> = Mutex::new(NetworkHealth::new());

#[derive(Debug)]
struct NetworkHealth {
    poor_until: Option<Instant>,
    slow_streak: u8,
    last_emitted: u8, // 0 = good, 1 = poor, 2 = offline
}

impl NetworkHealth {
    const fn new() -> Self {
        Self {
            poor_until: None,
            slow_streak: 0,
            last_emitted: 0,
        }
    }

    fn is_poor_at(&self, now: Instant) -> bool {
        self.poor_until.is_some_and(|until| until > now)
    }

    fn quality_at(&self, now: Instant, offline_mode: bool) -> &'static str {
        if offline_mode {
            "offline"
        } else if self.is_poor_at(now) {
            "poor"
        } else {
            "good"
        }
    }

    fn record_sample_at(&mut self, now: Instant, elapsed_ms: u64, succeeded: bool) {
        if !succeeded || elapsed_ms > SLOW_LATENCY_MS {
            self.poor_until = Some(now + POOR_COOLDOWN);
            self.slow_streak = 0;
        } else if elapsed_ms < FAST_RECOVERY_MS {
            self.poor_until = None;
            self.slow_streak = 0;
        } else {
            // Moderate latency (1500..=3500ms): two consecutive moderate samples degrade to poor.
            self.slow_streak = self.slow_streak.saturating_add(1);
            if self.slow_streak >= 2 {
                self.poor_until = Some(now + POOR_COOLDOWN);
                self.slow_streak = 0;
            }
        }
    }
}

fn quality_code(q: &str) -> u8 {
    match q {
        "poor" => 1,
        "offline" => 2,
        _ => 0,
    }
}

fn emit_if_changed(health: &mut NetworkHealth, offline_mode: bool) {
    let q = health.quality_at(Instant::now(), offline_mode);
    let code = quality_code(q);
    if health.last_emitted != code {
        health.last_emitted = code;
        if let Some(app) = APP_HANDLE.get() {
            let _ = app.emit("network-quality-changed", q);
        }
    }
}

fn current_offline_mode() -> bool {
    APP_HANDLE
        .get()
        .is_some_and(crate::desktop_settings::is_offline_mode)
}

pub(crate) fn init(app: &AppHandle) {
    let _ = APP_HANDLE.set(app.clone());
    if let Ok(base) = app.path().app_local_data_dir() {
        if let Ok(s) = std::fs::read_to_string(base.join("stream-mode.txt")) {
            if let Some(index) = MODES.iter().position(|m| *m == s.trim()) {
                MODE.store(index as u8, Ordering::Release);
            }
        }
    }
    if let Ok(mut health) = HEALTH.lock() {
        let offline = crate::desktop_settings::is_offline_mode(app);
        health.last_emitted = quality_code(health.quality_at(Instant::now(), offline));
    }
}

#[tauri::command]
pub fn stream_mode() -> &'static str {
    MODES[MODE.load(Ordering::Acquire) as usize]
}

#[tauri::command]
pub async fn set_stream_mode(app: AppHandle, mode: String) -> Result<(), String> {
    let index = MODES.iter().position(|m| *m == mode).ok_or("无效音质")?;
    let path = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("stream-mode.txt");
    crate::resume::write(&path, mode.as_bytes()).map_err(|e| e.to_string())?;
    MODE.store(index as u8, Ordering::Release);
    app.state::<crate::catalog::OnlineCache>().reset_stream_links();
    crate::audio_source::forget_quality();
    app.state::<crate::playback::Playback>()
        .post(crate::playback::Command::ResetLookahead);
    Ok(())
}

#[tauri::command]
pub fn network_quality(app: AppHandle) -> &'static str {
    let offline = crate::desktop_settings::is_offline_mode(&app);
    if let Ok(mut health) = HEALTH.lock() {
        let q = health.quality_at(Instant::now(), offline);
        let code = quality_code(q);
        if health.last_emitted != code {
            health.last_emitted = code;
            let _ = app.emit("network-quality-changed", q);
        }
        q
    } else if offline {
        "offline"
    } else {
        "good"
    }
}

pub(crate) fn notify_offline_mode_changed(offline_mode: bool) {
    if let Ok(mut health) = HEALTH.lock() {
        emit_if_changed(&mut health, offline_mode);
    }
}

pub(crate) fn record_sample(elapsed: Duration, succeeded: bool) {
    let offline = current_offline_mode();
    if offline {
        return;
    }
    if let Ok(mut health) = HEALTH.lock() {
        health.record_sample_at(Instant::now(), elapsed.as_millis() as u64, succeeded);
        emit_if_changed(&mut health, false);
    }
}

pub(crate) fn record_failure() {
    record_sample(Duration::from_secs(10), false);
}

pub(crate) fn is_poor_network() -> bool {
    HEALTH
        .lock()
        .is_ok_and(|health| health.is_poor_at(Instant::now()))
}

fn limit_for(mode: &str, poor_network: bool) -> u64 {
    match mode {
        "data" => 80_000,
        "balanced" => 160_000,
        "auto" if poor_network => AUTO_POOR_LIMIT_BPS,
        _ => u64::MAX,
    }
}

pub(crate) fn limit() -> u64 {
    limit_for(stream_mode(), is_poor_network())
}

// Prefer the highest rate within budget. Fall back to the lowest excess before unknown formats.
pub(crate) fn score(bitrate: u64, ceiling: u64) -> (u8, u64) {
    match bitrate {
        0 => (0, 0),
        b if b <= ceiling => (2, b),
        b => (1, u64::MAX - b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_budget_orders_fallbacks() {
        let rates = [0, 256000, 128000, 64000];
        let pick = |cap| rates.into_iter().max_by_key(|&b| score(b, cap)).unwrap();
        assert_eq!(pick(u64::MAX), 256000);
        assert_eq!(pick(160000), 128000);
        assert_eq!(pick(80000), 64000);
        assert_eq!(pick(32000), 64000);
    }

    #[test]
    fn network_health_degrades_recovers_and_expires() {
        let t0 = Instant::now();
        let mut health = NetworkHealth::new();
        assert_eq!(health.quality_at(t0, false), "good");
        assert_eq!(health.quality_at(t0, true), "offline");

        // Slow request (>3500ms) degrades to poor immediately.
        health.record_sample_at(t0, 4200, true);
        assert_eq!(health.quality_at(t0 + Duration::from_secs(1), false), "poor");
        assert_eq!(health.quality_at(t0 + Duration::from_secs(1), true), "offline");

        // Fast success (<1500ms) recovers immediately to good.
        health.record_sample_at(t0 + Duration::from_secs(2), 450, true);
        assert_eq!(health.quality_at(t0 + Duration::from_secs(2), false), "good");

        // Transient failure degrades to poor and expires after 45s cooldown.
        let t1 = t0 + Duration::from_secs(5);
        health.record_sample_at(t1, 100, false);
        assert_eq!(health.quality_at(t1 + Duration::from_secs(44), false), "poor");
        assert_eq!(health.quality_at(t1 + Duration::from_secs(46), false), "good");
    }

    #[test]
    fn auto_mode_steps_down_to_low_bitrate_when_poor() {
        assert_eq!(limit_for("auto", false), u64::MAX);
        assert_eq!(limit_for("auto", true), AUTO_POOR_LIMIT_BPS);
        assert_eq!(limit_for("high", true), u64::MAX);
        assert_eq!(limit_for("balanced", true), 160_000);
        assert_eq!(limit_for("data", false), 80_000);

        let rates = [256_000, 128_000, 64_000, 48_000];
        let picked = rates
            .into_iter()
            .max_by_key(|&b| score(b, limit_for("auto", true)))
            .unwrap();
        assert_eq!(picked, 64_000);
    }
}
