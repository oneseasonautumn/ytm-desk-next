//! Move the adjustment window independently of WebView2's input and paint rate.
use super::*;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
    time::Duration,
};
use windows_sys::Win32::UI::{
    Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON},
    WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON},
};

#[derive(Clone)]
pub(super) struct DragState {
    _session: Arc<()>,
    origin: (i32, i32),
    cursor: (i32, i32),
    last: (i32, i32),
    bounds: Option<(i32, i32, i32, i32)>,
    size: (i32, i32),
    scale: f64,
}

impl DragState {
    fn target(&self, cursor: (i32, i32)) -> (i32, i32) {
        let x = self.origin.0 + (cursor.0 - self.cursor.0);
        let y = self.origin.1 + (cursor.1 - self.cursor.1);
        clamp_in_bounds(self.bounds, x, y, self.size.0, self.size.1, self.scale)
    }
}

fn move_to(app: &AppHandle, win: &tauri::WebviewWindow, cursor: (i32, i32)) {
    let state = app.state::<OverlayState>();
    let target = {
        let Ok(mut guard) = state.drag.lock() else {
            return;
        };
        let Some(drag) = guard.as_mut() else { return };
        let target = drag.target(cursor);
        if drag.last == target {
            return;
        }
        drag.last = target;
        target
    };
    // A position change may re-enter the Moved handler; do not hold the lock.
    let _ = win.set_position(PhysicalPosition::new(target.0, target.1));
}

fn finish(app: &AppHandle, win: &tauri::WebviewWindow) -> Value {
    let state = app.state::<OverlayState>();
    if let Ok(mut guard) = state.drag.lock() {
        if let Some(drag) = guard.take() {
            drop(guard);
            save_physical_pos(app, drag.last.0, drag.last.1);
        }
    }
    let (near_top, vp) = viewport_info(app, win);
    if let Ok(mut slot) = state.near_top.lock() {
        *slot = near_top;
    }
    vp
}

fn start_tracking(win: tauri::WebviewWindow, session: Weak<()>, initial: (i32, i32)) -> bool {
    let key = unsafe {
        if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        }
    } as i32;
    if unsafe { GetAsyncKeyState(key) } >= 0 {
        return false;
    }
    std::thread::Builder::new()
        .name("lyrics-drag".into())
        .spawn(move || {
            let queued = Arc::new(AtomicBool::new(false));
            let mut last = initial;
            while session.strong_count() != 0 {
                let pressed = unsafe { GetAsyncKeyState(key) } < 0;
                let cursor = cursor_screen_px().unwrap_or(last);
                // Never build a backlog. The UI callback reads the latest point.
                if (!pressed || cursor != last) && !queued.swap(true, Ordering::AcqRel) {
                    last = cursor;
                    let ticket = session.clone();
                    let busy = queued.clone();
                    let target = win.clone();
                    if win
                        .run_on_main_thread(move || {
                            busy.store(false, Ordering::Release);
                            if ticket.strong_count() == 0 {
                                return;
                            }
                            let app = target.app_handle();
                            move_to(app, &target, cursor_screen_px().unwrap_or(cursor));
                            if !pressed {
                                let vp = finish(app, &target);
                                let _ = target
                                    .eval(&format!("window.__ytmOverlaySetEdge?.(false,{vp});"));
                            }
                        })
                        .is_err()
                        || !pressed
                    {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(7));
            }
        })
        .is_ok()
}

pub(super) fn handle(
    app: &AppHandle,
    win: &tauri::WebviewWindow,
    phase: &str,
    point: (f64, f64),
) -> Result<Value, String> {
    let state = app.state::<OverlayState>();
    if matches!(phase, "begin" | "mouse") {
        let scale = win.scale_factor().unwrap_or(1.0);
        let pos = win.outer_position().map_err(|e| e.to_string())?;
        let sz = win.outer_size().map_err(|e| e.to_string())?;
        let cursor = cursor_screen_px().unwrap_or((
            (point.0 * scale).round() as i32,
            (point.1 * scale).round() as i32,
        ));
        let session = Arc::new(());
        let ticket = Arc::downgrade(&session);
        let drag = DragState {
            _session: session,
            origin: (pos.x, pos.y),
            cursor,
            last: (pos.x, pos.y),
            bounds: virtual_desktop_bounds_px(app, Some(win)),
            size: (sz.width as i32, sz.height as i32),
            scale,
        };
        *state.drag.lock().map_err(|_| "drag unavailable")? = Some(drag);
        let native = phase == "mouse" && start_tracking(win.clone(), ticket, cursor);
        return Ok(serde_json::json!({"native":native}));
    }
    if !matches!(phase, "update" | "end") {
        return Err("unknown drag phase".into());
    }
    if let Some(cursor) = cursor_screen_px() {
        move_to(app, win, cursor);
    }
    Ok(if phase == "end" {
        finish(app, win)
    } else {
        Value::Null
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_is_absolute_and_allows_monitor_edges() {
        let mut drag = DragState {
            _session: Arc::new(()),
            origin: (478, -39),
            cursor: (880, 18),
            last: (478, -39),
            bounds: Some((-1920, 0, 1920, 1080)),
            size: (900, 220),
            scale: 1.0,
        };
        assert_eq!(drag.target((880, 18)), (478, -39));
        drag.last = drag.target((800, 48));
        assert_eq!(drag.target((100, 90)), (-302, 33));
        assert_eq!(drag.target((-5000, -4000)), (-2700, -148));
        assert_eq!(drag.target((5000, 4000)), (1800, 1008));
        let token = Arc::downgrade(&drag._session);
        drop(drag);
        assert_eq!(token.strong_count(), 0);
    }
}
