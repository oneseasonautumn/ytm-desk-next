use crate::playback::{Command, Playback};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::PathBuf, sync::Mutex};
use tauri::{
    AppHandle, Manager, State, WebviewWindow,
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_dialog::DialogExt;
use windows_sys::Win32::UI::{
    Shell::{
        NIF_ICON, NIF_INFO, NIF_TIP, NIIF_NOSOUND, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW, Shell_NotifyIconW,
    },
    WindowsAndMessaging::{IDI_APPLICATION, LoadIconW},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE},
};

const TRAY: &str = "ytm-desk-next";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_NAME: &str = "YTM Desk Next";
const NOTIFICATION: u32 = 0x5954_4d44;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Preferences {
    pub close_to_tray: bool,
    pub notifications: bool,
    pub notify_focused: bool,
    pub play_on_start: bool,
    pub start_minimized: bool,
    pub system_titlebar: bool,
    pub zoom: u16,
    pub offline_mode: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            close_to_tray: false,
            notifications: false,
            notify_focused: false,
            play_on_start: false,
            start_minimized: false,
            system_titlebar: false,
            zoom: 100,
            offline_mode: false,
        }
    }
}

pub(crate) struct DesktopSettings(Mutex<Preferences>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    preferences: Preferences,
    autostart: bool,
    custom_icon: bool,
}

fn data(app: &AppHandle, name: &str) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|path| path.join(name))
        .map_err(|_| "找不到应用数据目录".into())
}

fn autostart_enabled() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN, KEY_QUERY_VALUE)
        .ok()
        .and_then(|key| key.get_value::<String, _>(STARTUP_NAME).ok())
        .is_some()
}

fn set_autostart(enabled: bool) -> Result<(), String> {
    let registry = RegKey::predef(HKEY_CURRENT_USER);
    let run = registry
        .create_subkey_with_flags(RUN, KEY_SET_VALUE)
        .map_err(|_| "无法访问当前用户的启动项")?
        .0;
    if enabled {
        let path = std::env::current_exe().map_err(|_| "找不到当前程序路径")?;
        let command = format!("\"{}\" --autostart", path.display());
        if command.encode_utf16().count() > 259 {
            return Err("程序路径太长，无法注册开机启动".into());
        }
        run.set_value(STARTUP_NAME, &command)
            .map_err(|_| "无法写入开机启动项".into())
    } else {
        match run.delete_value(STARTUP_NAME) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("无法关闭开机启动".into()),
        }
    }
}

impl DesktopSettings {
    pub fn load(app: &AppHandle) -> Self {
        let preferences = data(app, "desktop-preferences.json")
            .ok()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Preferences>(&bytes).ok())
            .unwrap_or_default();
        Self(Mutex::new(Preferences {
            zoom: preferences.zoom.clamp(75, 135),
            ..preferences
        }))
    }

    pub fn current(&self) -> Preferences {
        self.0.lock().map(|value| *value).unwrap_or_default()
    }
}

pub(crate) fn is_offline_mode(app: &AppHandle) -> bool {
    app.try_state::<DesktopSettings>()
        .is_some_and(|settings| settings.current().offline_mode)
}

#[tauri::command]
pub(crate) async fn set_offline_mode(
    app: AppHandle,
    state: State<'_, DesktopSettings>,
    enabled: bool,
) -> Result<bool, String> {
    let mut next = state.current();
    next.offline_mode = enabled;
    let file = data(&app, "desktop-preferences.json")?;
    let bytes = serde_json::to_vec(&next).map_err(|_| "无法保存桌面设置")?;
    crate::resume::write(&file, &bytes)?;
    *state.0.lock().map_err(|_| "无法应用桌面设置")? = next;
    crate::stream_mode::notify_offline_mode_changed(enabled);
    Ok(enabled)
}

