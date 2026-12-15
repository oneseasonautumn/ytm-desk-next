use crate::timeline::{Frame, Segment, progress, segments};
use gpui::{
    App, Bounds, ContentMask, FontWeight, Hsla, Pixels, ShapedLine, TextAlign, TextRun, Window,
    fill, font, point, px, rgb, size,
};
use unicode_segmentation::UnicodeSegmentation;

fn tint(hex: &str, alpha: f32) -> Hsla {
    let s = hex.trim_start_matches('#');
    let expanded = if s.len() == 3 {
        s.chars().flat_map(|c| [c, c]).collect()
    } else {
        s.to_string()
    };
    let mut color: Hsla = rgb(u32::from_str_radix(&expanded, 16).unwrap_or(0xffffff)).into();
    color.a = alpha.clamp(0., 1.);
    color
}
fn shape(win: &Window, text: &str, sz: f32, bold: bool, color: Hsla) -> ShapedLine {
    let mut face = font("Microsoft YaHei UI");
    face.weight = if bold {
        FontWeight::BOLD
    } else {
        FontWeight::SEMIBOLD
    };
    let run = TextRun {
        len: text.len(),
        font: face,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    win.text_system()
        .shape_line(text.to_owned().into(), px(sz), &[run], None)
}
fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}
struct Piece {
    shadow: ShapedLine,
    active: ShapedLine,
    inactive: ShapedLine,
    x: f32,
    y: f32,
    height: f32,
    edges: Vec<f32>,
    start: usize,
}
impl Piece {
    fn draw(&self, now: f32, vertical: bool, win: &mut Window, cx: &mut App) {
        let put = |s: &ShapedLine, dx: f32, dy: f32, w: &mut Window, c: &mut App| {
            let _ = s.paint(
                point(px(self.x + dx), px(self.y + dy)),
                px(self.height),
                TextAlign::Left,
                None,
                w,
                c,
            );
        };
        put(&self.shadow, 0., 1.5, win, cx);
        let upto = now - self.start as f32;
        if upto <= 0. {
            return put(&self.inactive, 0., 0., win, cx);
        }
        if upto >= (self.edges.len() - 1) as f32 {
            return put(&self.active, 0., 0., win, cx);
        }
        let i = upto.floor() as usize;
        let p = self.edges[i] + (self.edges[i + 1] - self.edges[i]) * upto.fract();
        let w = f32::from(self.active.width);
        let (a, b) = if vertical {
            (
                bounds(self.x - 4., self.y - 4., w + 8., p + 4.),
                bounds(
                    self.x - 4.,
                    self.y + p,
                    w + 8.,
                    (self.height - p + 4.).max(0.),
                ),
            )
        } else {
            (
                bounds(self.x - 4., self.y - 4., p + 4., self.height + 8.),
                bounds(
                    self.x + p,
                    self.y - 4.,
                    (w - p + 4.).max(0.),
                    self.height + 8.,
                ),
            )
        };
        win.with_content_mask(Some(ContentMask { bounds: b }), |win| {
            put(&self.inactive, 0., 0., win, cx)
        });
        win.with_content_mask(Some(ContentMask { bounds: a }), |win| {
            put(&self.active, 0., 0., win, cx)
        });
    }
}

