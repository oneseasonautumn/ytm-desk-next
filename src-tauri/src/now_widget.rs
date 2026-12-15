use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl,
    WebviewWindowBuilder,
};

fn default_font_scale() -> u32 {
    100
}
fn default_bg_opacity() -> u32 {
    92
}
fn default_color() -> String {
    "#ffffff".into()
}
fn default_true() -> bool {
    true
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct NowWidgetSettings {
    pub width: u32,
    pub opacity: u32,
    #[serde(default = "default_font_scale")]
    pub font_scale: u32,
    #[serde(default = "default_bg_opacity")]
    pub bg_opacity: u32,
    #[serde(default = "default_color")]
    pub color: String,
    pub cover: bool,
    #[serde(default = "default_true")]
    pub show_progress: bool,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

impl Default for NowWidgetSettings {
    fn default() -> Self {
        Self {
            width: 340,
            opacity: 100,
            font_scale: 100,
            bg_opacity: 92,
            color: "#ffffff".into(),
            cover: true,
            show_progress: true,
            x: None,
            y: None,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowWidgetStatus {
    pub enabled: bool,
    pub editing: bool,
    pub settings: NowWidgetSettings,
}

pub struct NowWidgetState {
    pub enabled: Mutex<bool>,
    pub editing: Mutex<bool>,
    pub settings: Mutex<NowWidgetSettings>,
    pub last_payload: Mutex<Option<Value>>,
    pub fit_height: Mutex<f64>,
    pub push_lock: tauri::async_runtime::Mutex<()>,
}

fn local_config_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|d| d.join("now-playing-widget.json"))
}

fn electron_widget_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("YTM Desk/now-playing-widget.json"))
}

fn sanitize(mut s: NowWidgetSettings) -> NowWidgetSettings {
    s.width = s.width.clamp(260, 620);
    s.opacity = s.opacity.clamp(25, 100);
    s.font_scale = s.font_scale.clamp(80, 150);
    s.bg_opacity = s.bg_opacity.clamp(0, 100);
    if !s.color.starts_with('#') || (s.color.len() != 7 && s.color.len() != 4) {
        s.color = "#ffffff".into();
    }
    s
}

fn widget_dimensions(s: &NowWidgetSettings, editing: bool, fit_h: f64) -> (f64, f64) {
    let base_w = if editing { s.width.max(320) } else { s.width };
    let scale = f64::from(s.font_scale) / 100.0;
    let bar_h = if s.show_progress { 4.0 } else { 0.0 };
    let card_h = (78.0 * scale.max(0.85)).round() + 10.0 + bar_h;
    let h = if editing {
        fit_h.max(card_h + 196.0).min(520.0)
    } else {
        card_h
    };
    (f64::from(base_w), h)
}

impl NowWidgetState {
    pub fn load(app: &AppHandle) -> Self {
        let local_path = local_config_path(app);
        let settings = local_path
            .as_ref()
            .and_then(|p| fs::read(p).ok())
            .or_else(|| electron_widget_path().and_then(|p| fs::read(p).ok()))
            .and_then(|b| serde_json::from_slice::<NowWidgetSettings>(&b).ok())
            .map(sanitize)
            .unwrap_or_default();

        if let Some(p) = local_path {
            if !p.exists() {
                if let Ok(bytes) = serde_json::to_vec(&settings) {
                    let _ = crate::resume::write(&p, &bytes);
                }
            }
        }
        Self {
            enabled: Mutex::new(false),
            editing: Mutex::new(false),
            settings: Mutex::new(settings),
            last_payload: Mutex::new(None),
            fit_height: Mutex::new(0.0),
            push_lock: tauri::async_runtime::Mutex::new(()),
        }
    }
}

fn save_settings(app: &AppHandle, s: &NowWidgetSettings) {
    if let Some(p) = local_config_path(app) {
        if let Ok(bytes) = serde_json::to_vec(s) {
            let _ = crate::resume::write(&p, &bytes);
        }
    }
}

pub(crate) fn current_status(app: &AppHandle) -> NowWidgetStatus {
    let st = app.state::<NowWidgetState>();
    NowWidgetStatus {
        enabled: st.enabled.lock().map(|v| *v).unwrap_or(false),
        editing: st.editing.lock().map(|v| *v).unwrap_or(false),
        settings: st.settings.lock().map(|v| v.clone()).unwrap_or_default(),
    }
}

fn clamp_bounds(app: &AppHandle, win: Option<&tauri::WebviewWindow>, x: Option<f64>, y: Option<f64>, w: f64, h: f64) -> (f64, f64) {
    let monitor = win
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let scale = m.scale_factor();
        let area = m.work_area();
        let ax = f64::from(area.position.x) / scale;
        let ay = f64::from(area.position.y) / scale;
        let aw = f64::from(area.size.width) / scale;
        let ah = f64::from(area.size.height) / scale;
        let def_x = ax + (aw - w - 24.0).max(0.0);
        let def_y = ay + 40.0;
        let rx = x.filter(|v| v.is_finite()).unwrap_or(def_x);
        let ry = y.filter(|v| v.is_finite()).unwrap_or(def_y);
        return (
            rx.clamp(ax, (ax + aw - w).max(ax)),
            ry.clamp(ay, (ay + ah - h).max(ay)),
        );
    }
    (x.unwrap_or(40.0), y.unwrap_or(40.0))
}

