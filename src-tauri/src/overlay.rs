use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewUrl,
    WebviewWindowBuilder,
};

#[path = "overlay_gpui.rs"]
mod native;

fn default_align() -> String {
    "center".into()
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct OverlayConfig {
    pub gpui: bool,
    pub enabled: bool,
    pub font_size: u32,
    pub opacity: u32,
    pub bg_opacity: u32,
    pub color: String,
    pub width: u32,
    pub layout: String,
    #[serde(default = "default_align")]
    pub align: String,
    pub show_translation: bool,
    pub show_romanization: bool,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            gpui: native::executable().is_some(),
            enabled: false,
            font_size: 32,
            opacity: 100,
            bg_opacity: 0,
            color: "#ffffff".into(),
            width: 900,
            layout: "horizontal".into(),
            align: "center".into(),
            show_translation: true,
            show_romanization: true,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct SavedPosition {
    x: f64,
    y: f64,
    #[serde(default)]
    physical: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayStatus {
    pub gpui_available: bool,
    pub gpui_fallback: bool,
    pub config: OverlayConfig,
    pub editing: bool,
}

#[path = "overlay_drag.rs"]
mod drag;

pub struct OverlayState {
    native: Mutex<native::Renderer>,
    pub config: Mutex<OverlayConfig>,
    pub editing: Mutex<bool>,
    last_payload: Mutex<Option<(Value, std::time::Instant)>>,
    pub fit_height: Mutex<f64>,
    pub near_top: Mutex<bool>,
    drag: Mutex<Option<drag::DragState>>,
    pub push_lock: tauri::async_runtime::Mutex<()>,
}

impl OverlayState {
    pub fn load(app: &AppHandle) -> Self {
        let cfg = data_path(app, "overlay-config.json")
            .ok()
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<OverlayConfig>(&b).ok())
            .unwrap_or_default();
        Self {
            native: Mutex::default(),
            config: Mutex::new(sanitize(cfg)),
            editing: Mutex::new(false),
            last_payload: Mutex::new(None),
            fit_height: Mutex::new(0.0),
            near_top: Mutex::new(false),
            drag: Mutex::new(None),
            push_lock: tauri::async_runtime::Mutex::new(()),
        }
    }
}

#[cfg(target_os = "windows")]
fn cursor_screen_px() -> Option<(i32, i32)> {
    use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut pt = POINT { x: 0, y: 0 };
    let ok = unsafe { GetCursorPos(&mut pt) } != 0;
    ok.then_some((pt.x, pt.y))
}

#[cfg(not(target_os = "windows"))]
fn cursor_screen_px() -> Option<(i32, i32)> {
    None
}

fn data_path(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|d| d.join(name))
        .map_err(|_| "找不到应用数据目录".into())
}

fn sanitize(mut c: OverlayConfig) -> OverlayConfig {
    c.gpui &= native::executable().is_some();
    c.font_size = c.font_size.clamp(18, 64);
    c.opacity = c.opacity.clamp(25, 100);
    c.bg_opacity = c.bg_opacity.clamp(0, 90);
    c.width = c.width.clamp(240, 1400);
    if c.layout != "vertical" {
        c.layout = "horizontal".into();
    }
    if c.align != "left" && c.align != "right" {
        c.align = "center".into();
    }
    if !c.color.starts_with('#') || (c.color.len() != 7 && c.color.len() != 4) {
        c.color = "#ffffff".into();
    }
    c
}

fn dimensions(cfg: &OverlayConfig, _editing: bool) -> (f64, f64) {
    let short = (f64::from(cfg.font_size) * 4.5 + 76.0).clamp(160.0, 380.0);
    if cfg.layout == "vertical" {
        (short, f64::from(cfg.width).min(1000.0))
    } else {
        (f64::from(cfg.width), short)
    }
}

fn save_physical_pos(app: &AppHandle, px: i32, py: i32) {
    if px <= -30_000 || py <= -30_000 {
        return;
    }
    if let Ok(file) = data_path(app, "overlay-position.json") {
        let saved = SavedPosition {
            x: f64::from(px),
            y: f64::from(py),
            physical: true,
        };
        if let Ok(bytes) = serde_json::to_vec(&saved) {
            let _ = crate::resume::write(&file, &bytes);
        }
    }
}

fn load_physical_pos(app: &AppHandle, fallback_scale: f64) -> Option<(i32, i32)> {
    let saved = data_path(app, "overlay-position.json")
        .ok()
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<SavedPosition>(&b).ok())?;
    if !saved.x.is_finite() || !saved.y.is_finite() {
        return None;
    }
    let (px, py) = if saved.physical {
        (saved.x.round() as i32, saved.y.round() as i32)
    } else {
        (
            (saved.x * fallback_scale).round() as i32,
            (saved.y * fallback_scale).round() as i32,
        )
    };
    if px <= -30_000 || py <= -30_000 {
        return None;
    }
    Some((px, py))
}

