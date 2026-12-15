use libloading::Library;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

static BG_MODE: AtomicBool = AtomicBool::new(false);
static BG_GEN: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
struct ProcessEntry32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[repr(C)]
struct ProcessPowerThrottlingState {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const PROCESS_SET_QUOTA: u32 = 0x0100;
const PROCESS_SET_INFORMATION: u32 = 0x0200;
const PROCESS_POWER_THROTTLING: u32 = 4;
const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;

fn find_descendant_webview_pids(root_pid: u32) -> Vec<u32> {
    let mut children_map: HashMap<u32, Vec<(u32, String)>> = HashMap::new();
    unsafe {
        let Ok(k32) = Library::new("kernel32.dll") else {
            return Vec::new();
        };
        let Ok(create_snap) = k32
            .get::<unsafe extern "system" fn(u32, u32) -> *mut c_void>(b"CreateToolhelp32Snapshot\0")
        else {
            return Vec::new();
        };
        let Ok(first_fn) = k32
            .get::<unsafe extern "system" fn(*mut c_void, *mut ProcessEntry32W) -> i32>(
                b"Process32FirstW\0",
            )
        else {
            return Vec::new();
        };
        let Ok(next_fn) = k32
            .get::<unsafe extern "system" fn(*mut c_void, *mut ProcessEntry32W) -> i32>(
                b"Process32NextW\0",
            )
        else {
            return Vec::new();
        };
        let Ok(close_handle) =
            k32.get::<unsafe extern "system" fn(*mut c_void) -> i32>(b"CloseHandle\0")
        else {
            return Vec::new();
        };

        let snap = create_snap(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return Vec::new();
        }
        let mut entry: ProcessEntry32W = std::mem::zeroed();
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        if first_fn(snap, &mut entry) != 0 {
            loop {
                let end = entry
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let name = String::from_utf16_lossy(&entry.sz_exe_file[..end]).to_ascii_lowercase();
                children_map
                    .entry(entry.th32_parent_process_id)
                    .or_default()
                    .push((entry.th32_process_id, name));
                if next_fn(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        close_handle(snap);
    }

    // BFS from our PID to collect ONLY msedgewebview2.exe descendants.
    // Audio engines (YtmMpv.exe, YtmAudio.exe, YtmMedia.exe) are NEVER touched!
    let mut visited = HashSet::new();
    let mut stack = vec![root_pid];
    let mut webview_pids = Vec::new();
    while let Some(pid) = stack.pop() {
        if !visited.insert(pid) {
            continue;
        }
        if let Some(children) = children_map.get(&pid) {
            for (cid, name) in children {
                stack.push(*cid);
                if name == "msedgewebview2.exe" {
                    webview_pids.push(*cid);
                }
            }
        }
    }
    webview_pids
}

fn set_webview_eco_qos(enable: bool) {
    let pids = find_descendant_webview_pids(std::process::id());
    if pids.is_empty() {
        return;
    }
    unsafe {
        let Ok(k32) = Library::new("kernel32.dll") else {
            return;
        };
        let Ok(open_proc) = k32
            .get::<unsafe extern "system" fn(u32, i32, u32) -> *mut c_void>(b"OpenProcess\0")
        else {
            return;
        };
        let Ok(set_info) = k32
            .get::<unsafe extern "system" fn(*mut c_void, u32, *const c_void, u32) -> i32>(
                b"SetProcessInformation\0",
            )
        else {
            return;
        };
        let Ok(close_handle) =
            k32.get::<unsafe extern "system" fn(*mut c_void) -> i32>(b"CloseHandle\0")
        else {
            return;
        };

        let mut throttling = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            state_mask: if enable {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };
        let size = std::mem::size_of::<ProcessPowerThrottlingState>() as u32;

        for pid in pids {
            let h = open_proc(PROCESS_SET_INFORMATION, 0, pid);
            if !h.is_null() {
                let _ = set_info(
                    h,
                    PROCESS_POWER_THROTTLING,
                    (&mut throttling as *mut ProcessPowerThrottlingState) as *const c_void,
                    size,
                );
                close_handle(h);
            }
        }
    }
}

fn trim_working_sets() {
    let webview_pids = find_descendant_webview_pids(std::process::id());
    unsafe {
        let Ok(k32) = Library::new("kernel32.dll") else {
            return;
        };
        let Ok(get_current) = k32.get::<unsafe extern "system" fn() -> *mut c_void>(b"GetCurrentProcess\0") else {
            return;
        };
        let Ok(open_proc) = k32
            .get::<unsafe extern "system" fn(u32, i32, u32) -> *mut c_void>(b"OpenProcess\0")
        else {
            return;
        };
        let Ok(close_handle) =
            k32.get::<unsafe extern "system" fn(*mut c_void) -> i32>(b"CloseHandle\0")
        else {
            return;
        };
        let set_ws = k32
            .get::<unsafe extern "system" fn(*mut c_void, usize, usize) -> i32>(
                b"SetProcessWorkingSetSize\0",
            )
            .ok();
        let empty_ws = k32
            .get::<unsafe extern "system" fn(*mut c_void) -> i32>(b"K32EmptyWorkingSet\0")
            .ok();

        let trim_handle = |h: *mut c_void| {
            if let Some(ref f) = empty_ws {
                let _ = f(h);
            } else if let Some(ref f) = set_ws {
                let _ = f(h, usize::MAX, usize::MAX);
            }
        };

        trim_handle(get_current());
        for pid in webview_pids {
            let h = open_proc(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, 0, pid);
            if !h.is_null() {
                trim_handle(h);
                close_handle(h);
            }
        }
    }
}

fn set_webview_low_memory(window: &tauri::WebviewWindow, background: bool, hide_controller: bool) {
    let _ = window.with_webview(move |wv| {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;

        let controller = wv.controller();
        unsafe {
            if hide_controller {
                let _ = controller.SetIsVisible(!background);
            }
            if let Ok(core) = controller.CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let level = if background {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                    } else {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                    };
                    let _ = core19.SetMemoryUsageTargetLevel(level);
                }
            }
        }
    });
}

fn has_visible_floating_widgets(app: &AppHandle) -> bool {
    let overlay_visible = app
        .get_webview_window("overlay")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let widget_visible = app
        .get_webview_window("now-widget")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    overlay_visible || widget_visible || crate::overlay::native_overlay_open(app)
}

fn apply_webview_power_level(app: &AppHandle, background: bool) {
    let Some(main_win) = app.get_webview_window("main") else {
        return;
    };
    let still_hidden = !background
        || main_win.is_minimized().unwrap_or(false)
        || !main_win.is_visible().unwrap_or(true);
    if background && !still_hidden {
        return;
    }

    // Never hide the main WebView2 controller when floating lyrics / now-playing widget is visible,
    // otherwise Chromium freezes JS event callbacks (e.g. fetching lyrics on track change).
    let hide_main = !background || !has_visible_floating_widgets(app);
    set_webview_low_memory(&main_win, background, hide_main);

    // Also put hidden botguard-minter (kept alive for next-track URL resolution) into LOW memory mode.
    if let Some(bg_win) = app.get_webview_window("botguard-minter") {
        set_webview_low_memory(&bg_win, background, true);
    }

    if background {
        // Close heavy YouTube Music scraping WebViews (account-feed / account-collection / account-mixes)
        // that are not needed during background music playback — frees 400MB~1GB immediately.
        for label in ["account-feed", "account-collection", "account-mixes"] {
            if let Some(w) = app.get_webview_window(label) {
                let _ = w.close();
            }
        }
    }
}

pub fn set_background_mode(app: &AppHandle, background: bool) {
    let prev = BG_MODE.swap(background, Ordering::SeqCst);
    if prev == background {
        return;
    }
    let epoch = BG_GEN.fetch_add(1, Ordering::SeqCst) + 1;

    crate::logger::log_event(
        app,
        if background { "power_save.enter" } else { "power_save.leave" },
        serde_json::json!({ "background": background }),
    );

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.emit(
            "window-power-mode",
            serde_json::json!({ "background": background }),
        );
    }

    if !background {
        // Restore UI immediately with zero delay
        apply_webview_power_level(app, false);
        std::thread::spawn(|| {
            set_webview_eco_qos(false);
        });
        return;
    }

    let app_clone = app.clone();
    std::thread::spawn(move || {
        // Brief settle window so minimize animation & frontend .bg-idle class finish first
        std::thread::sleep(Duration::from_millis(220));
        if BG_GEN.load(Ordering::SeqCst) != epoch || !BG_MODE.load(Ordering::SeqCst) {
            return;
        }
        apply_webview_power_level(&app_clone, true);
        if !has_visible_floating_widgets(&app_clone) {
            set_webview_eco_qos(true);
        }
        trim_working_sets();

        // Second trim after WebView2 finishes V8/Blink LOW-memory GC and account-feed closes
        std::thread::sleep(Duration::from_millis(2200));
        if BG_GEN.load(Ordering::SeqCst) != epoch || !BG_MODE.load(Ordering::SeqCst) {
            return;
        }
        if !has_visible_floating_widgets(&app_clone) {
            set_webview_eco_qos(true);
        }
        trim_working_sets();

        // Periodic gentle trim while minimized (catches temporary RAM spikes after next-track URL resolve)
        loop {
            for _ in 0..30 {
                std::thread::sleep(Duration::from_secs(1));
                if BG_GEN.load(Ordering::SeqCst) != epoch || !BG_MODE.load(Ordering::SeqCst) {
                    return;
                }
            }
            trim_working_sets();
        }
    });
}
