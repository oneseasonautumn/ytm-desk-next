use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError},
    time::{Duration, Instant},
};

enum Event {
    State {
        length: f64,
        position: f64,
        playing: bool,
        token: u64,
    },
    Prepared(u64),
    End(u64),
    Error(String, u64),
}

impl Event {
    fn token(&self) -> u64 {
        match self {
            Event::State { token, .. }
            | Event::Prepared(token)
            | Event::End(token)
            | Event::Error(_, token) => *token,
        }
    }
}

pub(crate) enum Status {
    Active,
    Ended,
    Failed(String),
}

pub(crate) struct Session {
    child: Option<Child>,
    input: ChildStdin,
    events: Receiver<Event>,
    token: u64,
    pub length: Option<f64>,
    pub position: f64,
    pub paused: bool,
    pub playing: bool,
    pub prepared_filters_applied: bool,
    pub transport: &'static str,
    last_message: Instant,
    relay: Option<crate::audio_relay::AudioRelay>,
}

impl Session {
    pub(crate) fn mpv(
        executable: &Path,
        source: &str,
        position: f64,
        network: bool,
    ) -> Result<Self, String> {
        let mut session = Self::open(executable, source, position, network)?;
        session.transport = if network {
            "libmpv-stream"
        } else {
            "libmpv-file"
        };
        Ok(session)
    }

    pub(crate) fn prepare_mpv(
        executable: &Path,
        source: &str,
        network: bool,
    ) -> Result<Self, String> {
        let mut session = Self::launch(executable, source, 0.0, network, true)?;
        session.transport = if network {
            "libmpv-stream"
        } else {
            "libmpv-file"
        };
        Ok(session)
    }

    pub(crate) fn mpv_stream(
        executable: &Path,
        upstream: &str,
        position: f64,
        prepare: bool,
    ) -> Result<Self, String> {
        if let Ok(relay) = crate::audio_relay::AudioRelay::open(upstream) {
            if let Ok(mut session) =
                Self::launch(executable, relay.endpoint(), position, true, prepare)
            {
                session.transport = "libmpv-stream";
                session.relay = Some(relay);
                return Ok(session);
            }
        }
        if prepare {
            Self::prepare_mpv(executable, upstream, true)
        } else {
            Self::mpv(executable, upstream, position, true)
        }
    }

    pub(crate) fn mpv_stream_cached(
        executable: &Path,
        upstream: &str,
        position: f64,
        prepare: bool,
        staging: PathBuf,
        target: PathBuf,
    ) -> Result<Self, String> {
        if let Ok(relay) = crate::audio_relay::AudioRelay::open_with_cache(upstream, staging, target)
        {
            if let Ok(mut session) =
                Self::launch(executable, relay.endpoint(), position, true, prepare)
            {
                session.transport = "libmpv-stream";
                session.relay = Some(relay);
                return Ok(session);
            }
        }
        Self::mpv_stream(executable, upstream, position, prepare)
    }

    pub(crate) fn mpv_hls(
        executable: &Path,
        hls_url: &str,
        position: f64,
        prepare: bool,
    ) -> Result<Self, String> {
        let mut session = if prepare {
            Self::prepare_mpv(executable, hls_url, true)?
        } else {
            Self::mpv(executable, hls_url, position, true)?
        };
        session.transport = "libmpv-hls";
        Ok(session)
    }

    pub(crate) fn is_mpv(&self) -> bool {
        self.transport.starts_with("libmpv")
    }

    pub(crate) fn reload_file(
        &mut self,
        source: &str,
        position: f64,
        volume: f32,
    ) -> Result<(), String> {
        self.reload_internal(source, position, volume, false, None, "libmpv-file")
    }

    pub(crate) fn reload_hls(
        &mut self,
        hls_url: &str,
        position: f64,
        volume: f32,
    ) -> Result<(), String> {
        self.reload_internal(hls_url, position, volume, true, None, "libmpv-hls")
    }

    pub(crate) fn reload_stream(
        &mut self,
        upstream: &str,
        position: f64,
        volume: f32,
        persist: Option<(PathBuf, PathBuf)>,
    ) -> Result<(), String> {
        let relay = match persist {
            Some((staging, target)) => {
                crate::audio_relay::AudioRelay::open_with_cache(upstream, staging, target).ok()
            }
            None => crate::audio_relay::AudioRelay::open(upstream).ok(),
        };
        if let Some(relay) = relay {
            let endpoint = relay.endpoint().to_owned();
            if self
                .reload_internal(
                    &endpoint,
                    position,
                    volume,
                    true,
                    Some(relay),
                    "libmpv-stream",
                )
                .is_ok()
            {
                return Ok(());
            }
        }
        self.reload_internal(upstream, position, volume, true, None, "libmpv-stream")
    }

