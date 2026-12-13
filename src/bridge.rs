//! Host memory is valid only for a call. Callers must keep handles live, never
//! overlap two audio calls or two control calls, and join both before destroy.
#![allow(clippy::missing_safety_doc)]
use crate::{engine::*, parameters::*};
use std::{
    cell::UnsafeCell,
    ffi::c_void,
    mem::{align_of, size_of},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicUsize,
            Ordering::{AcqRel, Acquire, Release},
        },
    },
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LFBlock {
    pub frames: u32,
    pub silent_in: u32,
    pub count: u32,
    pub reserved: u32,
    pub input: [*const f32; 2],
    pub output: [*mut f32; 2],
    pub events: *const LFEvent,
}
#[derive(Clone, Copy, Default)]
struct Snapshot {
    generation: u64,
    values: Values,
}
struct Slots {
    data: [UnsafeCell<Snapshot>; 3],
    middle: AtomicUsize,
}
// One owner per endpoint, one shared index. The high bit marks unread data.
// Each swap transfers a disjoint slot with both acquire and release ordering.
unsafe impl Sync for Slots {}
impl Slots {
    fn new() -> Self {
        Self {
            data: Default::default(),
            middle: AtomicUsize::new(1),
        }
    }
    fn put(&self, writer: &mut usize, val: Snapshot) {
        // SAFETY: only this producer owns the write index.
        unsafe { *self.data[*writer].get() = val }
        *writer = self.middle.swap(*writer | 4, AcqRel) & 3;
    }
    fn take(&self, reader: &mut usize) -> Option<Snapshot> {
        if self.middle.load(Acquire) & 4 == 0 {
            return None;
        }
        *reader = self.middle.swap(*reader, AcqRel) & 3;
        // SAFETY: the consumer owns this slot until its next exchange.
        Some(unsafe { *self.data[*reader].get() })
    }
}
struct Shared {
    recall: Slots,
    feedback: Slots,
    poisoned: AtomicBool,
    epoch: AtomicUsize,
    published: AtomicUsize,
    ready: AtomicBool,
    display: UnsafeCell<LFDisplay>,
}
// A full slot belongs exclusively to the control reader. An empty slot belongs
// exclusively to the audio writer. Other shared fields are atomic or SPSC.
unsafe impl Sync for Shared {}
struct Audio {
    engine: Engine,
    scratch: Vec<f32>,
    active: bool,
    shared: Arc<Shared>,
    generation: u64,
    feed: usize,
    read: usize,
    peak: f64,
    warnings: u32,
}
struct Control {
    state: Snapshot,
    last: LFDisplay,
    last_epoch: usize,
    shared: Arc<Shared>,
    write: usize,
    read: usize,
}
impl Control {
    fn pull(&mut self) {
        if let Some(s) = self.shared.feedback.take(&mut self.read)
            && s.generation == self.state.generation
        {
            self.state = s
        }
    }
    fn recall(&mut self, v: Values) {
        self.state.generation = self.state.generation.wrapping_add(1);
        self.state.values = v;
        self.shared.recall.put(&mut self.write, self.state)
    }
}
impl Audio {
    fn adopt(&mut self, restart: bool) {
        if let Some(s) = self.shared.recall.take(&mut self.read) {
            self.generation = s.generation;
            if restart {
                self.engine.reset(s.values)
            } else {
                self.engine.recall(s.values)
            }
        } else if restart {
            self.engine.reset(self.engine.values)
        }
        if restart {
            self.shared.epoch.fetch_add(1, Release);
            self.warnings = 0;
            self.peak = 0.
        }
    }
    fn publish(&mut self, frames: u32) {
        self.shared.feedback.put(
            &mut self.feed,
            Snapshot {
                generation: self.generation,
                values: self.engine.values,
            },
        );
        if frames == 0 {
            return;
        }
        let mut d = self.engine.display;
        self.peak = self.peak.max(d.peak);
        self.warnings |= d.flags & (8 | 64);
        if !self.shared.ready.load(Acquire) {
            d.peak = self.peak;
            d.flags |= self.warnings;
            // SAFETY: the single producer saw the previous read complete.
            unsafe { *self.shared.display.get() = d }
            self.shared
                .published
                .store(self.shared.epoch.load(Acquire), Release);
            self.shared.ready.store(true, Release);
            self.peak = 0.;
            self.warnings = 0
        }
    }
}
fn valid<T>(p: *const T) -> bool {
    !p.is_null() && p.is_aligned()
}
fn span<T>(p: *const T, n: usize) -> Option<(usize, usize)> {
    let bytes = n.checked_mul(size_of::<T>())?;
    if !valid(p) || bytes > isize::MAX as usize {
        return None;
    }
    Some((p.addr(), p.addr().checked_add(bytes)?))
}
fn overlaps(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}
fn audio_call(handle: *mut c_void, op: impl FnOnce(&mut Audio) -> i32) -> i32 {
    let h = handle.cast::<Audio>();
    if !valid(h) {
        return -1;
    }
    // SAFETY: host serializes calls using this live audio token.
    let a = unsafe { &mut *h };
    if a.shared.poisoned.load(Acquire) {
        return -6;
    }
    catch_unwind(AssertUnwindSafe(|| op(a))).unwrap_or_else(|_| {
        a.shared.poisoned.store(true, Release);
        -6
    })
}
fn control_call(handle: *mut c_void, op: impl FnOnce(&mut Control) -> i32) -> i32 {
    let h = handle.cast::<Control>();
    if !valid(h) {
        return -1;
    }
    // SAFETY: host serializes calls using the separate control token.
    let c = unsafe { &mut *h };
    if c.shared.poisoned.load(Acquire) {
        return -6;
    }
    catch_unwind(AssertUnwindSafe(|| op(c))).unwrap_or_else(|_| {
        c.shared.poisoned.store(true, Release);
        -6
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_create(
    config: *const LFConfig,
    audio: *mut *mut c_void,
    control: *mut *mut c_void,
) -> i32 {
    if !valid(config) || !valid(audio) || !valid(control) || audio == control {
        return -1;
    }
    // SAFETY: caller supplies disjoint output slots and a readable config.
    let cfg = unsafe { *config };
    unsafe {
        audio.write(ptr::null_mut());
        control.write(ptr::null_mut())
    };
    if !cfg.valid() {
        return -1;
    }
    catch_unwind(|| {
        let Some(engine) = Engine::new(cfg) else {
            return -5;
        };
        let shared = Arc::new(Shared {
            recall: Slots::new(),
            feedback: Slots::new(),
            poisoned: AtomicBool::new(false),
            epoch: AtomicUsize::new(0),
            published: AtomicUsize::new(0),
            ready: AtomicBool::new(false),
            display: UnsafeCell::new(LFDisplay::default()),
        });
        let mut scratch = Vec::new();
        if scratch
            .try_reserve_exact(cfg.channels as usize * cfg.max_frames as usize)
            .is_err()
        {
            return -5;
        }
        let a = Box::new(Audio {
            engine,
            scratch,
            active: false,
            shared: shared.clone(),
            generation: 0,
            feed: 0,
            read: 2,
            peak: 0.,
            warnings: 0,
        });
        let c = Box::new(Control {
            state: Snapshot::default(),
            last: LFDisplay::default(),
            last_epoch: 0,
            shared,
            write: 0,
            read: 2,
        });
        // SAFETY: both tokens are fully constructed and now owned by the caller.
        unsafe {
            audio.write(Box::into_raw(a).cast());
            control.write(Box::into_raw(c).cast())
        }
        0
    })
    .unwrap_or(-5)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_start(audio: *mut c_void) -> i32 {
    audio_call(audio, |a| {
        if a.active {
            return -2;
        }
        a.adopt(true);
        a.active = true;
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_stop(audio: *mut c_void) -> i32 {
    audio_call(audio, |a| {
        if !a.active {
            return -2;
        }
        a.active = false;
        a.adopt(true);
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_reset(audio: *mut c_void) -> i32 {
    audio_call(audio, |a| {
        a.adopt(true);
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_destroy(audio: *mut c_void, control: *mut c_void) -> i32 {
    crate::boundary(-6, || {
        let a = audio.cast::<Audio>();
        let c = control.cast::<Control>();
        if !valid(a) || !valid(c) || audio == control {
            return -1;
        }
        // SAFETY: callers provide the pair from create and all callbacks have ended.
        unsafe {
            if !Arc::ptr_eq(&(*a).shared, &(*c).shared) {
                return -1;
            }
            let shared = &(*a).shared;
            if (*a).active && !shared.poisoned.load(Acquire) {
                return -2;
            }
            drop(Box::from_raw(a));
            drop(Box::from_raw(c));
        }
        0
    })
}

// Return the mask of input planes that must be copied before any output store.
// Read-only inputs may alias each other. No slice is formed over host samples.
pub(crate) fn plane_copies(b: &LFBlock, ch: usize) -> Option<u32> {
    let n = b.frames as usize;
    let mut copies = 0;
    if n != 0 {
        for j in 0..ch {
            let o = span(b.output[j], n)?;
            if j == 1 && overlaps(span(b.output[0], n)?, o) {
                return None;
            }
            for i in 0..ch {
                if b.silent_in & (1 << i) == 0 {
                    let v = span(b.input[i], n)?;
                    if overlaps(v, o) && (i != j || v != o) {
                        copies |= 1 << i;
                    }
                }
            }
        }
    }
    Some(copies)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_process_host(
    audio: *mut c_void,
    block: *const LFBlock,
    report: *mut LFDisplay,
) -> i32 {
    // SAFETY: same call contract as lf_process with adapter input staging.
    unsafe { process_block(audio, block, report, InputMode::Host) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_process(
    audio: *mut c_void,
    block: *const LFBlock,
    report: *mut LFDisplay,
) -> i32 {
    // SAFETY: the direct engine entry rejects overlaps that require staging.
    unsafe { process_block(audio, block, report, InputMode::Strict) }
}

enum InputMode {
    Strict,
    Host,
    #[cfg(any(test, feature = "clap"))]
    Prepared,
}

// CLAP commits its recall before consuming the bounded GUI queue. A recall
// published during delivery belongs to the following block.
#[cfg(any(test, feature = "clap"))]
pub(crate) fn begin_clap_block(audio: *mut c_void) -> bool {
    audio_call(audio, |a| {
        if !a.active {
            return -2;
        }
        a.adopt(false);
        0
    }) == 0
}
#[cfg(any(test, feature = "clap"))]
pub(crate) unsafe fn render_clap_block(
    audio: *mut c_void,
    b: &LFBlock,
    report: &mut LFDisplay,
) -> i32 {
    // SAFETY: the adapter owns the live token and validated this block's planes.
    unsafe { process_block(audio, b, report, InputMode::Prepared) }
}

unsafe fn process_block(
    audio: *mut c_void,
    block: *const LFBlock,
    report: *mut LFDisplay,
    mode: InputMode,
) -> i32 {
    if !valid(block) || !valid(report) {
        return -1;
    }
    // SAFETY: the caller guarantees a readable block and writable report.
    let mut b = unsafe { *block };
    audio_call(audio, |a| {
        if !a.active {
            return -2;
        }
        let cfg = a.engine.config;
        let n = b.frames as usize;
        let ch = cfg.channels as usize;
        if b.frames > cfg.max_frames
            || b.count as usize > n.max(1) * N
            || b.silent_in >> ch != 0
            || b.reserved != 0
        {
            return -1;
        }
        let Some(copies) = plane_copies(&b, ch) else {
            return -1;
        };
        if copies != 0 && matches!(mode, InputMode::Strict) {
            return -1;
        }
        let Some(r) = span(report, 1) else { return -1 };
        let event_range = if b.count == 0 {
            (0, 0)
        } else {
            let Some(e) = span(b.events, b.count as usize) else {
                return -1;
            };
            if overlaps(e, r) {
                return -1;
            }
            e
        };
        if n != 0 {
            for j in 0..ch {
                let Some(o) = span(b.output[j], n) else {
                    return -1;
                };
                if overlaps(r, o)
                    || overlaps(event_range, o)
                    || (b.silent_in & (1 << j) == 0
                        && span(b.input[j], n).is_some_and(|v| overlaps(v, r)))
                {
                    return -1;
                }
            }
        }
        // SAFETY: extents, alignment and writable overlap were checked. The host
        // keeps the event slice stable for the call. Never borrow host audio as
        // two slices: raw loads finish before the corresponding in-place stores.
        let events = if b.count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(b.events, b.count as usize) }
        };
        if !a.engine.valid_events(b.frames, events) {
            return -1;
        }
        if copies != 0 {
            let scratch = a.scratch.as_mut_ptr();
            for i in 0..ch {
                if copies & (1 << i) != 0 {
                    // SAFETY: scratch capacity covers ch * n. Each copied plane
                    // is initialized before render and remains private to this call.
                    unsafe {
                        let dst = scratch.add(i * n);
                        dst.copy_from_nonoverlapping(b.input[i], n);
                        b.input[i] = dst;
                    }
                }
            }
        }
        if matches!(mode, InputMode::Strict | InputMode::Host) {
            a.adopt(false);
        }
        let result = a.engine.render(
            b.frames,
            events,
            |k| {
                std::array::from_fn(|i| {
                    if i < ch && b.silent_in & (1 << i) == 0 {
                        unsafe { b.input[i].add(k).read() }
                    } else {
                        0.
                    }
                })
            },
            |k, x| {
                for (i, &v) in x.iter().enumerate().take(ch) {
                    unsafe { b.output[i].add(k).write(v) }
                }
            },
        );
        a.publish(b.frames);
        // SAFETY: a distinct caller-owned result record.
        unsafe { report.write(a.engine.display) };
        result
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_read(
    control: *mut c_void,
    values: *mut f64,
    display: *mut LFDisplay,
) -> i32 {
    control_call(control, |c| {
        if !values.is_null() && !valid(values) || !display.is_null() && !valid(display) {
            return -1;
        }
        c.pull();
        if !display.is_null() && c.shared.ready.load(Acquire) {
            // SAFETY: the producer cannot reuse the published record until release.
            c.last = unsafe { *c.shared.display.get() };
            c.last_epoch = c.shared.published.load(Acquire);
            c.shared.ready.store(false, Release)
        }
        if c.last_epoch != c.shared.epoch.load(Acquire) {
            c.last = LFDisplay::default();
        }
        // SAFETY: host supplies space for five doubles and one disjoint display.
        unsafe {
            if !values.is_null() {
                values.copy_from_nonoverlapping(c.state.values.as_ptr(), N)
            }
            if !display.is_null() {
                display.write(c.last)
            }
        }
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_load(control: *mut c_void, bytes: *const u8, length: u32) -> i32 {
    control_call(control, |c| {
        if !valid(bytes) {
            return -1;
        }
        if length as usize > MAX_STATE {
            return -3;
        }
        // SAFETY: the storage belongs to the calling control thread.
        match decode(unsafe { std::slice::from_raw_parts(bytes, length as usize) }) {
            Some(v) => {
                c.recall(v);
                0
            }
            None => -3,
        }
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_save(
    control: *mut c_void,
    bytes: *mut u8,
    capacity: u32,
    written: *mut u32,
) -> i32 {
    control_call(control, |c| {
        if !valid(written) {
            return -1;
        }
        // SAFETY: capacity describes the caller's writable byte range.
        unsafe { written.write(STATE_SIZE as u32) }
        if capacity == 0 && bytes.is_null() {
            return 0;
        }
        if bytes.is_null() {
            return -1;
        }
        if (capacity as usize) < STATE_SIZE {
            return -4;
        }
        c.pull();
        unsafe { bytes.copy_from_nonoverlapping(encode(c.state.values).as_ptr(), STATE_SIZE) }
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_parameter(index: u32, out: *mut LFParameter) -> i32 {
    let Some(p) = REGISTRY.get(index as usize) else {
        return -1;
    };
    if !valid(out) {
        return -1;
    }
    // SAFETY: the descriptor is copied to its own output storage.
    unsafe { out.write(*p) };
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_values(control: *mut c_void, values: *const f64) -> i32 {
    if !valid(values) {
        return -1;
    }
    // SAFETY: input is an array of N physical values.
    let v = unsafe { values.cast::<Values>().read() };
    if !REGISTRY.iter().zip(v).all(|(p, x)| p.valid(x)) {
        return -1;
    }
    control_call(control, |c| {
        c.recall(v);
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_decode(bytes: *const u8, length: u32, values: *mut f64) -> i32 {
    crate::boundary(-6, || {
        if !valid(values) || !valid(bytes) {
            return -1;
        }
        if length as usize > MAX_STATE {
            return -3;
        }
        // SAFETY: caller owns the full input and five-value output.
        let Some(v) = decode(unsafe { std::slice::from_raw_parts(bytes, length as usize) }) else {
            return -3;
        };
        unsafe { values.cast::<Values>().write(v) };
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_encode(values: *const f64, bytes: *mut u8, capacity: u32) -> i32 {
    crate::boundary(-6, || {
        if !valid(values) || !valid(bytes) {
            return -1;
        }
        if (capacity as usize) < STATE_SIZE {
            return -4;
        }
        // SAFETY: the caller provides five readable values and checked space.
        let v = unsafe { values.cast::<Values>().read() };
        if !REGISTRY.iter().zip(v).all(|(p, x)| p.valid(x)) {
            return -1;
        }
        unsafe { bytes.copy_from_nonoverlapping(encode(v).as_ptr(), STATE_SIZE) };
        0
    })
}

const _: () = {
    assert!(size_of::<LFParameter>() == 32 && align_of::<LFParameter>() == 8);
    assert!(size_of::<LFConfig>() == 16 && align_of::<LFConfig>() == 4);
    assert!(
        size_of::<LFEvent>() == 32 && size_of::<LFDisplay>() == 48 && size_of::<LFBlock>() == 56
    );
};

#[unsafe(no_mangle)]
pub extern "C" fn lf_normalized(id: u32, value: f64) -> f64 {
    crate::boundary(0., || {
        index(id).map_or(0., |j| REGISTRY[j].normalized(value))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn lf_physical(id: u32, value: f64) -> f64 {
    crate::boundary(0., || index(id).map_or(0., |j| REGISTRY[j].physical(value)))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_audio_values(audio: *mut c_void, out: *mut f64) -> i32 {
    if !valid(out) {
        return -1;
    }
    audio_call(audio, |a| {
        a.adopt(false);
        // SAFETY: the caller owns space for a complete snapshot.
        unsafe { out.copy_from_nonoverlapping(a.engine.values.as_ptr(), N) }
        0
    })
}
