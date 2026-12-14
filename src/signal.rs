#![forbid(unsafe_code)]
use crate::parameters::{BRIGHTNESS, Ramp, Values};
use std::f64::consts::{PI, TAU};
const BINS: usize = 145;
const WINDOW: usize = 192;
const LAGS: usize = 57;
const TAPS: usize = 385;

// Seven observations at 500 Hz. The symmetric Dolph-Chebyshev weights
// attenuate changes from 90 to 250 Hz on the analysis update clock.
const CORR_WEIGHTS: [f64; 7] = [
    0.0761404952079771,
    0.1311643472967324,
    0.1876523106163333,
    0.2100856937579144,
    0.1876523106163333,
    0.1311643472967324,
    0.0761404952079771,
];

struct Tracker {
    rate: f64,
    divisor: usize,
    channels: usize,
    size: usize,
    lags: usize,
    kernel: [f64; TAPS],
    weights: [f64; WINDOW],
    basis: Vec<[f64; LAGS]>,
    history: [[f64; TAPS]; 2],
    cursor: usize,
    ticks: u64,
    next_tick: u64,
    update: u64,
    previous: [f64; 2],
    window: [[f64; WINDOW]; 2],
    energy: [f64; WINDOW],
    power: f64,
    past_corr: [[f64; LAGS]; CORR_WEIGHTS.len() - 1],
    have_corr: bool,
    level: [f64; BINS],
    center: [f64; 2],
    confidence: [f64; 2],
    ready: bool,
    quiet: bool,
}
impl Tracker {
    fn new(rate: u32, channels: usize) -> Option<Self> {
        let divisor = if rate > 48000 { 8 } else { 4 };
        let dec = rate as f64 / divisor as f64;
        let size = (dec * 0.016).round() as usize;
        let lags = (dec * 0.00467) as usize + 1;
        let mut weights = [0.; WINDOW];
        for (i, w) in weights[..size].iter_mut().enumerate() {
            *w = 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / size as f64).cos()
        }
        let mut basis = Vec::new();
        basis.try_reserve_exact(BINS).ok()?;
        for bin in 0..BINS {
            let mut row = [0.; LAGS];
            row[0] = 1.;
            for (j, x) in row.iter_mut().enumerate().take(lags).skip(1) {
                let t = j as f64 / dec;
                *x = 2.
                    * (-0.5 * (TAU * 95. * t).powi(2)).exp()
                    * (TAU * 25. * bin as f64 * t).cos();
            }
            basis.push(row)
        }
        let m = 24 * divisor;
        let cutoff = (3600. + dec / 2.) / 2.;
        let mut kernel = [0.; TAPS];
        for (i, h) in kernel[..=2 * m].iter_mut().enumerate() {
            let j = i as f64 - m as f64;
            let a = PI * j / m as f64;
            let window = 0.42 + 0.5 * a.cos() + 0.08 * (2. * a).cos();
            *h = if j == 0. {
                2. * cutoff / rate as f64
            } else {
                window * (TAU * cutoff * j / rate as f64).sin() / (PI * j)
            }
        }
        let sum: f64 = kernel.iter().sum();
        for h in &mut kernel {
            *h /= sum
        }
        Some(Self {
            rate: dec,
            divisor,
            channels,
            size,
            lags,
            kernel,
            weights,
            basis,
            history: [[0.; TAPS]; 2],
            cursor: 0,
            ticks: 0,
            next_tick: size as u64,
            update: 8,
            previous: [0.; 2],
            window: [[0.; WINDOW]; 2],
            energy: [0.; WINDOW],
            power: 0.,
            past_corr: [[0.; LAGS]; CORR_WEIGHTS.len() - 1],
            have_corr: false,
            level: [0.; BINS],
            center: [600., 1800.],
            confidence: [0.; 2],
            ready: false,
            quiet: true,
        })
    }
    fn clear(&mut self) {
        self.history.fill([0.; TAPS]);
        self.window.fill([0.; WINDOW]);
        self.energy.fill(0.);
        self.cursor = 0;
        self.ticks = 0;
        self.next_tick = self.size as u64;
        self.update = 8;
        self.power = 0.;
        self.previous = [0.; 2];
        self.have_corr = false;
        self.level = [0.; BINS];
        self.center = [600., 1800.];
        self.confidence = [0.; 2];
        self.ready = false;
        self.quiet = true;
    }
    fn feed(&mut self, x: [f64; 2]) -> bool {
        let n = 48 * self.divisor + 1;
        for (h, v) in self.history.iter_mut().zip(x).take(self.channels) {
            h[self.cursor] = v;
            self.power += v * v;
        }
        self.cursor = (self.cursor + 1) % n;
        self.ticks += 1;
        if !self.ticks.is_multiple_of(self.divisor as u64) {
            return false;
        }
        for ch in 0..self.channels {
            let h = &self.history[ch][..n];
            let (left, right) = h.split_at(self.cursor);
            let y =
                dot(right, &self.kernel[..right.len()]) + dot(left, &self.kernel[right.len()..n]);
            let data = &mut self.window[ch];
            data.copy_within(1..self.size, 0);
            data[self.size - 1] = y - self.previous[ch];
            self.previous[ch] = y;
        }
        self.energy.copy_within(1..self.size, 0);
        self.energy[self.size - 1] = self.power;
        self.power = 0.;
        if self.ticks / (self.divisor as u64) < self.next_tick {
            return false;
        }
        self.update += 1;
        self.next_tick = (self.update as f64 * self.rate / 500.).round() as u64;
        self.measure();
        true
    }
    fn average_corr(&mut self, current: [f64; LAGS]) -> [f64; LAGS] {
        // Seed all lags at once so the first valid window needs no warm-up.
        if !self.have_corr {
            self.past_corr.fill(current);
            self.have_corr = true;
            return current;
        }
        let mut mean = [0.; LAGS];
        for (row, weight) in std::iter::once(&current)
            .chain(&self.past_corr)
            .zip(CORR_WEIGHTS)
        {
            for i in 0..self.lags {
                mean[i] += weight * row[i];
            }
        }
        self.past_corr.copy_within(..CORR_WEIGHTS.len() - 2, 1);
        self.past_corr[0] = current;
        mean
    }
    fn measure(&mut self) {
        self.quiet = self.energy[..self.size].iter().sum::<f64>()
            < 1e-7 * (self.size * self.divisor * self.channels) as f64;
        self.confidence = [0.; 2];
        if self.quiet {
            self.have_corr = false;
            return;
        }
        let mut corr = [0.; LAGS];
        for data in self.window.iter().take(self.channels) {
            let mut frame = [0.; WINDOW];
            for i in 0..self.size {
                frame[i] = data[i] * self.weights[i]
            }
            for (lag, r) in corr[..self.lags].iter_mut().enumerate() {
                *r += dot(&frame[lag..self.size], &frame[..self.size - lag])
            }
        }
        if corr[0] <= 1e-60 {
            self.have_corr = false;
            return;
        }
        let corr = self.average_corr(corr);
        let mut db = [0.; BINS];
        let mut sum = 0.;
        let mut log = 0.;
        for (i, (row, l)) in self.basis.iter().zip(&mut db).enumerate() {
            let p = dot(&corr[..self.lags], &row[..self.lags]).max(corr[0] * 1e-7);
            let v = p.ln();
            *l = v * (10. / std::f64::consts::LN_10);
            if (10..=140).contains(&i) {
                sum += p;
                log += v
            }
        }
        if (log / 131.).exp() > 0.6 * sum / 131. {
            return;
        }
        let mut peaks = [None; 2];
        for (j, (lo, hi)) in [(10, 38), (40, 100)].into_iter().enumerate() {
            let mut best = f64::NEG_INFINITY;
            for i in lo..=hi {
                let (a, b, c) = (db[i - 1], db[i], db[i + 1]);
                if b <= best || b < a || b < c || 2. * b <= a + c {
                    continue;
                }
                let offset = 0.5 * (a - c) / (a - 2. * b + c);
                let hz = 25. * (i as f64 + offset);
                if hz < 25. * lo as f64 || hz > 25. * hi as f64 {
                    continue;
                }
                let shoulder = at(&db, hz - 200.).max(at(&db, hz + 200.));
                best = b;
                let confidence = ((b + 0.25 * (c - a) * offset - shoulder - 1.) / 3.).clamp(0., 1.);
                peaks[j] = Some((hz, confidence));
            }
        }
        for (i, p) in peaks.into_iter().enumerate() {
            if let Some((f, c)) = p {
                self.center[i] = if self.ready {
                    0.6 * self.center[i] + 0.4 * f
                } else {
                    f
                };
                self.confidence[i] = c;
            }
        }
        for (v, new) in self.level.iter_mut().zip(db) {
            *v = if self.ready {
                0.6 * *v + 0.4 * new
            } else {
                new
            }
        }
        self.ready = true;
    }
}
fn at(db: &[f64; BINS], f: f64) -> f64 {
    let k = (f / 25.).clamp(0., 144.);
    let i = (k as usize).min(143);
    db[i] + (k - i as f64) * (db[i + 1] - db[i])
}
fn dot(x: &[f64], y: &[f64]) -> f64 {
    let mut lanes = [0.; 4];
    let n = x.len() & !3;
    for (a, b) in x[..n].chunks_exact(4).zip(y[..n].chunks_exact(4)) {
        for i in 0..4 {
            lanes[i] += a[i] * b[i]
        }
    }
    lanes.iter().sum::<f64>() + x[n..].iter().zip(&y[n..]).map(|(a, b)| a * b).sum::<f64>()
}