pub(crate) fn ensure_topmost_no_activate(win: &tauri::WebviewWindow) {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
        };
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                SetWindowPos(
                    hwnd.0 as _,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

pub(crate) fn apply_window_interactive(win: &tauri::WebviewWindow, interactive: bool) {
    let _ = win.set_ignore_cursor_events(!interactive);
    let _ = win.set_focusable(interactive);
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, WS_EX_NOACTIVATE,
            WS_EX_TRANSPARENT,
        };
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                let raw = hwnd.0 as _;
                let cur = GetWindowLongPtrW(raw, GWL_EXSTYLE);
                let flags = (WS_EX_TRANSPARENT | WS_EX_NOACTIVATE) as isize;
                let next = if interactive { cur & !flags } else { cur | flags };
                if next != cur {
                    SetWindowLongPtrW(raw, GWL_EXSTYLE, next);
                }
                SetWindowPos(
                    raw,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
}

fn ensure_widget_window(app: &AppHandle, s: &NowWidgetSettings, editing: bool) -> Result<tauri::WebviewWindow, String> {
    if let Some(existing) = app.get_webview_window("now-widget") {
        return Ok(existing);
    }
    let (w, h) = widget_dimensions(s, editing, 0.0);
    let (x, y) = clamp_bounds(app, None, s.x, s.y, w, h);

    let win = WebviewWindowBuilder::new(app, "now-widget", WebviewUrl::App("now-widget.html".into()))
        .title("YTM Desk · 当前歌曲悬浮窗")
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .resizable(false)
        .visible(false)
        .inner_size(w, h)
        .position(x, y)
        .build()
        .map_err(|e| e.to_string())?;

    let app_handle = app.clone();
    win.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            tauri::async_runtime::spawn(now_widget_close(app_handle.clone()));
        }
        tauri::WindowEvent::Moved(_) => {
            let st = app_handle.state::<NowWidgetState>();
            let editing = st.editing.lock().map(|v| *v).unwrap_or(false);
            if editing {
                if let Some(w) = app_handle.get_webview_window("now-widget") {
                    if !w.is_visible().unwrap_or(false) {
                        return;
                    }
                    if let (Ok(pos), Ok(scale)) = (w.outer_position(), w.scale_factor()) {
                        if let Ok(mut cfg) = st.settings.lock() {
                            cfg.x = Some(f64::from(pos.x) / scale);
                            cfg.y = Some(f64::from(pos.y) / scale);
                            save_settings(&app_handle, &cfg);
                        }
                    }
                }
            }
        }
        _ => {}
    });

    Ok(win)
}

