use super::*;

const RATES: [u32; 4] = [44100, 48000, 88200, 96000];

// Evaluate the transform of the actual impulse, independently of Section::response.
fn magnitude(samples: &[f64], rate: f64, hz: f64) -> f64 {
    let (sin, cos) = (TAU * hz / rate).sin_cos();
    let (mut re, mut im) = (0., 0.);
    for &x in samples.iter().rev() {
        (re, im) = (x + cos * re - sin * im, sin * re + cos * im);
    }
    re.hypot(im)
}

#[test]
fn analysis_fir() {
    for rate in RATES {
        let t = Tracker::new(rate, 1).unwrap();
        let divisor = if rate <= 48000 { 4 } else { 8 };
        assert_eq!(t.divisor, divisor);
        let h = &t.kernel[..=48 * divisor];
        let rate = f64::from(rate);
        let stop = rate / (2 * divisor) as f64;
        for i in 0..=4096 {
            let u = i as f64 / 4096.;
            let pass_db = 20. * magnitude(h, rate, u * 3600.).log10();
            let reject = magnitude(h, rate, stop + u * (rate / 2. - stop));
            assert!(pass_db.abs() <= 0.05, "{rate} Hz bin {i}: {pass_db} dB");
            assert!(reject <= 0.001, "{rate} Hz bin {i}: {reject}");
        }
        // The analysis branch emits the first difference of decimated samples.
        for i in 0..divisor {
            let mut t = Tracker::new(rate as u32, 1).unwrap();
            let mut prev = 0.;
            for n in 0..51 * divisor {
                t.feed([f64::from(n == i), 0.]);
                if (n + 1) % divisor == 0 {
                    let expected = h.get(n - i).copied().unwrap_or(0.);
                    let got = t.window[0][t.size - 1];
                    assert!((got - (expected - prev)).abs() < 1e-13);
                    prev = expected;
                }
            }
        }
    }
}

fn pole_radius(section: Section) -> f64 {
    let [a, b] = section.a;
    let d = a * a - 4. * b;
    if d < 0. {
        b.sqrt()
    } else {
        (a.abs() + d.sqrt()) / 2.
    }
}

fn impulse(section: Section) -> Vec<f64> {
    assert!(pole_radius(section) < 1.);
    let mut history = History::default();
    (0..8192)
        .map(|i| history.run(section, f64::from(i == 0)))
        .collect()
}

#[test]
fn audio_response() {
    assert!(
        !Section {
            a: [-1.5, 0.5],
            ..UNITY
        }
        .stable()
    );
    assert!(
        !Section {
            a: [0., 1.01],
            ..UNITY
        }
        .stable()
    );
    for rate in RATES.map(f64::from) {
        for gain in [-6., -1., 0., 1., 6.] {
            let h = impulse(Section::shelf(rate, gain));
            for (hz, target) in [(0., 0.), (3000., gain / 2.), (rate / 2., gain)] {
                let db = 20. * magnitude(&h, rate, hz).log10();
                assert!(
                    (db - target).abs() <= 0.01,
                    "shelf {rate} {hz} {gain}: {db}"
                );
            }
        }
        for hz in (100..=3600).step_by(100).map(f64::from) {
            for gain in [-9., -3., 0., 3., 9.] {
                let h = impulse(Section::bell(rate, hz, gain));
                let db = 20. * magnitude(&h, rate, hz).log10();
                assert!((db - gain).abs() <= 0.01, "bell {rate} {hz} {gain}: {db}");
            }
        }
        for (j, from) in [(0, 250.), (0, 950.), (1, 1000.), (1, 2500.)] {
            for shift in [-3., 3.] {
                let to = from * 2f64.powf(shift / 12.);
                let section = Section::resonance(rate, j, from, to);
                let h = impulse(section);
                for hz in [0., from, to, 3600., rate / 2.] {
                    let actual = 20. * magnitude(&h, rate, hz).log10();
                    assert!((actual - section.response(rate, hz)).abs() < 0.01);
                }
                assert!(magnitude(&h, rate, from) < 1.);
                assert!(magnitude(&h, rate, to) > 1.);
            }
        }
    }
}

