//! Reproduce docs/en/verification.md using the same engine as all three images.
#[path = "verify/sidebands.rs"]
mod sidebands;
use live_formant::engine::{Engine, LFConfig};
use std::f64::consts::{PI, TAU};
const R: usize = 48000;
const H: usize = R / 2;
const BROAD: [[f64; 2]; 4] = [[600., 1800.], [380., 2250.], [730., 1350.], [480., 1200.]];
const CASCADE: [[f64; 2]; 4] = [[470., 2050.], [670., 1590.], [320., 2350.], [560., 1150.]];
fn source(f: f64, [a, b]: [f64; 2], s: f64, cascade: bool) -> Vec<f32> {
    let mut x = vec![0.; R];
    let ratio = (s / 12.).exp2();
    let (a, b) = (a * ratio, b / ratio);
    for k in 1..100 {
        let k = k as f64;
        let hz = k * f;
        if hz >= 6000. {
            break;
        }
        let w = TAU * hz / R as f64;
        let g = |c: f64| (-0.5 * ((hz - c) / 115.).powi(2)).exp();
        let resonator = |c: f64, bw: f64| {
            let r = (-PI * bw / R as f64).exp();
            let p = 2. * r * (TAU * c / R as f64).cos();
            (1. - p + r * r) / ((1. + r * r) * w.cos() - p).hypot((1. - r * r) * w.sin())
        };
        let amp = if cascade {
            0.014
                * resonator(a, 90.)
                * resonator(b, 130.)
                * resonator(2900., 170.)
                * resonator(4050., 250.)
                / k.powf(1.12)
        } else {
            0.04 * (1. + 11. * g(a) + 16. * g(b) + 8. * g(3100.) + 6. * g(3950.)) / k
        };
        for (i, t) in x.iter_mut().enumerate() {
            *t += amp * (w * i as f64 + 0.7 * k * k).sin()
        }
    }
    x.into_iter().map(|v| v as f32).collect()
}

struct Rendered {
    samples: Vec<f32>,
    max_abs_applied: [f64; 2],
    flags: u32,
}

impl std::ops::Deref for Rendered {
    type Target = [f32];

    fn deref(&self) -> &[f32] {
        &self.samples
    }
}