#[derive(Clone, Copy)]
struct Section {
    b: [f64; 3],
    a: [f64; 2],
}
const UNITY: Section = Section {
    b: [1., 0., 0.],
    a: [0., 0.],
};
impl Section {
    fn stable(&self) -> bool {
        self.a.iter().chain(self.b.iter()).all(|x| x.is_finite())
            && self.a[1].abs() < 1.
            && self.a[0].abs() < 1. + self.a[1]
    }
    fn resonance(rate: f64, j: usize, f: f64, g: f64) -> Self {
        if f == g {
            return UNITY;
        }
        let r = (-PI * [150., 190.][j] / rate).exp();
        Self {
            b: [1., -2. * r * (TAU * f / rate).cos(), r * r],
            a: [-2. * r * (TAU * g / rate).cos(), r * r],
        }
    }
    fn response(self, rate: f64, f: f64) -> f64 {
        let (sn, cs) = (TAU * f / rate).sin_cos();
        let norm = |x: f64, y: f64| ((1. + y) * cs + x).powi(2) + ((1. - y) * sn).powi(2);
        10. * (norm(self.b[1], self.b[2]) / norm(self.a[0], self.a[1])).log10()
    }
    fn bell(rate: f64, hz: f64, gain: f64) -> Self {
        if gain == 0. {
            return UNITY;
        }
        let (sn, cs) = (TAU * hz / rate).sin_cos();
        let alpha = sn * 105. / hz;
        let a = 10f64.powf(gain / 40.);
        let d = 1. / (1. + alpha / a);
        Self {
            b: [(1. + alpha * a) * d, -2. * cs * d, (1. - alpha * a) * d],
            a: [-2. * cs * d, (1. - alpha / a) * d],
        }
    }
    fn shelf(rate: f64, gain: f64) -> Self {
        if gain == 0. {
            return UNITY;
        }
        let (sn, c) = (TAU * 3000. / rate).sin_cos();
        let a = 10f64.powf(gain / 40.);
        let (p, n, t) = (a + 1., a - 1., (2. * a).sqrt() * sn);
        let d = 1. / (p - n * c + t);
        Self {
            b: [
                a * (p + n * c + t) * d,
                -2. * a * (n + p * c) * d,
                a * (p + n * c - t) * d,
            ],
            a: [2. * (n - p * c) * d, (p - n * c - t) * d],
        }
    }
}
#[derive(Clone, Copy, Default)]
struct History {
    x: [f64; 2],
    y: [f64; 2],
}
impl History {
    fn run(&mut self, c: Section, x: f64) -> f64 {
        if c.b == UNITY.b && c.a == UNITY.a {
            self.x = [x, self.x[0]];
            self.y = self.x;
            return x;
        }
        let v = c.b[0] * x
            + (c.b[1] * self.x[0] - c.a[0] * self.y[0])
            + (c.b[2] * self.x[1] - c.a[1] * self.y[1]);
        let v = if v.abs() < 1e-30 { 0. } else { v };
        self.x = [x, self.x[0]];
        self.y = [v, self.y[0]];
        v
    }
}
fn destinations(f: [f64; 2], shift: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let dest = |s: f64| std::array::from_fn::<_, 2, _>(|i| f[i] * (shift[i] * s / 12.).exp2());
    let full = dest(1.);
    if full[1] - full[0] >= 100. {
        return (full, shift);
    }
    if f[1] - f[0] < 100. {
        return (f, [0.; 2]);
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..8 {
        let m = 0.5 * (lo + hi);
        let g = dest(m);
        if g[1] - g[0] >= 100. { lo = m } else { hi = m }
    }
    (dest(lo), shift.map(|x| x * lo))
}

pub struct Signal {
    rate: f64,
    tracker: Tracker,
    channels: usize,
    age: u64,
    freq: [Ramp; 2],
    dest: [Ramp; 2],
    bell_freq: [Ramp; 4],
    db: [Ramp; 4],
    brightness: Ramp,
    coeff: [Section; 7],
    memory: [[History; 7]; 2],
    applied: [f64; 2],
    limited: u32,
    silent: u32,
    tail: u32,
    fade: u32,
    interval: u32,
}
impl Signal {
    pub fn new(rate: u32, channels: usize) -> Option<Self> {
        if !matches!(rate, 44100 | 48000 | 88200 | 96000) || !(1..=2).contains(&channels) {
            return None;
        }
        let mut sig = Self {
            rate: rate as f64,
            tracker: Tracker::new(rate, channels)?,
            channels,
            age: 0,
            freq: [Ramp::default(); 2],
            dest: [Ramp::default(); 2],
            bell_freq: [Ramp::default(); 4],
            db: [Ramp::default(); 4],
            brightness: Ramp::default(),
            coeff: [UNITY; 7],
            memory: [[History::default(); 7]; 2],
            applied: [0.; 2],
            limited: 0,
            silent: 0,
            tail: (rate * 32).div_ceil(1000),
            fade: (rate * 4).div_ceil(1000),
            interval: rate.div_ceil(500),
        };
        sig.reset(0.);
        Some(sig)
    }
    pub fn reset(&mut self, brightness: f64) {
        self.tracker.clear();
        self.memory = [[History::default(); 7]; 2];
        self.coeff = [UNITY; 7];
        self.age = 0;
        self.silent = 0;
        self.limited = 0;
        self.applied = [0.; 2];
        self.brightness.set(brightness);
        for j in 0..2 {
            let f = self.tracker.center[j];
            self.freq[j].set(f);
            self.dest[j].set(f);
            for side in 0..2 {
                self.bell_freq[2 * j + side].set(f);
                self.db[2 * j + side].set(0.)
            }
        }
    }
    fn update(&mut self, p: Values) {
        let t = &self.tracker;
        let f = t.center;
        let (g, applied) = destinations(f, [p[0] * t.confidence[0], p[1] * t.confidence[1]]);
        self.limited = 0;
        let pair = [
            Section::resonance(self.rate, 0, f[0], g[0]),
            Section::resonance(self.rate, 1, f[1], g[1]),
        ];
        for j in 0..2 {
            if applied[j].abs() < p[j].abs() {
                self.limited |= 2 << j
            }
            self.freq[j].to(f[j], self.interval);
            self.dest[j].to(g[j], self.interval);
            let d = g[j] - f[j];
            for side in 0..2 {
                let k = 2 * j + side;
                let probe = (if side == 0 {
                    f[j] - 100. * d.signum()
                } else {
                    g[j] + 100. * d.signum()
                })
                .clamp(100., 3600.);
                let error = at(&t.level, (probe - d).clamp(100., 3600.))
                    - at(&t.level, probe)
                    - pair[0].response(self.rate, probe)
                    - pair[1].response(self.rate, probe);
                let gain = if side == 0 {
                    error.clamp(-9., 0.)
                } else {
                    error.clamp(0., 9.)
                };
                self.bell_freq[k].to(probe, self.interval);
                self.db[k].to(gain * (d.abs() / 25.).min(1.), self.interval);
            }
        }
    }
    pub fn status(&self) -> (u32, [f64; 2]) {
        let t = &self.tracker;
        let flag = if self.silent >= self.tail || t.quiet && t.ticks >= (t.size * t.divisor) as u64
        {
            1
        } else if t.ticks < (t.size * t.divisor) as u64 {
            128
        } else {
            self.limited
        };
        (flag, self.applied)
    }
    pub fn frame(&mut self, input: [f64; 2], p: Values) -> Option<[f64; 2]> {
        if input == [0.; 2] {
            if self.silent == self.tail {
                return Some([0.; 2]);
            }
            self.silent += 1;
            if self.silent == self.tail {
                self.reset(p[BRIGHTNESS]);
                self.silent = self.tail;
                return Some([0.; 2]);
            }
        } else {
            self.silent = 0
        }
        if self.tracker.feed(input) {
            self.update(p)
        }
        let refresh = self.age.is_multiple_of(8);
        self.age += 1;
        self.brightness.to(p[BRIGHTNESS], self.interval);
        let high = self.brightness.next();
        for j in 0..2 {
            let (f, g) = (self.freq[j].next(), self.dest[j].next());
            if refresh {
                self.coeff[j] = Section::resonance(self.rate, j, f, g);
                self.applied[j] = 12. * (g / f).log2();
            }
        }
        for j in 0..4 {
            let (f, db) = (self.bell_freq[j].next(), self.db[j].next());
            if refresh {
                self.coeff[2 + j] = Section::bell(self.rate, f, db)
            }
        }
        if refresh {
            self.coeff[6] = Section::shelf(self.rate, high);
            if !self.coeff.iter().all(Section::stable) {
                return None;
            }
        }
        let fade = ((self.tail - self.silent) as f64 / self.fade as f64).min(1.);
        let mut out = input;
        for (ch, x) in out.iter_mut().enumerate().take(self.channels) {
            for (state, &c) in self.memory[ch].iter_mut().zip(&self.coeff) {
                *x = state.run(c, *x);
            }
            *x *= fade;
            if !x.is_finite() {
                return None;
            }
        }
        Some(out)
    }
}

#[cfg(test)]
#[path = "signal_tests.rs"]
mod tests;