#[test]
fn resonance_bandwidth() {
    for rate in RATES.map(f64::from) {
        for (band, center, width) in [(0, 600., 150.), (1, 1800., 190.)] {
            let expected = (-PI * width / rate).exp();
            for destination in [center - 100., center + 100.] {
                let section = Section::resonance(rate, band, center, destination);
                let radius = pole_radius(section);
                assert!(
                    (radius - expected).abs() < 1e-12,
                    "band {band} at {rate} Hz: radius {radius}, expected {expected}"
                );
            }
        }
    }
}

#[test]
fn bell_bandwidth() {
    for rate in RATES.map(f64::from) {
        for center in (100..=3600).step_by(100).map(f64::from) {
            let w = TAU * center / rate;
            // The two half-gain points in dB are 2 atan(alpha) radians apart.
            // Compare the measured span to the design, independently of Section::bell.
            let expected = rate / PI * (210. * w.sin() / (2. * center)).atan();
            for gain in [-9., -3., 3., 9.] {
                let h = impulse(Section::bell(rate, center, gain));
                let relative_db = |hz| 20. * magnitude(&h, rate, hz).log10() / gain;
                assert!(relative_db(center) > 0.5);
                let edge = |mut outside: f64| {
                    assert!(relative_db(outside) < 0.5);
                    let mut inside = center;
                    for _ in 0..32 {
                        let hz = (outside + inside) / 2.;
                        if relative_db(hz) > 0.5 {
                            inside = hz;
                        } else {
                            outside = hz;
                        }
                    }
                    (outside + inside) / 2.
                };
                // Bracket both sides out to DC and Nyquist. A 100 Hz bell
                // has an upper edge near 250 Hz, beyond twice its center.
                let low = edge(0.);
                let high = edge(rate / 2.);
                let width = high - low;
                // With 8192 impulse samples and 32 bisections per edge the
                // largest error across 576 cases was 0.0000096 Hz. Allow
                // 0.00002 Hz for truncation, bisection and platform rounding.
                assert!(
                    (width - expected).abs() <= 0.00002,
                    "bell at {rate} Hz, center {center} Hz, {gain} dB: width {width} Hz, expected {expected} Hz"
                );
            }
        }
    }
}

#[test]
fn smoothing_with_a_fixed_observation() {
    for rate in RATES {
        let mut t = Tracker::new(rate, 1).unwrap();
        t.energy.fill(1.);
        for (i, x) in t.window[0].iter_mut().enumerate() {
            let phase = TAU * i as f64 / t.rate;
            *x = (420. * phase).sin() + (2200. * phase).sin();
        }
        let initial = t.center;
        t.measure();
        let target = t.center;
        assert!(t.confidence.iter().all(|&c| c > 0.));
        t.center = initial;
        for remaining in [0.6, 0.36, 0.216, 0.1296, 0.07776] {
            t.measure();
            for ((x, start), end) in t.center.into_iter().zip(initial).zip(target) {
                assert!((start - end).abs() > 100.);
                assert!(((x - end) / (start - end) - remaining).abs() < 1e-10);
            }
        }
    }
}

#[test]
fn varying_filters() {
    for rate in RATES {
        let mut s = Signal::new(rate, 2).unwrap();
        let mut moved = [false; 2];
        let mut phase = 0.;
        for i in 0..rate {
            let sign = if (i * 20 / rate) % 2 == 0 { 1. } else { -1. };
            let p = [3. * sign, -3. * sign, 6. * sign, 0., 0.];
            let t = i as f64 / rate as f64;
            phase += TAU * (20. + t * (rate as f64 / 2. - 20.)) / rate as f64;
            let sample = if t < 0.5 {
                (TAU * 600. * t).sin() * 0.5 + (TAU * 1800. * t).sin() * 0.5
            } else {
                phase.sin()
            };
            let y = s.frame([sample, 0.], p).unwrap();
            assert!(y[0].is_finite());
            assert_eq!(y[1], 0.);
            for (flag, shift) in moved.iter_mut().zip(s.applied) {
                *flag |= shift.abs() > 1.;
            }
            if i % 8 == 0 {
                assert!(s.coeff.iter().all(|&section| pole_radius(section) < 1.));
            }
        }
        assert_eq!(moved, [true, true]);
    }
}