    fn reload_internal(
        &mut self,
        source: &str,
        position: f64,
        volume: f32,
        network: bool,
        relay: Option<crate::audio_relay::AudioRelay>,
        transport: &'static str,
    ) -> Result<(), String> {
        if !self.is_mpv() {
            return Err("当前会话不支持复用切换".into());
        }
        if source.is_empty() || source.len() > 16_384 || source.contains(['\0', '\t', '\r', '\n']) {
            return Err("无效的 Windows 音频来源".into());
        }
        let next_token = self.token.wrapping_add(1);
        self.token = next_token;
        self.length = None;
        self.position = position.max(0.0);
        self.playing = false;
        self.paused = false;
        self.transport = transport;
        self.relay = relay;
        let vol = (volume.clamp(0.0, 1.0) * 100.0).round() as u32;
        self.send(&format!(
            "load\t{next_token}\t{}\t{vol}\t{source}",
            (position.max(0.0) * 1000.0) as u64
        ))?;
        let timeout = if !network { 3 } else { 8 };
        let deadline = Instant::now() + Duration::from_secs(timeout);
        loop {
            match self
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(event) => {
                    if event.token() != self.token {
                        continue;
                    }
                    match self.apply(event) {
                        Status::Active if self.playing => return Ok(()),
                        Status::Active => {}
                        Status::Ended => return Err("音频流没有可播放的数据".into()),
                        Status::Failed(error) => return Err(error),
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Err("Windows 音频切换超时".into()),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("Windows 音频组件提前退出".into());
                }
            }
        }
    }

    pub(crate) fn activate_prepared(&mut self, volume: f32) -> Result<(), String> {
        self.send(&format!("activate {}", (volume * 100.0).round() as u32))?;
        self.paused = false;
        Ok(())
    }

    pub(crate) fn stream(executable: &Path, upstream: &str, position: f64) -> Result<Self, String> {
        let relay = crate::audio_relay::AudioRelay::open(upstream)?;
        let mut session = Self::open(executable, relay.endpoint(), position, true)?;
        session.relay = Some(relay);
        Ok(session)
    }

    pub fn open(
        executable: &Path,
        source: &str,
        position: f64,
        network: bool,
    ) -> Result<Self, String> {
        Self::launch(executable, source, position, network, false)
    }

