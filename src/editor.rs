#![forbid(unsafe_code)]
use crate::{engine::LFDisplay, parameters::*};
use std::{
    f64::consts::PI,
    time::{Duration, Instant},
};
pub const BOXES: [[f64; 4]; 11] = [
    [550., 12., 188., 44.],
    [232., 79., 448., 84.],
    [686., 100., 44., 44.],
    [232., 186., 448., 84.],
    [686., 207., 44., 44.],
    [22., 296., 114., 123.],
    [143., 371., 44., 44.],
    [256., 296., 114., 123.],
    [377., 371., 44., 44.],
    [505., 305., 220., 119.],
    [0., 437., 760., 51.],
];
pub fn hit(x: f64, y: f64) -> i32 {
    BOXES[..9]
        .iter()
        .position(|&[a, b, w, h]| x >= a && x < a + w && y >= b && y < b + h)
        .map_or(-1, |i| i as i32)
}
pub fn parameter(i: usize) -> usize {
    if i == 0 { 4 } else { (i - 1) / 2 }
}
#[derive(Default)]
pub struct Editor {
    pub ja: bool,
    pub values: Values,
    pub focus: Option<usize>,
    pub drag: Option<usize>,
    anchor: f64,
    start: f64,
    acc: f64,
    pub gesture: Option<usize>,
    data: Option<(LFDisplay, Instant)>,
    error: Option<(usize, Instant)>,
    bad: Option<Instant>,
    over: Option<Instant>,
    mute: bool,
    stream: u32,
}
#[derive(Debug, Copy, Clone)]
pub enum Action {
    Begin(usize),
    Value(usize, f64),
    End(usize),
}
impl Editor {
    pub fn stream(&mut self, s: u32) {
        self.stream = s;
        self.data = None;
        if s == 3 {
            self.mute = false;
            self.bad = None;
            self.over = None;
            self.error = None;
        }
    }
    pub fn update(&mut self, v: Option<Values>, d: Option<LFDisplay>, now: Instant) {
        if let Some(values) = v {
            if let Some(j) = self.drag
                && values[j] != self.values[j]
            {
                self.acc = values[j];
            }
            self.values = values;
        }
        if let Some(d) = d
            && d.frames > 0
        {
            self.stream = 0;
            self.data = Some((d, now));
            self.mute |= d.flags & 16 != 0;
            if d.flags & 8 != 0 {
                self.bad = Some(now)
            }
            if d.flags & 64 != 0 {
                self.over = Some(now)
            }
        }
    }
    pub fn reject(&mut self, recall: bool) {
        self.error = Some((if recall { 8 } else { 7 }, Instant::now()))
    }
    pub fn finish(&mut self, out: &mut Vec<Action>) {
        self.drag = None;
        if let Some(j) = self.gesture.take() {
            out.push(Action::End(j))
        }
    }
    fn set(&mut self, j: usize, v: f64, out: &mut Vec<Action>) {
        let v = REGISTRY[j].clamp(v);
        if self.values[j] == v {
            return;
        }
        if self.gesture != Some(j) {
            if let Some(old) = self.gesture.replace(j) {
                out.push(Action::End(old))
            }
            out.push(Action::Begin(j))
        }
        self.values[j] = v;
        out.push(Action::Value(j, v))
    }
    pub fn action(&mut self, kind: u32, index: i32, x: f64, y: f64, fine: bool) -> Vec<Action> {
        let mut out = Vec::new();
        let i = (0..9).contains(&index).then_some(index as usize);
        let j = parameter(i.unwrap_or(0));
        let p = REGISTRY[j];
        // Native input: focus, press, move, activate, end, cancel, then keys.
        match kind {
            0 => {
                if self.focus != i {
                    self.finish(&mut out)
                }
                self.focus = i
            }
            1 if i.is_some() && index % 2 == 1 => {
                self.finish(&mut out);
                self.drag = Some(j);
                self.start = self.values[j];
                self.acc = self.start;
                self.anchor = if j < 2 { x } else { y };
                if j < 2 && !fine && (x - 456. - 68. * self.start).abs() > 10. {
                    self.acc = p.clamp((x - 456.) / 68.);
                    self.set(j, round(self.acc), &mut out)
                }
            }
            2 => {
                if let Some(k) = self.drag {
                    let spec = REGISTRY[k];
                    let point = if k < 2 { x } else { y };
                    let factor = if k < 2 {
                        1. / 68.
                    } else {
                        (spec.minimum - spec.maximum) / 180.
                    };
                    let delta = (point - self.anchor) * factor * if fine { 0.1 } else { 1. };
                    self.anchor = point;
                    if delta != 0. {
                        self.acc = spec.clamp(self.acc + delta);
                        self.set(k, round(self.acc), &mut out)
                    }
                }
            }
            3 if i.is_some() && index % 2 == 0 => {
                self.set(
                    j,
                    if j == 4 {
                        1. - self.values[4]
                    } else {
                        p.initial
                    },
                    &mut out,
                );
                self.finish(&mut out)
            }
            4 => self.finish(&mut out),
            5 => {
                if let Some(k) = self.drag {
                    self.set(k, self.start, &mut out)
                }
                self.finish(&mut out)
            }
            6..=12 if i.is_some() && index % 2 == 1 => {
                let step = if fine { 0.01 } else { 0.1 };
                let v = self.values[j];
                let target = match kind {
                    6 => v + step,
                    7 => v - step,
                    8 => v + 1.,
                    9 => v - 1.,
                    10 => p.minimum,
                    11 => p.maximum,
                    _ => x,
                };
                self.set(j, round(target), &mut out)
            }
            _ => {}
        }
        out
    }
    pub fn tr<'a>(&self, en: &'a str, ja: &'a str) -> &'a str {
        if self.ja { ja } else { en }
    }
    pub fn name(&self, i: usize) -> &'static str {
        self.tr(
            LABELS[i],
            [
                "第1フォルマント",
                "第2フォルマント",
                "明るさ",
                "出力音量",
                "バイパス",
            ][i],
        )
    }
    pub fn info(&self, now: Instant) -> Info {
        let recent = |t: Instant| now.saturating_duration_since(t) < Duration::from_secs(2);
        let d = self
            .data
            .filter(|(_, t)| now.saturating_duration_since(*t) < Duration::from_millis(500))
            .map(|(d, _)| d);
        let flags = d.map_or(0, |v| v.flags);
        let code = if self.mute {
            5
        } else if self.stream == 2 {
            11
        } else if self.bad.is_some_and(recent) {
            4
        } else if let Some((e, t)) = self.error
            && recent(t)
        {
            e
        } else if self.stream == 1 {
            10
        } else if d.is_none() {
            6
        } else if flags & 32 != 0 {
            12
        } else if flags & 1 != 0 {
            2
        } else if flags & 128 != 0 {
            9
        } else if self.values[0] == 0. && self.values[1] == 0. {
            if self.values[2] == 0. && self.values[3] == 0. {
                13
            } else {
                14
            }
        } else if flags & 6 != 0 {
            1
        } else {
            0
        };
        let alert = matches!(code, 4 | 5 | 7 | 8 | 11);
        let status = self.tr(
            [
                "Tracking",
                "Reduced shift",
                "No input",
                "",
                "Input error · Check source",
                "Muted · Restart processing in host",
                "No display data",
                "Edit rejected · Try again",
                "Restore failed · Settings kept",
                "Analyzing",
                "Standby",
                "Unsupported sample rate",
                "Bypassed · Original level",
                "Neutral",
                "Tone only",
            ][code],
            [
                "追従中",
                "移動量を制限中",
                "入力なし",
                "",
                "入力異常 · 音源を確認",
                "消音中 · ホストで処理を再開",
                "表示データなし",
                "編集できません · 再操作してください",
                "復元失敗 · 元の設定を維持",
                "分析中",
                "待機中",
                "未対応のサンプルレート",
                "バイパス中 · 原音の音量",
                "変更なし",
                "音色・音量のみ",
            ][code],
        );
        let color = if alert {
            WARN
        } else if d.is_none() {
            PALE
        } else if matches!(code, 1 | 2 | 9 | 12) {
            AMBER
        } else {
            MINT
        };
        let db = d.map(|r| 20. * r.peak.log10());
        let peak = match db {
            None => self.tr("No data", "情報なし").to_owned(),
            Some(v) if v.is_finite() => format!("{} dBFS", digits(v, 1)),
            _ if self.mute => self.tr("Muted", "消音").to_owned(),
            _ => self.tr("Silent", "無音").to_owned(),
        };
        let applied = d
            .filter(|_| !self.mute && flags & (1 | 32 | 128) == 0)
            .map(|r| r.applied);
        let format = d.map_or_else(
            || "—".into(),
            |r| {
                format!(
                    "{} kHz   /   {} {}",
                    r.rate as f64 / 1000.,
                    r.frames,
                    self.tr("frames", "フレーム")
                )
            },
        );
        Info {
            color,
            alert,
            status,
            peak,
            db,
            applied,
            format,
            over: self.over.is_some_and(recent),
        }
    }
    pub fn labels(&self, i: usize, info: &Info) -> (String, String) {
        if i == 10 {
            return (info.status.into(), info.format.clone());
        }
        if i == 9 {
            return (
                self.tr("Output peak", "出力ピーク").into(),
                if info.over {
                    format!("{} · {}", info.peak, self.tr("Overload", "音量超過"))
                } else {
                    info.peak.clone()
                },
            );
        }
        let j = parameter(i);
        let name = self.name(j);
        let value = if j == 4 {
            if self.values[j] == 1. {
                self.tr("On", "オン")
            } else {
                self.tr("Off", "オフ")
            }
        } else if j < 2 {
            self.tr("semitones", "半音")
        } else {
            "dB"
        };
        if i == 0 {
            return (name.into(), value.into());
        }
        if i.is_multiple_of(2) {
            return (
                format!("{} {}", self.tr("Reset", "初期値に戻す"), name),
                String::new(),
            );
        }
        let mut text = format!("{} {}", digits(self.values[j], 2), value);
        if j < 2
            && let Some(a) = info.applied
        {
            text += &format!(" · {} {}", self.tr("Applied", "適用"), digits(a[j], 2))
        }
        (name.into(), text)
    }
}
pub struct Info {
    color: u32,
    alert: bool,
    pub status: &'static str,
    peak: String,
    db: Option<f64>,
    applied: Option<[f64; 2]>,
    format: String,
    over: bool,
}
fn round(v: f64) -> f64 {
    (v * 100.).round() / 100.
}
fn digits(v: f64, n: usize) -> String {
    let s = format!("{:.*}", n, v.abs());
    if s.bytes().all(|b| matches!(b, b'0' | b'.')) {
        s
    } else {
        format!("{}{s}", if v < 0. { "−" } else { "+" })
    }
}
const INK: u32 = 0x172527;
const CREAM: u32 = 0xedf0e8;
const SLATE: u32 = 0x34484b;
const AMBER: u32 = 0xffba76;
const MINT: u32 = 0x75dfcf;
const PALE: u32 = 0xb8cbc7;
const WARN: u32 = 0xff9d88;
#[repr(C)]
#[derive(Clone, PartialEq)]
pub struct LFDraw {
    pub kind: u32,
    pub color: u32,
    pub end_color: u32,
    pub style: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub r: f64,
    pub size: f64,
    pub text: [u8; 128],
}
pub fn string_bytes(s: &str) -> [u8; 128] {
    let mut b = [0; 128];
    if s.len() < 128 {
        b[..s.len()].copy_from_slice(s.as_bytes())
    }
    b
}
#[derive(Default)]
pub struct Scene(pub Vec<LFDraw>);
impl Scene {
    fn shape(&mut self, kind: u32, xywh: [f64; 4], r: f64, size: f64, color: u32, end_color: u32) {
        let [x, y, w, h] = xywh;
        self.0.push(LFDraw {
            kind,
            color,
            end_color,
            style: 0,
            x,
            y,
            w,
            h,
            r,
            size,
            text: [0; 128],
        })
    }
    fn rect(&mut self, a: [f64; 4], r: f64, c: u32) {
        self.shape(0, a, r, 0., c, c)
    }
    fn line(&mut self, a: [f64; 4], w: f64, c: u32) {
        self.shape(1, a, 0., w, c, c)
    }
    fn dot(&mut self, x: f64, y: f64, r: f64, c: u32) {
        self.rect([x - r, y - r, 2. * r, 2. * r], r, c)
    }
    fn text(&mut self, t: &str, x: f64, y: f64, size: f64, c: u32, style: u32) {
        self.0.push(LFDraw {
            kind: 2,
            color: c,
            end_color: c,
            style,
            x,
            y,
            w: 0.,
            h: 0.,
            r: 0.,
            size,
            text: string_bytes(t),
        })
    }
    fn arc(&mut self, x: f64, y: f64, r: f64, angles: [f64; 2], width: f64, c: u32) {
        let [a, b] = angles;
        let n = ((a - b).abs() * r / 2.).ceil() as usize;
        let (mut u, mut v) = (x + r * a.cos(), y + r * a.sin());
        for k in 1..=n {
            let t = a + (b - a) * k as f64 / n as f64;
            let (w, h) = (x + r * t.cos(), y + r * t.sin());
            self.line([u, v, w, h], width, c);
            u = w;
            v = h
        }
    }
    fn reset(&mut self, x: f64, y: f64, c: u32) {
        self.arc(x, y, 8., [-2.6, 2.87], 1.9, c);
        self.line([x - 7., y - 4., x - 7., y - 11.], 2., c);
        self.line([x - 7., y - 4., x, y - 4.], 2., c)
    }
    // Text flags: center 1, right 2, tabular 4, bold 8.
    pub fn draw(&mut self, e: &Editor, info: &Info) {
        self.0.clear();
        let v = e.values;
        let direct = v[4] == 1.;
        self.shape(0, [0., 0., 760., 488.], 12., 0., 0xf1f3ed, 0xcbd3cf);
        self.rect([22., 15., 38., 38.], 9., INK);
        for (i, h) in [9., 19., 25., 12., 20., 7.].into_iter().enumerate() {
            self.rect(
                [29. + 4.35 * i as f64, 34. - h / 2., 2.7, h],
                1.3,
                if i < 3 { AMBER } else { MINT },
            )
        }
        self.text("Live Formant", 73., 35., 25., INK, 8);
        self.rect(BOXES[0], 9., if direct { INK } else { 0xf8faf6 });
        if !direct {
            self.shape(3, BOXES[0], 9., 1., 0x788982, 0)
        }
        let c = if direct { CREAM } else { INK };
        self.text(e.name(4), 564., 35., 14., c, 8);
        self.text(&e.labels(0, info).1, 669., 35., 13., c, 10);
        self.rect(
            [680., 23., 44., 22.],
            11.,
            if direct { AMBER } else { 0x516366 },
        );
        self.dot(
            if direct { 713. } else { 691. },
            34.,
            8.,
            if direct { INK } else { CREAM },
        );
        self.shape(0, [16., 68., 728., 214.], 9., 0., 0x1a3033, 0x142427);
        self.line([34., 175., 726., 175.], 1., 0x41575b);
        for (j, y, c) in [(0, 121., AMBER), (1, 228., MINT)] {
            self.text(e.name(j), 37., y - 30., 15., CREAM, 8);
            self.text(&digits(v[j], 2), 35., y + 1., 27., c, 12);
            self.text(e.tr("semitones", "半音"), 130., y + 5., 13., PALE, 0);
            self.text(e.tr("Applied", "適用"), 37., y + 33., 13., PALE, 0);
            self.text(
                &info.applied.map_or("—".into(), |a| digits(a[j], 2)),
                102.,
                y + 33.,
                14.,
                CREAM,
                4,
            );
            self.line([219., y - 34., 219., y + 34.], 1., 0x41575b);
            for k in -30..=30 {
                let x = 456. + k as f64 * 6.8;
                let major = k % 10 == 0;
                let col = if k == 0 {
                    CREAM
                } else if major {
                    PALE
                } else {
                    0x728989
                };
                let l = if major {
                    12.
                } else if k % 5 == 0 {
                    8.
                } else {
                    4.
                };
                self.line(
                    [x, y - 7. - l, x, y - 7.],
                    if major { 1.6 } else { 1. },
                    col,
                );
                if major {
                    self.text(&digits(k as f64 / 10., 0), x, y - 33., 13., col, 5)
                }
            }
            self.rect([251., y, 410., 6.], 3., 0x09191b);
            self.line([252., y + 3., 660., y + 3.], 2., 0x879a9a);
            let x = 456. + 68. * v[j];
            self.line([456., y + 3., x, y + 3.], 4., c);
            self.line([456., y + 8., 456., y + 16.], 1., 0x99aaa7);
            if let Some(a) = info.applied {
                self.shape(4, [456. + 68. * a[j], y + 18., 6., 10.], 0., 0., CREAM, 0)
            }
            self.rect([x - 10., y - 12., 20., 30.], 4., 0x09191b);
            self.rect([x - 9., y - 12., 18., 28.], 4., c);
            self.line([x, y - 7., x, y + 11.], 2., INK);
            self.reset(708., y + 1., CREAM)
        }
        for x in [249., 484.] {
            self.line([x, 305., x, 416.], 1., 0x9eafac)
        }
        for (j, x) in [(2, 79.), (3, 313.)] {
            let p = REGISTRY[j];
            let a = 0.75 * PI;
            let span = 1.5 * PI;
            let zero = a + span * p.normalized(0.);
            let theta = a + span * p.normalized(v[j]);
            let radial = |t: f64, r: f64, s: f64| {
                [
                    x + r * t.cos(),
                    355. + r * t.sin(),
                    x + s * t.cos(),
                    355. + s * t.sin(),
                ]
            };
            for k in 0..=24 {
                let major = k % 4 == 0;
                self.line(
                    radial(
                        a + span * k as f64 / 24.,
                        46.,
                        if major { 52. } else { 49. },
                    ),
                    if major { 1.6 } else { 1. },
                    SLATE,
                )
            }
            self.arc(x, 355., 40., [a, a + span], 4., 0x5b716d);
            self.arc(x, 355., 40., [zero, theta], 5., 0x126759);
            self.dot(x + 40. * zero.cos(), 355. + 40. * zero.sin(), 3.2, INK);
            self.dot(x, 358., 34., 0x9aa7a2);
            for (r, c, b) in [(34., 0x425557, 0x19292c), (29., 0x293d41, 0x192a2d)] {
                self.shape(0, [x - r, 355. - r, 2. * r, 2. * r], r, 0., c, b)
            }
            self.line(radial(theta, 16., 30.), 3.5, CREAM);
            self.text(&digits(p.minimum, 0), x - 32., 405., 12., SLATE, 5);
            self.text(&digits(p.maximum, 0), x + 32., 405., 12., SLATE, 5);
            self.text(e.name(j), x + 65., 324., 15., INK, 8);
            self.text(&digits(v[j], 2), x + 64., 356., 19., INK, 12);
            self.text("dB", x + 140., 358., 13., SLATE, 0);
            self.reset(x + 86., 393., INK)
        }
        self.text(e.tr("Output peak", "出力ピーク"), 505., 324., 15., INK, 8);
        self.text(
            if info.db.is_some() { &info.peak } else { "—" },
            724.,
            325.,
            14.,
            INK,
            6,
        );
        self.rect(BOX_METER, 5., INK);
        let edge = |db: i32| 510. + (db + 36) as f64 * 210. / 36.;
        for db in -36..0 {
            let c = if !info.db.is_some_and(|x| x > db as f64) {
                0x425659
            } else if db < -6 {
                MINT
            } else if db < -1 {
                AMBER
            } else {
                WARN
            };
            self.rect(
                [edge(db) + (210. / 36. - 4.55) / 2., 351., 4.55, 17.],
                1.,
                c,
            )
        }
        for db in [-36, -24, -12, -6, 0] {
            self.text(&digits(db as f64, 0), edge(db), 388., 11., SLATE, 5)
        }
        if info.over {
            self.rect([505., 399., 220., 25.], 5., 0x802913);
            self.text(
                e.tr("!   Overload", "!   音量超過"),
                615.,
                411.5,
                13.,
                0xffffff,
                9,
            )
        }
        self.rect(BOXES[10], 12., INK);
        self.rect([0., 437., 760., 15.], 0., INK);
        if info.alert {
            self.text("!", 32., 463., 19., WARN, 9)
        } else {
            self.dot(32., 462.5, 5., info.color)
        }
        self.text(info.status, 50., 463., 15., info.color, 8);
        self.text(&info.format, 730., 463., 13., PALE, 6);
        if let Some(i) = e.focus {
            let [x, y, w, h] = BOXES[i];
            let dark = if i == 0 { direct } else { i <= 4 };
            self.shape(
                3,
                [x + 2., y + 2., w - 4., h - 4.],
                7.,
                2.5,
                if dark { 0xffffff } else { 0x004f50 },
                0,
            )
        }
    }
}
const BOX_METER: [f64; 4] = [505., 345., 220., 29.];