fn virtual_desktop_bounds_px(
    app: &AppHandle,
    win: Option<&tauri::WebviewWindow>,
) -> Option<(i32, i32, i32, i32)> {
    if let Ok(monitors) = app.available_monitors() {
        if !monitors.is_empty() {
            let mut min_x = i32::MAX;
            let mut min_y = i32::MAX;
            let mut max_x = i32::MIN;
            let mut max_y = i32::MIN;
            for m in monitors {
                let p = m.position();
                let s = m.size();
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x + s.width as i32);
                max_y = max_y.max(p.y + s.height as i32);
            }
            if min_x < max_x && min_y < max_y {
                return Some((min_x, min_y, max_x, max_y));
            }
        }
    }
    let m = win
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())?;
    let p = m.position();
    let s = m.size();
    Some((p.x, p.y, p.x + s.width as i32, p.y + s.height as i32))
}

fn clamp_to_desktop_px(
    app: &AppHandle,
    win: Option<&tauri::WebviewWindow>,
    x: i32,
    y: i32,
    w_px: i32,
    h_px: i32,
    scale: f64,
) -> (i32, i32) {
    clamp_in_bounds(virtual_desktop_bounds_px(app, win), x, y, w_px, h_px, scale)
}

fn clamp_in_bounds(
    bounds: Option<(i32, i32, i32, i32)>, x: i32, y: i32,
    w_px: i32, h_px: i32, scale: f64,
) -> (i32, i32) {
    let Some((min_x, min_y, max_x, max_y)) = bounds else {
        return (x, y);
    };
    let min_vx = w_px.min((120.0 * scale).round() as i32).max(40);
    let min_vy = h_px.min((72.0 * scale).round() as i32).max(32);
    let lo_x = min_x - w_px + min_vx;
    let hi_x = (max_x - min_vx).max(lo_x);
    let lo_y = min_y - h_px + min_vy;
    let hi_y = (max_y - min_vy).max(lo_y);
    (x.clamp(lo_x, hi_x), y.clamp(lo_y, hi_y))
}

fn viewport_info(app: &AppHandle, win: &tauri::WebviewWindow) -> (bool, Value) {
    let (Ok(pos), Ok(sz), Ok(sc)) = (win.outer_position(), win.outer_size(), win.scale_factor()) else {
        return (false, serde_json::json!({ "left": 0, "top": 0, "width": 900, "height": 200 }));
    };
    let bw = f64::from(sz.width) / sc;
    let bh = f64::from(sz.height) / sc;

    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(m) = monitor else {
        return (f64::from(pos.y) / sc <= 100.0, serde_json::json!({ "left": 0, "top": 0, "width": bw, "height": bh }));
    };
    let mpos = m.position();
    let msz = m.size();
    let ax = mpos.x;
    let ay = mpos.y;
    let ar = mpos.x + msz.width as i32;
    let ab = mpos.y + msz.height as i32;

    let left = pos.x.max(ax);
    let top = pos.y.max(ay);
    let right = (pos.x + sz.width as i32).min(ar);
    let bottom = (pos.y + sz.height as i32).min(ab);
    let vp_left = (f64::from(left - pos.x) / sc).max(0.0);
    let vp_top = (f64::from(top - pos.y) / sc).max(0.0);
    let vp_width = (f64::from(right - left) / sc).max(0.0);
    let vp_height = (f64::from(bottom - top) / sc).max(0.0);
    let near_top = f64::from(pos.y - ay) / sc <= 100.0;

    (
        near_top,
        serde_json::json!({
            "left": vp_left.round(),
            "top": vp_top.round(),
            "width": vp_width.round(),
            "height": vp_height.round(),
        }),
    )
}