fn process(x: &[f32], a: f64, b: f64) -> Rendered {
    let mut e = Engine::new(LFConfig {
        channels: 1,
        rate: R as u32,
        max_frames: 64,
        reserved: 0,
    })
    .unwrap();
    e.reset([a, b, 0., 0., 0.]);
    let mut y = Rendered {
        samples: Vec::with_capacity(x.len()),
        max_abs_applied: [0.; 2],
        flags: 0,
    };
    for block in x.chunks(64) {
        assert_eq!(
            e.render(
                block.len() as u32,
                &[],
                |i| [block[i], 0.],
                |_, z| y.samples.push(z[0])
            ),
            0
        );
        // Read each block ending in the same half of the signal used by hann().
        if y.len() > H {
            for (peak, shift) in y.max_abs_applied.iter_mut().zip(e.display.applied) {
                *peak = peak.max(shift.abs());
            }
            y.flags |= e.display.flags;
        }
    }
    y
}
fn hann(x: &[f32]) -> Vec<f64> {
    x[H..]
        .iter()
        .enumerate()
        .map(|(i, &t)| t as f64 * (1. - (TAU * i as f64 / H as f64).cos()))
        .collect()
}
fn mag(x: &[f64], f: f64) -> f64 {
    let c = 2. * (TAU * f / R as f64).cos();
    let (mut a, mut b) = (0., 0.);
    for t in x {
        (a, b) = (t + c * a - b, a)
    }
    (a * a + b * b - a * b * c).max(0.).sqrt() * 2. / H as f64
}
fn grid(x: &[f64], f: f64) -> f64 {
    let mut best = 0.;
    let mut y = 0.;
    for k in -50..=50 {
        let hz = f + k as f64 / 100.;
        let v = mag(x, hz);
        if v > best {
            best = v;
            y = hz;
        }
    }
    y
}
fn period(x: &[f32]) -> f64 {
    let dist = |k: usize, step: usize| {
        (H..R - 805)
            .step_by(step)
            .map(|i| ((x[i] as f64) - (x[i + k] as f64)).powi(2))
            .sum::<f64>()
    };
    // Find the first sufficiently deep trough across 60–800 Hz. Refine
    // with all samples, independently of both the generator and the FFT grid.
    let threshold = 0.08
        * (H..R - 805)
            .step_by(11)
            .map(|i| (x[i] as f64).powi(2))
            .sum::<f64>();
    let mut prev = dist(59, 11);
    let mut cur = dist(60, 11);
    for k in 60..=800 {
        let next = dist(k + 1, 11);
        if cur < threshold && cur < prev && cur <= next {
            let (a, b, c) = (dist(k - 1, 1), dist(k, 1), dist(k + 1, 1));
            return R as f64 / (k as f64 + 0.5 * (a - c) / (a + c - 2. * b));
        }
        prev = cur;
        cur = next;
    }
    f64::INFINITY
}
fn error(x: &[f64], target: &[f64], f: f64) -> f64 {
    let (mut count, mut sum, mut squares) = (0., 0., 0.);
    for k in 1..32 {
        let h = f * k as f64;
        if !(250.0..=2700.).contains(&h) {
            continue;
        }
        let a = mag(x, h);
        let b = mag(target, h);
        assert!(a > 0. && b > 0.);
        let err = 20. * (a / b).log10();
        sum += err;
        squares += err * err;
        count += 1.;
    }
    (squares / count - (sum / count).powi(2)).max(0.).sqrt()
}
fn settling() {
    let mut times = vec![];
    for f in [100., 120., 150., 180., 200., 250.] {
        let profiles = BROAD.map(|p| source(f, p, 0., false));
        for i in 0..4 {
            let next = &profiles[(i + 1) % 4];
            let mut x = profiles[i].clone();
            x[H..].copy_from_slice(&next[H..]);
            for s in [-3., 3.] {
                let y = process(&x, s, -s);
                let reference = process(next, s, -s);
                let mut start = 0;
                for k in 0..80 {
                    let (mut diff, mut energy) = (0., 0.);
                    for t in H + 240 * k..H + 240 * (k + 1) {
                        diff += ((y[t] - reference[t]) as f64).powi(2);
                        energy += (reference[t] as f64).powi(2)
                    }
                    if diff > 0.01 * energy {
                        start = (k + 1) * 5
                    }
                }
                println!("transition f0={f} profile={i} shift={s} settled_ms={start}");
                times.push(start);
            }
        }
    }
    times.sort();
    let median = (times[23] + times[24]) as f64 / 2.;
    println!(
        "transitions={} middle={},{} median_ms={median} max_ms={}",
        times.len(),
        times[23],
        times[24],
        times[47]
    );
    assert!(median <= 30. && times[47] <= 50)
}
fn main() {
    let control = source(120., BROAD[0], 0., false);
    assert_eq!(control, process(&control, 0., 0.).samples);
    for (a, b) in [(3., 0.), (0., -3.)] {
        let y = process(&control, a, b);
        assert_ne!(control, y.samples);
        assert!((period(&y) - 120.).abs() < 0.1)
    }
    let detuned = source(120.25, BROAD[0], 0., false);
    assert!((grid(&hann(&detuned), 120.) - 120.25).abs() < 0.02);
    assert!((period(&detuned) - 120.25).abs() < 0.1);
    assert!((period(&source(240., BROAD[0], 0., false)) - 240.).abs() < 0.1);
    let mut spectrum = sidebands::Spectrum::checked();
    let mut passed = true;
    for cascade in [false, true] {
        let mut wet_peaks = Vec::new();
        let mut worst = [0f64; 2];
        let mut cases = 0;
        let mut wins = 0;
        let mut ties = 0;
        let mut worse = 0;
        let (mut before, mut after) = (0., 0.);
        let mut high = (0, 0);
        let (freq, profiles, amount) = if cascade {
            ((105..=315).step_by(30), CASCADE, 2.)
        } else {
            ((90..=200).step_by(10), BROAD, 3.)
        };
        for f in freq {
            let f = f as f64;
            for centers in profiles {
                let input = source(f, centers, 0., cascade);
                let dry = hann(&input);
                let original = spectrum.measure(&input, f);
                for s in [-amount, amount] {
                    let target = hann(&source(f, centers, s, cascade));
                    let y = process(&input, s, -s);
                    let processed = spectrum.measure(&y, f);
                    println!(
                        "sidebands cascade={cascade} f0={f} centers={centers:?} shift={s} dry_hz={} dry_peak_db={:.6} dry_total_db={:.6} wet_hz={} wet_peak_db={:.6} wet_total_db={:.6} wet_offset_hz={}",
                        original.frequency(),
                        original.peak_db,
                        original.total_db,
                        processed.frequency(),
                        processed.peak_db,
                        processed.total_db,
                        processed.nearest_offset()
                    );
                    wet_peaks.push(processed);
                    let wet = hann(&y);
                    let a = error(&dry, &target, f);
                    let b = error(&wet, &target, f);
                    let g = (grid(&wet, f) - f).abs();
                    let p = (period(&y) - f).abs();
                    worst[0] = worst[0].max(g);
                    worst[1] = worst[1].max(p);
                    if g >= 0.1 || p >= 0.1 {
                        println!(
                            "pitch failure f={f} centers={centers:?} shift={s} grid={g} period={p}"
                        )
                    }
                    cases += 1;
                    assert!(a.is_finite() && b.is_finite());
                    if b < a {
                        wins += 1;
                    } else {
                        ties += i32::from(b == a);
                        worse += i32::from(b > a);
                        println!(
                            "timbre f={f} centers={centers:?} shift={s} dry_db={a:.6} wet_db={b:.6} identical_samples={} max_abs_applied={:.6?} flags={:#x}",
                            input == y.samples,
                            y.max_abs_applied,
                            y.flags
                        );
                    }
                    before += a;
                    after += b;
                    if f >= 225. {
                        high.0 += i32::from(b < a);
                        high.1 += 1;
                    }
                }
            }
        }
        sidebands::report_offsets(cascade, &wet_peaks);
        assert_eq!(wins + ties + worse, cases);
        println!(
            "cascade={cascade} improvement={wins}/{cases} equal_error={ties} higher_error={worse} mean_db={:.4}->{:.4} high={}/{} max_grid_hz={:.4} max_period_hz={:.4}",
            before / cases as f64,
            after / cases as f64,
            high.0,
            high.1,
            worst[0],
            worst[1]
        );
        passed &= after < before && wins * 5 >= 4 * cases && worst.iter().all(|&v| v < 0.1);
    }
    settling();
    assert!(passed)
}
