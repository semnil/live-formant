//! Inspect complete cycles of the steady fixtures, independently of the pitch grid.
use super::{R, TAU};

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
    hz: f64,
    pub peak_db: f64,
    pub total_db: f64,
}

impl Reading {
    pub fn frequency(&self) -> String {
        // Roundoff can move the largest residual to an unrelated bin.
        if self.peak_db < -240. {
            "n/a".to_owned()
        } else {
            self.hz.to_string()
        }
    }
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
            } else {
                let amplitude = |hz: f64| {
                    let (re, im) = spectrum.bins[(hz / BIN_HZ) as usize];
                    re.hypot(im)
                };
                for hz in [130., 170.] {
                    assert!((amplitude(hz) / amplitude(150.) - 0.05).abs() < 1e-6);
                }
                assert!(m.hz == 130. || m.hz == 170.);
                assert!((m.peak_db - 20. * 0.05f64.log10()).abs() < 1e-4);
                assert!((m.total_db - 10. * 0.005f64.log10()).abs() < 1e-4);
            }
        }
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
        let mut hz = 0.;
        for (i, &(re, im)) in self.bins[..=N / 2].iter().enumerate().skip(1) {
            // Omit DC. Nyquist has no negative-frequency partner.
            let p = (re * re + im * im) * if i == N / 2 { 1. } else { 2. };
            let group = usize::from(!i.is_multiple_of(step));
            power[group] += p;
            if p > peak[group] {
                peak[group] = p;
                if group == 1 {
                    hz = i as f64 * BIN_HZ;
                }
            }
        }
        assert!(peak[0] > 0. && power.iter().all(|v| v.is_finite()));
        Reading {
            hz,
            peak_db: 10. * (peak[1] / peak[0]).log10(),
            total_db: 10. * (power[1] / power[0]).log10(),
        }
    }
}
