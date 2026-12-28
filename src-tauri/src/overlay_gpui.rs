//! Opt-in, isolated GPUI renderer. A release without the companion uses WebView2.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

#[path = "overlay_delivery.rs"]
mod delivery;

pub(super) fn executable() -> Option<PathBuf> {
    let file = std::env::current_exe()
        .ok()?
        .with_file_name("YtmLyricsGpui.exe");
    file.is_file().then_some(file)
}

struct Session {
    child: Child,
    input: delivery::Sender<(Instant, Value)>,
    probe: delivery::Probe,
    painted: Arc<AtomicU32>,
    ready: Arc<AtomicU32>,
    epoch: u32,
    parked: bool,
    started: Instant,
    rect: [i32; 4],
}

impl Drop for Session {
    fn drop(&mut self) {
        // Closing stdin also stops the child if the desktop process exits abruptly.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn geometry(app: &AppHandle, cfg: &OverlayConfig) -> [i32; 4] {
    let primary = app.primary_monitor().ok().flatten();
    let saved = load_physical_pos(app, primary.as_ref().map_or(1., |m| m.scale_factor()));
    let monitor = saved
        .and_then(|(x, y)| app.monitor_from_point(x as f64, y as f64).ok().flatten())
        .or(primary);
    let scale = monitor.as_ref().map_or(1., |m| m.scale_factor());
    let (w, h) = dimensions(cfg, false);
    let mut pw = (w * scale).round() as i32;
    let mut ph = (h * scale).round() as i32;
    let fallback = if let Some(m) = monitor {
        let a = m.work_area();
        pw = pw.min(a.size.width as i32);
        ph = ph.min(a.size.height as i32);
        (
            a.position.x + (a.size.width as i32 - pw) / 2,
            a.position.y + (a.size.height as i32 - ph - (56. * scale) as i32).max(0),
        )
    } else {
        (100, 100)
    };
    let (x, y) = saved.unwrap_or(fallback);
    let (x, y) = clamp_to_desktop_px(app, None, x, y, pw, ph, scale);
    [x, y, pw, ph]
}

impl Session {
    fn start(app: &AppHandle, file: &PathBuf, rect: [i32; 4]) -> Result<Self, String> {
        let mut child = Command::new(file)
            .arg("--stdin")
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut pipe = child.stdin.take().ok_or("GPUI input unavailable")?;
        let out = child.stdout.take().ok_or("GPUI output unavailable")?;
        let ready = Arc::new(AtomicU32::new(0));
        let signal = ready.clone();
        let painted = Arc::new(AtomicU32::new(0));
        let receipt = painted.clone();
        let host = app.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(id) = line
                    .strip_prefix("PAINT ")
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    receipt.store(id, Ordering::Release);
                    continue;
                }
                let Some(epoch) = line
                    .strip_prefix("READY ")
                    .and_then(|s| s.parse::<u32>().ok())
                else {
                    continue;
                };
                signal.store(epoch, Ordering::Release);
                // The editor displays live lyrics until the replacement has painted.
                if host.get_webview_window("overlay").is_some() {
                    let app = host.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = push_to_overlay_async(&app, false, false).await;
                    });
                }
            }
        });
        let (tx, rx) = delivery::latest::<(Instant, Value)>();
        std::thread::spawn(move || {
            let mut previous = Value::Null;
            while let Some((when, mut data)) = rx.recv() {
                if data["playing"] == true {
                    let delta = when.elapsed().as_secs_f64() * data["rate"].as_f64().unwrap_or(1.);
                    data["position"] =
                        serde_json::json!(data["position"].as_f64().unwrap_or_default() + delta);
                }
                // Keep the full timeline in the renderer. Clock corrections are tiny.
                if data["lines"] == previous {
                    if let Some(obj) = data.as_object_mut() {
                        obj.remove("lines");
                    }
                } else {
                    previous = data["lines"].clone();
                }
                let Ok(mut bytes) = serde_json::to_vec(&data) else {
                    continue;
                };
                bytes.push(b'\n');
                if pipe.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input: tx,
            painted,
            probe: delivery::Probe::default(),
            ready,
            epoch: 1,
            parked: false,
            rect,
            started: Instant::now(),
        })
    }
}

#[derive(Default)]
pub(super) struct Renderer {
    session: Option<Session>,
    failed: bool,
}
impl Renderer {
    pub fn active(&self) -> bool {
        self.session.is_some()
    }
    pub fn presented(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| !s.parked && s.ready.load(Ordering::Acquire) == s.epoch)
    }
    pub fn failed(&self) -> bool {
        self.failed
    }
    pub fn reset(&mut self) {
        self.failed = false;
    }
    pub fn stop(&mut self) {
        self.session.take();
    }
    fn failure(&mut self) -> Option<&'static str> {
        let s = self.session.as_mut()?;
        match s.child.try_wait() {
            Ok(Some(_)) => return Some("renderer exited"),
            Err(_) => return Some("renderer status unavailable"),
            Ok(None) => (),
        }
        if s.parked {
            return None;
        }
        if s.ready.load(Ordering::Acquire) != s.epoch {
            return (s.started.elapsed() > Duration::from_secs(12))
                .then_some("renderer first paint timed out");
        }
        s.probe
            .overdue(Instant::now(), s.painted.load(Ordering::Acquire))
            .then_some("renderer stopped painting")
    }
    pub fn push(
        &mut self,
        app: &AppHandle,
        cfg: &OverlayConfig,
        mut payload: Value,
        relayout: bool,
        parked: bool,
    ) -> bool {
        if self.failed {
            return false;
        }
        let result = (|| -> Result<(), String> {
            if let Some(reason) = self.failure() {
                return Err(reason.into());
            }
            if self.session.is_none() {
                let file = executable().ok_or("renderer missing")?;
                self.session = Some(Session::start(app, &file, geometry(app, cfg))?);
            }
            let s = self.session.as_mut().ok_or("renderer not initialized")?;
            if parked && s.parked {
                return Ok(());
            }
            if !parked && (relayout || s.parked) {
                s.rect = geometry(app, cfg);
            }
            if !parked && s.parked {
                s.epoch = s.epoch.wrapping_add(1).max(1);
                s.started = Instant::now();
            }
            if parked || s.parked {
                s.probe.reset();
            } else if s.ready.load(Ordering::Acquire) == s.epoch {
                payload["probe"] = Value::from(s.probe.request(Instant::now()));
            }
            s.parked = parked;
            payload["parked"] = Value::Bool(parked);
            payload["epoch"] = serde_json::json!(s.epoch);
            payload["rect"] = serde_json::json!(s.rect);
            payload["config"] = serde_json::json!(cfg);
            s.input
                .send((Instant::now(), payload))
                .map_err(String::from)
        })();
        if let Err(reason) = result {
            self.stop();
            self.failed = true;
            crate::logger::log_event(
                app,
                "overlay.gpui.fallback",
                serde_json::json!({"reason":reason}),
            );
            return false;
        }
        true
    }
}

pub(super) fn health(app: &AppHandle) -> (bool, bool) {
    app.try_state::<OverlayState>()
        .and_then(|s| {
            s.native
                .lock()
                .ok()
                .map(|mut r| (r.active(), r.failure().is_some()))
        })
        .unwrap_or_default()
}
