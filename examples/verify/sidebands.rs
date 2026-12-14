//! Inspect complete cycles of the steady fixtures, independently of the pitch grid.
use super::{R, TAU};
use std::collections::BTreeSet;

const N: usize = R * 2 / 5;
const BIN_HZ: f64 = R as f64 / N as f64;
type Complex = (f64, f64);

// Splitting the 19,200 samples by factors of 2, 3 and 5 keeps the harmonics
// exactly on bins. Padding to a power of two would spread their energy.
fn fft(x: &[f32], bins: &mut [Complex], work: &mut [Complex], roots: &[Complex]) {
    let n = bins.len();
    if n == 1 {
        bins[0] = (x[0] as f64, 0.);
        return;
    }
    let radix = [2, 3, 5]
        .into_iter()
        .find(|&r| n.is_multiple_of(r))
        .unwrap();
    let len = n / radix;
    let stride = N / n;
    for (j, part) in bins.chunks_mut(len).enumerate() {
        fft(&x[j * stride..], part, &mut work[..len], roots);
    }
    for (k, result) in work.iter_mut().enumerate() {
        let mut sum = (0., 0.);
        for j in 0..radix {
            let (re, im) = bins[j * len + k % len];
            let (c, s) = roots[(j * k % n) * stride];
            sum.0 += re * c - im * s;
            sum.1 += re * s + im * c;
        }
        *result = sum;
    }
    bins.copy_from_slice(work);
}

pub struct Spectrum {
    roots: Vec<Complex>,
    bins: Vec<Complex>,
    work: Vec<Complex>,
}

pub struct Reading {
    bin: Option<usize>,
    step: usize,
    pub peak_db: f64,
    pub total_db: f64,
}

impl Reading {
    pub fn frequency(&self) -> String {
        self.bin
            .map_or_else(|| "n/a".into(), |bin| (bin as f64 * BIN_HZ).to_string())
    }

    pub fn nearest_offset(&self) -> String {
        let Some(bin) = self.bin else {
            return "n/a".into();
        };
        // At a midpoint use the higher multiple, giving a negative offset.
        let nearest = (bin + self.step / 2) / self.step * self.step;
        ((bin as f64 - nearest as f64) * BIN_HZ).to_string()
    }
}

// The nearest multiple need not be the one that produced a sideband.
// Count each separation once per case, even when both signs match.
pub fn report_offsets(cascade: bool, readings: &[Reading]) {
    let mut counts = vec![0; N / 2 + 1];
    let mut visible = 0;
    for reading in readings {
        let Some(bin) = reading.bin else { continue };
        visible += 1;
        let offsets: BTreeSet<_> = (0..=N / 2)
            .step_by(reading.step)
            .map(|center| center.abs_diff(bin))
            .collect();
        for offset in offsets {
            counts[offset] += 1;
        }
    }
    let hits = *counts.iter().max().unwrap();
    let common = if hits == 0 {
        "n/a".into()
    } else {
        let bin = counts.iter().position(|&count| count == hits).unwrap();
        (bin as f64 * BIN_HZ).to_string()
    };
    println!(
        "sideband_offsets cascade={cascade} common_abs_hz={common} matches={hits}/{visible} omitted={}",
        readings.len() - visible
    );
}

impl Spectrum {
    pub fn checked() -> Self {
        let mut spectrum = Self {
            roots: (0..N)
                .map(|i| {
                    let (s, c) = (-TAU * i as f64 / N as f64).sin_cos();
                    (c, s)
                })
                .collect(),
            bins: vec![(0., 0.); N],
            work: vec![(0., 0.); N],
        };
        // 10% amplitude modulation puts 5% of the carrier amplitude on each side.
        for depth in [0., 0.1] {
            let x: Vec<_> = (0..N)
                .map(|i| {
                    let phase = TAU * i as f64 / R as f64;
                    ((150. * phase).sin() * (1. + depth * (20. * phase).cos())) as f32
                })
                .collect();
            let m = spectrum.measure(&x, 150.);
            if depth == 0. {
                assert!(m.total_db < -120.);
                assert_eq!(m.frequency(), "n/a");
                assert_eq!(m.nearest_offset(), "n/a");
            } else {
                let amplitude = |hz: f64| {
                    let (re, im) = spectrum.bins[(hz / BIN_HZ) as usize];
                    re.hypot(im)
                };
                for hz in [130., 170.] {
                    assert!((amplitude(hz) / amplitude(150.) - 0.05).abs() < 1e-6);
                }
                assert!(matches!(
                    (m.frequency().as_str(), m.nearest_offset().as_str()),
                    ("130", "-20") | ("170", "20")
                ));
                assert!((m.peak_db - 20. * 0.05f64.log10()).abs() < 1e-4);
                assert!((m.total_db - 10. * 0.005f64.log10()).abs() < 1e-4);
            }
        }
        // At 190 Hz the f32 rounding residual falls outside the harmonic bins.
        let tone: Vec<_> = (0..N)
            .map(|i| (TAU * 190. * i as f64 / R as f64).sin() as f32)
            .collect();
        let rounded = spectrum.measure(&tone, 190.);
        assert_eq!(rounded.frequency(), "n/a");
        assert_eq!(rounded.nearest_offset(), "n/a");
        spectrum
    }

    pub fn measure(&mut self, x: &[f32], f0: f64) -> Reading {
        let step = (f0 / BIN_HZ) as usize;
        assert!(step > 0 && step as f64 * BIN_HZ == f0);
        fft(
            &x[x.len() - N..],
            &mut self.bins,
            &mut self.work,
            &self.roots,
        );
        let mut peak = [0f64; 2];
        let mut power = [0.; 2];
        let mut bin = 0;
        for (i, &(re, im)) in self.bins[..=N / 2].iter().enumerate().skip(1) {
            // Omit DC. Nyquist has no negative-frequency partner.
            let p = (re * re + im * im) * if i == N / 2 { 1. } else { 2. };
            let group = usize::from(!i.is_multiple_of(step));
            power[group] += p;
            if p > peak[group] {
                peak[group] = p;
                if group == 1 {
                    bin = i;
                }
            }
        }
        assert!(peak[0] > 0. && power.iter().all(|v| v.is_finite()));
        let peak_db = 10. * (peak[1] / peak[0]).log10();
        // Half the f32 spacing at unity, expressed as an amplitude ratio in dB.
        // Only hide the position. Keep both power ratios for every input.
        let floor_db = 20. * (f64::from(f32::EPSILON) / 2.).log10();
        Reading {
            bin: (peak_db >= floor_db).then_some(bin),
            step,
            peak_db,
            total_db: 10. * (power[1] / power[0]).log10(),
        }
    }
}
