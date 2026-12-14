use live_formant::{bridge::*, engine::*, parameters::*};
use std::ptr;
fn cfg(rate: u32, ch: u32) -> LFConfig {
    LFConfig {
        rate,
        channels: ch,
        max_frames: 512,
        reserved: 0,
    }
}
fn render(
    rate: u32,
    parts: &[usize],
    bypass: bool,
    neutral: bool,
    change: Option<usize>,
) -> (Vec<f32>, Vec<f32>) {
    let mut e = Engine::new(cfg(rate, 2)).unwrap();
    let mut v = [2., -1., 1., -3., bypass as u8 as f64];
    if neutral {
        v = [0.; N]
    }
    e.reset(v);
    let mut x = Vec::new();
    let mut y = Vec::new();
    let mut i = 0;
    let mut calls = 0;
    while i < 40000 {
        let n = parts[calls % parts.len()].min(40000 - i);
        calls += 1;
        let sample = |k: usize| {
            let t = (i + k) as f64 * std::f64::consts::TAU / (rate as f64);
            let a = (0.13 * (120. * t).sin() + 0.2 * (600. * t).sin() + 0.12 * (1800. * t).sin())
                as f32
                + if change == Some(i + k) { 0.02 } else { 0. };
            [a, 0.]
        };
        x.extend((0..n).map(|k| sample(k)[0]));
        let mut ev = Vec::new();
        if !bypass && !neutral {
            for (time, j, target) in [(3000, 0, -2.), (5012, 4, 1.), (5051, 4, 0.), (9780, 1, 2.)] {
                if time >= i && time < i + n {
                    ev.push(LFEvent::step((time - i) as u32, j, target))
                }
            }
        }
        assert_eq!(
            e.render(n as u32, &ev, sample, |_, o| {
                assert_eq!(o[1], 0.);
                assert!(o[0].is_finite());
                y.push(o[0])
            }),
            0
        );
        i += n;
    }
    (x, y)
}
fn first_change(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter().zip(b).position(|(a, b)| (a - b).abs() > 1e-6)
}

#[test]
fn streaming() {
    for r in [44100, 48000, 88200, 96000] {
        for (b, neutral) in [(false, true), (true, false)] {
            let (x, y) = render(r, &[64], b, neutral, None);
            assert_eq!(x, y)
        }
        let (x, y) = render(r, &[64], false, false, None);
        let other = render(r, &[0, 23, 512, 7, 1, 64, 128], false, false, None).1;
        assert_eq!(y, other);
        assert_ne!(x, y);
        // Render each input perturbation independently, across and within blocks.
        for sample in [31231, 31232, 31271, 31272] {
            let changed = render(r, &[128], false, false, Some(sample)).1;
            assert_eq!(first_change(&y, &changed), Some(sample), "{r} Hz");
        }
    }
}

#[test]
fn gain_step_timing() {
    // Move the step from the last frame of one block to the first of the next.
    for rate in [44100, 48000, 88200, 96000] {
        for (event_block, offset, expected) in [(0, 63, 63), (1, 0, 64)] {
            let mut engine = Engine::new(cfg(rate, 1)).unwrap();
            engine.reset([0.; N]);
            let step = [LFEvent::step(offset, GAIN, -6.)];
            let mut output = Vec::new();
            for block in 0..2 {
                let events = if block == event_block { &step[..] } else { &[] };
                assert_eq!(
                    engine.render(64, events, |_| [0.25, 0.], |_, y| output.push(y[0])),
                    0
                );
            }
            assert_eq!(
                first_change(&[0.25; 128], &output),
                Some(expected),
                "{rate} Hz"
            );
        }
    }
}

#[test]
fn reset_and_tails() {
    for r in [44100, 48000, 88200, 96000] {
        let mut e = Engine::new(cfg(r, 2)).unwrap();
        e.reset([1., -1., 6., 0., 0.]);
        assert_eq!(e.frame([f32::NAN, 1.]), ([0., 0.], 8));
        e.frame([1., 1.]);
        for i in 1..=(32 * r).div_ceil(1000) + 20 {
            let (x, f) = e.frame([0.; 2]);
            assert_eq!(x[0], x[1]);
            assert_eq!(f, 0);
            if i >= (32 * r).div_ceil(1000) {
                assert_eq!(x, [0.; 2])
            }
        }
        assert_eq!(e.frame([f32::MAX; 2]).1, 16);
        assert_eq!(e.frame([0.2; 2]), ([0.; 2], 16));
        e.reset([0.; N]);
        assert_eq!(e.frame([0.2; 2]), ([0.2; 2], 0));
    }
}
#[test]
fn invalid_rates() {
    for r in [0, 32000, 192000] {
        assert!(Engine::new(cfg(r, 1)).is_none())
    }
}
#[test]
fn codec() {
    let values = [-2., 1., 3., -12., 1.];
    let a = encode(values);
    assert_eq!(decode(&a), Some(values));
    assert_eq!(decode(&a[0..67]), None);
    for i in 0..N {
        let mut b = a;
        b[12 + 12 * i..20 + 12 * i].copy_from_slice(&f64::NAN.to_le_bytes());
        assert_eq!(decode(&b), None)
    }
}