    fn launch(
        executable: &Path,
        source: &str,
        position: f64,
        network: bool,
        prepare: bool,
    ) -> Result<Self, String> {
        if source.is_empty() || source.len() > 16_384 || source.contains(['\0', '\t', '\r', '\n']) {
            return Err("无效的 Windows 音频来源".into());
        }
        let mut command = Command::new(executable);
        if prepare {
            command.arg("--prepare");
        }
        let mut child = command
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Windows 音频组件无法启动 · {error}"))?;
        let input = child.stdin.take().expect("audio worker stdin");
        let output = child.stdout.take().expect("audio worker stdout");
        let (sender, events) = mpsc::channel();
        let mut session = Self {
            child: Some(child),
            input,
            events,
            token: 0,
            length: None,
            position,
            playing: false,
            prepared_filters_applied: false,
            transport: if network {
                "windows-stream"
            } else {
                "windows-file"
            },
            paused: prepare,
            last_message: Instant::now(),
            relay: None,
        };
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if let Some(event) = parse_event(&line) {
                    if sender.send(event).is_err() {
                        break;
                    }
                }
            }
        });
        // Keep the candidate silent until the old backend has been released.
        session.send(&format!(
            "{}\t0\t{source}",
            (position.max(0.0) * 1000.0) as u64
        ))?;
        let timeout = if !network {
            3
        } else if source.starts_with("http://127.0.0.1:") {
            8
        } else {
            8
        };
        let deadline = Instant::now() + Duration::from_secs(timeout);
        loop {
            match session
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(event) => {
                    if event.token() != session.token {
                        continue;
                    }
                    let prepared = matches!(event, Event::Prepared(_));
                    match session.apply(event) {
                        Status::Active
                            if (prepare && prepared) || (!prepare && session.playing) =>
                        {
                            return Ok(session);
                        }
                        Status::Active => {}
                        Status::Ended => return Err("音频流没有可播放的数据".into()),
                        Status::Failed(error) => return Err(error),
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Err("Windows 音频打开超时".into()),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("Windows 音频组件提前退出".into());
                }
            }
        }
    }

    fn send(&mut self, command: &str) -> Result<(), String> {
        writeln!(self.input, "{command}")
            .and_then(|()| self.input.flush())
            .map_err(|_| "Windows 音频连接已关闭".into())
    }

    pub fn pause(&mut self, paused: bool) -> Result<(), String> {
        self.send(if paused { "pause 1" } else { "pause 0" })?;
        self.paused = paused;
        Ok(())
    }

    pub fn seek(&mut self, seconds: f64) -> Result<(), String> {
        let max = self.length.unwrap_or(24.0 * 60.0 * 60.0);
        self.send(&format!(
            "seek {}",
            (seconds.min(max).max(0.0) * 1000.0) as u64
        ))
    }

    pub fn effects(&mut self, value: crate::resume::AudioEffects) -> Result<(), String> {
        let reverb = match value.reverb {
            crate::resume::Reverb::Off => 0,
            crate::resume::Reverb::Room => 1,
            crate::resume::Reverb::Hall => 2,
        };
        self.send(&format!(
            "effects {} {} {reverb} {} {} {}",
            value.speed,
            value.pitch,
            u8::from(value.vocal_removal),
            if value.loudness_normalization { value.loudness_target.unsigned_abs() } else { 0 },
            u8::from(value.silence_trim)
        ))
    }

    pub fn audio_output(&mut self, device: &str, exclusive: bool) -> Result<(), String> {
        if !self.is_mpv() {
            return Ok(());
        }
        self.send(&format!("exclusive {}", u8::from(exclusive)))?;
        let clean = device.replace(['\r', '\n', '\t'], "");
        self.send(&format!(
            "device\t{}",
            if clean.is_empty() { "auto" } else { clean.as_str() }
        ))
    }

    pub fn volume(&mut self, value: f32) -> Result<(), String> {
        self.send(&format!("volume {}", (value * 100.0).round() as u32))
    }

    pub fn equalizer(&mut self, profile: &crate::playback::Equalizer) -> Result<(), String> {
        let values = profile
            .gains
            .iter()
            .map(|gain| gain.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        self.send(&format!(
            "eq {} {} {} {} {}",
            u8::from(profile.enabled),
            profile.preamp,
            values,
            profile.balance,
            u8::from(profile.headroom)
        ))
    }

    pub fn status(&mut self) -> Status {
        loop {
            match self.events.try_recv() {
                Ok(event) => {
                    if event.token() != self.token {
                        continue;
                    }
                    match self.apply(event) {
                        Status::Active => continue,
                        terminal => return terminal,
                    }
                }
                Err(TryRecvError::Empty)
                    if self.last_message.elapsed() < Duration::from_secs(14) =>
                {
                    return Status::Active;
                }
                Err(TryRecvError::Empty) => return Status::Failed("Windows 音频读取超时".into()),
                Err(TryRecvError::Disconnected) => {
                    return Status::Failed("Windows 音频组件已退出".into());
                }
            }
        }
    }

    fn apply(&mut self, event: Event) -> Status {
        self.last_message = Instant::now();
        match event {
            Event::State {
                length,
                position,
                playing,
                ..
            } => {
                self.length = (length > 0.0).then_some(length);
                self.position = position;
                self.playing = playing;
                Status::Active
            }
            Event::Prepared(_) => Status::Active,
            Event::End(_) => Status::Ended,
            Event::Error(error, _) => Status::Failed(error),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.relay = None;
        if let Some(mut child) = self.child.take() {
            // Reap outgoing audio helper off the playback loop thread so next-track transitions stay instant.
            std::thread::spawn(move || {
                let _ = child.kill();
                let _ = child.wait();
            });
        }
    }
}

fn parse_event(line: &str) -> Option<Event> {
    let mut parts = line.split('\t');
    match parts.next()? {
        "state" => Some(Event::State {
            length: parts.next()?.parse::<u64>().ok()? as f64 / 1000.0,
            position: parts.next()?.parse::<u64>().ok()? as f64 / 1000.0,
            playing: parts.next()? == "1",
            token: parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0),
        }),
        "prepared" => Some(Event::Prepared(
            parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0),
        )),
        "end" => Some(Event::End(
            parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0),
        )),
        "error" => {
            let operation = parts.next().unwrap_or_default();
            let code = parts.next().unwrap_or_default();
            let token = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            Some(Event::Error(
                format!("Windows 音频读取失败 · {operation} {code}"),
                token,
            ))
        }
        _ => None,
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioOutputDevice {
    pub name: String,
    pub description: String,
}

