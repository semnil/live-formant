use live_formant::{bridge::*, engine::*};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    ptr::{null, null_mut},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
struct Count;
thread_local! {static MONITOR: Cell<bool>=const{Cell::new(false)};}
static HEAP: AtomicUsize = AtomicUsize::new(0);
fn record() {
    if MONITOR.try_with(Cell::get) == Ok(true) {
        HEAP.fetch_add(1, Relaxed);
    }
}
// SAFETY: pass the caller's unmodified layout and pointer to System.
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        record();
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static ALLOC: Count = Count;
#[test]
fn allocation_free_render_and_stale_display() {
    let cfg = LFConfig {
        channels: 2,
        rate: 48000,
        max_frames: 64,
        reserved: 0,
    };
    let (mut a, mut c) = (null_mut(), null_mut());
    let mut l = [0.1f32; 64];
    let mut r = [0.0f32; 64];
    let events = [LFEvent::step(0, 0, 2.), LFEvent::step(9, 2, 6.)];
    let in_place = |l: &mut [f32; 64], r: &mut [f32; 64]| {
        let output = [l.as_mut_ptr(), r.as_mut_ptr()];
        LFBlock {
            frames: 64,
            count: 2,
            events: events.as_ptr(),
            reserved: 0,
            silent_in: 0,
            input: output.map(|p| p.cast_const()),
            output,
        }
    };
    let mut d = LFDisplay::default();
    // SAFETY: matched handles, exact in-place buffers and no overlapping calls.
    unsafe {
        assert_eq!(lf_create(&cfg, &mut a, &mut c), 0);
        assert_eq!(lf_start(a), 0);
        MONITOR.set(true);
        drop(std::hint::black_box(Box::new(1_u64)));
        MONITOR.set(false);
        assert!(HEAP.swap(0, Relaxed) >= 2);
        MONITOR.set(true);
        for i in 0..if cfg!(miri) { 2 } else { 1024 } {
            for (j, x) in l.iter_mut().enumerate() {
                *x = (((i * 64 + j) as f32 * 0.125).sin()) * 0.2;
            }
            assert_eq!(lf_process(a, &in_place(&mut l, &mut r), &mut d), 0);
            assert!(r.iter().all(|&x| x == 0.));
        }
        let mut crossed = in_place(&mut l, &mut r);
        crossed.output.swap(0, 1);
        assert_eq!(lf_process_host(a, &crossed, &mut d), 0);
        assert_eq!(lf_reset(a), 0);
        MONITOR.set(false);
        assert_eq!(HEAP.load(Relaxed), 0);
        assert_eq!(lf_read(c, null_mut(), &mut d), 0);
        assert_eq!(d.sequence, 0);
        assert_eq!(lf_process(a, &in_place(&mut l, &mut r), &mut d), 0);
        assert_eq!(lf_read(c, null_mut(), &mut d), 0);
        assert_eq!(d.sequence, 1);
        assert_eq!(lf_stop(a), 0);
        assert_eq!(lf_destroy(a, c), 0);
    }
}
#[test]
fn last_recall_wins_over_old_feedback() {
    let cfg = LFConfig {
        channels: 1,
        rate: 48000,
        max_frames: 1,
        reserved: 0,
    };
    let (mut a, mut c) = (null_mut(), null_mut());
    let mut v = [0.; 5];
    let mut b = LFBlock {
        frames: 0,
        count: 0,
        events: null(),
        reserved: 0,
        silent_in: 0,
        input: [null(); 2],
        output: [null_mut(); 2],
    };
    let mut d = LFDisplay::default();
    // SAFETY: empty calls never borrow planes. Both handles outlive the test.
    unsafe {
        assert_eq!(lf_create(&cfg, &mut a, &mut c), 0);
        assert_eq!(lf_start(a), 0);
        assert_eq!(lf_process(a, &b, &mut d), 0);
        for i in 0..100 {
            let snapshot = [(i % 3) as f64, 0., -1., -3., 0.];
            assert_eq!(lf_values(c, snapshot.as_ptr()), 0);
        }
        assert_eq!(lf_read(c, v.as_mut_ptr(), null_mut()), 0);
        assert_eq!(v, [0., 0., -1., -3., 0.]);
        let e = LFEvent::step(0, 0, -2.);
        b.events = &e;
        b.count = 1;
        assert_eq!(lf_process(a, &b, &mut d), 0);
        assert_eq!(lf_read(c, v.as_mut_ptr(), null_mut()), 0);
        assert_eq!(v, [-2., 0., -1., -3., 0.]);
        assert_eq!(lf_stop(a), 0);
        assert_eq!(lf_destroy(a, c), 0);
    }
}