#[test]
fn state_limits_preserve_both_owners() {
    fn payload(count: u32) -> Vec<u8> {
        let mut data = b"LFST".to_vec();
        data.extend(count.to_le_bytes());
        for i in 0..count {
            let id = if i == 0 { 100 } else { 1000 + i };
            data.extend(id.to_le_bytes());
            data.extend(1.25f64.to_le_bytes());
        }
        data
    }

    // SAFETY: the audio and control owners are serialized. Each length matches
    // the allocation including when the header deliberately lies about count.
    unsafe {
        let (mut a, mut c) = (ptr::null_mut(), ptr::null_mut());
        assert_eq!(lf_create(&cfg(48000, 1), &mut a, &mut c), 0);
        assert_eq!(lf_start(a), 0);
        let before = [-1., 2., 3., -4., 1.];
        let check = |data: &[u8], result, expected| {
            assert_eq!(lf_values(c, before.as_ptr()), 0);
            let mut values = [0.; N];
            assert_eq!(lf_audio_values(a, values.as_mut_ptr()), 0);
            assert_eq!(values, before);
            let n = data.len() as u32;
            assert_eq!(lf_load(c, data.as_ptr(), n), result);
            assert_eq!(lf_decode(data.as_ptr(), n, values.as_mut_ptr()), result);
            assert_eq!(values, expected);
            values.fill(f64::NAN);
            assert_eq!(lf_read(c, values.as_mut_ptr(), ptr::null_mut()), 0);
            assert_eq!(values, expected);
            values.fill(f64::NAN);
            assert_eq!(lf_audio_values(a, values.as_mut_ptr()), 0);
            assert_eq!(values, expected);
        };
        check(&payload(0), 0, [0.; N]);
        for n in [255, 256] {
            check(&payload(n), 0, [1.25, 0., 0., 0., 0.]);
        }
        let mut unknown = payload(256);
        unknown[8..12].copy_from_slice(&1000u32.to_le_bytes());
        check(&unknown, 0, [0.; N]);
        unknown[8..12].copy_from_slice(&1001u32.to_le_bytes());
        check(&unknown, -3, before);
        let mut bad = payload(256);
        bad.push(0);
        check(&bad, -3, before);
        check(&bad[..MAX_STATE - 1], -3, before);
        check(&payload(257), -3, before);
        check(b"LFST\xff\xff\xff\xff", -3, before);
        for (id, value) in [(100u32, 2.), (103, 7.), (104, 0.5), (999, f64::INFINITY)] {
            let mut data = payload(2);
            data[20..24].copy_from_slice(&id.to_le_bytes());
            data[24..].copy_from_slice(&value.to_le_bytes());
            check(&data, -3, before);
        }
        assert_eq!(lf_stop(a), 0);
        assert_eq!(lf_destroy(a, c), 0);
    }
}

#[test]
fn events() {
    let mut e = Engine::new(cfg(48000, 1)).unwrap();
    let op = LFEvent {
        offset: 0,
        id: 103,
        kind: 1,
        duration: 4,
        start: 0.,
        target: 4.,
    };
    let one = |e: &mut Engine, events: &[LFEvent]| e.render(1, events, |_| [1., 0.], |_, _| {});
    assert_eq!(one(&mut e, &[op]), 0);
    for i in 1..=4 {
        one(&mut e, &[]);
        assert_eq!(e.values[GAIN], i as f64)
    }
    assert_eq!(one(&mut e, &[LFEvent { offset: 1, ..op }]), -1);
    let ev = [LFEvent::step(0, 0, 1.), LFEvent::step(0, 0, 2.)];
    assert_eq!(
        e.render(0, &ev, |_| unreachable!(), |_, _| unreachable!()),
        0
    );
    assert_eq!(e.values[0], 2.);
}
#[test]
fn bridge_validation() {
    // SAFETY: all storage is caller owned for the full call. The invalid ranges
    // deliberately overlap inside allocated memory, never outside it.
    unsafe {
        let (mut a, mut c) = (ptr::null_mut(), ptr::null_mut());
        assert_eq!(lf_create(&cfg(48000, 1), &mut a, &mut c), 0);
        let mut v = [0.25f32; 6];
        let plane = v.as_mut_ptr();
        let mut report = LFDisplay::default();
        let mut block = LFBlock {
            frames: 4,
            silent_in: 0,
            count: 0,
            reserved: 0,
            input: [plane, ptr::null()],
            output: [plane, ptr::null_mut()],
            events: ptr::null(),
        };
        assert_eq!(lf_process(a, &block, &mut report), -2);
        assert_eq!(lf_start(a), 0);
        assert_eq!(lf_process(a, &block, &mut report), 0);
        assert_eq!(report.sequence, 1);
        block.output[0] = plane.add(1);
        assert_eq!(lf_process(a, &block, &mut report), -1);
        assert_eq!(v, [0.25; 6]);
        v = [0.1, 0.2, 0.3, 0.4, -1., 0.25];
        let plane = v.as_mut_ptr();
        block.input[0] = plane;
        block.output[0] = plane.add(1);
        assert_eq!(lf_process_host(a, &block, &mut report), 0);
        assert_eq!(v, [0.1, 0.1, 0.2, 0.3, 0.4, 0.25]);
        v[0] = 0.25;
        block.output[0] = v.as_mut_ptr().add(1);
        block.input[0] = ptr::null();
        block.silent_in = 1;
        assert_eq!(lf_process(a, &block, &mut report), 0);
        assert_eq!(v, [0.25, 0., 0., 0., 0., 0.25]);
        let settings = [1., -1., 0., -4., 0.];
        let buf = encode(settings);
        assert_eq!(lf_load(c, buf.as_ptr(), 68), 0);
        assert_eq!(lf_load(c, buf.as_ptr(), 67), -3);
        let mut actual = [0.; N];
        assert_eq!(lf_read(c, actual.as_mut_ptr(), ptr::null_mut()), 0);
        assert_eq!(actual, settings);
        let mut small = [7u8; 64];
        let mut size = 0;
        assert_eq!(lf_save(c, small.as_mut_ptr(), 64, &mut size), -4);
        assert_eq!(small, [7; 64]);
        assert_eq!(size, 68);
        assert_eq!(lf_stop(a), 0);
        assert_eq!(lf_destroy(a, c), 0)
    }
}