fn ensure_overlay_window(app: &AppHandle, cfg: &OverlayConfig) -> Result<tauri::WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window("overlay") {
        return Ok(existing);
    }
    let (w, h) = dimensions(cfg, false);
    let win = WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("overlay.html".into()))
        .title("YTM Desk 桌面歌词")
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .resizable(false)
        .visible(false)
        .inner_size(w, h)
        .build()
        .map_err(|e| e.to_string())?;

    let scale = win
        .scale_factor()
        .ok()
        .or_else(|| app.primary_monitor().ok().flatten().map(|m| m.scale_factor()))
        .unwrap_or(1.0);
    let w_px = (w * scale).round() as i32;
    let h_px = (h * scale).round() as i32;
    let target_pos = if let Some((px, py)) = load_physical_pos(app, scale) {
        clamp_to_desktop_px(app, Some(&win), px, py, w_px, h_px, scale)
    } else if let Ok(Some(monitor)) = app.primary_monitor() {
        let area = monitor.work_area();
        let msc = monitor.scale_factor();
        let mw_px = (w * msc).round() as i32;
        let mh_px = (h * msc).round() as i32;
        let x = area.position.x + ((area.size.width as i32 - mw_px) / 2).max(0);
        let y = area.position.y + (area.size.height as i32 - mh_px - (56.0 * msc).round() as i32).max(16);
        (x, y)
    } else {
        (100, 100)
    };
    let _ = win.set_position(PhysicalPosition::new(target_pos.0, target_pos.1));

    let initial_editing = app
        .try_state::<OverlayState>()
        .and_then(|s| s.editing.lock().ok().map(|v| *v))
        .unwrap_or(false);
    crate::now_widget::apply_window_interactive(&win, initial_editing);

    let app_handle = app.clone();
    win.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            tauri::async_runtime::spawn(overlay_close(app_handle.clone()));
        }
        tauri::WindowEvent::Moved(_) => {
            if let Some(state) = app_handle.try_state::<OverlayState>() {
                let editing = state.editing.lock().map(|v| *v).unwrap_or(false);
                let dragging = state.drag.lock().map(|d| d.is_some()).unwrap_or(false);
                if editing && !dragging {
                    if let Some(w) = app_handle.get_webview_window("overlay") {
                        if w.is_visible().unwrap_or(false) {
                            if let Ok(pos) = w.outer_position() {
                                save_physical_pos(&app_handle, pos.x, pos.y);
                            }
                            let (nt, vp) = viewport_info(&app_handle, &w);
                            if let Ok(mut slot) = state.near_top.lock() {
                                *slot = nt;
                            }
                            if let Ok(vp_json) = serde_json::to_string(&vp) {
                                let _ = w.eval(&format!(
                                    "window.__ytmOverlaySetEdge && window.__ytmOverlaySetEdge({nt}, {vp_json});"
                                ));
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    });
    Ok(win)
}

fn clamp_overlay_position(
    app: &AppHandle,
    win: &tauri::WebviewWindow,
    next_w: f64,
    next_h: f64,
) {
    let sc = win.scale_factor().unwrap_or(1.0);
    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    let (w, h) = if let Some(m) = monitor {
        let msc = m.scale_factor();
        let aw = f64::from(m.size().width) / msc;
        let ah = f64::from(m.size().height) / msc;
        (next_w.min(aw), next_h.min(ah))
    } else {
        (next_w, next_h)
    };

    let target_pw = (w * sc).round() as i32;
    let target_ph = (h * sc).round() as i32;

    let cur_pos = win.outer_position().ok();
    let cur_sz = win.outer_size().ok();
    let cur_pw = cur_sz.map(|s| s.width as i32).unwrap_or(target_pw);
    let cur_ph = cur_sz.map(|s| s.height as i32).unwrap_or(target_ph);

    let size_changed = (cur_pw - target_pw).abs() > 2 || (cur_ph - target_ph).abs() > 2;
    if size_changed {
        let _ = win.set_size(LogicalSize::new(w, h));
    }

    let (raw_x, raw_y) = if let Some(pos) = cur_pos.filter(|p| p.x > -30_000 && p.y > -30_000) {
        let dx = if (cur_pw - target_pw).abs() > 2 {
            (cur_pw - target_pw) / 2
        } else {
            0
        };
        (pos.x + dx, pos.y)
    } else if let Some((px, py)) = load_physical_pos(app, sc) {
        (px, py)
    } else {
        return;
    };

    let (clamped_x, clamped_y) =
        clamp_to_desktop_px(app, Some(win), raw_x, raw_y, target_pw, target_ph, sc);
    let moved = cur_pos.is_none_or(|p| p.x != clamped_x || p.y != clamped_y);
    if moved {
        let _ = win.set_position(PhysicalPosition::new(clamped_x, clamped_y));
        save_physical_pos(app, clamped_x, clamped_y);
    }
}

fn current_status(app: &AppHandle) -> OverlayStatus {
    let state = app.state::<OverlayState>();
    let config = state.config.lock().map(|c| c.clone()).unwrap_or_default();
    let editing = state.editing.lock().map(|e| *e).unwrap_or(false);
    OverlayStatus { config, editing, gpui_available: native::executable().is_some(),
        gpui_fallback: state.native.try_lock().is_ok_and(|n| n.failed()) }
}

// A settings click may arrive well after the last player clock sync.
fn current_payload(state: &OverlayState) -> Value {
    let Some((mut data, at)) = state.last_payload.lock().ok().and_then(|v| v.clone()) else {
        return serde_json::json!({});
    };
    if data["playing"] == true {
        let rate = data["rate"].as_f64().unwrap_or(1.);
        let pos = data["position"].as_f64().unwrap_or_default();
        data["position"] = serde_json::json!(pos + rate * at.elapsed().as_secs_f64().min(3.));
    }
    data
}

fn push_to_overlay(app: &AppHandle, relayout: bool, focus_on_edit: bool) -> Result<(), String> {
    let status = current_status(app);
    let has_window = app.get_webview_window("overlay").is_some();
    let state = app.state::<OverlayState>();
    // The editor uses a static sample. Do not push whole song timelines while moving.
    if status.editing && !relayout && state.drag.lock().is_ok_and(|d| d.is_some()) {
        return Ok(());
    }
    if !status.editing || !status.config.enabled {
        if let Ok(mut slot) = state.drag.lock() { *slot = None; }
    }
    let mut payload = current_payload(&state);
    let has_song = payload["title"]
        .as_str()
        .is_some_and(|t| !t.trim().is_empty());
    let should_show = status.config.enabled && (status.editing || has_song);
    if should_show && status.config.gpui && has_song {
        let (drawing, presented) = {
            let mut renderer = state.native.lock().map_err(|_| "renderer unavailable")?;
            let drawing = renderer.push(app, &status.config, payload.clone(), relayout, status.editing);
            (drawing, renderer.presented())
        };
        if drawing && !status.editing && (presented || !has_window) {
            if let Some(editor) = app.get_webview_window("overlay") {
                let _ = editor.hide();
                let _ = editor.destroy();
            }
            return Ok(());
        }
        if !drawing && !status.gpui_fallback {
            let _ = app.emit("overlay-state-changed", current_status(app));
        }
    } else if let Ok(mut native) = state.native.lock() {
        native.stop();
    }
    if !should_show && !has_window {
        return Ok(());
    }
    let win = ensure_overlay_window(app, &status.config)?;

    let was_visible = win.is_visible().unwrap_or(false);

    if relayout || (!was_visible && status.config.enabled) {
        let (w, h) = dimensions(&status.config, status.editing);
        clamp_overlay_position(app, &win, w, h);
    }

    let (near_top, vp) = viewport_info(app, &win);
    if let Ok(mut slot) = state.near_top.lock() {
        *slot = near_top;
    }

    if let Some(obj) = payload.as_object_mut() {
        obj.insert("editing".into(), Value::Bool(status.editing));
        obj.insert("nearTop".into(), Value::Bool(near_top));
        obj.insert("viewport".into(), vp);
        obj.insert(
            "config".into(),
            serde_json::to_value(&status.config).unwrap_or_default(),
        );
    }

    if should_show {
        if let Ok(serialized) = serde_json::to_string(&payload) {
            let js = format!("window.__ytmOverlaySetState && window.__ytmOverlaySetState({serialized});");
            let _ = win.eval(&js);
        }
        if !was_visible || relayout {
            let _ = win.unminimize();
            let _ = win.show();
            crate::now_widget::apply_window_interactive(&win, status.editing);
            if status.editing && focus_on_edit {
                let _ = win.set_focus();
            } else if !status.editing {
                crate::now_widget::ensure_topmost_no_activate(&win);
            }
        }
    } else if was_visible {
        let _ = win.hide();
    }
    Ok(())
}

async fn push_to_overlay_async(
    app: &AppHandle,
    relayout: bool,
    focus_on_edit: bool,
) -> Result<(), String> {
    let state = app.state::<OverlayState>();
    let _guard = state.push_lock.lock().await;
    push_to_overlay(app, relayout, focus_on_edit)
}

#[tauri::command]
pub async fn overlay_config(
    app: AppHandle,
    state: State<'_, OverlayState>,
    patch: Option<OverlayConfig>,
) -> Result<OverlayStatus, String> {
    if let Some(next_raw) = patch {
        let next = sanitize(next_raw);
        let file = data_path(&app, "overlay-config.json")?;
        let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        crate::resume::write(&file, &bytes)?;
        let (prev_enabled, prev_width, prev_layout, prev_font) = state
            .config
            .lock()
            .map(|c| (c.enabled, c.width, c.layout.clone(), c.font_size))
            .unwrap_or((false, 900, "horizontal".into(), 32));
        let becoming_enabled = !prev_enabled && next.enabled;
        let renderer_changed = state.config.lock().is_ok_and(|c| c.gpui != next.gpui);
        if renderer_changed || becoming_enabled {
            if let Ok(mut native)=state.native.lock(){ native.reset(); }
        }
        // A display toggle must never capture input. Only explicit edit/reset
        // commands may unlock the overlay. Keep editing when only styling changes.
        if !next.enabled || becoming_enabled {
            if let Ok(mut ed) = state.editing.lock() {
                *ed = false;
            }
        }
        let geometry_changed = renderer_changed || prev_enabled != next.enabled
            || prev_width != next.width
            || prev_layout != next.layout
            || prev_font != next.font_size;
        if let Ok(mut cfg) = state.config.lock() {
            *cfg = next;
        }
        push_to_overlay_async(&app, geometry_changed, false).await?;
        let _ = app.emit("overlay-state-changed", current_status(&app));
    }
    Ok(current_status(&app))
}

#[tauri::command]
pub fn overlay_ready(app: AppHandle) -> Value {
    let status = current_status(&app);
    let state = app.state::<OverlayState>();
    let (near_top, vp) = app
        .get_webview_window("overlay")
        .map(|w| viewport_info(&app, &w))
        .unwrap_or_else(|| {
            (
                state.near_top.lock().map(|v| *v).unwrap_or(false),
                serde_json::json!({ "left": 0, "top": 0, "width": 900, "height": 200 }),
            )
        });
    let mut payload = current_payload(&state);
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("editing".into(), Value::Bool(status.editing));
        obj.insert("nearTop".into(), Value::Bool(near_top));
        obj.insert("viewport".into(), vp);
        obj.insert(
            "config".into(),
            serde_json::to_value(&status.config).unwrap_or_default(),
        );
    }
    payload
}

#[tauri::command]
pub async fn overlay_close(app: AppHandle) -> Result<OverlayStatus, String> {
    let state = app.state::<OverlayState>();
    if let Ok(mut ed) = state.editing.lock() {
        *ed = false;
    }
    if let Ok(mut cfg) = state.config.lock() {
        cfg.enabled = false;
        if let Ok(file) = data_path(&app, "overlay-config.json") {
            if let Ok(bytes) = serde_json::to_vec(&*cfg) {
                let _ = crate::resume::write(&file, &bytes);
            }
        }
    }
    let _ = push_to_overlay_async(&app, true, false).await;
    let status = current_status(&app);
    let _ = app.emit("overlay-state-changed", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn overlay_sync(
    app: AppHandle,
    state: State<'_, OverlayState>,
    payload: Value,
) -> Result<(), String> {
    if let Ok(mut slot) = state.last_payload.lock() {
        *slot = Some((payload, std::time::Instant::now()));
    }
    let status = current_status(&app);
    if !status.config.enabled && !status.editing && app.get_webview_window("overlay").is_none() {
        return Ok(());
    }
    let _ = push_to_overlay_async(&app, false, false).await;
    Ok(())
}

#[tauri::command]
pub async fn overlay_edit(app: AppHandle) -> Result<OverlayStatus, String> {
    edit_inner_async(&app).await
}

async fn edit_inner_async(app: &AppHandle) -> Result<OverlayStatus, String> {
    let state = app.state::<OverlayState>();
    if let Ok(mut cfg) = state.config.lock() {
        if !cfg.enabled {
            cfg.enabled = true;
            if let Ok(file) = data_path(app, "overlay-config.json") {
                if let Ok(bytes) = serde_json::to_vec(&*cfg) {
                    let _ = crate::resume::write(&file, &bytes);
                }
            }
        }
    }
    if let Ok(mut ed) = state.editing.lock() {
        *ed = true;
    }
    if let Ok(mut fh) = state.fit_height.lock() {
        *fh = 0.0;
    }
    push_to_overlay_async(app, true, true).await?;
    let status = current_status(app);
    let _ = app.emit("overlay-state-changed", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn overlay_reset(app: AppHandle) -> Result<OverlayStatus, String> {
    let state = app.state::<OverlayState>();
    let cfg = {
        let mut c = state.config.lock().map_err(|_| "状态锁失败".to_string())?;
        c.enabled = true;
        if let Ok(file) = data_path(&app, "overlay-config.json") {
            if let Ok(bytes) = serde_json::to_vec(&*c) {
                let _ = crate::resume::write(&file, &bytes);
            }
        }
        c.clone()
    };
    let (w, h) = dimensions(&cfg, true);
    if let Ok(Some(m)) = app.primary_monitor() {
        let sc = m.scale_factor();
        let area = m.work_area();
        let aw = f64::from(area.size.width) / sc;
        let ah = f64::from(area.size.height) / sc;
        let clamped_w = w.min(aw);
        let clamped_h = h.min(ah);
        let pw = (clamped_w * sc).round() as i32;
        let ph = (clamped_h * sc).round() as i32;
        let px = area.position.x + ((area.size.width as i32 - pw) / 2).max(0);
        let py = area.position.y + (area.size.height as i32 - ph - (48.0 * sc).round() as i32).max(16);
        save_physical_pos(&app, px, py);
        if let Some(win) = app.get_webview_window("overlay") {
            let _ = win.set_size(LogicalSize::new(clamped_w, clamped_h));
            let _ = win.set_position(PhysicalPosition::new(px, py));
        }
    }
    if let Ok(mut ed) = state.editing.lock() {
        *ed = true;
    }
    push_to_overlay_async(&app, true, true).await?;
    let status = current_status(&app);
    let _ = app.emit("overlay-state-changed", status.clone());
    crate::logger::log_event(&app, "overlay.reset", serde_json::json!({}));
    Ok(status)
}

#[tauri::command]
pub fn overlay_fit(_app: AppHandle, _height: f64) {}

#[tauri::command]
pub fn overlay_drag(
    app: AppHandle,
    phase: String,
    origin_x: Option<f64>,
    origin_y: Option<f64>,
) -> Result<Value, String> {
    let state = app.state::<OverlayState>();
    if !state.editing.lock().map(|e| *e).unwrap_or(false) {
        return Err("请先进入歌词调整模式".into());
    }
    let win = app
        .get_webview_window("overlay")
        .ok_or_else(|| "悬浮歌词窗口未打开".to_string())?;
    drag::handle(&app, &win, &phase, (origin_x.unwrap_or_default(), origin_y.unwrap_or_default()))
}

#[tauri::command]
pub fn overlay_start_drag(win: tauri::WebviewWindow) -> Result<(), String> {
    if win.label() != "overlay" || !win.state::<OverlayState>().editing.lock().is_ok_and(|ed| *ed) {
        return Err("请先进入歌词调整模式".into());
    }
    win.start_dragging().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn overlay_nudge(app: AppHandle, dx: f64, dy: f64) {
    if !dx.is_finite() || !dy.is_finite() {
        return;
    }
    let state = app.state::<OverlayState>();
    if !state.editing.lock().map(|e| *e).unwrap_or(false) {
        return;
    }
    let Some(win) = app.get_webview_window("overlay") else {
        return;
    };
    if let (Ok(pos), Ok(sz), Ok(scale)) = (win.outer_position(), win.outer_size(), win.scale_factor()) {
        let raw_x = pos.x + (dx.clamp(-20.0, 20.0) * scale).round() as i32;
        let raw_y = pos.y + (dy.clamp(-20.0, 20.0) * scale).round() as i32;
        let (nx, ny) = clamp_to_desktop_px(&app, Some(&win), raw_x, raw_y, sz.width as i32, sz.height as i32, scale);
        let _ = win.set_position(PhysicalPosition::new(nx, ny));
        save_physical_pos(&app, nx, ny);
        let (nt, vp) = viewport_info(&app, &win);
        if let Ok(mut slot) = state.near_top.lock() {
            *slot = nt;
        }
        if let Ok(vp_json) = serde_json::to_string(&vp) {
            let _ = win.eval(&format!(
                "window.__ytmOverlaySetEdge && window.__ytmOverlaySetEdge({nt}, {vp_json});"
            ));
        }
    }
}

#[tauri::command]
pub fn overlay_offset_delta(app: AppHandle, delta: f64) {
    if !delta.is_finite() {
        return;
    }
    let _ = app.emit("overlay-lyric-offset", serde_json::json!({ "delta": delta }));
}

#[tauri::command]
pub async fn overlay_lock(app: AppHandle, toolbar_height: Option<f64>) -> Result<OverlayStatus, String> {
    lock_inner_async(&app, toolbar_height.unwrap_or(0.0)).await
}

async fn lock_inner_async(app: &AppHandle, _toolbar_height: f64) -> Result<OverlayStatus, String> {
    let state = app.state::<OverlayState>();
    if let Ok(mut d) = state.drag.lock() {
        *d = None;
    }
    if let Some(win) = app.get_webview_window("overlay") {
        if let Ok(pos) = win.outer_position() {
            save_physical_pos(app, pos.x, pos.y);
        }
    }
    if let Ok(mut ed) = state.editing.lock() {
        *ed = false;
    }
    if let Ok(mut fh) = state.fit_height.lock() {
        *fh = 0.0;
    }
    // Relinquish input before waiting for a redraw or a GPUI handoff.
    if let Some(win) = app.get_webview_window("overlay") {
        crate::now_widget::apply_window_interactive(&win, false);
        crate::now_widget::ensure_topmost_no_activate(&win);
    }
    push_to_overlay_async(app, false, false).await?;
    let status = current_status(app);
    let _ = app.emit("overlay-state-changed", status.clone());
    Ok(status)
}

pub(crate) fn toggle_enabled(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        {
            let state = app.state::<OverlayState>();
            let mut cfg = match state.config.lock() {
                Ok(c) => c,
                Err(_) => return,
            };
            cfg.enabled = !cfg.enabled;
            if !cfg.enabled {
                if let Ok(mut ed) = state.editing.lock() {
                    *ed = false;
                }
            }
            if let Ok(file) = data_path(&app, "overlay-config.json") {
                if let Ok(bytes) = serde_json::to_vec(&*cfg) {
                    let _ = crate::resume::write(&file, &bytes);
                }
            }
        }
        let _ = push_to_overlay_async(&app, true, false).await;
        let _ = app.emit("overlay-state-changed", current_status(&app));
    });
}

pub(crate) fn toggle_edit(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let is_editing = app
            .state::<OverlayState>()
            .editing
            .lock()
            .map(|e| *e)
            .unwrap_or(false);
        if is_editing {
            let _ = lock_inner_async(&app, 0.0).await;
        } else {
            let _ = edit_inner_async(&app).await;
        }
    });
}

pub(crate) fn native_overlay_open(app:&AppHandle)->bool{
    app.try_state::<OverlayState>().is_some_and(|s|s.native.try_lock().map_or(true,|n|n.active()))
}

pub(crate) fn spawn_hotkeys(app: AppHandle) {
    // Native background sync loop for floating lyrics overlay: immune to WebView2 hidden-window timer throttling
    {
        let bg_app = app.clone();
        std::thread::spawn(move || {
            let mut last_song_key = String::new();
            let mut last_playing = false;
            let mut last_pushed_pos = -10.0f64;
            let mut last_push_at = std::time::Instant::now();
            let mut last_discord_push_at = std::time::Instant::now();
            let mut last_widget_push_at = std::time::Instant::now();
            loop {
                let (native_open,native_lost)=native::health(&bg_app);
                if native_lost {
                    let app=bg_app.clone();
                    tauri::async_runtime::spawn(async move {let _=push_to_overlay_async(&app,true,false).await;});
                }
                let overlay_open = native_open || bg_app
                    .get_webview_window("overlay")
                    .and_then(|w| w.is_visible().ok())
                    .unwrap_or(false);
                let widget_open = bg_app
                    .get_webview_window("now-widget")
                    .and_then(|w| w.is_visible().ok())
                    .unwrap_or(false);
                std::thread::sleep(std::time::Duration::from_millis(if overlay_open || widget_open { 400 } else { 900 }));
                let Some(playback) = bg_app.try_state::<crate::playback::Playback>() else {
                    continue;
                };
                let requested_at = std::time::Instant::now();
                let Ok(snap) = playback.request_blocking(crate::playback::Command::Snapshot) else {
                    continue;
                };
                let song_key = snap
                    .current_song
                    .as_ref()
                    .map(|s| s.id.clone())
                    .or_else(|| snap.index.and_then(|i| snap.queue.get(i).cloned()))
                    .unwrap_or_default();
                let song_changed = song_key != last_song_key;
                let playing_changed = snap.playing != last_playing;
                let expected_pos = if last_playing {
                    last_pushed_pos + last_push_at.elapsed().as_secs_f64() * f64::from(snap.speed.max(0.25))
                } else {
                    last_pushed_pos
                };
                let pos_drifted = (snap.position - expected_pos).abs() > 0.45;

                // 1. Always keep Discord Rich Presence synced natively in Rust (independent of WebView2 timers)
                if song_changed
                    || playing_changed
                    || pos_drifted
                    || last_discord_push_at.elapsed() >= std::time::Duration::from_secs(5)
                {
                    if let Some(presence) = bg_app.try_state::<crate::discord::Presence>() {
                        presence.update(&snap);
                    }
                    last_discord_push_at = std::time::Instant::now();
                }

                // 2. Keep Now-Playing Floating Widget synced natively in Rust
                if widget_open
                    && (song_changed
                        || playing_changed
                        || pos_drifted
                        || (snap.playing && last_widget_push_at.elapsed() >= std::time::Duration::from_millis(1000)))
                {
                    crate::now_widget::sync_from_snapshot(&bg_app, &snap);
                    last_widget_push_at = std::time::Instant::now();
                }

                // 3. Keep Floating Lyrics Overlay synced natively in Rust + wake main UI on track change
                if song_changed {
                    last_song_key = song_key;
                    let _ = bg_app.emit("overlay-bg-refresh", ());
                }

                let periodic_due = overlay_open
                    && snap.playing
                    && last_push_at.elapsed() >= std::time::Duration::from_millis(1500);
                if playing_changed || pos_drifted || periodic_due || song_changed {
                    last_playing = snap.playing;
                    last_pushed_pos = snap.position;
                    last_push_at = std::time::Instant::now();
                    if overlay_open {
                        let state = bg_app.state::<OverlayState>();
                        let updated = if let Ok(mut slot) = state.last_payload.lock() {
                            // The UI may have already delivered complete lyrics for this song.
                            // Never erase them or rewind to a snapshot taken before that delivery.
                            if let Some((val, at)) = slot.as_mut().filter(|(_, at)| *at <= requested_at) {
                                *at = std::time::Instant::now();
                                if let Some(obj) = val.as_object_mut() {
                                    if song_changed && obj.get("songId").and_then(Value::as_str) != Some(last_song_key.as_str()) {
                                        let title = snap.current_song.as_ref().map(|s| s.title.clone())
                                            .unwrap_or_else(|| last_song_key.clone());
                                        let artist = snap.current_song.as_ref()
                                            .map(|s| crate::lyrics::artist_name(&s.detail).to_owned()).unwrap_or_default();
                                        obj.insert("songId".into(), Value::String(last_song_key.clone()));
                                        obj.insert("title".into(), Value::String(title));
                                        obj.insert("artist".into(), Value::String(artist));
                                        obj.insert("lines".into(), Value::Array(Vec::new()));
                                        obj.insert("synced".into(), Value::Bool(false));
                                        obj.insert("offset".into(), Value::from(0));
                                    }
                                    let offset = obj.get("offset").and_then(|v| v.as_f64()).unwrap_or(0.0);
                                    obj.insert("playing".into(), Value::Bool(snap.playing));
                                    obj.insert("rate".into(), serde_json::json!(snap.speed));
                                    obj.insert("position".into(), serde_json::json!((snap.position - offset).max(0.0)));
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        if updated {
                            let push_app = bg_app.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = push_to_overlay_async(&push_app, false, false).await;
                            });
                        }
                    }
                    if !song_changed && (playing_changed || pos_drifted) {
                        let _ = bg_app.emit("overlay-bg-refresh", ());
                    }
                }
            }
        });
    }
    std::thread::spawn(move || {
        use windows_sys::Win32::UI::{
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
            },
            WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY},
        };
        unsafe {
            // Ctrl+Alt+L (toggle lyrics overlay), Ctrl+Alt+Shift+L (toggle lyrics settings/drag)
            // Ctrl+Alt+W (toggle now-playing widget), Ctrl+Alt+Shift+W (toggle now-playing widget settings/drag)
            let ok1 = RegisterHotKey(std::ptr::null_mut(), 901, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(b'L')) != 0;
            let ok2 = RegisterHotKey(
                std::ptr::null_mut(),
                902,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                u32::from(b'L'),
            ) != 0;
            let ok3 = RegisterHotKey(std::ptr::null_mut(), 903, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(b'W')) != 0;
            let ok4 = RegisterHotKey(
                std::ptr::null_mut(),
                904,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                u32::from(b'W'),
            ) != 0;
            if !ok1 && !ok2 && !ok3 && !ok4 {
                return;
            }
            let mut msg = std::mem::zeroed::<MSG>();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_HOTKEY {
                    match msg.wParam as i32 {
                        901 => toggle_enabled(&app),
                        902 => toggle_edit(&app),
                        903 => crate::now_widget::toggle_enabled_hotkey(&app),
                        904 => crate::now_widget::toggle_edit_hotkey(&app),
                        _ => {}
                    }
                }
            }
            if ok1 {
                UnregisterHotKey(std::ptr::null_mut(), 901);
            }
            if ok2 {
                UnregisterHotKey(std::ptr::null_mut(), 902);
            }
            if ok3 {
                UnregisterHotKey(std::ptr::null_mut(), 903);
            }
            if ok4 {
                UnregisterHotKey(std::ptr::null_mut(), 904);
            }
        }
    });
}

