use crate::native_audio::{Session as NativeSession, Status as NativeStatus};
use crate::resume::{AudioEffects, QueuePreferences, Session as SavedSession, Store, Track};
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, TryRecvError},
    },
    time::{Duration, Instant},
};
use tauri::Manager;

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Lyric {
    pub(crate) time: f64,
    pub(crate) text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) translation: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) romanization: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) words: Vec<TimedWord>,
    #[serde(rename = "romanizationWords", skip_serializing_if = "Vec::is_empty")]
    pub(crate) romanization_words: Vec<TimedWord>,
    #[serde(skip_serializing_if = "is_false")]
    pub(crate) background: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) voice: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct TimedWord {
    pub(crate) text: String,
    pub(crate) start: f64,
    pub(crate) end: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub(crate) queue: Vec<String>,
    pub(crate) queue_ids: Vec<Option<String>>,
    pub(crate) queue_songs: Vec<Option<crate::catalog::Song>>,
    pub(crate) current_song: Option<crate::catalog::Song>,
    next_song: Option<crate::catalog::Song>,
    pub(crate) index: Option<usize>,
    pub(crate) position: f64,
    pub(crate) duration: Option<f64>,
    pub(crate) playing: bool,
    ended: bool,
    transport: &'static str,
    pub(crate) speed: f32,
    pub(crate) audio_effects: AudioEffects,
    equalizer: Equalizer,
    has_next: bool,
    pub(crate) volume: f32,
    pub(crate) repeat_one: bool,
    pub(crate) repeat_all: bool,
    pub(crate) shuffle: bool,
    restore_queue: bool,
    queue_preferences: QueuePreferences,
    lyrics: Vec<Lyric>,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub(crate) struct Equalizer {
    pub(crate) enabled: bool,
    pub(crate) preamp: f32,
    pub(crate) gains: [f32; 10],
    #[serde(default)]
    pub(crate) balance: f32,
    #[serde(default)]
    pub(crate) headroom: bool,
}

impl Equalizer {
    fn checked(self) -> Result<Self, String> {
        if !self.preamp.is_finite()
            || !self.balance.is_finite()
            || self.gains.iter().any(|gain| !gain.is_finite())
        {
            return Err("均衡器参数无效".into());
        }
        Ok(Self {
            enabled: self.enabled,
            preamp: self.preamp.clamp(-24.0, 24.0),
            gains: self.gains.map(|gain| gain.clamp(-20.0, 20.0)),
            balance: self.balance.clamp(-1.0, 1.0),
            headroom: self.headroom,
        })
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum QueueMode {
    Play,
    Next,
    Append,
}

#[derive(Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub(crate) enum Command {
    Snapshot,
    #[serde(skip_deserializing)]
    Checkpoint,
    #[serde(skip_deserializing)]
    ResetLookahead,
    #[serde(skip_deserializing)]
    ClaimPrepared(PathBuf, mpsc::Sender<NativeSession>),
    #[serde(skip_deserializing)]
    RadioCandidate(String, Option<crate::catalog::Song>),
    #[serde(skip_deserializing)]
    UpdateSongTitle(String, String),
    RestoreQueue(bool),
    QueuePreferences(QueuePreferences),
    #[serde(skip_deserializing)]
    Add(Vec<PathBuf>),
    #[serde(skip_deserializing)]
    QueueLocal(Vec<PathBuf>, usize, bool),
    #[serde(skip_deserializing)]
    Prepared(Selection, Box<Command>),
    #[serde(skip_deserializing)]
    PlayOnline(PathBuf, crate::catalog::Song, Option<NativeSession>),
    #[serde(skip_deserializing)]
    SwitchCurrentAudio(PathBuf, f64),
    #[serde(skip_deserializing)]
    QueueOnline(
        Vec<(PathBuf, crate::catalog::Song)>,
        QueueMode,
        usize,
        bool,
        Option<NativeSession>,
    ),
    MoveQueue([usize; 2]),
    RemoveQueue(usize),
    ClearUpcoming,
    Play(usize),
    Toggle,
    Pause,
    Resume,
    Next,
    Previous,
    Seek(f64),
    #[serde(skip_deserializing)]
    SeekBy(f64),
    Volume(f32),
    AudioEffects(AudioEffects),
    #[serde(skip_deserializing)]
    AudioOutput(String, bool),
    Equalizer(Equalizer),
    RepeatOne,
    CycleRepeat,
    Shuffle,
}

type Message = (Command, mpsc::Sender<Result<Snapshot, String>>);

#[derive(Clone)]
pub(crate) struct Playback(mpsc::Sender<Message>, Arc<AtomicBool>, Arc<AtomicU64>);

#[derive(Clone)]
pub(crate) struct Selection {
    epoch: Arc<AtomicU64>,
    id: u64,
    started: Instant,
}

impl Selection {
    pub fn check(&self) -> Result<(), String> {
        if self.epoch.load(Ordering::Acquire) == self.id { Ok(()) }
        else { Err("已切换至其他歌曲".into()) }
    }
    pub fn ready(self, command: Command) -> Command {
        Command::Prepared(self, Box::new(command))
    }
}

#[test]
fn only_latest_selection_may_start() {
    let (tx, _) = mpsc::channel();
    let playback = Playback(tx, Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
    let first = playback.begin_selection();
    let second = playback.begin_selection();
    assert!(first.check().is_err());
    playback.interrupt_selection(&Command::Snapshot);
    assert!(second.check().is_ok());
    playback.interrupt_selection(&Command::Next);
    assert!(second.check().is_err());
}

impl Playback {
    pub(crate) fn spawn(app: tauri::AppHandle) -> Self {
        let (sender, receiver) = mpsc::channel::<Message>();
        let resident_mpv = Arc::new(AtomicBool::new(false));
        let resident_flag = Arc::clone(&resident_mpv);
        std::thread::spawn(move || {
            let store = app.path().app_local_data_dir().ok().map(Store::new);
            let scrobbler = app.state::<crate::scrobble::Scrobbler>().inner().clone();
            let mut media = crate::catalog::audio_tools(&app)
                .ok()
                .and_then(|tools| crate::windows_media::MediaBridge::open(&tools));
            let mut player = Player {
                app: Some(app),
                ..Player::default()
            };
            player.restore_queue = store.as_ref().is_none_or(Store::enabled);
            player.queue_preferences = store
                .as_ref()
                .map_or_else(QueuePreferences::default, Store::queue_preferences);
            player.audio_effects = store
                .as_ref()
                .map_or_else(AudioEffects::default, Store::audio_effects);
            player.audio_output = store
                .as_ref()
                .map_or_else(crate::resume::AudioOutputConfig::default, Store::audio_output);
            let mut saved = store.as_ref().and_then(Store::load);
            if let Some(state) = saved.as_ref().filter(|_| player.restore_queue) {
                player.restore(state);
                player.prefetch_restored_source();
            }
            let mut last_checkpoint = Instant::now();
            let mut last_listen = Instant::now();
            let mut announced = 0;
            let mut pending_start: Option<(u64, Instant)> = None;
            let mut first_tick: Option<(u64, Instant, f64)> = None;
            let mut notice_expiry = None;
            let mut used_queue = !player.queue.is_empty();
            loop {
                let mut flush = false;
                let mut reply_result = None;
                let wait_ms = if player.outgoing.is_some() { 20 } else if player.is_playing()
                    && player
                        .duration
                        .is_some_and(|d| d.as_secs_f64() - player.position() < 2.5)
                {
                    25
                } else if player.is_playing() {
                    70
                } else {
                    500
                };
                match receiver.recv_timeout(Duration::from_millis(wait_ms)) {
                    Ok((command, reply)) => {
                        let issued = Instant::now();
                        let previous_generation = player.generation;
                        flush = !matches!(
                            command,
                            Command::Snapshot
                                | Command::Equalizer(_)
                                | Command::ClaimPrepared(..)
                                | Command::RadioCandidate(..)
                                | Command::UpdateSongTitle(..)
                        );
                        player.advance();
                        let result = match command {
                            Command::RestoreQueue(enabled) => store
                                .as_ref()
                                .ok_or("找不到播放记录目录".to_owned())
                                .and_then(|store| store.set_enabled(enabled))
                                .map(|()| player.restore_queue = enabled),
                            Command::QueuePreferences(value) => store
                                .as_ref()
                                .ok_or("找不到播放设置目录".to_owned())
                                .and_then(|store| store.set_queue_preferences(value))
                                .map(|()| {
                                    player.queue_preferences = value;
                                    player.next_plan_dirty = true;
                                }),
                            Command::AudioEffects(value) => value.validated().and_then(|value| {
                                let store = store.as_ref().ok_or("找不到音效設定目錄")?;
                                let previous = player.audio_effects;
                                player.set_effects(value)?;
                                if let Err(error) = store.set_audio_effects(value) {
                                    let _ = player.set_effects(previous);
                                    return Err(error);
                                }
                                Ok(())
                            }),
                            Command::Prepared(ticket, command) => ticket.check().and_then(|()| {
                                player.apply(*command)?;
                                pending_start = Some((player.generation, ticket.started));
                                Ok(())
                            }),
                            command => player.apply(command),
                        };
                        if result.is_ok() && previous_generation != player.generation
                            && pending_start.is_none_or(|(gen_id, _)| gen_id != player.generation) {
                            pending_start = Some((player.generation, issued));
                        }
                        reply_result = Some((reply, result));
                    }
                    Err(RecvTimeoutError::Timeout) => player.advance(),
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                if let Some(media) = media.as_mut() {
                    while let Some(command) = media.next_button() {
                        let _ = player.apply(command);
                        flush = true;
                    }
                    let path = player.index.and_then(|index| player.queue.get(index));
                    media.update(
                        path.and_then(|path| player.online.get(path)),
                        path.and_then(|path| path.file_stem())
                            .and_then(|name| name.to_str()),
                        player.is_playing(),
                    );
                }
                if last_listen.elapsed() >= Duration::from_millis(500) {
                    last_listen = Instant::now();
                    if scrobbler.enabled() {
                        let song = player
                            .index
                            .and_then(|index| player.queue.get(index))
                            .and_then(|path| player.online.get(path));
                        scrobbler.observe(
                            player.generation,
                            song,
                            player.position(),
                            player.duration.map(|value| value.as_secs_f64()),
                            player.is_playing(),
                        );
                    }
                }
                if let Some(app) = &player.app {
                    if player.generation != announced && player.is_playing() {
                        announced = player.generation;
                        let start = pending_start.take().filter(|(generation, _)| *generation == announced).map(|(_, start)|start);
                        first_tick = Some((announced, start.unwrap_or_else(Instant::now), player.position()));
                        if let Some(start) = start {
                            crate::logger::log_event(app, "audio.playing", serde_json::json!({
                                "requestToPlayingMs": start.elapsed().as_millis()
                            }));
                        }
                        let options = app
                            .state::<crate::desktop_settings::DesktopSettings>()
                            .current();
                        if options.notifications
                            && let Some(path) = player.index.and_then(|i| player.queue.get(i))
                        {
                            let song = player.online.get(path);
                            let title = song
                                .map(|song| song.title.as_str())
                                .or_else(|| path.file_stem().and_then(|name| name.to_str()))
                                .unwrap_or("YTM Desk Next");
                            let artist = song
                                .map(|song| crate::lyrics::artist_name(&song.detail))
                                .unwrap_or("");
                            crate::desktop_settings::notify(
                                app,
                                title,
                                artist,
                                options.notify_focused,
                            );
                            notice_expiry = Some(Instant::now() + Duration::from_secs(16));
                        }
                    }
                    if notice_expiry.is_some_and(|deadline| Instant::now() >= deadline) {
                        crate::desktop_settings::remove_notice(app);
                        notice_expiry = None;
                    }
                }
                if let Some((generation, start, initial)) = first_tick {
                    if generation != player.generation || !player.is_playing() || start.elapsed() > Duration::from_secs(45) {
                        first_tick = None;
                    } else if player.position() > initial + 0.01 {
                        if let Some(app) = &player.app {
                            crate::logger::log_event(app, "audio.first_progress", serde_json::json!({
                                "elapsedMs": start.elapsed().as_millis(), "engine": player.transport
                            }));
                        }
                        first_tick = None;
                    }
                }
                if let Some((reply, result)) = reply_result.take() {
                    let _ = reply.send(result.map(|()| player.snapshot()));
                }
                resident_flag.store(
                    player.native.as_ref().is_some_and(NativeSession::is_mpv)
                        && player.outgoing.is_none(),
                    Ordering::Relaxed,
                );
                player.refresh_lookahead();
                used_queue |= !player.queue.is_empty();
                if used_queue && (flush || last_checkpoint.elapsed() >= Duration::from_secs(3)) {
                    last_checkpoint = Instant::now();
                    let current = player.checkpoint();
                    if saved.as_ref() != Some(&current)
                        && store
                            .as_ref()
                            .is_some_and(|store| store.save(&current).is_ok())
                    {
                        saved = Some(current);
                    }
                }
            }
        });
        Self(sender, resident_mpv, Arc::new(AtomicU64::new(0)))
    }

    pub(crate) fn has_resident_mpv(&self) -> bool {
        self.1.load(Ordering::Relaxed)
    }

    pub(crate) fn checkpoint(&self) {
        let (reply, result) = mpsc::channel();
        if self.0.send((Command::Checkpoint, reply)).is_ok() {
            let _ = result.recv_timeout(Duration::from_millis(350));
        }
    }

    pub(crate) fn begin_selection(&self) -> Selection {
        Selection {
            id: self.2.fetch_add(1, Ordering::AcqRel).wrapping_add(1),
            epoch: self.2.clone(),
            started: Instant::now(),
        }
    }

    fn interrupt_selection(&self, command: &Command) {
        if matches!(command, Command::Next | Command::Previous | Command::Play(_) | Command::QueueLocal(..)
            | Command::QueueOnline(_, QueueMode::Play, ..) | Command::Pause) {
            self.2.fetch_add(1, Ordering::AcqRel);
        }
    }

    pub(crate) fn post(&self, command: Command) {
        self.interrupt_selection(&command);
        let (reply, _) = mpsc::channel();
        let _ = self.0.send((command, reply));
    }

    pub(crate) fn claim_prepared(&self, path: &Path) -> Option<NativeSession> {
        let (sender, ready) = mpsc::channel();
        self.post(Command::ClaimPrepared(path.to_path_buf(), sender));
        ready.recv_timeout(Duration::from_millis(70)).ok()
    }

    pub(crate) async fn request(&self, command: Command) -> Result<Snapshot, String> {
        let playback = self.clone();
        tauri::async_runtime::spawn_blocking(move || playback.request_blocking(command))
            .await
            .map_err(|error| error.to_string())?
    }

    pub(crate) fn request_blocking(&self, command: Command) -> Result<Snapshot, String> {
        self.interrupt_selection(&command);
        let (reply, result) = mpsc::channel();
        self.0.send((command, reply)).map_err(|_| "播放器已停止")?;
        result.recv().map_err(|_| "播放器未返回结果")?
    }
}

#[derive(Default)]
struct Lookahead {
    revision: u64,
    path: Option<PathBuf>,
    attempted: bool,
    pending: Option<(PathBuf, mpsc::Receiver<Option<NativeSession>>)>,
    ready: Option<NativeSession>,
}

impl Lookahead {
    fn poll(&mut self) {
        let revision = crate::catalog::FALLBACK_REVISION.load(std::sync::atomic::Ordering::Acquire);
        if revision != self.revision {
            self.revision = revision;
            self.ready = None;
            self.pending = None;
            self.attempted = false;
        }
        if let Some((path, receiver)) = &self.pending {
            match receiver.try_recv() {
                Ok(session) => {
                    if self.path.as_ref() == Some(path) {
                        self.attempted = true;
                        self.ready = session;
                    }
                    self.pending = None;
                }
                Err(TryRecvError::Disconnected) => self.pending = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if self
            .ready
            .as_mut()
            .is_some_and(|session| !matches!(session.status(), NativeStatus::Active))
        {
            self.ready = None;
        }
    }

    fn target(&mut self, path: Option<PathBuf>) {
        if self.path != path {
            self.path = path;
            self.pending = None;
            self.attempted = false;
            self.ready = None;
        }
    }

    fn take(&mut self, path: &Path) -> Option<NativeSession> {
        self.poll();
        if self.path.as_deref() == Some(path) {
            if self.ready.is_none()
                && let Some((pending_path, receiver)) = &self.pending
                && pending_path.as_path() == path
            {
                if let Ok(session) = receiver.recv_timeout(Duration::from_millis(450)) {
                    self.ready = session;
                    self.pending = None;
                }
            }
            self.ready.take()
        } else {
            None
        }
    }
}

struct Player {
    app: Option<tauri::AppHandle>,
    native: Option<NativeSession>,
    outgoing: Option<(NativeSession, Instant, f32)>,
    transport: &'static str,
    equalizer: Equalizer,
    sink: Option<Sink>,
    output: Option<OutputStream>,
    queue: Vec<PathBuf>,
    unshuffled_queue: Vec<PathBuf>,
    played: Vec<usize>,
    priority: Vec<usize>,
    appended: Vec<usize>,
    history: Vec<usize>,
    pub(crate) audio_effects: AudioEffects,
    audio_output: crate::resume::AudioOutputConfig,
    online: std::collections::HashMap<PathBuf, crate::catalog::Song>,
    index: Option<usize>,
    generation: u64,
    duration: Option<Duration>,
    resume_at: Option<f64>,
    restore_queue: bool,
    queue_preferences: QueuePreferences,
    volume: f32,
    repeat_one: bool,
    repeat_all: bool,
    shuffle: bool,
    planned_next: Option<usize>,
    next_plan_dirty: bool,
    prefetched_gen: u64,
    lookahead: Lookahead,
    radio_candidate: Option<(PathBuf, crate::catalog::Song)>,
    lyrics: Vec<Lyric>,
    error: Option<String>,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            app: None,
            native: None,
            outgoing: None,
            transport: "idle",
            equalizer: Equalizer::default(),
            sink: None,
            output: None,
            queue: vec![],
            unshuffled_queue: vec![],
            online: Default::default(),
            index: None,
            generation: 0,
            duration: None,
            resume_at: None,
            restore_queue: true,
            queue_preferences: QueuePreferences::default(),
            volume: 0.75,
            repeat_one: false,
            repeat_all: false,
            shuffle: false,
            planned_next: None,
            next_plan_dirty: true,
            prefetched_gen: 0,
            lookahead: Lookahead::default(),
            radio_candidate: None,
            played: vec![],
            priority: vec![],
            appended: vec![],
            audio_effects: AudioEffects::default(),
            audio_output: crate::resume::AudioOutputConfig::default(),
            history: vec![],
            lyrics: vec![],
            error: None,
        }
    }
}

fn fade_gains(fraction: f32) -> (f32, f32) {
    let (incoming, outgoing) = (fraction.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).sin_cos();
    (outgoing.max(0.0), incoming)
}

#[test]
fn equal_power_transition_has_no_midpoint_dip() {
    for i in 0..=100 {
        let (outgoing, incoming) = fade_gains(i as f32 / 100.);
        assert!((outgoing * outgoing + incoming * incoming - 1.).abs() < 1e-5);
    }
}

impl Player {
    fn restore(&mut self, saved: &SavedSession) {
        let Some(app) = self.app.as_ref() else { return };
        let mut remap = Vec::new();
        for entry in saved.entries.iter().take(2000) {
            let path = match entry {
                Track::Online(song) if crate::catalog::valid_id(&song.id) => {
                    crate::catalog::queue_path(app, &song.id)
                        .ok()
                        .inspect(|path| {
                            self.online.insert(path.clone(), song.clone());
                        })
                }
                Track::Local(path) if is_local_audio(path) => Some(path.clone()),
                _ => None,
            };
            remap.push(path.map(|path| {
                self.queue.push(path);
                self.queue.len() - 1
            }));
        }
        let mapped = |index: usize| remap.get(index).copied().flatten();
        let remap_list =
            |indexes: &[usize]| indexes.iter().filter_map(|&index| mapped(index)).collect();
        self.played = remap_list(&saved.played);
        self.history = remap_list(&saved.history);
        self.priority = remap_list(&saved.priority);
        self.appended = remap_list(&saved.appended);
        self.shuffle = saved.shuffle;
        self.repeat_one = saved.repeat_one;
        self.repeat_all = saved.repeat_all;
        if saved.volume.is_finite() {
            self.volume = saved.volume.clamp(0.0, 1.0);
        }
        let chosen = saved.index.and_then(mapped);
        self.index = chosen.or_else(|| {
            let index = saved.index?;
            remap
                .get(index..)
                .and_then(|tail| tail.iter().find_map(|i| *i))
                .or_else(|| self.queue.len().checked_sub(1))
        });
        if let Some(index) = self.index {
            self.duration = saved
                .duration
                .filter(|value| {
                    chosen.is_some() && value.is_finite() && *value > 0.0 && *value <= 86400.0
                })
                .map(Duration::from_secs_f64);
            self.resume_at = Some(if chosen.is_some() && saved.position.is_finite() {
                saved.position.clamp(
                    0.0,
                    self.duration
                        .map_or(86400.0, |duration| (duration.as_secs_f64() - 0.1).max(0.0)),
                )
            } else {
                0.0
            });
            self.lyrics = read_lyrics(&self.queue[index]);
        }
    }

    fn prefetch_restored_source(&self) {
        let Some(app) = self.app.as_ref() else {
            return;
        };
        if crate::desktop_settings::is_offline_mode(app) || crate::stream_mode::is_poor_network() {
            return;
        }
        let Some(path) = self.index.and_then(|index| self.queue.get(index)) else {
            return;
        };
        if path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
            || (crate::catalog::preferred_mpv(app).is_none()
                && crate::catalog::audio_host(app).is_none())
        {
            return;
        }
        let Some(song) = self.online.get(path) else {
            return;
        };
        if crate::catalog::cached_disk_audio(app, &song.id).is_some() {
            return;
        }
        let id = song.id.clone();
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = crate::catalog::resolved_audio(&app, &id);
        });
    }

    fn position(&self) -> f64 {
        if let Some(native) = self.native.as_ref() {
            return native.position;
        }
        if let Some(sink) = self.sink.as_ref() {
            return sink.get_pos().as_secs_f64();
        }
        self.resume_at
            .or_else(|| self.duration.map(|duration| duration.as_secs_f64()))
            .unwrap_or_default()
    }

    fn checkpoint(&self) -> SavedSession {
        SavedSession {
            entries: self
                .queue
                .iter()
                .map(|path| {
                    self.online.get(path).map_or_else(
                        || Track::Local(path.clone()),
                        |song| Track::Online(song.clone()),
                    )
                })
                .collect(),
            index: self.index,
            position: if self.index.is_some()
                && self.native.is_none()
                && self.sink.is_none()
                && self.resume_at.is_none()
            {
                0.0
            } else {
                self.position()
            },
            duration: self.duration.map(|duration| duration.as_secs_f64()),
            volume: self.volume,
            repeat_one: self.repeat_one,
            repeat_all: self.repeat_all,
            shuffle: self.shuffle,
            played: self.played.clone(),
            priority: self.priority.clone(),
            history: self.history.clone(),
            appended: self.appended.clone(),
        }
    }

    fn is_playing(&self) -> bool {
        self.native
            .as_ref()
            .map(|session| !session.paused)
            .unwrap_or_else(|| {
                self.sink
                    .as_ref()
                    .is_some_and(|sink| !sink.is_paused() && !sink.empty())
            })
    }

    fn play(&mut self, index: usize) -> Result<(), String> {
        self.select_track(index, None)
    }

    fn select_track(
        &mut self,
        index: usize,
        prepared: Option<NativeSession>,
    ) -> Result<(), String> {
        self.select_at(index, prepared, 0.0)
    }

    fn select_at(
        &mut self,
        index: usize,
        prepared: Option<NativeSession>,
        position: f64,
    ) -> Result<(), String> {
        let path = self.queue.get(index).ok_or("队列中没有这首歌")?.clone();
        let prepared = prepared.or_else(|| {
            let app = self.app.as_ref()?;
            (position == 0.0 && crate::catalog::mpv_selected(app))
                .then(|| self.lookahead.take(&path))
                .flatten()
        });
        match prepared {
            Some(session) => {
                if self.activate_native(session).is_err() {
                    self.open_track(&path, position, true, true)?;
                }
            }
            None => self.open_track(&path, position, true, true)?,
        }
        self.resume_at = None;
        self.lyrics = read_lyrics(&path);
        self.priority.retain(|&i| i != index);
        if self.shuffle {
            if !self.played.contains(&index) {
                self.played.push(index);
            }
            if let Some(old) = self.index.filter(|i| *i != index) {
                self.history.push(old);
            }
        }
        self.index = Some(index);
        self.radio_candidate = None;
        self.generation = self.generation.wrapping_add(1);
        self.error = None;
        self.next_plan_dirty = true;
        Ok(())
    }

    fn refresh_lookahead(&mut self) {
        let next = self.plan_next();
        let app = self
            .app
            .as_ref()
            .filter(|app| crate::catalog::mpv_selected(app));
        let upcoming = if self.transport.starts_with("libmpv") && app.is_some() {
            if let Some(next) = next {
                (self.index != Some(next) && self.native.is_some())
                    .then(|| self.queue.get(next))
                    .flatten()
            } else {
                self.radio_candidate.as_ref().map(|(path, _)| path)
            }
        } else {
            None
        };
        if self.lookahead.path.as_ref() != upcoming {
            self.lookahead.target(upcoming.cloned());
        }
        self.lookahead.poll();
        if let Some(prepared) = self.lookahead.ready.as_mut()
            && !prepared.prepared_filters_applied
        {
            let _ = prepared.equalizer(&self.equalizer);
            if prepared.transport.starts_with("libmpv") {
                let _ = prepared.effects(self.audio_effects);
                let _ = prepared.audio_output(&self.audio_output.device, self.audio_output.exclusive);
            }
            prepared.prepared_filters_applied = true;
        }
        if let Some(app) = self.app.as_ref()
            && !self.shuffle && !self.repeat_one && self.priority.is_empty()
            && self.prefetched_gen != self.generation
            && self.is_playing()
        {
            self.prefetched_gen = self.generation;
            let mut cursor = next.or(self.index);
            let mut remaining = 1usize;
            let mut visited = Vec::with_capacity(3);
            while remaining > 0 {
                let Some(cur) = cursor else { break };
                let after = if cur + 1 < self.queue.len() {
                    Some(cur + 1)
                } else if self.repeat_all && !self.queue.is_empty() {
                    Some(0)
                } else {
                    None
                };
                let Some(cand) = after else { break };
                if Some(cand) == self.index || visited.contains(&cand) {
                    break;
                }
                visited.push(cand);
                cursor = Some(cand);
                if let Some(path) = self.queue.get(cand)
                    && let Some(song) = self.online.get(path)
                {
                    crate::catalog::prefetch_track_url_async(app, song.id.clone());
                    remaining -= 1;
                }
            }
        }
        let (Some(path), Some(app)) = (upcoming, app) else {
            return;
        };
        if !self.is_playing() || self.lookahead.attempted || self.lookahead.pending.is_some() {
            return;
        }
        self.lookahead.attempted = true;
        let (reply, ready) = mpsc::channel();
        self.lookahead.pending = Some((path.clone(), ready));
        let app = app.clone();
        let path = path.clone();
        let upcoming_song = self.online.get(&path).cloned().or_else(|| {
            self.radio_candidate
                .as_ref()
                .filter(|(target, _)| *target == path)
                .map(|(_, song)| song.clone())
        });
        tauri::async_runtime::spawn_blocking(move || {
            let session = crate::catalog::prepare_next_audio(&app, &path, upcoming_song.as_ref());
            let _ = reply.send(session);
        });
    }

    fn open_track(
        &mut self,
        path: &Path,
        position: f64,
        allow_native: bool,
        allow_stream: bool,
    ) -> Result<(), String> {
        let helper = self
            .app
            .as_ref()
            .filter(|_| allow_native)
            .and_then(crate::catalog::audio_host);
        let mpv = self
            .app
            .as_ref()
            .filter(|_| allow_native)
            .and_then(crate::catalog::preferred_mpv);
        let effective_disk = if path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
            Some(path.to_path_buf())
        } else if let Some((app, song)) = self.app.as_ref().zip(self.online.get(path)) {
            crate::catalog::cached_disk_audio(app, &song.id)
                .or_else(|| crate::catalog::cached_alternative(app, song))
        } else {
            None
        };
        if let Some(disk_path) = effective_disk {
            return self.open_disk_path(&disk_path, position, mpv.as_deref(), helper.as_deref());
        }
        let app = self.app.clone();
        let song = self.online.get(path).cloned();

        if let (Some(app), Some(song)) = (app, song) {
            if crate::desktop_settings::is_offline_mode(&app) {
                return Err("离线模式下仅可播放已下载或已缓存的本地歌曲".into());
            }
            if let Some(disk) = crate::catalog::restore_fallback(&app, &song) {
                return self.open_disk_path(&disk, position, mpv.as_deref(), helper.as_deref());
            }
            let stream = crate::catalog::resolved_audio(&app, &song.id);
            if allow_stream && (mpv.is_some() || helper.is_some()) {
                if let Some(resolved) = &stream {
                    if mpv.is_some()
                        && self.outgoing.is_none()
                        && self.native.as_ref().is_some_and(NativeSession::is_mpv)
                    {
                        let reload_ok = if let Some(session) = self.native.as_mut() {
                            let res = if resolved.is_hls {
                                session.reload_hls(&resolved.url, position, self.volume)
                            } else {
                                let persist = (position == 0.0)
                                    .then(|| {
                                        crate::catalog::stream_cache_targets(
                                            &app,
                                            &song.id,
                                            resolved.is_opus,
                                        )
                                    })
                                    .flatten();
                                session.reload_stream(&resolved.url, position, self.volume, persist)
                            };
                            if res.is_ok() {
                                self.duration = session.length.map(Duration::from_secs_f64);
                                self.transport = session.transport;
                                self.sink = None;
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        if reload_ok {
                            if !resolved.is_hls {
                                crate::catalog::remember_audio(&app, &song.id, &resolved.url);
                            }
                            return Ok(());
                        }
                        self.native = None;
                        crate::catalog::clear_resolved_audio(&app, &song.id);
                    }
                    if let Ok(session) = crate::catalog::open_online_session(
                        &app,
                        mpv.as_deref(),
                        helper.as_deref(),
                        &song.id,
                        resolved,
                        position,
                        false,
                    ) {
                        if !resolved.is_hls {
                            crate::catalog::remember_audio(&app, &song.id, &resolved.url);
                        }
                        return self.activate_native(session);
                    }
                    crate::catalog::clear_resolved_audio(&app, &song.id);
                }
            }
            let dl_url = stream
                .as_ref()
                .filter(|s| !s.is_hls && !s.is_opus)
                .map(|s| s.url.as_str());
            let dl_path = crate::catalog::download_with_youtube_fallback(&app, &song, dl_url)?;
            return match self.open_disk_path(&dl_path, position, mpv.as_deref(), helper.as_deref()) {
                Ok(()) => Ok(()),
                Err(original_open_error) => {
                    // A cached/downloaded file can exist but still be unreadable by
                    // the active audio backend. In that case, explicitly try the
                    // public YouTube alternative instead of treating the cache hit
                    // as a successful primary download.
                    let alternative_path = crate::catalog::download_youtube_alternative(&app, &song)
                        .map_err(|fallback_error| {
                            format!("{original_open_error} · YouTube fallback failed: {fallback_error}")
                        })?;
                    self.open_disk_path(
                        &alternative_path,
                        position,
                        mpv.as_deref(),
                        helper.as_deref(),
                    )
                }
            }
        }
        Err("音频来源不可用".into())
    }

    fn open_disk_path(
        &mut self,
        disk_path: &Path,
        position: f64,
        mpv: Option<&Path>,
        helper: Option<&Path>,
    ) -> Result<(), String> {
        if mpv.is_some()
            && self.outgoing.is_none()
            && self.native.as_ref().is_some_and(NativeSession::is_mpv)
        {
            let reload_ok = if let Some(session) = self.native.as_mut() {
                if session
                    .reload_file(&disk_path.to_string_lossy(), position, self.volume)
                    .is_ok()
                {
                    self.duration = session.length.map(Duration::from_secs_f64);
                    self.transport = session.transport;
                    self.sink = None;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if reload_ok {
                return Ok(());
            }
            self.native = None;
        }
        if let Some(executable) = mpv {
            if let Ok(session) =
                NativeSession::mpv(executable, &disk_path.to_string_lossy(), position, false)
            {
                return self.activate_native(session);
            }
        }
        if let Some(helper) = helper
            && disk_path.extension().and_then(|e| e.to_str()) != Some("webm")
        {
            if let Ok(session) =
                NativeSession::open(helper, &disk_path.to_string_lossy(), position, false)
            {
                return self.activate_native(session);
            }
        }
        let source = Decoder::try_from(File::open(disk_path).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
        if self.output.is_none() {
            self.output = Some(
                OutputStreamBuilder::open_default_stream().map_err(|error| error.to_string())?,
            );
        }
        let sink = Sink::connect_new(self.output.as_ref().expect("output initialized").mixer());
        sink.pause();
        sink.set_volume(rodio_perceptual_gain(self.volume));
        let duration = source.total_duration();
        sink.append(source);
        if position > 0.0 {
            let seconds = position.min(duration.map_or(position, |length| length.as_secs_f64()));
            let _ = sink.try_seek(Duration::from_secs_f64(seconds));
        }
        self.native = None;
        self.sink = Some(sink);
        self.duration = duration;
        self.transport = "compatibility";
        self.sink.as_ref().expect("sink initialized").play();
        Ok(())
    }

    fn activate_native(&mut self, mut session: NativeSession) -> Result<(), String> {
        if !session.prepared_filters_applied {
            session.equalizer(&self.equalizer)?;
            if session.transport.starts_with("libmpv") {
                session.effects(self.audio_effects)?;
                let _ = session.audio_output(&self.audio_output.device, self.audio_output.exclusive);
            }
            session.prepared_filters_applied = true;
        }
        let target_volume = if self.outgoing.is_some() { 0.0 } else { self.volume };
        if session.paused {
            // Non-blocking drop initiates closing the outgoing deck before unmuting the prepared track.
            self.native = None;
            session.activate_prepared(target_volume)?;
        } else {
            session.volume(target_volume)?;
        }
        self.sink = None;
        self.duration = session.length.map(Duration::from_secs_f64);
        self.transport = session.transport;
        self.native = Some(session);
        Ok(())
    }

    fn advance(&mut self) {
        let mut finish_fade = false;
        if let Some((ref mut old, started, fade_secs)) = self.outgoing {
            let t = (started.elapsed().as_secs_f32() / fade_secs.max(0.1)).clamp(0.0, 1.0);
            let (out_gain, in_gain) = fade_gains(t);
            let _ = old.volume(self.volume * out_gain);
            if let Some(cur) = self.native.as_mut() {
                let _ = cur.volume(self.volume * in_gain);
            }
            if t >= 1.0 || !matches!(old.status(), NativeStatus::Active) {
                finish_fade = true;
            }
        }
        if finish_fade {
            self.outgoing = None;
            if let Some(cur) = self.native.as_mut() {
                let _ = cur.volume(self.volume);
            }
        }

        let fade_secs = self.audio_effects.crossfade_seconds;
        if fade_secs > 0 && !self.audio_output.exclusive && self.outgoing.is_none() && !self.repeat_one && self.is_playing() {
            let should_fade = self.native.as_ref().is_some_and(|session| {
                session.length.is_some_and(|len| {
                    len > fade_secs as f64 + 2.0
                        && session.position > 1.0
                        && (len - session.position) <= fade_secs as f64
                })
            });
            if should_fade && self.lookahead.ready.is_some() {
                if let Some(next) = self.next_track(true) {
                    if let Some(old) = self.native.take() {
                        self.outgoing = Some((old, Instant::now(), fade_secs as f32));
                        if let Err(err) = self.play(next) {
                            self.outgoing = None;
                            self.error = Some(err);
                        }
                        return;
                    }
                } else if let Some((path, song)) = self.radio_candidate.take() {
                    let prepared = self.lookahead.take(&path);
                    if prepared.is_some() {
                        if let Some(old) = self.native.take() {
                            self.outgoing = Some((old, Instant::now(), fade_secs as f32));
                            let existing = self.queue.iter().position(|item| item == &path);
                            let idx = existing.unwrap_or(self.queue.len());
                            if existing.is_none() {
                                self.queue.push(path.clone());
                            }
                            self.online.insert(path, song);
                            if let Err(err) = self.select_track(idx, prepared) {
                                self.outgoing = None;
                                self.error = Some(err);
                            }
                            return;
                        }
                    } else {
                        self.radio_candidate = Some((path, song));
                    }
                }
            }
        }

        if let Some(session) = self.native.as_mut() {
            let previous_position = session.position;
            let status = session.status();
            let network = self.transport.ends_with("-stream") || self.transport == "libmpv-hls";
            // An unavailable stream can send End instead of Error before its
            // first audio frame. Retry this queue item once on a file backend.
            let status = match status {
                NativeStatus::Ended if network && previous_position < 0.25 && session.position < 0.25
                    && session.length.is_none_or(|seconds| seconds > 1.0) =>
                    NativeStatus::Failed("Stream ended before playback started".into()),
                other => other,
            };
            match status {
                NativeStatus::Active => return,
                NativeStatus::Ended => {
                    self.native = None;
                }
                NativeStatus::Failed(native_error) => {
                    if self.transport.ends_with("-stream") || self.transport == "libmpv-hls" {
                        crate::stream_mode::record_failure();
                    }
                    let position = session.position;
                    let was_paused = session.paused;
                    let was_stream = network;
                    self.native = None;
                    let Some(path) = self.index.and_then(|index| self.queue.get(index)).cloned()
                    else {
                        self.error = Some(native_error);
                        return;
                    };
                    if was_stream && let (Some(app), Some(song)) = (self.app.as_ref(), self.online.get(&path)) {
                        crate::catalog::clear_resolved_audio(app, &song.id);
                    }
                    self.error = self
                        .open_track(&path, position, was_stream, false)
                        .err()
                        .map(|message| format!("{native_error} · {message}"));
                    if was_paused && self.error.is_none() {
                        let _ = self.apply(Command::Pause);
                    }
                    return;
                }
            }
        } else {
            if !self.sink.as_ref().is_some_and(|sink| sink.empty()) {
                return;
            }
            self.sink = None;
        }
        if let Some(next) = self.next_track(true) {
            self.error = self.play(next).err();
        } else if let Some((path, song)) = self.radio_candidate.take() {
            let prepared = self.lookahead.take(&path);
            let existing = self.queue.iter().position(|item| item == &path);
            let idx = existing.unwrap_or(self.queue.len());
            if existing.is_none() {
                self.queue.push(path.clone());
            }
            self.online.insert(path, song);
            self.error = self.select_track(idx, prepared).err();
        }
    }

    fn plan_next(&mut self) -> Option<usize> {
        if self.next_plan_dirty {
            self.planned_next = self.pick_next();
            self.next_plan_dirty = false;
        }
        self.planned_next
    }

    fn pick_next(&self) -> Option<usize> {
        let index = self.index?;
        if let Some(&next) = self.priority.first() {
            return Some(next);
        }
        if index + 1 < self.queue.len() {
            Some(index + 1)
        } else if self.repeat_all && !self.queue.is_empty() {
            Some(0)
        } else {
            None
        }
    }

    fn next_track(&mut self, automatic: bool) -> Option<usize> {
        let index = self.index?;
        if automatic && self.repeat_one {
            return Some(index);
        }
        let next = self.plan_next();
        self.next_plan_dirty = true;
        next
    }

    fn shuffle_visible_queue(&mut self) {
        let len = self.queue.len();
        if len <= 1 {
            self.played.clear();
            self.played.extend(self.index);
            self.history.clear();
            self.next_plan_dirty = true;
            return;
        }
        if self.unshuffled_queue.is_empty() {
            self.unshuffled_queue = self.queue.clone();
        }
        let mut used = vec![false; len];
        let mut order = Vec::with_capacity(len);
        if let Some(cur) = self.index.filter(|&i| i < len) {
            order.push(cur);
            used[cur] = true;
        }
        for &p in &self.priority {
            if p < len && !used[p] {
                order.push(p);
                used[p] = true;
            }
        }
        let mut non_appended = Vec::new();
        let mut appended_rest = Vec::new();
        for i in 0..len {
            if used[i] {
                continue;
            }
            if !self.queue_preferences.shuffle_entire_queue && self.appended.contains(&i) {
                appended_rest.push(i);
            } else {
                non_appended.push(i);
            }
        }
        let shuffle_slice = |slice: &mut Vec<usize>| {
            if slice.len() < 2 {
                return;
            }
            let before = slice.clone();
            fastrand::shuffle(slice.as_mut_slice());
            if *slice == before {
                slice.rotate_left(1);
            }
        };
        if !self.queue_preferences.shuffle_entire_queue && !non_appended.is_empty() {
            shuffle_slice(&mut non_appended);
            order.extend(non_appended);
            order.extend(appended_rest);
        } else {
            non_appended.extend(appended_rest);
            shuffle_slice(&mut non_appended);
            order.extend(non_appended);
        }
        self.edit_queue(order);
        self.played.clear();
        self.played.extend(self.index);
        self.history.clear();
        self.next_plan_dirty = true;
    }

    fn unshuffle_visible_queue(&mut self) {
        if self.unshuffled_queue.is_empty() || self.queue.len() <= 1 {
            self.unshuffled_queue.clear();
            self.played.clear();
            self.played.extend(self.index);
            self.history.clear();
            self.next_plan_dirty = true;
            return;
        }
        let len = self.queue.len();
        let mut used = vec![false; len];
        let mut order = Vec::with_capacity(len);
        for orig_path in &self.unshuffled_queue {
            if let Some(pos) = self
                .queue
                .iter()
                .enumerate()
                .position(|(i, p)| !used[i] && p == orig_path)
            {
                used[pos] = true;
                order.push(pos);
            }
        }
        for (i, &taken) in used.iter().enumerate() {
            if !taken {
                order.push(i);
            }
        }
        self.unshuffled_queue.clear();
        self.edit_queue(order);
        self.played.clear();
        self.played.extend(self.index);
        self.history.clear();
        self.next_plan_dirty = true;
    }

    fn queue_online(
        &mut self,
        mut entries: Vec<(PathBuf, crate::catalog::Song)>,
        mode: QueueMode,
        start: usize,
        shuffle: bool,
        prepared: Option<NativeSession>,
    ) -> Result<(), String> {
        if self.queue_preferences.prevent_duplicates && !matches!(mode, QueueMode::Play) {
            let mut seen: std::collections::HashSet<String> =
                self.online.values().map(|song| song.id.clone()).collect();
            entries.retain(|(_, song)| seen.insert(song.id.clone()));
        }
        let (paths, songs): (Vec<_>, std::collections::HashMap<_, _>) = entries
            .into_iter()
            .map(|(path, song)| (path.clone(), (path, song)))
            .unzip();
        if matches!(mode, QueueMode::Play) {
            self.replace_queue(paths, songs, start, shuffle, prepared)?;
        } else {
            if self.queue.len() + paths.len() > 2000 {
                return Err("播放队列最多保留 2,000 首".into());
            }
            let point = if matches!(mode, QueueMode::Next) {
                self.index.map_or(0, |index| index + 1)
            } else {
                self.queue.len()
            };
            let added = paths.len();
            if added == 0 {
                return Ok(());
            }
            if !self.unshuffled_queue.is_empty() {
                self.unshuffled_queue.extend(paths.iter().cloned());
            }
            self.queue.splice(point..point, paths);
            self.online.extend(songs);
            for index in self
                .played
                .iter_mut()
                .chain(&mut self.history)
                .chain(&mut self.priority)
                .chain(&mut self.appended)
            {
                if *index >= point {
                    *index += added;
                }
            }
            if matches!(mode, QueueMode::Next) {
                self.priority.splice(0..0, point..point + added);
            } else {
                self.appended.extend(point..point + added);
                if self.shuffle && self.queue_preferences.shuffle_entire_queue {
                    self.shuffle_visible_queue();
                }
            }
            self.next_plan_dirty = true;
        }
        Ok(())
    }

    fn replace_queue(
        &mut self,
        paths: Vec<PathBuf>,
        songs: std::collections::HashMap<PathBuf, crate::catalog::Song>,
        start: usize,
        shuffle: bool,
        prepared: Option<NativeSession>,
    ) -> Result<(), String> {
        let old_queue = std::mem::replace(&mut self.queue, paths);
        let old_unshuffled = std::mem::take(&mut self.unshuffled_queue);
        let old_online = std::mem::replace(&mut self.online, songs);
        let old_index = self.index.take();
        let old_played = std::mem::take(&mut self.played);
        let old_history = std::mem::take(&mut self.history);
        let old_priority = std::mem::take(&mut self.priority);
        let old_appended = std::mem::take(&mut self.appended);
        let shuffle = shuffle || (self.queue_preferences.keep_shuffle && self.shuffle);
        let old_shuffle = std::mem::replace(&mut self.shuffle, shuffle);
        let play_start = if shuffle && self.queue.len() > 1 && start < self.queue.len() {
            self.unshuffled_queue = self.queue.clone();
            let mut rest: Vec<usize> = (0..self.queue.len()).filter(|&i| i != start).collect();
            if rest.len() >= 2 {
                let before = rest.clone();
                fastrand::shuffle(rest.as_mut_slice());
                if rest == before {
                    rest.rotate_left(1);
                }
            }
            let mut order = Vec::with_capacity(self.queue.len());
            order.push(start);
            order.extend(rest);
            self.queue = order.into_iter().map(|i| self.queue[i].clone()).collect();
            0
        } else {
            start
        };
        if let Err(error) = self.select_track(play_start, prepared) {
            self.queue = old_queue;
            self.unshuffled_queue = old_unshuffled;
            self.online = old_online;
            self.index = old_index;
            self.played = old_played;
            self.history = old_history;
            self.priority = old_priority;
            self.appended = old_appended;
            self.shuffle = old_shuffle;
            return Err(error);
        }
        Ok(())
    }

    fn edit_queue(&mut self, order: Vec<usize>) {
        self.next_plan_dirty = true;
        let mut remap = vec![None; self.queue.len()];
        for (index, &old) in order.iter().enumerate() {
            remap[old] = Some(index);
        }
        self.queue = order
            .into_iter()
            .map(|index| self.queue[index].clone())
            .collect();
        self.index = self.index.and_then(|index| remap[index]);
        for indexes in [
            &mut self.played,
            &mut self.history,
            &mut self.priority,
            &mut self.appended,
        ] {
            *indexes = indexes.iter().filter_map(|&old| remap[old]).collect();
        }
        let remaining: std::collections::HashSet<_> = self.queue.iter().collect();
        self.online.retain(|path, _| remaining.contains(path));
    }

    fn apply(&mut self, command: Command) -> Result<(), String> {
        if matches!(
            &command,
            Command::Add(_)
                | Command::QueueOnline(..)
                | Command::RepeatOne
                | Command::CycleRepeat
                | Command::Shuffle
        ) {
            self.next_plan_dirty = true;
        }
        match command {
            Command::Snapshot
            | Command::Checkpoint
            | Command::RestoreQueue(_)
            | Command::QueuePreferences(_) => {}
            Command::ResetLookahead => self.lookahead = Lookahead::default(),
            Command::ClaimPrepared(path, reply) => {
                if self.app.as_ref().is_some_and(crate::catalog::mpv_selected) {
                    if let Some(session) = self.lookahead.take(&path) {
                        if let Err(error) = reply.send(session) {
                            self.lookahead.ready = Some(error.0);
                        }
                    }
                }
            }
            Command::RadioCandidate(seed, candidate) => {
                let current = self
                    .index
                    .and_then(|index| self.queue.get(index))
                    .and_then(|path| self.online.get(path));
                if current.is_some_and(|song| song.id == seed) {
                    self.radio_candidate =
                        self.app.as_ref().zip(candidate).and_then(|(app, song)| {
                            crate::catalog::queue_path(app, &song.id)
                                .ok()
                                .map(|path| (path, song))
                        });
                }
            }
            Command::UpdateSongTitle(id, title) => {
                if !title.trim().is_empty() {
                    for song in self.online.values_mut() {
                        if song.id == id {
                            song.title = title.clone();
                        }
                    }
                    if let Some((_, cand)) = self.radio_candidate.as_mut() {
                        if cand.id == id {
                            cand.title = title;
                        }
                    }
                }
            }
            Command::Add(paths) => {
                for path in paths {
                    if is_local_audio(&path) && !self.queue.contains(&path) {
                        self.queue.push(path);
                    }
                }
                if self.index.is_none() && !self.queue.is_empty() {
                    self.play(0)?;
                }
            }
            Command::Prepared(ticket, inner) => {
                ticket.check()?;
                return self.apply(*inner);
            }
            Command::PlayOnline(path, song, prepared) => {
                self.outgoing = None;
                let existing = self.queue.iter().position(|item| item == &path);
                let index = existing.unwrap_or(self.queue.len());
                if existing.is_none() {
                    self.queue.push(path.clone());
                }
                let old_song = self.online.insert(path.clone(), song);
                if let Err(error) = self.select_track(index, prepared) {
                    if let Some(old) = old_song {
                        self.online.insert(path, old);
                    } else {
                        self.online.remove(&path);
                    }
                    if existing.is_none() {
                        self.queue.pop();
                    }
                    return Err(error);
                }
            }
            Command::SwitchCurrentAudio(new_path, pos) => {
                self.outgoing = None;
                let idx = self.index.ok_or("当前没有正在播放的曲目")?;
                let old_path = self.queue.get(idx).cloned().ok_or("当前播放索引无效")?;
                let shared_elsewhere = self
                    .queue
                    .iter()
                    .enumerate()
                    .any(|(i, p)| i != idx && p == &old_path);
                let song = if shared_elsewhere {
                    self.online.get(&old_path).cloned()
                } else {
                    self.online.remove(&old_path)
                };
                if let Some(song) = song {
                    self.online.insert(new_path.clone(), song);
                }
                self.queue[idx] = new_path;
                self.select_at(idx, None, pos)?;
            }
            Command::QueueLocal(paths, index, shuffle) => {
                self.outgoing = None;
                if paths.get(index).is_none_or(|path| !is_local_audio(path)) {
                    return Err("本地歌曲文件不可用，请刷新音乐目录".into());
                }
                let start = paths[..index]
                    .iter()
                    .filter(|path| is_local_audio(path))
                    .count();
                let paths = paths
                    .into_iter()
                    .filter(|path| is_local_audio(path))
                    .collect();
                self.replace_queue(paths, Default::default(), start, shuffle, None)?;
            }
            Command::QueueOnline(entries, mode, start, shuffle, prepared) => {
                self.queue_online(entries, mode, start, shuffle, prepared)?
            }
            Command::MoveQueue([from, to]) => {
                if from >= self.queue.len() || to >= self.queue.len() {
                    return Err("队列已更新".into());
                }
                let mut order: Vec<_> = (0..self.queue.len()).collect();
                order.remove(from);
                order.insert(to, from);
                self.edit_queue(order);
                // Explicit reordering takes precedence over pending insertions.
                self.priority.sort_unstable();
            }
            Command::RemoveQueue(index) => {
                if index >= self.queue.len() || self.index == Some(index) {
                    return Err("无法移除此队列项".into());
                }
                self.edit_queue((0..self.queue.len()).filter(|&i| i != index).collect());
            }
            Command::ClearUpcoming => {
                self.edit_queue((0..self.index.map_or(0, |index| index + 1)).collect());
                self.priority.clear();
            }
            Command::Play(index) => {
                self.outgoing = None;
                self.play(index)?;
            }
            Command::Next => {
                self.outgoing = None;
                if let Some(next) = self.next_track(false).or_else(|| {
                    self.index
                        .is_none()
                        .then_some(0)
                        .filter(|_| !self.queue.is_empty())
                }) {
                    self.play(next)?;
                }
            }
            Command::Previous => {
                self.outgoing = None;
                if let Some(index) = self.index {
                    if index == 0 && self.repeat_all && !self.queue.is_empty() {
                        self.play(self.queue.len() - 1)?;
                    } else {
                        self.play(index.saturating_sub(1))?;
                    }
                }
            }
            Command::Pause => {
                self.finish_transition();
                if let Some(session) = self.native.as_mut() {
                    session.pause(true)?;
                } else if let Some(sink) = &self.sink {
                    sink.pause();
                }
            }
            Command::Resume => {
                if let Some(session) = self.native.as_mut() {
                    session.pause(false)?;
                } else if let Some(sink) = &self.sink {
                    sink.play();
                } else if let Some(index) = self.index {
                    self.select_at(index, None, self.resume_at.unwrap_or_default())?;
                }
            }
            Command::Toggle => {
                self.finish_transition();
                if let Some(session) = self.native.as_mut() {
                    session.pause(!session.paused)?;
                } else if let Some(sink) = &self.sink {
                    if sink.is_paused() {
                        sink.play();
                    } else {
                        sink.pause();
                    }
                } else if !self.queue.is_empty() {
                    self.select_at(
                        self.index.unwrap_or(0),
                        None,
                        self.resume_at.unwrap_or_default(),
                    )?;
                }
            }
            Command::Seek(seconds) if seconds.is_finite() && seconds >= 0.0 => {
                self.finish_transition();
                self.seek_to(seconds)?;
            }
            Command::SeekBy(delta) if delta.is_finite() => {
                if self.index.is_some() {
                    let target = (self.position() + delta).max(0.0);
                    let bounded = self
                        .duration
                        .map_or(target, |d| target.min((d.as_secs_f64() - 0.1).max(0.0)));
                    self.finish_transition();
                    self.seek_to(bounded)?;
                }
            }
            Command::Volume(volume) if volume.is_finite() => {
                self.volume = volume.clamp(0.0, 1.0);
                if let Some(session) = self.native.as_mut() {
                    if self.outgoing.is_none() {
                        session.volume(self.volume)?;
                    }
                } else if let Some(sink) = &self.sink {
                    sink.set_volume(rodio_perceptual_gain(self.volume));
                }
            }
            Command::AudioEffects(value) => self.set_effects(value.validated()?)?,
            Command::AudioOutput(device, exclusive) => {
                self.finish_transition();
                if let Some(session) = self
                    .native
                    .as_mut()
                    .filter(|s| s.transport.starts_with("libmpv"))
                {
                    session.audio_output(&device, exclusive)?;
                }
                self.audio_output = crate::resume::AudioOutputConfig { device, exclusive };
                self.lookahead = Lookahead::default();
            }
            Command::Equalizer(profile) => {
                self.equalizer = profile.checked()?;
                if let Some(next) = self.lookahead.ready.as_mut() { next.prepared_filters_applied = false; }
                if let Some(session) = self.native.as_mut() {
                    session.equalizer(&self.equalizer)?;
                }
            }
            Command::RepeatOne => {
                self.repeat_one = !self.repeat_one;
                self.repeat_all = false;
            }
            Command::CycleRepeat => {
                (self.repeat_all, self.repeat_one) = match (self.repeat_all, self.repeat_one) {
                    (false, false) => (true, false),
                    (true, false) => (false, true),
                    _ => (false, false),
                };
            }
            Command::Shuffle => {
                self.shuffle = !self.shuffle;
                if self.shuffle {
                    self.shuffle_visible_queue();
                } else {
                    self.unshuffle_visible_queue();
                }
            }
            Command::Volume(_) | Command::Seek(_) | Command::SeekBy(_) => {
                return Err("无效的播放参数".into())
            }
        }
        Ok(())
    }

    fn seek_to(&mut self, seconds: f64) -> Result<(), String> {
        if let Some(session) = self.native.as_mut() {
            session.seek(seconds)?;
        } else if let (Some(sink), Some(duration)) = (&self.sink, self.duration) {
            sink.try_seek(Duration::from_secs_f64(seconds.min(duration.as_secs_f64())))
                .map_err(|error| error.to_string())?;
        } else if self.resume_at.is_some() {
            self.resume_at = Some(seconds.min(
                self.duration.map_or(86400.0, |duration| {
                    (duration.as_secs_f64() - 0.1).max(0.0)
                }),
            ));
        }
        Ok(())
    }

    fn finish_transition(&mut self) {
        if self.outgoing.take().is_some() {
            if let Some(cur) = self.native.as_mut() { let _ = cur.volume(self.volume); }
        }
    }

    fn set_effects(&mut self, value: AudioEffects) -> Result<(), String> {
        if let Some(session) = self
            .native
            .as_mut()
            .filter(|session| session.transport.starts_with("libmpv"))
        {
            session.effects(value)?;
        }
        if let Some(next) = self.lookahead.ready.as_mut() { next.prepared_filters_applied = false; }
        if value.crossfade_seconds == 0 { self.finish_transition(); }
        self.audio_effects = value;
        Ok(())
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            next_song: if self.repeat_one {
                None
            } else {
                self.planned_next
                    .and_then(|index| self.queue.get(index))
                    .and_then(|path| self.online.get(path))
                    .cloned()
            },
            current_song: self
                .index
                .and_then(|i| self.online.get(&self.queue[i]))
                .cloned(),
            queue: self
                .queue
                .iter()
                .map(|path| {
                    if let Some(song) = self.online.get(path) {
                        return song.title.clone();
                    }
                    path.file_stem()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
                .collect(),
            queue_ids: self
                .queue
                .iter()
                .map(|path| self.online.get(path).map(|song| song.id.clone()))
                .collect(),
            queue_songs: self
                .queue
                .iter()
                .map(|path| self.online.get(path).cloned())
                .collect(),
            index: self.index,
            position: self.position(),
            duration: self.duration.map(|duration| duration.as_secs_f64()),
            playing: self.is_playing(),
            ended: self.index.is_some()
                && self.native.is_none()
                && self.sink.is_none()
                && self.resume_at.is_none()
                && self.error.is_none(),
            transport: self.transport,
            speed: if self.transport.starts_with("libmpv") {
                self.audio_effects.speed
            } else {
                1.0
            },
            audio_effects: self.audio_effects,
            equalizer: self.equalizer,
            has_next: self.index.map_or(!self.queue.is_empty(), |index| {
                self.repeat_all
                    || !self.priority.is_empty()
                    || index + 1 < self.queue.len()
            }),
            volume: self.volume,
            repeat_one: self.repeat_one,
            repeat_all: self.repeat_all,
            shuffle: self.shuffle,
            restore_queue: self.restore_queue,
            queue_preferences: self.queue_preferences,
            lyrics: self.lyrics.clone(),
            error: self.error.clone(),
        }
    }
}

pub(crate) fn is_local_audio(path: &Path) -> bool {
    path.is_absolute()
        && path.is_file()
        && path.extension().is_some_and(|value| {
            matches!(
                value.to_string_lossy().to_ascii_lowercase().as_str(),
                "mp3" | "m4a" | "mp4" | "flac" | "wav" | "ogg"
            )
        })
}

fn read_lyrics(path: &Path) -> Vec<Lyric> {
    let mut contents = String::new();
    let result = File::open(path.with_extension("lrc"))
        .and_then(|file| file.take(1024 * 1024).read_to_string(&mut contents));
    if result.is_err() {
        return vec![];
    }
    parse_lyrics(&contents)
}

pub(crate) fn parse_lyrics(contents: &str) -> Vec<Lyric> {
    let mut lyrics = Vec::new();
    let mut offset_secs = 0.0_f64;
    for raw_line in contents.trim_start_matches('\u{feff}').lines() {
        let trimmed = raw_line.trim();
        if let Some(val) = trimmed
            .strip_prefix("[offset:")
            .or_else(|| trimmed.strip_prefix("[OFFSET:"))
            .and_then(|s| s.strip_suffix(']'))
        {
            if let Ok(ms) = val.trim().parse::<f64>() {
                offset_secs = ms / 1000.0;
            }
            continue;
        }
        let mut rest = trimmed;
        let mut timestamps = Vec::new();
        while let Some((tag, text)) = rest
            .strip_prefix('[')
            .and_then(|value| value.split_once(']'))
        {
            let Some(time) = tag.split_once(':').and_then(|(m, s)| {
                let minute = m.parse::<u32>().ok()?;
                let second = s.parse::<f64>().ok()?;
                (0.0..60.0)
                    .contains(&second)
                    .then_some(f64::from(minute) * 60.0 + second)
            }) else {
                break;
            };
            timestamps.push((time + offset_secs).max(0.0));
            rest = text;
        }
        if timestamps.is_empty() {
            continue;
        }
        let mut voice = String::new();
        let mut background = false;
        let mut body = rest.trim_start();
        loop {
            if let Some(after) = body.strip_prefix("v1:").or_else(|| body.strip_prefix("[v1:]")) {
                voice = "v1".to_owned();
                body = after.trim_start();
            } else if let Some(after) = body.strip_prefix("v2:").or_else(|| body.strip_prefix("[v2:]")) {
                voice = "v2".to_owned();
                body = after.trim_start();
            } else if let Some(after) = body.strip_prefix("bg:").or_else(|| body.strip_prefix("[bg:]")) {
                background = true;
                body = after.trim_start();
            } else {
                break;
            }
        }
        let (clean_text, parsed_words) = parse_enhanced_lrc_words(body, timestamps[0]);
        let line_text = clean_text.trim().to_owned();
        for (idx, time) in timestamps.into_iter().enumerate() {
            let words = if idx == 0 && !line_text.is_empty() {
                parsed_words.clone()
            } else {
                Vec::new()
            };
            lyrics.push(Lyric {
                time,
                text: line_text.clone(),
                words,
                background: if line_text.is_empty() { false } else { background },
                voice: if line_text.is_empty() { String::new() } else { voice.clone() },
                ..Default::default()
            });
        }
    }
    if !lyrics.iter().any(|l| !l.text.is_empty()) {
        return Vec::new();
    }
    lyrics.sort_by(|a, b| a.time.total_cmp(&b.time));
    finalize_line_word_ends(&mut lyrics);
    lyrics
}

fn parse_enhanced_lrc_words(body: &str, line_start: f64) -> (String, Vec<TimedWord>) {
    let mut clean = String::with_capacity(body.len());
    let mut words: Vec<(String, f64)> = Vec::new();
    let mut rest = body;
    let mut cur_start = line_start;
    let mut has_tags = false;

    while let Some(open) = rest.find('<') {
        let prefix = &rest[..open];
        let after = &rest[open + 1..];
        if let Some(close) = after.find('>') {
            let tag = &after[..close];
            if let Some(t) = tag.split_once(':').and_then(|(m, s)| {
                let minute = m.parse::<u32>().ok()?;
                let second = s.parse::<f64>().ok()?;
                (0.0..60.0)
                    .contains(&second)
                    .then_some(f64::from(minute) * 60.0 + second)
            }) {
                has_tags = true;
                if !prefix.is_empty() {
                    clean.push_str(prefix);
                    words.push((prefix.to_owned(), cur_start));
                }
                cur_start = t;
                rest = &after[close + 1..];
                continue;
            }
        }
        clean.push_str(&rest[..open + 1]);
        rest = &rest[open + 1..];
    }
    if !rest.is_empty() {
        clean.push_str(rest);
        if has_tags {
            words.push((rest.to_owned(), cur_start));
        }
    }
    if !has_tags || words.len() < 2 {
        return (clean, Vec::new());
    }
    let trimmed_clean = clean.trim();
    let joined: String = words.iter().map(|(w, _)| w.as_str()).collect();
    if joined.trim() != trimmed_clean {
        return (clean, Vec::new());
    }
    let mut out = Vec::with_capacity(words.len());
    for i in 0..words.len() {
        let (ref text, start) = words[i];
        let end = words
            .get(i + 1)
            .map(|(_, next_s)| *next_s)
            .filter(|e| *e > start)
            .unwrap_or(start + 0.45);
        out.push(TimedWord {
            text: text.clone(),
            start,
            end,
        });
    }
    (clean, out)
}

pub(crate) fn finalize_line_word_ends(lines: &mut [Lyric]) {
    for i in 0..lines.len() {
        let next_line_time = lines
            .get(i + 1)
            .map(|l| l.time)
            .filter(|t| *t > lines[i].time);
        let fill_words = |words: &mut [TimedWord], fallback_end: Option<f64>| {
            let len = words.len();
            for j in 0..len {
                if words[j].end <= words[j].start {
                    let next_w = words.get(j + 1).map(|w| w.start).filter(|s| *s > words[j].start);
                    words[j].end = next_w
                        .or(fallback_end
                            .filter(|e| *e > words[j].start)
                            .map(|e| e.min(words[j].start + 3.0)))
                        .unwrap_or(words[j].start + 0.45);
                }
            }
        };
        fill_words(&mut lines[i].words, next_line_time);
        fill_words(&mut lines[i].romanization_words, next_line_time);
    }
}

/// Maps a normalized linear UI volume slider (`0.0..=1.0`) to a perceptually smooth
/// linear amplitude gain for `rodio::Sink` (used on macOS / Linux and compatibility fallback).
/// Human hearing is logarithmic; a 2.5 power curve gives comfortable fine-grained control
/// in the quiet 1%–30% range instead of cramming all usable attenuation into 0%–10%.
fn rodio_perceptual_gain(volume: f32) -> f32 {
    if !volume.is_finite() || volume <= 0.0 {
        0.0
    } else if volume >= 1.0 {
        1.0
    } else {
        volume.powf(2.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shuffled_cycle_and_repeat_modes() {
        let mut p = Player::default();
        p.queue = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        p.index = Some(2);
        p.apply(Command::Shuffle).unwrap();
        // Currently playing track ("c") moves to position 0 and remaining tracks are visibly shuffled
        assert_eq!(p.index, Some(0));
        assert_eq!(p.queue[0], PathBuf::from("c"));
        assert_eq!(p.queue.len(), 4);
        for step in 1..4 {
            let n = p.next_track(true).unwrap();
            assert_eq!(n, step);
            p.index = Some(n);
        }
        assert!(p.next_track(true).is_none());
        p.apply(Command::CycleRepeat).unwrap();
        assert_eq!(p.next_track(true), Some(0));
        p.apply(Command::CycleRepeat).unwrap();
        assert_eq!(p.next_track(true), p.index);
        // Turning shuffle off restores original order and keeps current track pointed accurately
        let current_path = p.queue[p.index.unwrap()].clone();
        p.apply(Command::Shuffle).unwrap();
        assert_eq!(p.queue, vec![PathBuf::from("a"), "b".into(), "c".into(), "d".into()]);
        assert_eq!(p.queue[p.index.unwrap()], current_path);
    }
    #[test]
    fn shuffle_keeps_priority_and_manual_additions_after_collection() {
        let mut player = Player {
            queue: ["one", "two", "next", "extra"].map(PathBuf::from).into(),
            shuffle: false,
            index: Some(0),
            priority: vec![2],
            appended: vec![3],
            ..Player::default()
        };
        player.apply(Command::Shuffle).unwrap();
        // Queue order should be: current("one"), priority("next"), shuffled collection("two"), appended("extra")
        assert_eq!(player.queue[0], PathBuf::from("one"));
        assert_eq!(player.queue[1], PathBuf::from("next"));
        assert_eq!(player.queue[2], PathBuf::from("two"));
        assert_eq!(player.queue[3], PathBuf::from("extra"));
        assert_eq!(player.next_track(false), Some(1));
    }

    #[test]
    fn shuffle_uses_the_prepared_order_and_replans_after_queue_edits() {
        let mut player = Player {
            queue: ["current", "a", "b", "c"].map(PathBuf::from).into(),
            index: Some(0),
            ..Player::default()
        };
        player.apply(Command::Shuffle).unwrap();
        let prepared = player.plan_next().unwrap();
        assert_eq!(prepared, 1);
        let removed_path = player.queue[prepared].clone();
        player.apply(Command::RemoveQueue(prepared)).unwrap();
        let remaining = player.plan_next().unwrap();
        assert_ne!(player.queue[remaining], removed_path);
        assert_eq!(player.next_track(true), Some(remaining));
    }

    #[test]
    fn lrc_skips_metadata_and_sorts_repeated_timestamps() {
        let lyrics = parse_lyrics(
            "\u{feff}[ti:Track]\n[00:12.20][00:02.05]Repeat\n[00:07.10]Middle\n[00:99]Invalid",
        );
        let lines: Vec<_> = lyrics
            .iter()
            .map(|line| (line.time, line.text.as_str()))
            .collect();
        assert_eq!(lines, [(2.05, "Repeat"), (7.1, "Middle"), (12.2, "Repeat")]);
    }

    #[test]
    fn playback_commands_keep_valid_state_without_an_audio_device() {
        let mut player = Player::default();
        assert!(player.apply(Command::Seek(f64::NAN)).is_err());
        assert!(player.apply(Command::Play(4)).is_err());
        player.apply(Command::Volume(2.0)).unwrap();
        player.apply(Command::RepeatOne).unwrap();
        let state = player.snapshot();
        assert_eq!(state.volume, 1.0);
        assert!(state.repeat_one);
        assert_eq!(state.index, None);
        assert!(!state.playing);
    }

    #[test]
    fn parses_duet_and_background_lrc_markers() {
        let lyrics = parse_lyrics("[00:05.00][v2:] Duet line\n[00:08.00][bg:] (Ooh)");
        assert_eq!(lyrics.len(), 2);
        assert_eq!(lyrics[0].voice, "v2");
        assert!(!lyrics[0].background);
        assert_eq!(lyrics[0].text, "Duet line");
        assert!(lyrics[1].background);
        assert_eq!(lyrics[1].text, "(Ooh)");
    }

    #[test]
    fn validates_extended_audio_effects_and_crossfade() {
        let ok = AudioEffects {
            speed: 1.25,
            pitch: 2,
            reverb: crate::resume::Reverb::Hall,
            vocal_removal: true,
            loudness_normalization: true,
            loudness_target: -16,
            crossfade_seconds: 6,
            silence_trim: false,
        };
        assert!(ok.validated().is_ok());
        let too_long = AudioEffects {
            crossfade_seconds: 20,
            ..ok
        };
        assert!(too_long.validated().is_err());
    }

    #[test]
    fn rodio_perceptual_gain_maps_linear_slider_to_smooth_curve() {
        assert_eq!(rodio_perceptual_gain(0.0), 0.0);
        assert_eq!(rodio_perceptual_gain(-0.5), 0.0);
        assert_eq!(rodio_perceptual_gain(f32::NAN), 0.0);
        assert_eq!(rodio_perceptual_gain(1.0), 1.0);
        assert_eq!(rodio_perceptual_gain(1.5), 1.0);
        let low = rodio_perceptual_gain(0.1);
        let mid = rodio_perceptual_gain(0.5);
        let high = rodio_perceptual_gain(0.8);
        assert!(low > 0.0 && low < 0.01, "10% slider should be genuinely quiet, got {low}");
        assert!(mid > 0.15 && mid < 0.22, "50% slider should be around -15 dB, got {mid}");
        assert!(low < mid && mid < high && high < 1.0);
    }
}