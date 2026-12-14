//! Invalid calls at the C boundary must not consume handles or partial data.
use live_formant::{bridge::*, engine::*, parameters::*};
use std::ptr::{null, null_mut};

const STEREO: LFConfig = LFConfig {
    rate: 48000,
    max_frames: 64,
    channels: 2,
    reserved: 0,
};

#[test]
fn lifetime_and_pairing() {
    // SAFETY: each live token has a distinct output slot. Nulls test the
    // documented argument checks. No token is used after a successful destroy.
    unsafe {
        let (mut a, mut c) = (null_mut(), null_mut());
        let (mut other, mut control) = (null_mut(), null_mut());
        assert_eq!(lf_create(null(), &mut a, &mut c), -1);
        let invalid = LFConfig {
            channels: 3,
            ..STEREO
        };
        assert_eq!(lf_create(&invalid, &mut a, &mut c), -1);
        assert!(a.is_null() && c.is_null());
        assert_eq!(lf_start(a), -1);
        assert_eq!(lf_read(c, null_mut(), null_mut()), -1);
        assert_eq!(lf_destroy(a, c), -1);

        assert_eq!(lf_create(&STEREO, &mut a, &mut c), 0);
        assert_eq!(lf_create(&STEREO, &mut other, &mut control), 0);
        assert_eq!(lf_destroy(a, control), -1);
        assert_eq!(lf_stop(a), -2);
        assert_eq!(lf_start(a), 0);
        assert_eq!(lf_start(a), -2);
        assert_eq!(lf_destroy(a, c), -2);
        assert_eq!(lf_reset(a), 0);
        assert_eq!(lf_stop(a), 0);
        assert_eq!(lf_destroy(a, c), 0);
        assert_eq!(lf_destroy(other, control), 0);
    }
}

#[test]
fn rejected_presets_leave_values_and_destination_intact() {
    let settings = [1., -1., 2., -4., 1.];
    let mut invalid = settings;
    invalid[BYPASS] = 0.5;
    let mut payload = [0xa5; STATE_SIZE];
    let capacity = payload.len() as u32;
    let mut actual = [0.; N];
    // SAFETY: each non-null output spans the declared capacity. The one
    // misaligned address stays within the array and is never dereferenced.
    unsafe {
        let (mut a, mut c) = (null_mut(), null_mut());
        assert_eq!(lf_create(&STEREO, &mut a, &mut c), 0);
        let mut p = REGISTRY[0];
        assert_eq!(lf_parameter(N as u32, &mut p), -1);
        assert_eq!(p.id, 100);
        assert_eq!(lf_parameter(0, null_mut()), -1);
        assert_eq!(lf_values(c, settings.as_ptr()), 0);
        assert_eq!(lf_values(c, null()), -1);
        assert_eq!(lf_values(c, invalid.as_ptr()), -1);
        assert_eq!(lf_load(c, null(), 0), -1);
        assert_eq!(lf_load(c, payload.as_ptr(), capacity), -3);
        assert_eq!(lf_decode(null(), 0, actual.as_mut_ptr()), -1);
        assert_eq!(actual, [0.; N]);
        assert_eq!(lf_audio_values(a, null_mut()), -1);
        let mut storage = [0_u64; N + 1];
        let unaligned = storage.as_mut_ptr().byte_add(1).cast();
        assert_eq!(lf_read(c, unaligned, null_mut()), -1);
        assert_eq!(storage, [0; N + 1]);

        let mut size = 0;
        let dst = payload.as_mut_ptr();
        assert_eq!(lf_save(c, null_mut(), 0, &mut size), 0);
        assert_eq!(size, capacity);
        assert_eq!(lf_save(c, null_mut(), capacity, &mut size), -1);
        assert_eq!(lf_save(c, dst, capacity, null_mut()), -1);
        assert_eq!(lf_encode(null(), dst, capacity), -1);
        assert_eq!(lf_encode(settings.as_ptr(), dst, capacity - 1), -4);
        assert_eq!(lf_encode(invalid.as_ptr(), dst, capacity), -1);
        assert_eq!(payload, [0xa5; STATE_SIZE]);
        size = 0;
        assert_eq!(lf_save(c, payload.as_mut_ptr(), capacity, &mut size), 0);
        assert_eq!(size, capacity);
        assert_eq!(payload, encode(settings));
        assert_eq!(lf_decode(payload.as_ptr(), size, actual.as_mut_ptr()), 0);
        assert_eq!(actual, settings);
        assert_eq!(lf_destroy(a, c), 0);
    }
}

#[test]
fn invalid_blocks_do_not_advance_or_publish() {
    let left = [0.25; 4];
    let right = [-0.5; 4];
    let mut output = [[1.; 4]; 2];
    let [l, r] = output.each_mut().map(|p| p.as_mut_ptr());
    let block = LFBlock {
        frames: 4,
        silent_in: 0,
        count: 0,
        reserved: 0,
        input: [left.as_ptr(), right.as_ptr()],
        output: [l, r],
        events: null(),
    };
    let mut report = LFDisplay::default();
    let dst = &raw mut report;
    // SAFETY: all non-null ranges have sufficient storage. Overlapping
    // arguments use raw pointers to the same allocation, never aliased references.
    unsafe {
        let (mut a, mut c) = (null_mut(), null_mut());
        assert_eq!(lf_create(&STEREO, &mut a, &mut c), 0);
        assert_eq!(lf_start(a), 0);
        assert_eq!(lf_process(a, null(), dst), -1);
        for bad in [
            LFBlock {
                reserved: 1,
                ..block
            },
            LFBlock {
                silent_in: 4,
                ..block
            },
            LFBlock {
                output: [l, l],
                ..block
            },
            LFBlock {
                output: [dst.cast(), r],
                ..block
            },
            LFBlock { count: 1, ..block },
            LFBlock {
                count: 1,
                events: dst.cast(),
                ..block
            },
        ] {
            assert_eq!(lf_process_host(a, &bad, dst), -1);
        }
        // A valid first point must not be applied before rejecting the second.
        let first = LFEvent::step(0, GAIN, -6.);
        for last in [
            LFEvent { id: 99, ..first },
            LFEvent { kind: 2, ..first },
            LFEvent { offset: 4, ..first },
        ] {
            let events = [first, last];
            let bad = LFBlock {
                count: 2,
                events: events.as_ptr(),
                ..block
            };
            assert_eq!(lf_process(a, &bad, dst), -1);
        }
        assert_eq!(report.sequence, 0);
        assert_eq!(output, [[1.; 4]; 2]);
        let mut published = LFDisplay::default();
        assert_eq!(lf_read(c, null_mut(), &mut published), 0);
        assert_eq!(published.sequence, 0);
        assert_eq!(lf_process(a, &block, dst), 0);
        assert_eq!(report.sequence, 1);
        assert_eq!(output, [left, right]);
        assert_eq!(lf_stop(a), 0);
        assert_eq!(lf_destroy(a, c), 0);
    }
}
