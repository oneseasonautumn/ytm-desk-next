#![windows_subsystem = "windows"]
mod paint;
mod timeline;

use gpui::{
    App, Bounds, Context, Task, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, canvas, point, prelude::*, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    io::{self, BufRead, Write},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use timeline::{Frame, Packet};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
    UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
};

// HTTRANSPARENT alone only forwards hits inside the same GUI thread.
// The layered transparent surface also passes through to other processes.
unsafe extern "system" fn passthrough(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    _: usize,
) -> isize {
    match msg {
        WM_NCHITTEST => return HTTRANSPARENT as isize,
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as isize,
        WM_NCDESTROY => unsafe {
            RemoveWindowSubclass(hwnd, Some(passthrough), id);
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

fn visible(win: &Window) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(win) else {
        return false;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return false;
    };
    let hwnd = raw.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    let mut rect = windows_sys::Win32::Foundation::RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return false;
        }
        let visible = IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0;
        if std::env::args().any(|s| s == "--frame-stats") {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let hit = SendMessageW(hwnd, WM_NCHITTEST, 0, 0);
            let point = windows_sys::Win32::Foundation::POINT {
                x: (rect.left + rect.right) / 2,
                y: (rect.top + rect.bottom) / 2,
            };
            let own = hwnd as usize;
            std::thread::spawn(move || {
                let intercepts = WindowFromPoint(point) as usize == own;
                eprintln!("visible={visible} style={style:x} hit={hit} intercepts={intercepts}");
            });
        }
        visible
            && rect.right > rect.left
            && rect.bottom > rect.top
            && !MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).is_null()
            && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32
                & (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)
                == (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE)
            && SendMessageW(hwnd, WM_NCHITTEST, 0, 0) == HTTRANSPARENT as isize
    }
}

fn place(win: &Window, [x, y, w, h]: [i32; 4], init: bool, parked: bool) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(win) else {
        return false;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return false;
    };
    let hwnd = raw.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    unsafe {
        if init {
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            SetWindowLongW(
                hwnd,
                GWL_STYLE,
                ((style & !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU)) | WS_POPUP) as i32,
            );
            let ext = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let role = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
            SetWindowLongW(
                hwnd,
                GWL_EXSTYLE,
                ((ext & !WS_EX_APPWINDOW) | WS_EX_LAYERED) as i32,
            );
            if SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) == 0 {
                eprintln!("layering failed: {}", std::io::Error::last_os_error());
                return false;
            }
            let layered = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongW(hwnd, GWL_EXSTYLE, (layered | role) as i32);
            if SetWindowSubclass(hwnd, Some(passthrough), 1, 0) == 0 {
                return false;
            }
            SetWindowTextW(
                hwnd,
                "YTM Desk · GPUI Lyrics\0"
                    .encode_utf16()
                    .collect::<Vec<_>>()
                    .as_ptr(),
            );
        }
        if parked {
            ShowWindow(hwnd, SW_HIDE);
            return true;
        }
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | if init { SWP_FRAMECHANGED } else { 0 },
        ) != 0
    }
}

const SWEEP_FRAME: Duration = Duration::from_nanos(1_000_000_000 / 144);

// Pace against an absolute clock. On a 144/165 Hz monitor, rounding every
// frame up to the next refresh would otherwise accumulate a large drift.
#[derive(Default)]
struct SweepClock {
    deadline: std::cell::Cell<Option<std::time::Instant>>,
    pending: std::cell::Cell<bool>,
}
impl SweepClock {
    fn request(self: &Rc<Self>, win: &Window) {
        if self.pending.replace(true) {
            return;
        }
        let clock = self.clone();
        win.on_next_frame(move |win, _| {
            clock.pending.set(false);
            let Some(target) = clock.deadline.get() else {
                return;
            };
            let now = std::time::Instant::now();
            if now + Duration::from_micros(900) < target {
                clock.request(win);
                return;
            }
            let next = target + SWEEP_FRAME;
            clock
                .deadline
                .set(Some(if next <= now { now + SWEEP_FRAME } else { next }));
            win.refresh();
        });
    }
}

