#![forbid(unsafe_code)]
use crate::{parameters::*, signal::Signal};
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LFConfig {
    pub rate: u32,
    pub max_frames: u32,
    pub channels: u32,
    pub reserved: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct LFEvent {
    pub offset: u32,
    pub id: u32,
    pub kind: u32,
    pub duration: u32,
    pub start: f64,
    pub target: f64,
}
impl LFEvent {
    pub fn step(offset: u32, j: usize, v: f64) -> Self {
        Self {
            offset,
            id: REGISTRY[j].id,
            kind: 0,
            duration: 0,
            start: v,
            target: v,
        }
    }
    pub fn valid(&self, frames: u32) -> bool {
        let Some(j) = index(self.id) else {
            return false;
        };
        let p = REGISTRY[j];
        self.offset < frames.max(1)
            && p.valid(self.target)
            && match self.kind {
                0 => self.duration == 0,
                1 => frames > 0 && self.duration > 0 && j != BYPASS && p.valid(self.start),
                _ => false,
            }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct LFDisplay {
    pub sequence: u64,
    pub flags: u32,
    pub silent_out: u32,
    pub applied: [f64; 2],
    pub peak: f64,
    pub rate: u32,
    pub frames: u32,
}
impl LFConfig {
    pub fn valid(self) -> bool {
        matches!(self.rate, 44100 | 48000 | 88200 | 96000)
            && (1..=2).contains(&self.channels)
            && self.max_frames > 0
            && self.max_frames <= u32::MAX / (N as u32)
            && self.reserved == 0
    }
}
#[derive(Default, Clone, Copy)]
struct Line {
    age: u32,
    length: u32,
    from: f64,
    to: f64,
}
pub struct Engine {
    pub config: LFConfig,
    pub values: Values,
    signal: Signal,
    lines: [Line; N],
    blend: Ramp,
    db: Ramp,
    steps: u32,
    fault: bool,
    pub display: LFDisplay,
}
impl Engine {
    pub fn new(config: LFConfig) -> Option<Self> {
        if !config.valid() {
            return None;
        }
        Some(Self {
            config,
            values: [0.; N],
            signal: Signal::new(config.rate, config.channels as usize)?,
            lines: [Line::default(); N],
            blend: Ramp::default(),
            db: Ramp::default(),
            steps: config.rate.div_ceil(200),
            fault: false,
            display: LFDisplay::default(),
        })
    }
    pub fn reset(&mut self, values: Values) {
        self.values = values;
        self.lines = [Line::default(); N];
        self.db.set(values[GAIN]);
        self.blend.set(values[BYPASS]);
        self.signal.reset(values[BRIGHTNESS]);
        self.fault = false;
        self.display = LFDisplay::default()
    }
    pub fn recall(&mut self, values: Values) {
        self.values = values;
        self.lines = [Line::default(); N];
        self.db.to(values[GAIN], self.steps);
        self.blend.to(values[BYPASS], self.steps);
    }
    fn event(&mut self, e: LFEvent) {
        if let Some(j) = index(e.id) {
            self.lines[j] = Line {
                from: e.start,
                to: e.target,
                length: e.duration,
                age: 0,
            };
            if e.duration == 0 {
                self.values[j] = e.target;
                if j == GAIN {
                    self.db.to(e.target, self.steps)
                }
                if j == BYPASS {
                    self.blend.to(e.target, self.steps)
                }
            } else if j == GAIN {
                // Interrupted gain ramps start from the audible gain.
                self.lines[j].from = self.db.value;
            }
        }
    }
    pub fn frame(&mut self, mut x: [f32; 2]) -> ([f32; 2], u32) {
        for (i, line) in self.lines.iter_mut().enumerate() {
            if line.length != 0 {
                let v = if line.age >= line.length {
                    line.length = 0;
                    line.to
                } else {
                    let v =
                        line.from + (line.to - line.from) * (line.age as f64 / line.length as f64);
                    line.age += 1;
                    v
                };
                self.values[i] = v;
                if i == GAIN {
                    self.db.set(v)
                }
            }
        }
        let db = self.db.next();
        let blend = self.blend.next();
        if self.fault {
            return ([0.; 2], 16);
        }
        let mut flag = 0;
        if !x.iter().all(|v| v.is_finite()) {
            self.signal.reset(self.values[BRIGHTNESS]);
            x = [0.; 2];
            flag = 8;
        }
        let Some(wet) = self.signal.frame(x.map(f64::from), self.values) else {
            self.fault = true;
            return ([0.; 2], 16 | flag);
        };
        let mut out = x;
        if blend != 1. {
            let level = if db == 0. { 1. } else { 10f64.powf(db / 20.) };
            for ch in 0..self.config.channels as usize {
                let v = level * wet[ch];
                out[ch] = if blend == 0. {
                    v as f32
                } else {
                    (v + blend * (x[ch] as f64 - v)) as f32
                };
                if !out[ch].is_finite() {
                    self.fault = true;
                    return ([0.; 2], 16 | flag);
                }
            }
        }
        (out, flag)
    }
    pub fn valid_events(&self, frames: u32, events: &[LFEvent]) -> bool {
        frames <= self.config.max_frames
            && events.len() <= frames.max(1) as usize * N
            && events.windows(2).all(|w| w[0].offset <= w[1].offset)
            && events.iter().all(|e| e.valid(frames))
    }
    // A single frame is read into locals before either channel is written.
    pub fn render(
        &mut self,
        frames: u32,
        events: &[LFEvent],
        mut input: impl FnMut(usize) -> [f32; 2],
        mut output: impl FnMut(usize, [f32; 2]),
    ) -> i32 {
        if !self.valid_events(frames, events) {
            return -1;
        }
        if frames == 0 {
            for e in events {
                self.event(*e)
            }
            return if self.fault { 2 } else { 0 };
        }
        let mut bits = 0;
        let mut peak = 0f64;
        let mut silent = (1 << self.config.channels) - 1;
        let mut next = 0;
        for k in 0..frames {
            while next < events.len() && events[next].offset == k {
                self.event(events[next]);
                next += 1
            }
            let (v, f) = self.frame(input(k as usize));
            bits |= f;
            for (j, s) in v.iter().enumerate() {
                if *s != 0. {
                    silent &= !(1 << j)
                }
                peak = peak.max(s.abs() as f64)
            }
            output(k as usize, v);
        }
        let (flags, applied) = self.signal.status();
        bits |= flags;
        if self.blend.value == 1. {
            bits |= 32
        }
        if peak >= 1. {
            bits |= 64
        }
        self.display = LFDisplay {
            sequence: self.display.sequence.wrapping_add(1),
            flags: bits,
            silent_out: silent,
            applied,
            peak,
            rate: self.config.rate,
            frames,
        };
        if self.fault {
            2
        } else if bits & 8 != 0 {
            1
        } else {
            0
        }
    }
}
