use live_formant::{bridge::*, engine::*, parameters::*};
use std::{ffi::c_void, ptr, sync::mpsc::sync_channel, thread};

struct Audio(*mut c_void);
// SAFETY: exactly one thread owns this token. Return it on join before disposal.
unsafe impl Send for Audio {}

fn start() -> (Audio, *mut c_void) {
    let (mut a, mut c) = (ptr::null_mut(), ptr::null_mut());
    let config = LFConfig {
        rate: 48000,
        channels: 1,
        max_frames: 64,
        reserved: 0,
    };
    // SAFETY: separate writable slots and a fully initialized configuration.
    unsafe {
        assert_eq!(lf_create(&config, &mut a, &mut c), 0);
        assert_eq!(lf_start(a), 0);
    }
    (Audio(a), c)
}

impl Audio {
    fn render(&mut self, sample: f32) -> LFDisplay {
        let mut output = 0.;
        let block = LFBlock {
            frames: 1,
            silent_in: 0,
            count: 0,
            reserved: 0,
            input: [&sample, ptr::null()],
            output: [&mut output, ptr::null_mut()],
            events: ptr::null(),
        };
        let mut report = LFDisplay::default();
        // SAFETY: exclusive audio access, disjoint one-frame planes and report.
        unsafe {
            assert_eq!(
                lf_process(self.0, &block, &mut report),
                i32::from(sample.is_nan())
            )
        };
        assert!(output.is_finite());
        report
    }

    fn values(&mut self) -> Values {
        let mut v = [0.; N];
        // SAFETY: exclusive audio access with a full destination.
        unsafe { assert_eq!(lf_audio_values(self.0, v.as_mut_ptr()), 0) };
        v
    }

    unsafe fn finish(self, c: *mut c_void) {
        // SAFETY: caller returns both original endpoints after all reads.
        unsafe {
            assert_eq!(lf_stop(self.0), 0);
            assert_eq!(lf_destroy(self.0, c), 0);
        }
    }
}

fn preset(i: u32) -> Values {
    let x = f64::from(i) / 4096.;
    [x, -x, 2. * x, -2. * x, f64::from(i % 2)]
}

#[test]
fn concurrent_recalls_and_independent_instances() {
    let rounds = if cfg!(miri) { 5 } else { 2048 };
    let (audio, c) = start();
    let (other, c2) = start();
    let (send, begin) = sync_channel::<()>(0);
    let (done, wait) = sync_channel::<()>(0);
    let worker = thread::spawn(move || {
        let mut a = audio;
        let mut prev = 0;
        for batch in 1..=3 {
            begin.recv().unwrap();
            for _ in 0..rounds {
                a.render(0.125);
                let values = a.values();
                let i = (values[0] * 4096.) as u32;
                assert!((prev..=batch * rounds).contains(&i));
                assert_eq!(values, preset(i));
                prev = i;
            }
            done.send(()).unwrap();
        }
        a
    });
    let mut last = 0;
    // SAFETY: only this thread uses control. The second pair is entirely local.
    unsafe {
        let mut second = Some((other, c2));
        for batch in 0..3 {
            send.send(()).unwrap();
            for i in batch * rounds + 1..=(batch + 1) * rounds {
                let expected = preset(i);
                assert_eq!(lf_values(c, expected.as_ptr()), 0);
                let mut actual = [0.; N];
                let mut d = LFDisplay::default();
                assert_eq!(lf_read(c, actual.as_mut_ptr(), &mut d), 0);
                assert_eq!(actual, expected);
                assert!(d.sequence >= last);
                if d.sequence > 0 {
                    assert_eq!((d.rate, d.frames), (48000, 1));
                }
                last = d.sequence;
            }
            wait.recv().unwrap();
            if let Some((mut other, token)) = second.take() {
                assert_eq!(other.render(0.5).peak, 0.5);
                assert_eq!(other.values(), [0.; N]);
                other.finish(token);
            }
        }
        let mut audio = worker.join().unwrap();
        assert_eq!(audio.values(), preset(3 * rounds));
        assert_eq!(audio.render(0.125).sequence, u64::from(3 * rounds + 1));
        audio.finish(c);
    }
}

#[test]
fn delayed_reader_keeps_first_record_then_receives_transients() {
    let (mut audio, c) = start();
    let read = || {
        let mut d = LFDisplay::default();
        // SAFETY: the only consumer reads a complete record before disposal.
        unsafe { assert_eq!(lf_read(c, ptr::null_mut(), &mut d), 0) };
        d
    };
    audio.render(0.25);
    audio.render(1.25);
    audio.render(f32::NAN);
    let d = read();
    assert_eq!((d.sequence, d.peak, d.flags & 72), (1, 0.25, 0));
    audio.render(0.125);
    let d = read();
    assert_eq!((d.sequence, d.peak, d.flags & 72), (4, 1.25, 72));
    audio.render(0.25);
    // SAFETY: reset with an unread record and return the joined pair.
    unsafe {
        assert_eq!(lf_reset(audio.0), 0);
        assert_eq!(read().sequence, 0);
        audio.render(0.5);
        let d = read();
        assert_eq!((d.peak, d.flags & 72), (0.5, 0));
        audio.finish(c);
    }
}