struct Overlay {
    clock: Rc<SweepClock>,
    // Optional aggregate diagnostics, without any lyric or account information.
    frames: Option<Rc<std::cell::Cell<(std::time::Instant, u32)>>>,
    signal_ready: Rc<std::cell::Cell<bool>>,
    last_probe: Rc<std::cell::Cell<u32>>,
    data: Frame,
    prepared: Option<(Option<usize>, f32, f32, Rc<paint::Layout>)>,
    timer: Option<Task<()>>,
}
impl Overlay {
    fn apply(&mut self, mut frame: Frame, win: &mut Window, cx: &mut Context<Self>) {
        frame.reconcile(&self.data);
        let prev = &self.data.packet;
        let next = &frame.packet;
        let handoff = prev.parked != next.parked || prev.epoch != next.epoch;
        if handoff {
            if let Some(frames) = &self.frames {
                frames.set((std::time::Instant::now(), 0));
            }
            self.signal_ready.set(!next.parked);
            self.timer = None;
            self.clock.deadline.set(None);
        }
        if (prev.rect != next.rect || handoff) && !place(win, next.rect, false, next.parked) {
            cx.quit();
            return;
        }
        if !Arc::ptr_eq(&self.data.lines, &frame.lines)
            || next.config != prev.config
            || next.title != prev.title
            || next.artist != prev.artist
            || next.synced != prev.synced
        {
            self.prepared = None;
        }
        self.data = frame;
        if !self.data.packet.parked {
            cx.notify();
        }
    }
}

impl Render for Overlay {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = self.data.pos();
        let current = self.data.current(now);
        let view = win.viewport_size();
        let (w, h) = (f32::from(view.width), f32::from(view.height));
        if self
            .prepared
            .as_ref()
            .is_none_or(|(i, x, y, _)| *i != current || *x != w || *y != h)
        {
            let layout = paint::Layout::build(&self.data, current, w, h, win);
            self.prepared = Some((current, w, h, Rc::new(layout)));
        }
        let layout = self.prepared.as_ref().unwrap().3.clone();
        let parked = self.data.packet.parked;
        let epoch = self.data.packet.epoch;
        let sweeping = !parked && self.data.packet.playing && layout.active(now);
        self.timer = if sweeping {
            // Wait for vsync instead of sleeping a frame *and* waiting for vsync.
            if self.clock.deadline.get().is_none() {
                self.clock
                    .deadline
                    .set(Some(std::time::Instant::now() + SWEEP_FRAME));
            }
            self.clock.request(win);
            None
        } else {
            self.clock.deadline.set(None);
            let wake = layout.wake(now, self.data.until(current));
            self.data.idle_delay(now, wake).map(|delay| {
                cx.spawn(async move |weak, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = weak.update(cx, |_, cx| cx.notify());
                })
            })
        };
        let frames = self.frames.clone();
        let signal = self.signal_ready.clone();
        let last_probe = self.last_probe.clone();
        let probe = self.data.packet.probe;
        canvas(
            |_, _, _| (),
            move |_, (), win, cx| {
                if parked {
                    return;
                }
                layout.paint(now, win, cx);
                if let Some(counter) = frames {
                    let (since, count) = counter.get();
                    let elapsed = since.elapsed().as_secs_f64();
                    if !sweeping || count == 0 {
                        counter.set((std::time::Instant::now(), u32::from(sweeping)));
                    } else if elapsed >= 1.0 {
                        eprintln!("sweep_fps={:.1}", count as f64 / elapsed);
                        counter.set((std::time::Instant::now(), 1));
                    } else {
                        counter.set((since, count + 1));
                    }
                }
                // A successful window creation alone is insufficient for the host.
                let ready = signal.replace(false);
                if ready || (probe != 0 && last_probe.get() != probe) {
                    if !visible(win) {
                        cx.quit();
                        return;
                    }
                    let mut out = io::stdout().lock();
                    if !ready {
                        last_probe.set(probe);
                        let _ = writeln!(out, "PAINT {probe}");
                    } else if epoch == 0 {
                        let _ = writeln!(out, "READY");
                    } else {
                        let _ = writeln!(out, "READY {epoch}");
                    }
                    let _ = out.flush();
                }
            },
        )
        .size_full()
    }
}