pub(crate) fn setup(app: &AppHandle) -> tauri::Result<()> {
    let preferences = app.state::<DesktopSettings>().current();
    let show = MenuItem::with_id(app, "show", "打开 YTM Desk Next", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "播放／暂停", true, None::<&str>)?;
    let overlay_toggle = MenuItem::with_id(app, "overlay_toggle", "开关桌面歌词", true, None::<&str>)?;
    let overlay_edit = MenuItem::with_id(app, "overlay_edit", "调整桌面歌词位置", true, None::<&str>)?;
    let widget_toggle = MenuItem::with_id(app, "widget_toggle", "开关当前歌曲悬浮窗", true, None::<&str>)?;
    let widget_edit = MenuItem::with_id(app, "widget_edit", "调整当前歌曲悬浮窗", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 YTM Desk Next", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &toggle,
            &overlay_toggle,
            &overlay_edit,
            &widget_toggle,
            &widget_edit,
            &quit,
        ],
    )?;
    let mut builder = TrayIconBuilder::with_id(TRAY)
        .tooltip("YTM Desk Next")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_window(app),
            "toggle" => app.state::<Playback>().post(Command::Toggle),
            "overlay_toggle" => crate::overlay::toggle_enabled(app),
            "overlay_edit" => crate::overlay::toggle_edit(app),
            "widget_toggle" => {
                tauri::async_runtime::spawn(crate::now_widget::now_widget_toggle(app.clone()));
            }
            "widget_edit" => {
                tauri::async_runtime::spawn(crate::now_widget::now_widget_edit(app.clone()));
            }
            "quit" => {
                app.state::<Playback>().checkpoint();
                remove_notice(app);
                app.exit(0);
            }
            _ => (),
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = window_icon(app) {
        builder = builder.icon(icon);
    }
    builder.build(app)?.set_visible(preferences.close_to_tray)?;
    if let Some(window) = app.get_webview_window("main") {
        window.set_decorations(preferences.system_titlebar)?;
        window.set_zoom(f64::from(preferences.zoom) / 100.0)?;
        if let Some(icon) = window_icon(app) {
            window.set_icon(icon)?;
        }
        if preferences.start_minimized && std::env::args_os().any(|arg| arg == "--autostart") {
            window.minimize()?;
            crate::power_save::set_background_mode(app, true);
        }
    }
    Ok(())
}

pub(crate) fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        crate::power_save::set_background_mode(app, false);
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        #[cfg(target_os = "windows")]
        if let Ok(hwnd) = window.hwnd() {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                    hwnd.0 as _,
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_RESTORE,
                );
                windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd.0 as _);
            }
        }
    }
}

fn status(app: &AppHandle, preferences: Preferences) -> Status {
    Status {
        preferences,
        autostart: autostart_enabled(),
        custom_icon: data(app, "window-icon.png").is_ok_and(|path| path.is_file()),
    }
}

#[tauri::command]
pub(crate) async fn desktop_settings(
    app: AppHandle,
    state: State<'_, DesktopSettings>,
    preferences: Option<Preferences>,
    autostart: Option<bool>,
) -> Result<Status, String> {
    let old = state.current();
    if let Some(value) = preferences {
        if !(75..=135).contains(&value.zoom) {
            return Err("缩放需介于 75% 与 135% 之间".into());
        }
        let file = data(&app, "desktop-preferences.json")?;
        let bytes = serde_json::to_vec(&value).map_err(|_| "无法保存桌面设置")?;
        let window = app.get_webview_window("main").ok_or("窗口未就绪")?;
        let apply = |previous: Preferences, next: Preferences| -> tauri::Result<()> {
            if previous.system_titlebar != next.system_titlebar {
                window.set_decorations(next.system_titlebar)?;
            }
            if previous.zoom != next.zoom {
                window.set_zoom(f64::from(next.zoom) / 100.0)?;
            }
            if previous.close_to_tray != next.close_to_tray
                && let Some(tray) = app.tray_by_id(TRAY)
            {
                tray.set_visible(next.close_to_tray)?;
            }
            Ok(())
        };
        if let Err(error) = apply(old, value)
            .map_err(|e| e.to_string())
            .and_then(|()| crate::resume::write(&file, &bytes))
        {
            let _ = apply(value, old);
            return Err(error);
        }
        *state.0.lock().map_err(|_| "无法应用桌面设置")? = value;
        if value.offline_mode != old.offline_mode {
            crate::stream_mode::notify_offline_mode_changed(value.offline_mode);
        }
        if !value.notifications && old.notifications {
            remove_notice(&app);
        }
    }
    if let Some(enabled) = autostart {
        set_autostart(enabled)?;
    }
    Ok(status(&app, state.current()))
}