#[tauri::command]
pub async fn list_audio_devices(app: tauri::AppHandle) -> Result<Vec<AudioOutputDevice>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use std::ffi::{c_char, c_int, c_void, CStr, CString};
        use tauri::Manager;
        let mpv_dll = crate::catalog::mpv_host(&app)
            .and_then(|p| p.parent().map(|d| d.join("libmpv-2.dll")))
            .or_else(|| {
                app.path()
                    .resource_dir()
                    .ok()
                    .map(|d| d.join("tools").join("libmpv-2.dll"))
                    .filter(|p| p.is_file())
            })
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join("tools").join("libmpv-2.dll")))
                    .filter(|p| p.is_file())
            });
        let Some(dll_path) = mpv_dll else {
            return Ok(vec![AudioOutputDevice {
                name: "auto".into(),
                description: "系统默认输出设备".into(),
            }]);
        };
        unsafe {
            let lib = libloading::Library::new(&dll_path)
                .map_err(|e| format!("无法加载 libmpv-2.dll: {e}"))?;
            let create: libloading::Symbol<unsafe extern "C" fn() -> *mut c_void> =
                lib.get(b"mpv_create\0").map_err(|e| e.to_string())?;
            let set_opt: libloading::Symbol<
                unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
            > = lib.get(b"mpv_set_option_string\0").map_err(|e| e.to_string())?;
            let init: libloading::Symbol<unsafe extern "C" fn(*mut c_void) -> c_int> =
                lib.get(b"mpv_initialize\0").map_err(|e| e.to_string())?;
            let get_str: libloading::Symbol<
                unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char,
            > = lib
                .get(b"mpv_get_property_string\0")
                .map_err(|e| e.to_string())?;
            let mpv_free: libloading::Symbol<unsafe extern "C" fn(*mut c_void)> =
                lib.get(b"mpv_free\0").map_err(|e| e.to_string())?;
            let destroy: libloading::Symbol<unsafe extern "C" fn(*mut c_void)> =
                lib.get(b"mpv_terminate_destroy\0").map_err(|e| e.to_string())?;

            let handle = create();
            if handle.is_null() {
                return Ok(vec![AudioOutputDevice {
                    name: "auto".into(),
                    description: "系统默认输出设备".into(),
                }]);
            }
            for (k, v) in [("ao", "wasapi"), ("vid", "no"), ("config", "no")] {
                let ck = CString::new(k).unwrap();
                let cv = CString::new(v).unwrap();
                let _ = set_opt(handle, ck.as_ptr(), cv.as_ptr());
            }
            let mut out = vec![AudioOutputDevice {
                name: "auto".into(),
                description: "系统默认输出设备".into(),
            }];
            if init(handle) >= 0 {
                let prop = CString::new("audio-device-list").unwrap();
                let raw = get_str(handle, prop.as_ptr());
                if !raw.is_null() {
                    if let Ok(text) = CStr::from_ptr(raw).to_str() {
                        if let Ok(items) = serde_json::from_str::<Vec<AudioOutputDevice>>(text) {
                            let mut seen = std::collections::HashSet::new();
                            seen.insert("auto".to_string());
                            for item in items {
                                if item.name.starts_with("wasapi/") && seen.insert(item.name.clone()) {
                                    out.push(item);
                                }
                            }
                        }
                    }
                    mpv_free(raw as *mut c_void);
                }
            }
            destroy(handle);
            Ok(out)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_audio_output(
    app: tauri::AppHandle,
) -> Result<crate::resume::AudioOutputConfig, String> {
    use tauri::Manager;
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    Ok(crate::resume::Store::new(dir).audio_output())
}

#[tauri::command]
pub async fn set_audio_output(
    app: tauri::AppHandle,
    device: String,
    exclusive: bool,
    playback: tauri::State<'_, crate::playback::Playback>,
) -> Result<crate::resume::AudioOutputConfig, String> {
    use tauri::Manager;
    let cfg = crate::resume::AudioOutputConfig {
        device: if device.trim().is_empty() {
            "auto".into()
        } else {
            device.trim().to_string()
        },
        exclusive,
    };
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    if cfg.device.len() > 512 || cfg.device.chars().any(char::is_control) { return Err("无效输出设备".into()); }
    let store = crate::resume::Store::new(dir);
    let old = store.audio_output();
    playback
        .request(crate::playback::Command::AudioOutput(
            cfg.device.clone(),
            cfg.exclusive,
        ))
        .await?;
    if let Err(error) = store.set_audio_output(&cfg) {
        let _ = playback.request(crate::playback::Command::AudioOutput(old.device, old.exclusive)).await;
        return Err(error);
    }
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_and_tokenized_mpv_events() {
        assert!(matches!(
            parse_event("state\t120000\t1500\t1"),
            Some(Event::State { token: 0, playing: true, .. })
        ));
        assert!(matches!(
            parse_event("state\t120000\t1500\t1\t7"),
            Some(Event::State { token: 7, playing: true, .. })
        ));
        assert!(matches!(parse_event("end\t4"), Some(Event::End(4))));
        assert!(matches!(parse_event("prepared\t2"), Some(Event::Prepared(2))));
        assert!(matches!(
            parse_event("error\tmpv-stream\t-13\t9"),
            Some(Event::Error(_, 9))
        ));
    }
}