fn read_frames(tx: async_channel::Sender<Frame>) {
    let mut previous = Arc::default();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(packet) = timeline::parse_packet(&line) else {
            break;
        };
        let [_, _, w, h] = packet.rect;
        if !(32..=8192).contains(&w) || !(32..=8192).contains(&h) {
            break;
        }
        if tx.force_send(Frame::new(packet, &mut previous)).is_err() {
            break;
        }
    }
}

fn demo(tx: async_channel::Sender<Frame>) {
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let w = 900.min(width);
    let packet:Packet=serde_json::from_value(serde_json::json!({
        "config":{"fontSize":36,"align":"center","opacity":100,"bgOpacity":68,"color":"#f3fff9","showTranslation":true,"showRomanization":true},
        "title":"YTM Desk","artist":"GPUI", "rect":[(width-w)/2,(height-220)/2,w,220],
        "synced":true,"playing":true,"rate":1.0,"position":0.0,"lines":[
            {"time":0,"text":"星の光をたどって","romanization":"Hoshi no hikari o tadotte","translation":"循着星光前行",
             "words":[{"text":"星の","start":0,"end":1.3},{"text":"光を","start":1.3,"end":3.4},{"text":"たどって","start":3.4,"end":5.8}],
             "romanizationWords":[{"text":"Hoshi no","start":0,"end":1.3},{"text":"hikari o","start":1.3,"end":3.4},{"text":"tadotte","start":3.4,"end":5.8}]},
            {"time":6,"text":"風に歌を乗せよう","romanization":"Kaze ni uta o noseyou","translation":"让风捎去这首歌"}
        ]
    })).unwrap();
    let _ = tx.send_blocking(Frame::new(packet, &mut Arc::default()));
    std::thread::sleep(Duration::from_secs(13));
}

fn main() {
    let (tx, rx) = async_channel::bounded(1);
    let piped = std::env::args().nth(1).as_deref() == Some("--stdin");
    std::thread::spawn(move || if piped { read_frames(tx) } else { demo(tx) });
    let Ok(first) = rx.recv_blocking() else {
        return;
    };
    let [x, y, w, h] = first.packet.rect;
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::new(
            point(px(x as f32), px(y as f32)),
            size(px(w as f32), px(h as f32)),
        );
        let opening = cx.open_window(
            WindowOptions {
                titlebar: None,
                focus: false,
                show: true,
                is_resizable: false,
                is_movable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                kind: WindowKind::PopUp,
                inactive_frame_interval: None,
                low_power_frame_interval: None,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|_| Overlay {
                    clock: Rc::default(),
                    frames: std::env::args()
                        .any(|s| s == "--frame-stats")
                        .then(|| Rc::new(std::cell::Cell::new((std::time::Instant::now(), 0)))),
                    signal_ready: Rc::default(),
                    last_probe: Rc::default(),
                    data: first,
                    prepared: None,
                    timer: None,
                })
            },
        );
        cx.spawn(async move |cx| {
            let Ok(handle) = opening.await.inspect_err(|e| eprintln!("open {e}")) else {
                cx.update(|cx| cx.quit());
                return;
            };
            let ready = cx
                .update(|cx| {
                    handle.update(cx, |view, win, cx| {
                        let parked = view.data.packet.parked;
                        let ok = place(win, view.data.packet.rect, true, parked);
                        if !ok {
                            eprintln!("placement failed");
                        }
                        view.signal_ready.set(ok && piped && !parked);
                        cx.notify();
                        ok
                    })
                })
                .unwrap_or(false);
            if ready {
                while let Ok(frame) = rx.recv().await {
                    if cx
                        .update(|cx| handle.update(cx, |view, win, cx| view.apply(frame, win, cx)))
                        .is_err()
                    {
                        break;
                    }
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