fn push_widget(app: &AppHandle, relayout: bool, focus_on_edit: bool) -> Result<(), String> {
    let status = current_status(app);
    if !status.enabled {
        if let Some(win) = app.get_webview_window("now-widget") {
            let _ = win.hide();
        }
        return Ok(());
    }
    let win = ensure_widget_window(app, &status.settings, status.editing)?;
    let st = app.state::<NowWidgetState>();
    let was_visible = win.is_visible().unwrap_or(false);

    if relayout || !was_visible {
        let fit_h = st.fit_height.lock().ok().map(|v| *v).unwrap_or(0.0);
        let (w, h) = widget_dimensions(&status.settings, status.editing, fit_h);
        let cur_pos = win
            .outer_position()
            .ok()
            .zip(win.scale_factor().ok())
            .map(|(p, sc)| (f64::from(p.x) / sc, f64::from(p.y) / sc));
        let (cx, cy) = clamp_bounds(
            app,
            Some(&win),
            cur_pos.map(|p| p.0).or(status.settings.x),
            cur_pos.map(|p| p.1).or(status.settings.y),
            w,
            h,
        );
        let _ = win.set_size(LogicalSize::new(w, h));
        let _ = win.set_position(LogicalPosition::new(cx, cy));
    }

    let mut payload = st
        .last_payload
        .lock()
        .ok()
        .and_then(|v| v.clone())
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("editing".into(), Value::Bool(status.editing));
        obj.insert(
            "settings".into(),
            serde_json::to_value(&status.settings).unwrap_or_default(),
        );
    }
    if let Ok(serialized) = serde_json::to_string(&payload) {
        let js = format!("window.__ytmNowWidgetSetState && window.__ytmNowWidgetSetState({serialized});");
        let _ = win.eval(&js);
    }
    if !was_visible || relayout {
        let _ = win.unminimize();
        let _ = win.show();
        apply_window_interactive(&win, status.editing);
        if status.editing && focus_on_edit {
            let _ = win.set_focus();
        } else if !status.editing {
            ensure_topmost_no_activate(&win);
        }
    }
    Ok(())
}

async fn push_widget_async(app: &AppHandle, relayout: bool, focus_on_edit: bool) -> Result<(), String> {
    let st = app.state::<NowWidgetState>();
    let _guard = st.push_lock.lock().await;
    push_widget(app, relayout, focus_on_edit)
}

#[tauri::command]
pub fn now_widget_ready(app: AppHandle) -> Value {
    let status = current_status(&app);
    let st = app.state::<NowWidgetState>();
    let mut payload = st
        .last_payload
        .lock()
        .ok()
        .and_then(|v| v.clone())
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("editing".into(), Value::Bool(status.editing));
        obj.insert(
            "settings".into(),
            serde_json::to_value(&status.settings).unwrap_or_default(),
        );
    }
    payload
}

#[tauri::command]
pub fn now_widget_status(app: AppHandle) -> NowWidgetStatus {
    current_status(&app)
}

#[tauri::command]
pub async fn now_widget_toggle(app: AppHandle) -> Result<NowWidgetStatus, String> {
    let st = app.state::<NowWidgetState>();
    let prev_enabled = st.enabled.lock().map_err(|_| "状态锁失败".to_string()).map(|v| *v)?;
    let next_enabled = !prev_enabled;
    {
        let mut en = st.enabled.lock().map_err(|_| "状态锁失败".to_string())?;
        *en = next_enabled;
    }
    if next_enabled {
        if let Ok(mut ed) = st.editing.lock() {
            *ed = false;
        }
        if let Ok(mut fh) = st.fit_height.lock() {
            *fh = 0.0;
        }
    }
    if let Err(err) = push_widget_async(&app, true, false).await {
        if let Ok(mut en) = st.enabled.lock() {
            *en = prev_enabled;
        }
        crate::logger::log_event(&app, "now_widget.open_error", serde_json::json!({ "error": err }));
        return Err(err);
    }
    let status = current_status(&app);
    let _ = app.emit("now-widget-state-changed", status.clone());
    Ok(status)
}

pub(crate) fn toggle_enabled_hotkey(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = now_widget_toggle(app).await;
    });
}

pub(crate) fn toggle_edit_hotkey(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let cur = current_status(&app);
        if cur.enabled && cur.editing {
            let _ = now_widget_lock(app).await;
        } else {
            let _ = now_widget_edit(app).await;
        }
    });
}