#[tauri::command]
pub(crate) fn window_control(window: WebviewWindow, action: &str) -> Result<(), String> {
    match action {
        "minimize" => {
            let res = window.minimize();
            if res.is_ok() {
                crate::power_save::set_background_mode(window.app_handle(), true);
            }
            res
        }
        "maximize" => {
            if window.is_maximized().unwrap_or(false) {
                window.unmaximize()
            } else {
                window.maximize()
            }
        }
        "close" => window.close(),
        "mini_enter" => {
            if window.is_maximized().unwrap_or(false) {
                let _ = window.unmaximize();
            }
            let _ = window.set_min_size(Some(tauri::LogicalSize::new(360.0_f64, 124.0_f64)));
            let _ = window.set_always_on_top(true);
            window.set_size(tauri::LogicalSize::new(430.0_f64, 148.0_f64))
        }
        "mini_exit" => {
            let _ = window.set_always_on_top(false);
            let _ = window.set_min_size(Some(tauri::LogicalSize::new(720.0_f64, 480.0_f64)));
            window.set_size(tauri::LogicalSize::new(1180.0_f64, 760.0_f64))
        }
        _ => return Err("未知的窗口操作".into()),
    }
    .map_err(|error| error.to_string())
}

fn png_icon(bytes: &[u8]) -> Result<Image<'static>, String> {
    if bytes.len() < 24
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.get(12..16) != Some(b"IHDR")
    {
        return Err("请选择有效的 PNG 图标".into());
    }
    for offset in [16, 20] {
        let size = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap());
        if !(1..=1024).contains(&size) {
            return Err("图标不能超过 1024 × 1024 像素".into());
        }
    }
    Image::from_bytes(bytes)
        .map(|image| image.to_owned())
        .map_err(|_| "无法读取 PNG 图标".into())
}

fn window_icon(app: &AppHandle) -> Option<Image<'static>> {
    data(app, "window-icon.png")
        .ok()
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| png_icon(&bytes).ok())
        .or_else(|| app.default_window_icon().cloned().map(Image::to_owned))
}

#[tauri::command]
pub(crate) async fn desktop_icon(app: AppHandle, reset: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file = data(&app, "window-icon.png")?;
        if reset {
            match fs::remove_file(&file) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(_) => return Err("无法删除自定义图标".into()),
            }
        } else {
            let mut picker = app.dialog().file().add_filter("PNG", &["png"]);
            if let Some(window) = app.get_webview_window("main") {
                picker = picker.set_parent(&window);
            }
            let Some(path) = picker
                .blocking_pick_file()
                .and_then(|path| path.into_path().ok())
            else {
                return Ok(file.is_file());
            };
            let mut bytes = Vec::new();
            fs::File::open(path)
                .map_err(|_| "打不开所选图标")?
                .take(8 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "无法读取图标")?;
            if bytes.len() > 8 * 1024 * 1024 {
                return Err("图标文件不能超过 8 MB".into());
            }
            png_icon(&bytes)?;
            crate::resume::write(&file, &bytes)?;
        }
        if let Some(icon) = window_icon(&app) {
            if let Some(window) = app.get_webview_window("main") {
                window.set_icon(icon.clone()).map_err(|e| e.to_string())?;
            }
            if let Some(tray) = app.tray_by_id(TRAY) {
                tray.set_icon(Some(icon)).map_err(|e| e.to_string())?;
            }
        }
        Ok(file.is_file())
    })
    .await
    .map_err(|_| "图标任务已停止")?
}

fn notification_data(app: &AppHandle) -> Option<NOTIFYICONDATAW> {
    let hwnd = app.get_webview_window("main")?.hwnd().ok()?;
    Some(NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd.0,
        uID: NOTIFICATION,
        ..Default::default()
    })
}

pub(crate) fn remove_notice(app: &AppHandle) {
    if let Some(notice) = notification_data(app) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &notice);
        }
    }
}

pub(crate) fn notify(app: &AppHandle, title: &str, artist: &str, focused: bool) {
    if !focused
        && app
            .get_webview_window("main")
            .is_some_and(|window| window.is_focused().unwrap_or(false))
    {
        return;
    }
    let Some(mut notice) = notification_data(app) else {
        return;
    };
    let text = |buffer: &mut [u16], value: &str| {
        let length = buffer.len() - 1;
        for (target, source) in buffer[..length]
            .iter_mut()
            .zip(value.encode_utf16().take(length))
        {
            *target = source;
        }
    };
    notice.uFlags = NIF_INFO;
    notice.dwInfoFlags = NIIF_NOSOUND;
    text(&mut notice.szInfoTitle, "YTM Desk Next");
    let details = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{title} · {artist}")
    };
    text(&mut notice.szInfo, &details);
    if unsafe { Shell_NotifyIconW(NIM_MODIFY, &notice) } == 0 {
        notice.uFlags |= NIF_ICON | NIF_TIP;
        notice.hIcon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
        text(&mut notice.szTip, "YTM Desk Next");
        if unsafe { Shell_NotifyIconW(NIM_ADD, &notice) } != 0 {
            unsafe {
                Shell_NotifyIconW(NIM_MODIFY, &notice);
            }
        }
    }
}