struct Row {
    parts: Vec<Piece>,
    path: Vec<Segment>,
}
pub struct Layout {
    rows: Vec<Row>,
    panel: Bounds<Pixels>,
    opacity: f32,
    vertical: bool,
}
struct Spec<'a> {
    text: &'a str,
    scale: f32,
    strength: f32,
    path: Vec<Segment>,
}
impl Layout {
    pub fn build(frame: &Frame, idx: Option<usize>, width: f32, height: f32, win: &Window) -> Self {
        let cfg = &frame.packet.config;
        let vertical = cfg.layout == "vertical";
        let mut specs = Vec::new();
        if let Some(i) = idx {
            let l = &frame.lines[i];
            let next = frame.until(idx);
            specs.push(Spec {
                text: &l.text,
                scale: 1.,
                strength: 1.,
                path: segments(&l.text, &l.words, l.time, next),
            });
            if cfg.show_romanization && !l.romanization.trim().is_empty() {
                specs.push(Spec {
                    text: &l.romanization,
                    scale: 0.57,
                    strength: 0.94,
                    path: segments(&l.romanization, &l.romanization_words, l.time, next),
                });
            }
            if cfg.show_translation && !l.translation.trim().is_empty() {
                specs.push(Spec {
                    text: &l.translation,
                    scale: 0.64,
                    strength: 0.94,
                    path: vec![],
                });
            }
        } else {
            specs.push(Spec {
                text: &frame.packet.title,
                scale: 1.,
                strength: 1.,
                path: vec![],
            });
            if !frame.packet.artist.is_empty() {
                specs.push(Spec {
                    text: &frame.packet.artist,
                    scale: 0.63,
                    strength: 0.9,
                    path: vec![],
                });
            }
        }
        let (span, depth) = if vertical {
            (height, width)
        } else {
            (width, height)
        };
        let limit = (span - 32.).max(40.);
        let mut base = cfg.font_size.clamp(18., 64.);
        // Try the chosen size, wrapping full grapheme clusters. Only shrink dense lines.
        let (groups, total, widest) = loop {
            let mut groups = Vec::new();
            let mut total = 0.;
            let mut widest = 0.0f32;
            for spec in &specs {
                let sz = base * spec.scale;
                let step = sz * 1.36;
                let text = spec.text.replace(['\r', '\n', '\t'], " ");
                let shaped = shape(win, &text, sz, spec.scale == 1., tint("#fff", 1.));
                let mut lines = Vec::new();
                let mut start = 0;
                let mut consumed = 0.;
                let mut length = 0.;
                for (k, g) in text.grapheme_indices(true) {
                    let next = if vertical {
                        consumed + length + step
                    } else {
                        f32::from(shaped.x_for_index(k + g.len()))
                    };
                    if next - consumed > limit && k > start {
                        lines.push((text[start..k].to_owned(), length));
                        widest = widest.max(length);
                        total += step;
                        start = k;
                        consumed += length;
                    }
                    length = (next - consumed).max(0.);
                }
                if start < text.len() {
                    lines.push((text[start..].to_owned(), length));
                    total += step;
                    widest = widest.max(length);
                }
                groups.push(lines);
            }
            if total <= depth - 18. || base <= 12. {
                break (groups, total, widest);
            }
            base = (base * 0.9).max(12.);
        };
        let align = |w: f32| match cfg.align.as_str() {
            "left" => 16.,
            "right" => span - 16. - w,
            _ => (span - w) * 0.5,
        };
        let mut depth_pos = (depth - total) * 0.5;
        let mut rows = Vec::new();
        for (spec, lines) in specs.into_iter().zip(groups) {
            let mut parts = vec![];
            let sz = spec.scale * base;
            let step = sz * 1.36;
            let bold = spec.scale == 1.;
            let alpha = (cfg.opacity / 100.).clamp(0.25, 1.) * spec.strength;
            let mut pos = 0;
            for (text, length) in lines {
                let mut left = align(length);
                let pieces: Vec<_> = if vertical {
                    text.graphemes(true).collect()
                } else {
                    vec![text.as_str()]
                };
                for piece in pieces {
                    let active = shape(win, piece, sz, bold, tint(&cfg.color, alpha));
                    let inactive = shape(win, piece, sz, bold, tint(&cfg.color, alpha * 0.48));
                    let shadow = shape(win, piece, sz, bold, tint("#000", alpha * 0.76));
                    let mut edges = vec![0.];
                    for (byte, g) in piece.grapheme_indices(true) {
                        edges.push(if vertical {
                            step
                        } else {
                            f32::from(active.x_for_index(byte + g.len()))
                        });
                    }
                    let (x, y) = if vertical {
                        (
                            width - depth_pos - step + (step - f32::from(active.width)) * 0.5,
                            left,
                        )
                    } else {
                        (left, depth_pos)
                    };
                    let start = pos;
                    pos += edges.len() - 1;
                    parts.push(Piece {
                        active,
                        inactive,
                        shadow,
                        edges,
                        x,
                        y,
                        height: step,
                        start,
                    });
                    left += step;
                }
                depth_pos += step;
            }
            rows.push(Row {
                parts,
                path: spec.path,
            });
        }
        let offset = align(widest) - 14.;
        let inset = (depth - total) * 0.5 - 9.;
        let panel = if vertical {
            bounds(inset, offset, total + 18., widest + 28.)
        } else {
            bounds(offset, inset, widest + 28., total + 18.)
        };
        Self {
            rows,
            vertical,
            panel,
            opacity: (cfg.bg_opacity / 100.).clamp(0., 0.9),
        }
    }

    pub fn active(&self, now: f64) -> bool {
        self.rows
            .iter()
            .any(|r| r.path.iter().any(|s| s.start <= now && s.end > now))
    }
    pub fn wake(&self, now: f64, next: f64) -> f64 {
        self.rows
            .iter()
            .flat_map(|r| r.path.iter())
            .filter(|s| s.start > now)
            .map(|s| s.start)
            .fold(next, f64::min)
    }
    pub fn paint(&self, now: f64, win: &mut Window, cx: &mut App) {
        if self.opacity > 0. {
            let mut panel = fill(self.panel, tint("#090a0f", self.opacity));
            panel.corner_radii = px(15.).into();
            win.paint_quad(panel);
        }
        for r in &self.rows {
            let amount = if r.path.is_empty() {
                f32::INFINITY
            } else {
                progress(&r.path, now)
            };
            for piece in &r.parts {
                piece.draw(amount, self.vertical, win, cx)
            }
        }
    }
}
