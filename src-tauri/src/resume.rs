use crate::catalog::Song;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Track {
    Online(Song),
    Local(PathBuf),
}

#[derive(Deserialize, PartialEq, Serialize)]
pub(crate) struct Session {
    pub entries: Vec<Track>,
    pub index: Option<usize>,
    pub position: f64,
    pub duration: Option<f64>,
    pub volume: f32,
    pub repeat_one: bool,
    pub repeat_all: bool,
    pub shuffle: bool,
    pub played: Vec<usize>,
    pub priority: Vec<usize>,
    pub history: Vec<usize>,
    #[serde(default)]
    pub appended: Vec<usize>,
}

pub(crate) struct Store(PathBuf);

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct QueuePreferences {
    pub prevent_duplicates: bool,
    pub keep_shuffle: bool,
    pub shuffle_entire_queue: bool,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reverb {
    #[default]
    Off,
    Room,
    Hall,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AudioEffects {
    pub speed: f32,
    pub pitch: i8,
    pub reverb: Reverb,
    pub vocal_removal: bool,
    pub loudness_normalization: bool,
    pub loudness_target: i8,
    pub crossfade_seconds: u8,
    pub silence_trim: bool,
}

impl Default for AudioEffects {
    fn default() -> Self {
        Self {
            speed: 1.0,
            pitch: 0,
            reverb: Reverb::Off,
            vocal_removal: false,
            loudness_normalization: false,
            loudness_target: -14,
            crossfade_seconds: 0,
            silence_trim: false,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AudioOutputConfig {
    pub device: String,
    pub exclusive: bool,
}

impl Default for AudioOutputConfig {
    fn default() -> Self {
        Self {
            device: "auto".into(),
            exclusive: false,
        }
    }
}

impl AudioEffects {
    pub fn validated(self) -> Result<Self, String> {
        if (0.5..=2.0).contains(&self.speed)
            && (-12..=12).contains(&self.pitch)
            && matches!(self.loudness_target, -14 | -16 | -18)
            && self.crossfade_seconds <= 12
        {
            Ok(self)
        } else {
            Err("無效的音效參數".into())
        }
    }
}

impl Store {
    pub fn new(directory: PathBuf) -> Self {
        Self(directory)
    }

    pub fn enabled(&self) -> bool {
        std::fs::read(self.0.join("restore-queue")).map_or(true, |bytes| bytes != b"0")
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        write(
            &self.0.join("restore-queue"),
            if enabled { b"1" } else { b"0" },
        )
    }

    pub fn queue_preferences(&self) -> QueuePreferences {
        std::fs::read(self.0.join("queue-preferences.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }

    pub fn set_queue_preferences(&self, value: QueuePreferences) -> Result<(), String> {
        let data = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
        write(&self.0.join("queue-preferences.json"), &data)
    }

    pub fn audio_effects(&self) -> AudioEffects {
        std::fs::read(self.0.join("audio-effects.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<AudioEffects>(&data).ok())
            .and_then(|value| value.validated().ok())
            .unwrap_or_default()
    }

    pub fn set_audio_effects(&self, value: AudioEffects) -> Result<(), String> {
        let data = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
        write(&self.0.join("audio-effects.json"), &data)
    }

    pub fn audio_output(&self) -> AudioOutputConfig {
        std::fs::read(self.0.join("audio-output.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<AudioOutputConfig>(&data).ok())
            .unwrap_or_default()
    }

    pub fn set_audio_output(&self, value: &AudioOutputConfig) -> Result<(), String> {
        let data = serde_json::to_vec(value).map_err(|error| error.to_string())?;
        write(&self.0.join("audio-output.json"), &data)
    }

    pub fn load(&self) -> Option<Session> {
        let mut data = Vec::new();
        File::open(self.0.join("playback-session.json"))
            .ok()?
            .take(8 * 1024 * 1024)
            .read_to_end(&mut data)
            .ok()?;
        serde_json::from_slice(&data).ok()
    }

    pub fn save(&self, state: &Session) -> Result<(), String> {
        let data = serde_json::to_vec(state).map_err(|error| error.to_string())?;
        write(&self.0.join("playback-session.json"), &data)
    }
}

pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let directory = path.parent().ok_or("找不到播放记录目录")?;
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    temp.write_all(bytes).map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