#[tauri::command]
pub(crate) fn wallpaper_palette(app: AppHandle) -> Result<Option<String>, String> {
    let directory = app.path().config_dir().map_err(|_| "找不到配置目录")?;
    for file in [
        directory.join("YTM Desk Next/matugen.css"),
        directory.join("limusic/matugen.css"),
    ] {
        let mut input = match fs::File::open(file) {
            Ok(input) => input,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err("无法打开壁纸调色文件".into()),
        };
        let mut text = String::new();
        input
            .by_ref()
            .take(64 * 1024 + 1)
            .read_to_string(&mut text)
            .map_err(|_| "无法读取壁纸调色文件")?;
        if text.len() > 64 * 1024 {
            return Err("壁纸调色文件过大".into());
        }
        return Ok(Some(text));
    }
    Ok(None)
}

#[tauri::command]
pub(crate) async fn artwork_accent(
    app: AppHandle,
    cover: String,
    light: bool,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use base64::Engine as _;
        let data = if let Some(b64) = cover
            .strip_prefix("data:image/")
            .and_then(|rest| rest.split_once(";base64,"))
            .map(|(_, payload)| payload)
        {
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|_| "无法解码本地封面")?
        } else if cover.starts_with("file://") || std::path::Path::new(&cover).is_absolute() {
            let path_str = cover.strip_prefix("file://").unwrap_or(&cover);
            std::fs::read(path_str).map_err(|_| "无法读取本地封面")?
        } else {
            if is_offline_mode(&app) {
                return Ok(None);
            }
            let Some(url) = crate::discord::cover_url(&cover).filter(|url| url.len() <= 2048) else {
                return Ok(None);
            };
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(6)))
                .max_redirects(3)
                .build()
                .into();
            agent
                .get(url)
                .call()
                .map_err(|_| "无法读取歌曲封面")?
                .body_mut()
                .with_config()
                .limit(2 * 1024 * 1024)
                .read_to_vec()
                .map_err(|_| "无法读取封面")?
        };
        let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
            .with_guessed_format()
            .map_err(|_| "封面格式不支持")?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2048);
        limits.max_image_height = Some(2048);
        limits.max_alloc = Some(20 * 1024 * 1024);
        reader.limits(limits);
        let image = reader
            .decode()
            .map_err(|_| "无法解码封面")?
            .thumbnail(40, 40)
            .to_rgba8();
        let mut buckets = [(0u32, 0u32, 0u32, 0u32); 64];
        let mut avg_color = (0u32, 0u32, 0u32, 0u32);
        for pixel in image.pixels() {
            let [r, g, b, a] = pixel.0;
            if a < 160 {
                continue;
            }
            avg_color.0 += 1;
            avg_color.1 += u32::from(r);
            avg_color.2 += u32::from(g);
            avg_color.3 += u32::from(b);
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            if max < 48 || min > 217 || max - min < 23 {
                continue;
            }
            let group = &mut buckets[((r / 64) * 16 + (g / 64) * 4 + (b / 64)) as usize];
            group.0 += 1;
            group.1 += u32::from(r);
            group.2 += u32::from(g);
            group.3 += u32::from(b);
        }
        let Some((n, r, g, b)) = buckets
            .into_iter()
            .max_by_key(|bucket| bucket.0)
            .filter(|bucket| bucket.0 > 0)
            .or_else(|| {
                if avg_color.0 > 0 {
                    Some(avg_color)
                } else {
                    None
                }
            })
        else {
            return Ok(None);
        };
        let [r, g, b] = [r / n, g / n, b / n].map(|channel| {
            if light {
                channel * 66 / 100
            } else {
                (channel * 64 + 255 * 36) / 100
            }
        });
        Ok(Some(format!("#{r:02x}{g:02x}{b:02x}")))
    })
    .await
    .map_err(|_| "取色任务已停止")?
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub is_current: bool,
}

#[derive(Clone)]
struct SavedMainBounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

