use serde::Serialize;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardBackendInfo {
    pub id: String,      // "openrgb" | "razer" | "steelseries"
    pub name: String,    // Display label
    pub connected: bool, // Actively controllable
    pub status: String,  // "ready" | "offline"
    pub devices: Vec<String>,
    pub detail: String,
    pub battery: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardRgbStatus {
    pub connected: bool,
    pub rhythm_capable: bool,
    pub summary: String,
    pub backends: Vec<KeyboardBackendInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyboardRgbApplyResult {
    pub hex: String,
    pub applied: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone)]
struct CachedAvail {
    at: Instant,
    openrgb: bool,
    razer: bool,
    steelseries: bool,
}

static KB_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static AVAIL_CACHE: OnceLock<Mutex<Option<CachedAvail>>> = OnceLock::new();

fn lock_kb() -> &'static Mutex<()> {
    KB_LOCK.get_or_init(|| Mutex::new(()))
}

fn avail_cache() -> &'static Mutex<Option<CachedAvail>> {
    AVAIL_CACHE.get_or_init(|| Mutex::new(None))
}

fn normalize_openrgb_addr(addr: Option<String>) -> String {
    let trimmed = addr.unwrap_or_default().trim().to_string();
    if trimmed.is_empty() {
        "127.0.0.1:6742".to_string()
    } else if !trimmed.contains(':') {
        format!("{trimmed}:6742")
    } else {
        trimmed
    }
}

fn normalize_provider(provider: Option<String>) -> String {
    match provider
        .unwrap_or_else(|| "auto".to_string())
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "openrgb" => "openrgb".to_string(),
        "razer" => "razer".to_string(),
        "steelseries" => "steelseries".to_string(),
        _ => "auto".to_string(),
    }
}