#[test]
fn approaching_formants_preserve_a_common_shift_ratio() {
    let close = [900., 999.];
    assert_eq!(destinations(close, [3., -2.]), (close, [0.; 2]));
    let source = [850., 1050.];
    for requested in [[3., -3.], [2., -1.], [0., -3.]] {
        let (centers, applied) = destinations(source, requested);
        // Search the whole 1/256 grid, independently of the bisection.
        let expected = (0..=256)
            .rev()
            .find_map(|k| {
                let ratio = f64::from(k) / 256.;
                let hz = |i: usize| source[i] * 2_f64.powf(requested[i] * ratio / 12.);
                (hz(1) - hz(0) >= 100.).then_some(ratio)
            })
            .unwrap();
        assert!(expected > 0. && expected < 1.);
        assert_eq!(applied, requested.map(|s| s * expected));
        assert!(centers[1] - centers[0] >= 100.);
        for j in 0..2 {
            let measured = 12. * (centers[j] / source[j]).log2();
            assert!((measured - applied[j]).abs() < 1e-12);
        }
    }
}

fn set_tone(t: &mut Tracker, hz: f64, amplitude: f64) {
    t.energy.fill(amplitude * amplitude / 2.);
    for (i, x) in t.window[0].iter_mut().enumerate() {
        *x = amplitude * (TAU * hz * i as f64 / t.rate).sin();
    }
}

// Compare an actual change of spectrum with a linear blend of the two
// steady powers. Averaging dB or the detected centers gives a different step.
#[test]
fn correlation_step_precedes_log_power() {
    // Cumulative weights from the seven observations in the signal contract.
    let step = [
        0.0761404952,
        0.2073048425,
        0.3949571531,
        0.6050428469,
        0.7926951575,
        0.9238595048,
        1.,
    ];
    for rate in RATES {
        let mut t = Tracker::new(rate, 1).unwrap();
        set_tone(&mut t, 500., 1.);
        t.measure();
        let from = t.level;
        set_tone(&mut t, 700., 1.);
        let mut reference = Tracker::new(rate, 1).unwrap();
        set_tone(&mut reference, 700., 1.);
        reference.measure();
        let to = reference.level;
        let mut expected = from;
        for weight in step {
            t.measure();
            for i in [20, 24, 28] {
                let power =
                    (1. - weight) * 10f64.powf(from[i] / 10.) + weight * 10f64.powf(to[i] / 10.);
                expected[i] = 0.6 * expected[i] + 0.4 * (10. * power.log10());
                assert!(
                    (t.level[i] - expected[i]).abs() < 1e-8,
                    "{rate} Hz, bin {i}, weight {weight}: {} vs {}",
                    t.level[i],
                    expected[i]
                );
            }
        }
    }
}

#[test]
fn correlation_history_starts_fresh_after_gaps() {
    for rate in RATES {
        let check = |gap: fn(&mut Tracker), blend: f64| {
            let mut t = Tracker::new(rate, 1).unwrap();
            set_tone(&mut t, 500., 1.);
            t.measure();
            let previous = t.level[20];
            gap(&mut t);
            assert_eq!(t.confidence, [0.; 2]);
            set_tone(&mut t, 500., 0.5);
            t.measure();
            let expected = previous - blend * 20. * 2f64.log10();
            assert!((t.level[20] - expected).abs() < 1e-10, "{rate} Hz");
        };
        // A reset also clears the log-power smoother. Gaps preserve it.
        check(Tracker::clear, 1.);
        check(
            |t| {
                t.energy.fill(0.);
                t.measure();
            },
            0.4,
        );
        check(
            |t| {
                t.window[0].fill(0.);
                t.measure();
            },
            0.4,
        );
    }
}