static SAVED_IMMERSIVE_BOUNDS: std::sync::Mutex<Option<SavedMainBounds>> =
    std::sync::Mutex::new(None);
static SUPPRESSED_WIDGETS: std::sync::Mutex<(bool, bool)> = std::sync::Mutex::new((false, false));

#[tauri::command]
pub(crate) fn list_monitors(app: AppHandle) -> Result<Vec<MonitorInfo>, String> {
    let Some(win) = app.get_webview_window("main") else {
        return Ok(Vec::new());
    };
    let current = win.current_monitor().ok().flatten();
    let cur_pos = current.as_ref().map(|m| (m.position().x, m.position().y));
    let monitors = win.available_monitors().map_err(|e| e.to_string())?;
    Ok(monitors
        .into_iter()
        .enumerate()
        .map(|(idx, m)| {
            let pos = m.position();
            let size = m.size();
            let name = m
                .name()
                .map(|s| s.to_owned())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("显示器 {}", idx + 1));
            MonitorInfo {
                index: idx,
                name,
                width: size.width,
                height: size.height,
                x: pos.x,
                y: pos.y,
                is_current: cur_pos == Some((pos.x, pos.y)),
            }
        })
        .collect())
}

#[tauri::command]
pub(crate) fn immersive_display_mode(
    app: AppHandle,
    monitor_index: Option<usize>,
    fullscreen: bool,
) -> Result<(), String> {
    let Some(win) = app.get_webview_window("main") else {
        return Ok(());
    };
    if monitor_index.is_some() || fullscreen {
        if let Ok(mut saved) = SAVED_IMMERSIVE_BOUNDS.lock() {
            if saved.is_none() {
                if let (Ok(pos), Ok(size)) = (win.outer_position(), win.outer_size()) {
                    *saved = Some(SavedMainBounds {
                        x: pos.x,
                        y: pos.y,
                        width: size.width,
                        height: size.height,
                        maximized: win.is_maximized().unwrap_or(false),
                    });
                }
            }
        }
        if let Some(idx) = monitor_index {
            let monitors = win.available_monitors().map_err(|e| e.to_string())?;
            if let Some(target) = monitors.get(idx) {
                let _ = win.set_fullscreen(false);
                if win.is_maximized().unwrap_or(false) {
                    let _ = win.unmaximize();
                }
                let pos = target.position();
                let size = target.size();
                let _ = win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
                    pos.x, pos.y,
                )));
                let _ = win.set_size(tauri::Size::Physical(tauri::PhysicalSize::new(
                    size.width,
                    size.height,
                )));
            }
        }
        let _ = win.set_fullscreen(fullscreen);
        if !fullscreen {
            let _ = win.maximize();
        }
    } else {
        let _ = win.set_fullscreen(false);
        let prev = SAVED_IMMERSIVE_BOUNDS
            .lock()
            .ok()
            .and_then(|mut s| s.take());
        if let Some(b) = prev {
            if win.is_maximized().unwrap_or(false) && !b.maximized {
                let _ = win.unmaximize();
            }
            let _ = win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
                b.x, b.y,
            )));
            let _ = win.set_size(tauri::Size::Physical(tauri::PhysicalSize::new(
                b.width,
                b.height,
            )));
            if b.maximized {
                let _ = win.maximize();
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn set_floating_widgets_suppressed(app: AppHandle, suppressed: bool) {
    if suppressed {
        let overlay_vis = app
            .get_webview_window("overlay")
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false);
        let widget_vis = app
            .get_webview_window("now-widget")
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false);
        if let Ok(mut slot) = SUPPRESSED_WIDGETS.lock() {
            slot.0 = slot.0 || overlay_vis;
            slot.1 = slot.1 || widget_vis;
        }
        if overlay_vis {
            if let Some(w) = app.get_webview_window("overlay") {
                let _ = w.hide();
            }
        }
        if widget_vis {
            if let Some(w) = app.get_webview_window("now-widget") {
                let _ = w.hide();
            }
        }
    } else {
        let (restore_overlay, restore_widget) = SUPPRESSED_WIDGETS
            .lock()
            .map(|mut slot| {
                let cur = *slot;
                *slot = (false, false);
                cur
            })
            .unwrap_or((false, false));
        if restore_overlay {
            if let Some(w) = app.get_webview_window("overlay") {
                let _ = w.show();
            }
        }
        if restore_widget {
            if let Some(w) = app.get_webview_window("now-widget") {
                let _ = w.show();
            }
        }
    }
}
