use serde::Deserialize;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Default, Deserialize, PartialEq, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub font_size: f32,
    pub opacity: f32,
    pub bg_opacity: f32,
    pub color: String,
    pub align: String,
    pub layout: String,
    pub show_translation: bool,
    pub show_romanization: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Line {
    pub text: String,
    pub time: f64,
    pub words: Vec<Word>,
    pub romanization: String,
    pub romanization_words: Vec<Word>,
    pub translation: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Packet {
    #[serde(default)]
    pub parked: bool,
    #[serde(default)]
    pub epoch: u32,
    #[serde(default)]
    pub probe: u32,
    pub config: Config,
    pub rect: [i32; 4],
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub lines: Option<Vec<Line>>,
    #[serde(default)]
    pub synced: bool,
    pub playing: bool,
    pub rate: f64,
    pub position: f64,
}
// Keep the normal path allocation-free apart from the typed packet. Imported
// lyrics sometimes contain null fields or a single broken word timing.
pub fn parse_packet(raw: &str) -> serde_json::Result<Packet> {
    serde_json::from_str(raw).or_else(|_| {
        let mut data: serde_json::Value = serde_json::from_str(raw)?;
        if let Some(lines) = data.get_mut("lines").and_then(|v| v.as_array_mut()) {
            lines.retain_mut(|line| {
                let Some(obj) = line.as_object_mut() else {
                    return false;
                };
                if !obj.get("time").is_some_and(|t| t.is_number())
                    || !obj.get("text").is_some_and(|s| s.is_string())
                {
                    return false;
                }
                for key in ["translation", "romanization"] {
                    if !obj.get(key).is_some_and(|v| v.is_string()) {
                        obj.remove(key);
                    }
                }
                for key in ["words", "romanizationWords"] {
                    if !obj
                        .get(key)
                        .and_then(|v| v.as_array())
                        .is_some_and(|words| {
                            words.iter().all(|w| {
                                w["text"].is_string()
                                    && w["start"].is_number()
                                    && w.get("end").is_none_or(|t| t.is_number())
                            })
                        })
                    {
                        obj.remove(key);
                    }
                }
                true
            });
        }
        serde_json::from_value(data)
    })
}

pub struct Frame {
    pub packet: Packet,
    pub lines: Arc<Vec<Line>>,
    pub at: Instant,
    correction: f64,
}
impl Frame {
    pub fn new(mut packet: Packet, previous: &mut Arc<Vec<Line>>) -> Self {
        if let Some(mut list) = packet.lines.take() {
            list.retain(|l| !l.text.trim().is_empty() && l.time.is_finite());
            list.sort_by(|a, b| a.time.total_cmp(&b.time));
            *previous = Arc::new(list);
        }
        Self {
            packet,
            lines: previous.clone(),
            at: Instant::now(),
            correction: 0.,
        }
    }
    // A clock packet from the player can lag the overlay by a few milliseconds.
    // Ease small corrections instead of skipping or reversing the current syllable.
    pub fn reconcile(&mut self, old: &Self) {
        if !self.packet.playing
            || !old.packet.playing
            || self.packet.parked
            || old.packet.parked
            || self.packet.epoch != old.packet.epoch
            || self.packet.title != old.packet.title
            || !Arc::ptr_eq(&self.lines, &old.lines)
            || self.packet.rate != old.packet.rate
        {
            return;
        }
        let delta = old.position_at(self.at) - self.packet.position;
        if delta.abs() <= 0.12 * self.packet.rate.clamp(0.1, 4.) {
            self.correction = delta;
        }
    }
    fn position_at(&self, now: Instant) -> f64 {
        if !self.packet.playing {
            return self.packet.position;
        }
        let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
        self.packet.position
            + elapsed * self.packet.rate.clamp(0.1, 4.)
            + self.correction * (1. - elapsed / 0.45).max(0.)
    }
    pub fn pos(&self) -> f64 {
        self.position_at(Instant::now())
    }
    pub fn current(&self, at: f64) -> Option<usize> {
        if !self.packet.synced {
            return None;
        }
        self.lines.partition_point(|l| l.time <= at).checked_sub(1)
    }
    pub fn until(&self, idx: Option<usize>) -> f64 {
        self.lines
            .get(idx.map_or(0, |i| i + 1))
            .map_or(f64::INFINITY, |l| l.time)
    }
    pub fn idle_delay(&self, at: f64, next: f64) -> Option<Duration> {
        if self.packet.parked || !self.packet.playing || !self.packet.synced {
            return None;
        }
        if !next.is_finite() {
            return None;
        }
        Some(Duration::from_secs_f64(
            ((next - at) / self.packet.rate.clamp(0.1, 4.)).clamp(0.001, 10.),
        ))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub from: f32,
    pub to: f32,
}
// Timings are absolute seconds. Offsets are grapheme counts, never raw UTF-8 bytes.
pub fn segments(text: &str, words: &[Word], start: f64, next: f64) -> Vec<Segment> {
    let count = text.graphemes(true).count() as f32;
    if count == 0. {
        return vec![];
    }
    let end = next.min(start + 6.).max(start + 0.08);
    let fallback = || {
        vec![Segment {
            start,
            end,
            from: 0.,
            to: count,
        }]
    };
    if words.len() < 2 {
        return fallback();
    }
    let normalized: Vec<_> = text
        .graphemes(true)
        .enumerate()
        .filter(|(_, g)| !g.trim().is_empty())
        .collect();
    let mut result = vec![];
    let mut cursor = 0;
    for (i, word) in words.iter().enumerate() {
        let first = cursor;
        for g in word.text.graphemes(true).filter(|g| !g.trim().is_empty()) {
            if normalized.get(cursor).map(|(_, s)| *s) != Some(g) {
                return fallback();
            }
            cursor += 1;
        }
        if first == cursor {
            continue;
        }
        if i > 0 && words[i - 1].start > word.start {
            return fallback();
        }
        let stop = words.get(i + 1).map_or(next, |w| w.start).min(next);
        let finish = if word.end > word.start {
            word.end.min(stop)
        } else if stop.is_finite() {
            stop
        } else {
            word.start + 0.45
        };
        result.push(Segment {
            start: word.start,
            end: finish.max(word.start + 0.01),
            from: normalized[first].0 as f32,
            to: (normalized[cursor - 1].0 + 1) as f32,
        });
    }
    if cursor != normalized.len() || result.is_empty() {
        return fallback();
    }
    result
}

pub fn progress(path: &[Segment], now: f64) -> f32 {
    let Some(at) = path.partition_point(|s| s.start <= now).checked_sub(1) else {
        return 0.;
    };
    let s = path[at];
    s.from + (s.to - s.from) * ((now - s.start) / (s.end - s.start)).clamp(0., 1.) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_lyrics_fall_back_per_line_without_losing_the_track() {
        let raw = serde_json::json!({
            "config": {}, "rect": [10,20,900,220], "title":"test", "playing":true,
            "rate":1, "position":0, "lines":[
                {"time":0, "text":"good", "translation":null, "romanizationWords":null, "words":[{"start":"bad"}]},
                null, {"time":null, "text":"invalid"},
                {"time":3, "text":"next", "words":[{"start":3,"text":"next"}]}
            ]
        });
        let lines = parse_packet(&raw.to_string()).unwrap().lines.unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "good");
        assert!(lines[0].words.is_empty());
        assert_eq!(lines[1].words.len(), 1);
        assert!(parse_packet("{}").is_err());
    }

    #[test]
    fn smooth_small_drift_but_jump_on_seek_or_resume() {
        let mut lines = Arc::default();
        let mut make =
            |pos| {
                Frame::new(serde_json::from_value(serde_json::json!({
            "config":{},"rect":[0,0,900,220],"title":"demo","synced":true,"playing":true,
            "position":pos,"rate":1.0
        })).unwrap(), &mut lines)
            };
        let old = make(2.);
        let mut clock = make(2.04);
        clock.at = old.at + Duration::from_millis(100);
        clock.reconcile(&old);
        assert_eq!(clock.position_at(clock.at), 2.1);
        assert!(clock.position_at(clock.at + Duration::from_millis(10)) > 2.1);
        assert!((clock.position_at(clock.at + Duration::from_millis(500)) - 2.54).abs() < 1e-6);
        let mut seek = make(15.);
        seek.reconcile(&old);
        assert_eq!(seek.position_at(seek.at), 15.);
        let mut edit = make(2.04);
        edit.packet.parked = true;
        assert_eq!(edit.idle_delay(2.04, 2.5), None);
        let mut resume = make(2.08);
        resume.reconcile(&edit);
        assert_eq!(resume.position_at(resume.at), 2.08);
    }
    #[test]
    fn exact_sweep_and_rewind() {
        let words = vec![
            Word {
                text: "夜".into(),
                start: 1.,
                end: 1.5,
            },
            Word {
                text: "空".into(),
                start: 2.,
                end: 3.,
            },
        ];
        let s = segments("夜 空", &words, 1., 4.);
        assert_eq!(progress(&s, 1.25), 0.5);
        assert_eq!(progress(&s, 1.9), 1.);
        assert_eq!(progress(&s, 2.5), 2.5);
        assert_eq!(progress(&s, 0.2), 0.);
    }
    #[test]
    fn fallback_uses_visible_characters() {
        let s = segments("e\u{301}月", &[], 2., 6.);
        assert_eq!(progress(&s, 4.), 1.);
        assert_eq!(progress(&s, 9.), 2.);
    }
    #[test]
    fn clock_updates_keep_timeline_and_pause_stops_animation() {
        let mut lines = Arc::default();
        let load = |extra: &str| {
            serde_json::from_str::<Packet>(&format!(r#"{{"config":{{}},"title":"a","position":3,"playing":false,"synced":true,"rate":1,"rect":[0,0,400,160]{extra}}}"#)).unwrap()
        };
        let a = Frame::new(load(r#","lines":[{"text":"x","time":3}]"#), &mut lines);
        let b = Frame::new(load(""), &mut lines);
        assert!(Arc::ptr_eq(&a.lines, &b.lines));
        assert_eq!(b.current(2.), None);
        assert_eq!(b.current(3.), Some(0));
        assert_eq!(b.idle_delay(3., 5.), None);
        assert_eq!(
            Frame::new(load(r#","lines":[]"#), &mut lines).current(3.),
            None
        );
    }
}