/// Boost UI pastel accent colors into vivid, saturated RGB LED colors so
/// physical mechanical keyboard LEDs don't wash out to white.
fn boost_led_rgb(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max_c = rf.max(gf).max(bf);
    let min_c = rf.min(gf).min(bf);
    let delta = max_c - min_c;
    if max_c < 0.01 {
        return (0, 0, 0);
    }
    let sat = delta / max_c;
    if sat < 0.08 {
        return (r, g, b);
    }
    let mut hue = if (max_c - rf).abs() < 1e-4 {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if (max_c - gf).abs() < 1e-4 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    let s_led = (sat * 2.4).clamp(0.88, 1.0);
    let v_led = 1.0f32;
    let c = v_led * s_led;
    let x = c * (1.0 - (((hue / 60.0) % 2.0) - 1.0).abs());
    let m = v_led - c;
    let (r1, g1, b1) = if hue < 60.0 {
        (c, x, 0.0)
    } else if hue < 120.0 {
        (x, c, 0.0)
    } else if hue < 180.0 {
        (0.0, c, x)
    } else if hue < 240.0 {
        (0.0, x, c)
    } else if hue < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let gamma = |v: f32| ((v.clamp(0.0, 1.0)).powf(1.35) * 255.0).round().clamp(0.0, 255.0) as u8;
    (gamma(r1 + m), gamma(g1 + m), gamma(b1 + m))
}

#[tauri::command]
pub async fn keyboard_rgb_status(
    provider: Option<String>,
    openrgb_addr: Option<String>,
) -> KeyboardRgbStatus {
    let prov = normalize_provider(provider);
    let orgb = normalize_openrgb_addr(openrgb_addr);
    tauri::async_runtime::spawn_blocking(move || {
        let _g = lock_kb().lock().unwrap_or_else(|e| e.into_inner());
        probe_all_sync(&prov, &orgb)
    })
    .await
    .unwrap_or_else(|e| KeyboardRgbStatus {
        connected: false,
        rhythm_capable: false,
        summary: format!("探测任务异常: {e}"),
        backends: vec![],
    })
}

#[tauri::command]
pub async fn keyboard_rgb_set_color(
    r: u8,
    g: u8,
    b: u8,
    provider: Option<String>,
    openrgb_addr: Option<String>,
) -> Result<KeyboardRgbApplyResult, String> {
    let prov = normalize_provider(provider);
    let orgb = normalize_openrgb_addr(openrgb_addr);
    let (vr, vg, vb) = boost_led_rgb(r, g, b);
    rhythm::update_base_color(vr, vg, vb);
    tauri::async_runtime::spawn_blocking(move || {
        let _g = lock_kb().lock().unwrap_or_else(|e| e.into_inner());
        apply_all_sync(vr, vg, vb, &prov, &orgb)
    })
    .await
    .map_err(|e| format!("键盘联动写入异常: {e}"))?
}

#[tauri::command]
pub fn keyboard_rgb_rhythm_config(
    enabled: bool,
    r: u8,
    g: u8,
    b: u8,
    style: Option<String>,
    provider: Option<String>,
    openrgb_addr: Option<String>,
) {
    let prov = normalize_provider(provider);
    let orgb = normalize_openrgb_addr(openrgb_addr);
    let st = style.unwrap_or_else(|| "cover_pulse".to_string());
    let (vr, vg, vb) = boost_led_rgb(r, g, b);
    rhythm::configure(enabled, (vr, vg, vb), st, prov, orgb);
}

pub fn is_rhythm_active() -> bool {
    rhythm::is_active()
}

fn probe_all_sync(provider: &str, openrgb_addr: &str) -> KeyboardRgbStatus {
    let mut backends = Vec::new();
    let want = |id: &str| provider == "auto" || provider == id;

    let mut av = CachedAvail {
        at: Instant::now(),
        openrgb: false,
        razer: false,
        steelseries: false,
    };

    if want("openrgb") {
        let info = openrgb::probe(openrgb_addr);
        av.openrgb = info.connected;
        backends.push(info);
    }
    if want("razer") {
        let info = razer::probe();
        av.razer = info.connected;
        backends.push(info);
    }
    if want("steelseries") {
        let info = steelseries::probe();
        av.steelseries = info.connected;
        backends.push(info);
    }

    if provider == "auto" {
        if let Ok(mut guard) = avail_cache().lock() {
            *guard = Some(av.clone());
        }
    }

    let ready_names: Vec<String> = backends
        .iter()
        .filter(|b| b.connected)
        .map(|b| {
            if !b.devices.is_empty() {
                format!("{}（{}）", b.name, b.devices.join(" / "))
            } else {
                b.name.clone()
            }
        })
        .collect();

    let connected = !ready_names.is_empty();
    let summary = if connected {
        format!("已就绪：{}", ready_names.join(" + "))
    } else {
        "未检测到可用键盘 RGB 服务（支持 OpenRGB / 雷蛇雷云 / 赛睿 GG）".to_string()
    };

    KeyboardRgbStatus {
        connected,
        rhythm_capable: connected,
        summary,
        backends,
    }
}

fn get_or_refresh_avail(openrgb_addr: &str) -> CachedAvail {
    if let Ok(guard) = avail_cache().lock() {
        if let Some(av) = guard.as_ref() {
            if av.at.elapsed() < Duration::from_secs(20) {
                return av.clone();
            }
        }
    }
    let _ = probe_all_sync("auto", openrgb_addr);
    avail_cache()
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .unwrap_or(CachedAvail {
            at: Instant::now(),
            openrgb: false,
            razer: false,
            steelseries: false,
        })
}

fn apply_all_sync(
    r: u8,
    g: u8,
    b: u8,
    provider: &str,
    openrgb_addr: &str,
) -> Result<KeyboardRgbApplyResult, String> {
    let hex = format!("#{:02X}{:02X}{:02X}", r, g, b);
    let mut applied = Vec::new();
    let mut errors = Vec::new();

    let av = if provider == "auto" {
        Some(get_or_refresh_avail(openrgb_addr))
    } else {
        None
    };

    let try_openrgb = provider == "openrgb" || av.as_ref().is_some_and(|a| a.openrgb);
    let try_razer = provider == "razer" || av.as_ref().is_some_and(|a| a.razer);
    let try_ss = provider == "steelseries" || av.as_ref().is_some_and(|a| a.steelseries);

    if try_openrgb {
        match openrgb::set_color(openrgb_addr, r, g, b) {
            Ok(Some(msg)) => applied.push(msg),
            Ok(None) => {}
            Err(e) => {
                if provider == "openrgb" {
                    errors.push(format!("OpenRGB: {e}"));
                }
            }
        }
    }

    if try_razer {
        match razer::set_color(r, g, b) {
            Ok(Some(msg)) => applied.push(msg),
            Ok(None) => {}
            Err(e) => {
                if provider == "razer" {
                    errors.push(format!("Razer Chroma: {e}"));
                }
            }
        }
    }

    if try_ss {
        match steelseries::set_color(r, g, b) {
            Ok(Some(msg)) => applied.push(msg),
            Ok(None) => {}
            Err(e) => {
                if provider == "steelseries" {
                    errors.push(format!("SteelSeries GG: {e}"));
                }
            }
        }
    }

    if !applied.is_empty() {
        let summary = format!("已同步 {hex} → {}", applied.join("、"));
        Ok(KeyboardRgbApplyResult {
            hex,
            applied,
            summary,
        })
    } else if !errors.is_empty() {
        Err(errors.join("；"))
    } else {
        Err("未找到已连接的键盘 RGB 服务（请开启 OpenRGB SDK / 雷云 Synapse / 赛睿 GG）".to_string())
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// Real-Time Music Rhythm Engine (22 FPS WASAPI 48-Band FFT → Keyboard LEDs)
// ═════════════════════════════════════════════════════════════════════════════
mod rhythm {
    use super::*;

    #[derive(Clone)]
    struct RhythmState {
        enabled: bool,
        base_rgb: (u8, u8, u8),
        style: String, // "cover_pulse" | "spectrum_wave" | "rainbow_beat"
        provider: String,
        openrgb_addr: String,
    }

    static STATE: OnceLock<Mutex<RhythmState>> = OnceLock::new();
    static THREAD_RUNNING: AtomicBool = AtomicBool::new(false);

    fn state_lock() -> &'static Mutex<RhythmState> {
        STATE.get_or_init(|| {
            Mutex::new(RhythmState {
                enabled: false,
                base_rgb: (64, 180, 255),
                style: "cover_pulse".to_string(),
                provider: "auto".to_string(),
                openrgb_addr: "127.0.0.1:6742".to_string(),
            })
        })
    }

    pub fn update_base_color(r: u8, g: u8, b: u8) {
        if let Ok(mut st) = state_lock().lock() {
            st.base_rgb = (r, g, b);
        }
    }

    pub fn is_active() -> bool {
        state_lock()
            .lock()
            .map(|st| st.enabled)
            .unwrap_or(false)
            && THREAD_RUNNING.load(Ordering::SeqCst)
    }

    pub fn configure(
        enabled: bool,
        base_rgb: (u8, u8, u8),
        style: String,
        provider: String,
        openrgb_addr: String,
    ) {
        let should_spawn = {
            let mut st = state_lock().lock().unwrap_or_else(|e| e.into_inner());
            st.enabled = enabled;
            st.base_rgb = base_rgb;
            st.style = style;
            st.provider = provider;
            st.openrgb_addr = openrgb_addr;
            enabled && !THREAD_RUNNING.swap(true, Ordering::SeqCst)
        };
        if should_spawn {
            std::thread::spawn(rhythm_loop);
        }
    }

    fn hsv_to_rgb(h_deg: f32, s: f32, v: f32) -> (u8, u8, u8) {
        let h = ((h_deg % 360.0) + 360.0) % 360.0;
        let c = v * s;
        let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
        let m = v - c;
        let (r1, g1, b1) = if h < 60.0 {
            (c, x, 0.0)
        } else if h < 120.0 {
            (x, c, 0.0)
        } else if h < 180.0 {
            (0.0, c, x)
        } else if h < 240.0 {
            (0.0, x, c)
        } else if h < 300.0 {
            (x, 0.0, c)
        } else {
            (c, 0.0, x)
        };
        (
            ((r1 + m).clamp(0.0, 1.0) * 255.0) as u8,
            ((g1 + m).clamp(0.0, 1.0) * 255.0) as u8,
            ((b1 + m).clamp(0.0, 1.0) * 255.0) as u8,
        )
    }

    fn rhythm_loop() {
        let mut smooth_bass = 0.0f32;
        let mut smooth_mid = 0.0f32;
        let mut smooth_high = 0.0f32;
        let mut phase = 0.0f32;
        let mut frame_idx = 0u64;

        loop {
            let cfg = {
                let g = match state_lock().lock() {
                    Ok(g) => g,
                    Err(_) => {
                        THREAD_RUNNING.store(false, Ordering::SeqCst);
                        break;
                    }
                };
                if !g.enabled {
                    THREAD_RUNNING.store(false, Ordering::SeqCst);
                    break;
                }
                g.clone()
            };

            let t0 = Instant::now();
            let bands = crate::spectrum::spectrum_bands();
            let n = bands.len().max(1);
            let bass_raw: f32 = bands.iter().take(10).copied().sum::<f32>() / 10.0;
            let mid_raw: f32 = bands.iter().skip(10).take(16).copied().sum::<f32>() / 16.0;
            let high_raw: f32 =
                bands.iter().skip(26).copied().sum::<f32>() / (n.saturating_sub(26).max(1) as f32);

            smooth_bass = if bass_raw > smooth_bass {
                smooth_bass * 0.25 + bass_raw * 0.75
            } else {
                smooth_bass * 0.78 + bass_raw * 0.22
            };
            smooth_mid = if mid_raw > smooth_mid {
                smooth_mid * 0.30 + mid_raw * 0.70
            } else {
                smooth_mid * 0.80 + mid_raw * 0.20
            };
            smooth_high = if high_raw > smooth_high {
                smooth_high * 0.30 + high_raw * 0.70
            } else {
                smooth_high * 0.82 + high_raw * 0.18
            };

            let energy =
                (smooth_bass * 1.15 + smooth_mid * 0.75 + smooth_high * 0.55).clamp(0.0, 1.0);
            phase = (phase + 0.14 + energy * 0.22) % (std::f32::consts::TAU * 100.0);

            let (br, bg, bb) = cfg.base_rgb;
            let mut slots = [(0u8, 0u8, 0u8); 126];

            let uniform = match cfg.style.as_str() {
                "rainbow_beat" => {
                    let tot = (smooth_bass + smooth_mid + smooth_high).max(0.001);
                    let tilt = (smooth_high - smooth_bass) / tot;
                    let base_h = (250.0 + tilt * 110.0 + phase * 18.0) % 360.0;
                    let val = (0.18 + energy * 0.82).clamp(0.16, 1.0);
                    for (i, slot) in slots.iter_mut().enumerate() {
                        let frac = i as f32 / 126.0;
                        let b_val = bands[((frac * (n as f32)) as usize).min(n - 1)];
                        let v = (0.15 + (energy * 0.55 + b_val * 0.65)).clamp(0.14, 1.0);
                        *slot = hsv_to_rgb(base_h + frac * 110.0, 0.92, v);
                    }
                    hsv_to_rgb(base_h, 0.92, val)
                }
                "spectrum_wave" => {
                    let level = (0.22 + energy * 0.78).clamp(0.20, 1.0);
                    for (i, slot) in slots.iter_mut().enumerate() {
                        let frac = i as f32 / 126.0;
                        let bi = ((frac * (n as f32)) as usize).min(n - 1);
                        let b_val = bands[bi];
                        let wave = 0.55 + 0.45 * (frac * 6.28 - phase * 1.6).sin();
                        let gain =
                            (0.14 + b_val * 0.95 + smooth_bass * 0.25 * wave).clamp(0.12, 1.0);
                        let hi = (smooth_high * 0.45 * b_val).clamp(0.0, 0.45);
                        let r = ((br as f32 * gain) + (255.0 - br as f32) * hi).clamp(0.0, 255.0)
                            as u8;
                        let g = ((bg as f32 * gain) + (255.0 - bg as f32) * hi).clamp(0.0, 255.0)
                            as u8;
                        let b = ((bb as f32 * gain) + (255.0 - bb as f32) * hi).clamp(0.0, 255.0)
                            as u8;
                        *slot = (r, g, b);
                    }
                    (
                        (br as f32 * level) as u8,
                        (bg as f32 * level) as u8,
                        (bb as f32 * level) as u8,
                    )
                }
                _ => {
                    let pulse = (0.20 + smooth_bass * 0.85 + smooth_mid * 0.20).clamp(0.18, 1.0);
                    let shimmer = (smooth_high * 0.32).clamp(0.0, 0.35);
                    let ur = ((br as f32 * pulse) + (255.0 - br as f32) * shimmer)
                        .clamp(0.0, 255.0) as u8;
                    let ug = ((bg as f32 * pulse) + (255.0 - bg as f32) * shimmer)
                        .clamp(0.0, 255.0) as u8;
                    let ub = ((bb as f32 * pulse) + (255.0 - bb as f32) * shimmer)
                        .clamp(0.0, 255.0) as u8;
                    for (i, slot) in slots.iter_mut().enumerate() {
                        let frac = i as f32 / 126.0;
                        let ripple = 0.82 + 0.18 * (frac * 9.42 - phase).sin();
                        *slot = (
                            (ur as f32 * ripple).clamp(0.0, 255.0) as u8,
                            (ug as f32 * ripple).clamp(0.0, 255.0) as u8,
                            (ub as f32 * ripple).clamp(0.0, 255.0) as u8,
                        );
                    }
                    (ur, ug, ub)
                }
            };

            let av = if cfg.provider == "auto" {
                Some(get_or_refresh_avail(&cfg.openrgb_addr))
            } else {
                None
            };

            let do_openrgb = cfg.provider == "openrgb" || av.as_ref().is_some_and(|a| a.openrgb);
            let do_razer = cfg.provider == "razer" || av.as_ref().is_some_and(|a| a.razer);
            let do_ss = cfg.provider == "steelseries" || av.as_ref().is_some_and(|a| a.steelseries);

            let audio_active = energy > 0.015;
            if (audio_active || frame_idx % 20 == 0) && (do_openrgb || do_razer || do_ss) {
                if let Ok(_guard) = lock_kb().try_lock() {
                    if do_openrgb {
                        let _ = openrgb::set_leds_frame(&cfg.openrgb_addr, &slots);
                    }
                    if frame_idx % 2 == 0 {
                        if do_razer {
                            let _ = razer::set_color(uniform.0, uniform.1, uniform.2);
                        }
                        if do_ss {
                            let _ = steelseries::set_color(uniform.0, uniform.1, uniform.2);
                        }
                    }
                }
            }

            frame_idx = frame_idx.wrapping_add(1);
            let elapsed = t0.elapsed();
            let target = Duration::from_millis(45); // ~22 FPS OpenRGB, ~11 FPS HTTP SDKs
            if elapsed < target {
                std::thread::sleep(target - elapsed);
            }
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 1. OpenRGB SDK v0 TCP Client (Logitech, Corsair, ASUS ROG, MSI, Razer,
//    SteelSeries, HyperX, Keychron, Wooting, Ducky, Cooler Master, etc.)
// ═════════════════════════════════════════════════════════════════════════════
mod openrgb {
    use super::*;

    const PKT_REQUEST_CONTROLLER_COUNT: u32 = 0;
    const PKT_REQUEST_CONTROLLER_DATA: u32 = 1;
    const PKT_SET_CLIENT_NAME: u32 = 50;
    const PKT_UPDATE_LEDS: u32 = 1050;
    const PKT_SET_CUSTOM_MODE: u32 = 1100;
    const DEVICE_TYPE_KEYBOARD: i32 = 5;
    const DEVICE_TYPE_MOUSEMAT: i32 = 6;
    const DEVICE_TYPE_LEDSTRIP: i32 = 8;

    #[derive(Clone)]
    struct OrgbDevice {
        index: u32,
        device_type: i32,
        name: String,
        led_count: usize,
    }

    struct OrgbLiveConn {
        addr: String,
        stream: TcpStream,
        targets: Vec<OrgbDevice>,
    }

    static LIVE_CONN: OnceLock<Mutex<Option<OrgbLiveConn>>> = OnceLock::new();

    fn connect(addr: &str) -> Result<TcpStream, String> {
        let sock: SocketAddr = addr
            .to_socket_addrs()
            .map_err(|e| format!("无效地址 {addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("无法解析地址 {addr}"))?;
        let stream = TcpStream::connect_timeout(&sock, Duration::from_millis(90))
            .map_err(|_| format!("未检测到 OpenRGB SDK 服务（{addr}）"))?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
        Ok(stream)
    }

    fn send_packet(
        stream: &mut TcpStream,
        dev_idx: u32,
        pkt_id: u32,
        data: &[u8],
    ) -> Result<(), String> {
        let mut hdr = [0u8; 16];
        hdr[0..4].copy_from_slice(b"ORGB");
        hdr[4..8].copy_from_slice(&dev_idx.to_le_bytes());
        hdr[8..12].copy_from_slice(&pkt_id.to_le_bytes());
        hdr[12..16].copy_from_slice(&(data.len() as u32).to_le_bytes());
        stream.write_all(&hdr).map_err(|e| e.to_string())?;
        if !data.is_empty() {
            stream.write_all(data).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn recv_packet(stream: &mut TcpStream) -> Result<(u32, u32, Vec<u8>), String> {
        let mut hdr = [0u8; 16];
        stream.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        if &hdr[0..4] != b"ORGB" {
            return Err("OpenRGB 协议头无效".to_string());
        }
        let dev_idx = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        let pkt_id = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]);
        let data_len = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]) as usize;
        if data_len > 2 * 1024 * 1024 {
            return Err("OpenRGB 数据包过大".to_string());
        }
        let mut data = vec![0u8; data_len];
        if data_len > 0 {
            stream.read_exact(&mut data).map_err(|e| e.to_string())?;
        }
        Ok((dev_idx, pkt_id, data))
    }

    struct Cursor<'a> {
        buf: &'a [u8],
        pos: usize,
    }

    impl<'a> Cursor<'a> {
        fn new(buf: &'a [u8]) -> Self {
            Self { buf, pos: 0 }
        }
        fn read_u16(&mut self) -> Option<u16> {
            let end = self.pos.checked_add(2)?;
            let s = self.buf.get(self.pos..end)?;
            self.pos = end;
            Some(u16::from_le_bytes([s[0], s[1]]))
        }
        fn read_u32(&mut self) -> Option<u32> {
            let end = self.pos.checked_add(4)?;
            let s = self.buf.get(self.pos..end)?;
            self.pos = end;
            Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        }
        fn read_i32(&mut self) -> Option<i32> {
            self.read_u32().map(|v| v as i32)
        }
        fn skip(&mut self, n: usize) -> Option<()> {
            let end = self.pos.checked_add(n)?;
            if end <= self.buf.len() {
                self.pos = end;
                Some(())
            } else {
                None
            }
        }
        fn read_str(&mut self) -> Option<String> {
            let len = self.read_u16()? as usize;
            let end = self.pos.checked_add(len)?;
            let bytes = self.buf.get(self.pos..end)?;
            self.pos = end;
            let trimmed = bytes.strip_suffix(&[0]).unwrap_or(bytes);
            Some(String::from_utf8_lossy(trimmed).to_string())
        }
    }

    fn parse_controller_v0(index: u32, data: &[u8]) -> Option<OrgbDevice> {
        let mut c = Cursor::new(data);
        let _data_size = c.read_u32()?;
        let device_type = c.read_i32()?;
        let name = c.read_str()?;
        let _desc = c.read_str()?;
        let _ver = c.read_str()?;
        let _serial = c.read_str()?;
        let _loc = c.read_str()?;

        let num_modes = c.read_u16()? as usize;
        let _active_mode = c.read_i32()?;
        for _ in 0..num_modes {
            let _mname = c.read_str()?;
            c.skip(4 * 9)?;
            let num_colors = c.read_u16()? as usize;
            c.skip(num_colors * 4)?;
        }

        let num_zones = c.read_u16()? as usize;
        for _ in 0..num_zones {
            let _zname = c.read_str()?;
            c.skip(4 * 4)?;
            let matrix_len = c.read_u16()? as usize;
            c.skip(matrix_len)?;
        }

        let num_leds = c.read_u16()? as usize;
        Some(OrgbDevice {
            index,
            device_type,
            name,
            led_count: num_leds,
        })
    }

    fn pick_targets(devs: &[OrgbDevice]) -> Vec<OrgbDevice> {
        let preferred: Vec<OrgbDevice> = devs
            .iter()
            .filter(|d| {
                d.led_count > 0
                    && matches!(
                        d.device_type,
                        DEVICE_TYPE_KEYBOARD | DEVICE_TYPE_LEDSTRIP | DEVICE_TYPE_MOUSEMAT
                    )
            })
            .cloned()
            .collect();
        if !preferred.is_empty() {
            preferred
        } else {
            devs.iter().filter(|d| d.led_count > 0).cloned().collect()
        }
    }

    fn list_devices(stream: &mut TcpStream) -> Result<Vec<OrgbDevice>, String> {
        let _ = send_packet(stream, 0, PKT_SET_CLIENT_NAME, b"YTM Desk Next\0");
        send_packet(stream, 0, PKT_REQUEST_CONTROLLER_COUNT, &[])?;
        let (_, _, count_buf) = recv_packet(stream)?;
        if count_buf.len() < 4 {
            return Ok(vec![]);
        }
        let count = u32::from_le_bytes([count_buf[0], count_buf[1], count_buf[2], count_buf[3]]);
        let mut devices = Vec::new();
        for i in 0..count.min(64) {
            if send_packet(stream, i, PKT_REQUEST_CONTROLLER_DATA, &[]).is_err() {
                continue;
            }
            if let Ok((_, _, data)) = recv_packet(stream) {
                if let Some(dev) = parse_controller_v0(i, &data) {
                    devices.push(dev);
                }
            }
        }
        Ok(devices)
    }

    pub fn probe(addr: &str) -> KeyboardBackendInfo {
        match connect(addr).and_then(|mut s| list_devices(&mut s)) {
            Ok(devs) => {
                let targets = pick_targets(&devs);
                let names: Vec<String> = targets.iter().map(|d| d.name.clone()).collect();
                let connected = !targets.is_empty();
                let detail = if connected {
                    format!(
                        "已连接 OpenRGB（{addr}），发现 {} 台可控 RGB 设备（含键盘/灯带）",
                        targets.len()
                    )
                } else {
                    format!("已连上 OpenRGB（{addr}），但未发现带 LED 的设备")
                };
                KeyboardBackendInfo {
                    id: "openrgb".to_string(),
                    name: "OpenRGB 通用协议".to_string(),
                    connected,
                    status: if connected { "ready" } else { "offline" }.to_string(),
                    devices: names,
                    detail,
                    battery: None,
                }
            }
            Err(_) => KeyboardBackendInfo {
                id: "openrgb".to_string(),
                name: "OpenRGB 通用协议".to_string(),
                connected: false,
                status: "offline".to_string(),
                devices: vec![],
                detail: "未连接（打开 OpenRGB → SDK Server 开启服务即可支持罗技/海盗船/ROG/微星/Keychron/Wooting 等）".to_string(),
                battery: None,
            },
        }
    }

    pub fn set_color(addr: &str, r: u8, g: u8, b: u8) -> Result<Option<String>, String> {
        let slots = [(r, g, b); 126];
        set_leds_frame(addr, &slots)
    }

    pub fn set_leds_frame(
        addr: &str,
        slots: &[(u8, u8, u8); 126],
    ) -> Result<Option<String>, String> {
        let lock = LIVE_CONN.get_or_init(|| Mutex::new(None));
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());

        if guard.as_ref().is_none_or(|c| c.addr != addr) {
            let mut stream = connect(addr)?;
            let devs = list_devices(&mut stream)?;
            let targets = pick_targets(&devs);
            for dev in &targets {
                let _ = send_packet(&mut stream, dev.index, PKT_SET_CUSTOM_MODE, &[]);
            }
            *guard = Some(OrgbLiveConn {
                addr: addr.to_string(),
                stream,
                targets,
            });
        }

        let Some(conn) = guard.as_mut() else {
            return Ok(None);
        };
        if conn.targets.is_empty() {
            return Ok(None);
        }

        let mut synced = Vec::new();
        let mut failed = false;
        for dev in &conn.targets {
            let data_size = (4 + 2 + dev.led_count * 4) as u32;
            let mut payload = Vec::with_capacity(data_size as usize);
            payload.extend_from_slice(&data_size.to_le_bytes());
            payload.extend_from_slice(&(dev.led_count as u16).to_le_bytes());
            for i in 0..dev.led_count {
                let si = (i * 126 / dev.led_count.max(1)).min(125);
                let (r, g, b) = slots[si];
                payload.push(r);
                payload.push(g);
                payload.push(b);
                payload.push(0);
            }
            if send_packet(&mut conn.stream, dev.index, PKT_UPDATE_LEDS, &payload).is_ok() {
                synced.push(dev.name.clone());
            } else {
                failed = true;
            }
        }
        if failed {
            *guard = None;
        }
        if synced.is_empty() {
            Ok(None)
        } else {
            Ok(Some(format!("OpenRGB（{}）", synced.join(" / "))))
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 2. Razer Chroma REST SDK (http://localhost:54235/razer/chromasdk)
// ═════════════════════════════════════════════════════════════════════════════
mod razer {
    use super::*;

    struct RazerSession {
        uri: String,
        last_touch: Instant,
    }

    static SESSION: OnceLock<Mutex<Option<RazerSession>>> = OnceLock::new();

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(250)))
            .build()
            .into()
    }

    pub fn probe() -> KeyboardBackendInfo {
        let ok = agent()
            .get("http://localhost:54235/razer/chromasdk")
            .call()
            .is_ok();
        KeyboardBackendInfo {
            id: "razer".to_string(),
            name: "雷蛇 Razer Chroma".to_string(),
            connected: ok,
            status: if ok { "ready" } else { "offline" }.to_string(),
            devices: if ok {
                vec!["Razer Chroma 键盘".to_string()]
            } else {
                vec![]
            },
            detail: if ok {
                "检测到 Razer Chroma SDK 服务，可直接同步雷蛇全系键盘与侧灯".to_string()
            } else {
                "未检测到雷云 Chroma SDK（安装并运行 Razer Synapse 后自动生效）".to_string()
            },
            battery: None,
        }
    }

    fn init_session(ag: &ureq::Agent) -> Result<String, String> {
        let body = serde_json::json!({
            "title": "YTM Desk Next",
            "description": "Music album cover RGB keyboard sync",
            "author": {
                "name": "YTM Desk Next",
                "contact": "https://github.com/zuucha-gg/ytm-desk-next"
            },
            "device_supported": ["keyboard"],
            "category": "application"
        });
        let mut resp = ag
            .post("http://localhost:54235/razer/chromasdk")
            .send_json(&body)
            .map_err(|_| "未检测到 Razer Chroma SDK".to_string())?;
        let val: serde_json::Value = resp
            .body_mut()
            .read_json()
            .map_err(|e| format!("Chroma 响应解析失败: {e}"))?;
        let uri = val
            .get("uri")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Chroma 会话未返回 uri".to_string())?
            .to_string();
        std::thread::sleep(Duration::from_millis(120));
        Ok(uri)
    }

    pub fn set_color(r: u8, g: u8, b: u8) -> Result<Option<String>, String> {
        let ag = agent();
        let bgr: u32 = ((b as u32) << 16) | ((g as u32) << 8) | (r as u32);
        let payload = serde_json::json!({
            "effect": "CHROMA_STATIC",
            "param": { "color": bgr }
        });

        let lock = SESSION.get_or_init(|| Mutex::new(None));
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());

        if let Some(sess) = guard.as_mut() {
            if sess.last_touch.elapsed() < Duration::from_secs(12) {
                let _ = ag.put(&format!("{}/heartbeat", sess.uri)).send_empty();
                if ag
                    .put(&format!("{}/keyboard", sess.uri))
                    .send_json(&payload)
                    .is_ok()
                {
                    sess.last_touch = Instant::now();
                    return Ok(Some("雷蛇 Razer Chroma".to_string()));
                }
            }
        }

        let uri = init_session(&ag)?;
        ag.put(&format!("{uri}/keyboard"))
            .send_json(&payload)
            .map_err(|e| format!("Chroma 下发失败: {e}"))?;
        *guard = Some(RazerSession {
            uri,
            last_touch: Instant::now(),
        });
        Ok(Some("雷蛇 Razer Chroma".to_string()))
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 3. SteelSeries GG / Engine GameSense (local HTTP via coreProps.json)
// ═════════════════════════════════════════════════════════════════════════════
mod steelseries {
    use super::*;
    use std::path::PathBuf;

    static REGISTERED: OnceLock<Mutex<Option<String>>> = OnceLock::new();

    fn core_props_address() -> Option<String> {
        let program_data = std::env::var("PROGRAMDATA").ok()?;
        let path = PathBuf::from(program_data)
            .join("SteelSeries")
            .join("SteelSeries Engine 3")
            .join("coreProps.json");
        let text = std::fs::read_to_string(path).ok()?;
        let val: serde_json::Value = serde_json::from_str(&text).ok()?;
        val.get("address")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_millis(250)))
            .build()
            .into()
    }

    pub fn probe() -> KeyboardBackendInfo {
        let addr = core_props_address();
        let ok = addr
            .as_deref()
            .and_then(|a| a.to_socket_addrs().ok()?.next())
            .and_then(|sock| TcpStream::connect_timeout(&sock, Duration::from_millis(90)).ok())
            .is_some();
        KeyboardBackendInfo {
            id: "steelseries".to_string(),
            name: "赛睿 SteelSeries GG".to_string(),
            connected: ok,
            status: if ok { "ready" } else { "offline" }.to_string(),
            devices: if ok {
                vec!["SteelSeries RGB 键盘".to_string()]
            } else {
                vec![]
            },
            detail: if ok {
                "检测到 SteelSeries GameSense 服务，可直接同步赛睿全系键盘".to_string()
            } else {
                "未检测到 SteelSeries GG 服务（安装并运行 SteelSeries GG 后自动生效）".to_string()
            },
            battery: None,
        }
    }

    pub fn set_color(r: u8, g: u8, b: u8) -> Result<Option<String>, String> {
        let Some(addr) = core_props_address() else {
            return Err("未找到 SteelSeries GG 配置文件".to_string());
        };
        let base = format!("http://{addr}");
        let ag = agent();

        let reg_lock = REGISTERED.get_or_init(|| Mutex::new(None));
        let mut reg = reg_lock.lock().unwrap_or_else(|e| e.into_inner());
        if reg.as_deref() != Some(addr.as_str()) {
            let meta = serde_json::json!({
                "game": "YTM_DESK",
                "game_display_name": "YTM Desk Next",
                "developer": "YTM Desk Next"
            });
            ag.post(&format!("{base}/game_metadata"))
                .send_json(&meta)
                .map_err(|_| "无法连接 SteelSeries GG 服务".to_string())?;
            *reg = Some(addr.clone());
        }

        let bind = serde_json::json!({
            "game": "YTM_DESK",
            "event": "COVER_COLOR",
            "value_optional": true,
            "handlers": [
                {
                    "device-type": "rgb-per-key-zones",
                    "zone": "all",
                    "color": { "red": r, "green": g, "blue": b },
                    "mode": "color"
                },
                {
                    "device-type": "keyboard",
                    "zone": "all",
                    "color": { "red": r, "green": g, "blue": b },
                    "mode": "color"
                }
            ]
        });
        let _ = ag.post(&format!("{base}/bind_game_event")).send_json(&bind);

        let evt = serde_json::json!({
            "game": "YTM_DESK",
            "event": "COVER_COLOR",
            "data": { "value": 100 }
        });
        ag.post(&format!("{base}/game_event"))
            .send_json(&evt)
            .map_err(|e| format!("SteelSeries 下发失败: {e}"))?;
        Ok(Some("赛睿 SteelSeries GG".to_string()))
    }
}