#[tauri::command]
pub async fn now_widget_edit(app: AppHandle) -> Result<NowWidgetStatus, String> {
    let st = app.state::<NowWidgetState>();
    if let Ok(mut en) = st.enabled.lock() {
        *en = true;
    }
    if let Ok(mut ed) = st.editing.lock() {
        *ed = true;
    }
    if let Err(err) = push_widget_async(&app, true, true).await {
        crate::logger::log_event(&app, "now_widget.edit_error", serde_json::json!({ "error": err }));
        return Err(err);
    }
    let status = current_status(&app);
    let _ = app.emit("now-widget-state-changed", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn now_widget_lock(app: AppHandle) -> Result<NowWidgetStatus, String> {
    let st = app.state::<NowWidgetState>();
    if let Some(win) = app.get_webview_window("now-widget") {
        if let (Ok(pos), Ok(scale)) = (win.outer_position(), win.scale_factor()) {
            if let Ok(mut cfg) = st.settings.lock() {
                cfg.x = Some(f64::from(pos.x) / scale);
                cfg.y = Some(f64::from(pos.y) / scale);
                save_settings(&app, &cfg);
            }
        }
    }
    if let Ok(mut ed) = st.editing.lock() {
        *ed = false;
    }
    if let Ok(mut fh) = st.fit_height.lock() {
        *fh = 0.0;
    }
    let _ = push_widget_async(&app, true, false).await;
    let status = current_status(&app);
    let _ = app.emit("now-widget-state-changed", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn now_widget_close(app: AppHandle) -> Result<NowWidgetStatus, String> {
    let st = app.state::<NowWidgetState>();
    if let Some(win) = app.get_webview_window("now-widget") {
        if let (Ok(pos), Ok(scale)) = (win.outer_position(), win.scale_factor()) {
            if let Ok(mut cfg) = st.settings.lock() {
                cfg.x = Some(f64::from(pos.x) / scale);
                cfg.y = Some(f64::from(pos.y) / scale);
                save_settings(&app, &cfg);
            }
        }
        let _ = win.hide();
    }
    if let Ok(mut en) = st.enabled.lock() {
        *en = false;
    }
    let status = current_status(&app);
    let _ = app.emit("now-widget-state-changed", status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn now_widget_config(
    app: AppHandle,
    width: Option<u32>,
    opacity: Option<u32>,
    font_scale: Option<u32>,
    bg_opacity: Option<u32>,
    color: Option<String>,
    cover: Option<bool>,
    show_progress: Option<bool>,
) -> Result<NowWidgetStatus, String> {
    let st = app.state::<NowWidgetState>();
    let mut size_changed = false;
    if let Ok(mut cfg) = st.settings.lock() {
        let prev = cfg.clone();
        if let Some(w) = width {
            cfg.width = w;
        }
        if let Some(op) = opacity {
            cfg.opacity = op;
        }
        if let Some(fs) = font_scale {
            cfg.font_scale = fs;
        }
        if let Some(bo) = bg_opacity {
            cfg.bg_opacity = bo;
        }
        if let Some(cl) = color {
            cfg.color = cl;
        }
        if let Some(c) = cover {
            cfg.cover = c;
        }
        if let Some(sp) = show_progress {
            cfg.show_progress = sp;
        }
        *cfg = sanitize(cfg.clone());
        size_changed = prev.width != cfg.width
            || prev.font_scale != cfg.font_scale
            || prev.show_progress != cfg.show_progress;
        save_settings(&app, &cfg);
    }
    push_widget_async(&app, size_changed, false).await?;
    let status = current_status(&app);
    let _ = app.emit("now-widget-state-changed", status.clone());
    Ok(status)
}

#[tauri::command]
pub fn now_widget_fit(app: AppHandle, height: f64) {
    if !height.is_finite() {
        return;
    }
    let st = app.state::<NowWidgetState>();
    let clamped = height.clamp(80.0, 540.0);
    if let Ok(mut slot) = st.fit_height.lock() {
        if (*slot - clamped).abs() < 4.0 {
            return;
        }
        *slot = clamped;
    }
    let status = current_status(&app);
    if !status.enabled {
        return;
    }
    if let Some(win) = app.get_webview_window("now-widget") {
        let (w, base_h) = widget_dimensions(&status.settings, status.editing, clamped);
        let h = if status.editing { clamped.max(base_h) } else { clamped.max(80.0) };
        let cur_pos = win
            .outer_position()
            .ok()
            .zip(win.scale_factor().ok())
            .map(|(p, sc)| (f64::from(p.x) / sc, f64::from(p.y) / sc));
        let (cx, cy) = clamp_bounds(
            &app,
            Some(&win),
            cur_pos.map(|p| p.0).or(status.settings.x),
            cur_pos.map(|p| p.1).or(status.settings.y),
            w,
            h,
        );
        let _ = win.set_size(LogicalSize::new(w, h));
        let _ = win.set_position(LogicalPosition::new(cx, cy));
    }
}

#[tauri::command]
pub fn now_widget_start_drag(win: tauri::WebviewWindow) -> Result<(), String> {
    apply_window_interactive(&win, true);
    win.start_dragging().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn now_widget_nudge(app: AppHandle, dx: f64, dy: f64) {
    if !dx.is_finite() || !dy.is_finite() {
        return;
    }
    let st = app.state::<NowWidgetState>();
    if !st.editing.lock().map(|e| *e).unwrap_or(false) {
        return;
    }
    let Some(win) = app.get_webview_window("now-widget") else {
        return;
    };
    if let (Ok(pos), Ok(scale)) = (win.outer_position(), win.scale_factor()) {
        let nx = f64::from(pos.x) / scale + dx.clamp(-20.0, 20.0);
        let ny = f64::from(pos.y) / scale + dy.clamp(-20.0, 20.0);
        let _ = win.set_position(LogicalPosition::new(nx, ny));
        if let Ok(mut cfg) = st.settings.lock() {
            cfg.x = Some(nx);
            cfg.y = Some(ny);
            save_settings(&app, &cfg);
        }
    }
}

#[tauri::command]
pub async fn now_widget_sync(app: AppHandle, payload: Value) -> Result<(), String> {
    let st = app.state::<NowWidgetState>();
    if let Ok(mut slot) = st.last_payload.lock() {
        *slot = Some(payload);
    }
    if current_status(&app).enabled {
        let _ = push_widget_async(&app, false, false).await;
    }
    Ok(())
}

pub(crate) fn sync_from_snapshot(app: &AppHandle, snap: &crate::playback::Snapshot) {
    if !current_status(app).enabled {
        return;
    }
    let Some(win) = app.get_webview_window("now-widget") else {
        return;
    };
    if !win.is_visible().unwrap_or(false) {
        return;
    }
    let st = app.state::<NowWidgetState>();
    let title = snap
        .current_song
        .as_ref()
        .map(|s| s.title.clone())
        .or_else(|| snap.index.and_then(|i| snap.queue.get(i).cloned()))
        .unwrap_or_else(|| "等待播放".into());
    let artist = snap
        .current_song
        .as_ref()
        .map(|s| s.detail.clone())
        .unwrap_or_default();
    let cover = snap
        .current_song
        .as_ref()
        .map(|s| s.cover.clone())
        .unwrap_or_default();
    let accent = st
        .last_payload
        .lock()
        .ok()
        .and_then(|slot| {
            slot.as_ref()
                .and_then(|v| v.get("accent").and_then(|a| a.as_str()).map(String::from))
        });
    let mut payload = serde_json::json!({
        "title": title,
        "artist": artist,
        "cover": cover,
        "playing": snap.playing,
        "position": snap.position,
        "duration": snap.duration.unwrap_or(0.0),
    });
    if let (Some(acc), Some(obj)) = (accent, payload.as_object_mut()) {
        obj.insert("accent".into(), Value::String(acc));
    }
    if let Ok(mut slot) = st.last_payload.lock() {
        *slot = Some(payload);
    }
    let push_app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = push_widget_async(&push_app, false, false).await;
    });
}
