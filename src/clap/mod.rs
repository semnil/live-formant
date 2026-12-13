//! CLAP 1.2.11. Host pointer lifetimes follow clap/plugin.h. Only the
//! process/flush owner touches scratch space. The GUI and state live on the
//! main thread. Host calls can synchronously re-enter read-only extensions.
#![allow(clippy::missing_safety_doc)]
#[allow(
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    dead_code
)]
/// cbindgen:ignore
mod raw;
use crate::{bridge::*, engine::*, parameters::*};
use core::{
    cell::UnsafeCell,
    ffi::{CStr, c_char, c_void},
    ptr::{null, null_mut},
    sync::atomic::{
        AtomicBool, AtomicU32, AtomicU64, AtomicUsize,
        Ordering::{Acquire, Relaxed, Release},
    },
};
use raw::*;

type P = *const clap_plugin;
type O = *const clap_output_events;
type I = *const clap_input_events;
const VERSION: clap_version = clap_version {
    major: CLAP_VERSION_MAJOR,
    minor: CLAP_VERSION_MINOR,
    revision: CLAP_VERSION_REVISION,
};
const ID: &CStr = c"com.semnil.live-formant";
struct Const<T>(T);
// SAFETY: only immutable tables of static strings and function pointers use Const.
unsafe impl<T> Sync for Const<T> {}
static FEATURES: Const<[*const c_char; 5]> = Const([
    c"audio-effect".as_ptr(),
    c"filter".as_ptr(),
    c"mono".as_ptr(),
    c"stereo".as_ptr(),
    null(),
]);
static DESC: Const<clap_plugin_descriptor> = Const(clap_plugin_descriptor {
    clap_version: VERSION,
    id: ID.as_ptr(),
    name: c"Live Formant".as_ptr(),
    vendor: c"semnil".as_ptr(),
    version: concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast(),
    description: c"Live formant and tone control".as_ptr(),
    features: FEATURES.0.as_ptr(),
    url: c"https://github.com/semnil/live-formant".as_ptr(),
    manual_url: null(),
    support_url: null(),
});
#[unsafe(no_mangle)]
pub static clap_entry: clap_plugin_entry = clap_plugin_entry {
    clap_version: VERSION,
    init: Some(entry_init),
    deinit: Some(deinit),
    get_factory: Some(factory),
};
extern "C" fn entry_init(_p: *const c_char) -> bool {
    true
}
extern "C" fn deinit() {}
fn matches_id(s: *const c_char, key: &[u8]) -> bool {
    // SAFETY: CLAP identifiers are NUL-terminated for the duration of each call.
    !s.is_null() && unsafe { CStr::from_ptr(s).to_bytes_with_nul() == key }
}
extern "C" fn factory(id: *const c_char) -> *const c_void {
    crate::boundary(null(), || {
        if matches_id(id, CLAP_PLUGIN_FACTORY_ID) {
            (&FACTORY as *const clap_plugin_factory).cast()
        } else {
            null()
        }
    })
}
static FACTORY: clap_plugin_factory = clap_plugin_factory {
    get_plugin_count: Some(plugin_count),
    get_plugin_descriptor: Some(descriptor),
    create_plugin: Some(create),
};
extern "C" fn plugin_count(_: *const clap_plugin_factory) -> u32 {
    1
}
extern "C" fn descriptor(_: *const clap_plugin_factory, i: u32) -> *const clap_plugin_descriptor {
    if i == 0 { &DESC.0 } else { null() }
}

#[derive(Clone, Copy, Default)]
struct Message {
    generation: u64,
    kind: u16,
    id: u32,
    value: f64,
}
const QUEUE: usize = 256;
struct Edits {
    buf: UnsafeCell<[Message; QUEUE]>,
    write: AtomicUsize,
    read: AtomicUsize,
    generation: AtomicU64,
    // Consumer-only. Finish gestures already announced to the host on recall.
    open: core::cell::Cell<Option<u32>>,
    // Producer-only overflow slot. Keep room in the ring for this value and end.
    deferred: core::cell::Cell<Option<Message>>,
}
impl Edits {
    #[cfg(feature = "native")]
    fn push(&self, msg: Message) -> bool {
        let w = self.write.load(Relaxed);
        let free = QUEUE - w.wrapping_sub(self.read.load(Acquire));
        let kind = msg.kind as u32;
        if kind == CLAP_EVENT_PARAM_VALUE {
            if free <= 2 {
                self.deferred.set(Some(msg));
                return true;
            }
            self.deferred.set(None);
        } else if kind == CLAP_EVENT_PARAM_GESTURE_END {
            if let Some(last) = self.deferred.take() {
                if free < 2 {
                    return false;
                }
                // SAFETY: begin reserved both slots. Publish the pair together.
                unsafe {
                    (*self.buf.get())[w % QUEUE] = last;
                    (*self.buf.get())[w.wrapping_add(1) % QUEUE] = msg;
                }
                self.write.store(w.wrapping_add(2), Release);
                return true;
            }
            if free == 0 {
                return false;
            }
        } else if free < 3 {
            return false;
        }
        // SAFETY: one main-thread producer, slot not readable until the release.
        unsafe { (*self.buf.get())[w % QUEUE] = msg }
        self.write.store(w.wrapping_add(1), Release);
        true
    }
    fn drain(&self, end: usize, out: O, mut accepted: impl FnMut(u32, f64)) {
        // SAFETY: the host supplies an output list valid for this flush/process.
        let Some(push) = (unsafe { out.as_ref() }).and_then(|x| x.try_push) else {
            return;
        };
        let mut r = self.read.load(Relaxed);
        let generation = self.generation.load(Acquire);
        while r != end {
            // SAFETY: only the consumer can release a published slot. CLAP copies
            // each accepted event before the callback returns.
            let msg = unsafe { (*self.buf.get())[r % QUEUE] };
            let kind = msg.kind as u32;
            if msg.generation != generation
                && !(kind == CLAP_EVENT_PARAM_GESTURE_END && self.open.get() == Some(msg.id))
            {
                r = r.wrapping_add(1);
                self.read.store(r, Release);
                continue;
            }
            let mut h = clap_event_header {
                size: 0,
                time: 0,
                space_id: 0,
                type_: msg.kind,
                flags: 1,
            };
            let ok = if msg.kind as u32 == CLAP_EVENT_PARAM_VALUE {
                h.size = size_of::<clap_event_param_value>() as u32;
                let v = clap_event_param_value {
                    header: h,
                    param_id: msg.id,
                    cookie: null_mut(),
                    note_id: -1,
                    port_index: -1,
                    channel: -1,
                    key: -1,
                    value: msg.value,
                };
                unsafe { push(out, &v.header) }
            } else {
                h.size = size_of::<clap_event_param_gesture>() as u32;
                let e = clap_event_param_gesture {
                    header: h,
                    param_id: msg.id,
                };
                unsafe { push(out, &e.header) }
            };
            if !ok {
                break;
            }
            match kind {
                CLAP_EVENT_PARAM_GESTURE_BEGIN => self.open.set(Some(msg.id)),
                CLAP_EVENT_PARAM_GESTURE_END => self.open.set(None),
                _ => accepted(msg.id, msg.value),
            }
            r = r.wrapping_add(1);
            self.read.store(r, Release)
        }
    }
}
#[derive(Default)]
struct Audio {
    handle: *mut c_void,
    control: *mut c_void,
    events: Vec<LFEvent>,
    max: u32,
    running: bool,
    #[cfg(test)]
    panic_on_process: bool,
    quiet: u32,
    rate: u32,
}
#[repr(C)]
struct Instance {
    api: clap_plugin,
    poisoned: AtomicBool,
    host: *const clap_host,
    channels: AtomicU32,
    audio: UnsafeCell<Audio>,
    values: [AtomicU64; N],
    edits: Edits,
    state: AtomicU32,
    reset_count: AtomicU64,
    tail: AtomicU32,
    control: core::cell::Cell<*mut c_void>,
    #[cfg(feature = "native")]
    gui: UnsafeCell<Gui>,
}
#[cfg(feature = "native")]
#[derive(Default)]
struct Gui {
    created: bool,
    view: *mut c_void,
    scale: f64,
    prev: u32,
    reset_count: u64,
    last: Option<Values>,
    seq: u64,
}
fn instance<'a>(p: P) -> &'a Instance {
    // SAFETY: api is the first field. Host retains the object until destroy.
    unsafe { &*p.cast::<Instance>() }
}
fn guarded<T>(p: P, failure: T, operation: impl FnOnce() -> T) -> T {
    let s = instance(p);
    if !s.poisoned.load(Acquire) {
        if let Ok(value) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
            return value;
        }
        s.poisoned.store(true, Release);
    }
    failure
}
impl Instance {
    fn snapshot(&self) -> Values {
        let mut v = std::array::from_fn(|i| f64::from_bits(self.values[i].load(Acquire)));
        // SAFETY: on the main thread the separate control handle is valid from
        // activation to deactivation. The audio side only sees its own token.
        if !self.control.get().is_null() {
            unsafe {
                lf_read(self.control.get(), v.as_mut_ptr(), null_mut());
            }
        }
        v
    }
    fn update(&self, j: usize, v: f64) {
        self.values[j].store(v.to_bits(), Release)
    }
    fn host_ext<T>(&self, key: &[u8]) -> Option<&T> {
        // SAFETY: the host outlives the plug-in. T corresponds to the given ID.
        unsafe {
            ((*self.host).get_extension?)(self.host, key.as_ptr().cast())
                .cast::<T>()
                .as_ref()
        }
    }
    #[cfg(feature = "native")]
    fn notify(&self) {
        if let Some(cb) = self
            .host_ext::<clap_host_params>(CLAP_EXT_PARAMS)
            .and_then(|p| p.request_flush)
        {
            // SAFETY: called on the main thread with the creating host.
            unsafe { cb(self.host) }
        }
    }
}
extern "C" fn create(
    _: *const clap_plugin_factory,
    host: *const clap_host,
    id: *const c_char,
) -> P {
    crate::boundary(null(), || create_inner(host, id))
}
fn create_inner(host: *const clap_host, id: *const c_char) -> P {
    if !matches_id(id, ID.to_bytes_with_nul()) || host.is_null() {
        return null();
    }
    // SAFETY: factory receives a live host descriptor.
    if unsafe { (*host).clap_version.major } < 1 {
        return null();
    }
    let mut s = Box::new(Instance {
        poisoned: false.into(),
        api: clap_plugin {
            desc: &DESC.0,
            plugin_data: null_mut(),
            init: Some(init),
            destroy: Some(destroy),
            activate: Some(activate),
            deactivate: Some(deactivate),
            start_processing: Some(start),
            stop_processing: Some(stop),
            reset: Some(reset),
            process: Some(process),
            get_extension: Some(extension),
            on_main_thread: Some(main_thread),
        },
        host,
        channels: 2.into(),
        audio: Default::default(),
        values: Default::default(),
        edits: Edits {
            buf: UnsafeCell::new([Message::default(); QUEUE]),
            write: 0.into(),
            read: 0.into(),
            generation: 0.into(),
            open: Default::default(),
            deferred: Default::default(),
        },
        state: 0.into(),
        reset_count: 0.into(),
        tail: 0.into(),
        control: core::cell::Cell::new(null_mut()),
        #[cfg(feature = "native")]
        gui: Default::default(),
    });
    s.api.plugin_data = (&raw mut *s).cast();
    Box::into_raw(s).cast()
}
extern "C" fn init(_: P) -> bool {
    true
}
extern "C" fn main_thread(_: P) {}
extern "C" fn destroy(p: P) {
    crate::boundary((), || {
        gui_destroy(p);
        deactivate(p);
        // SAFETY: destroy is the final call on the allocated instance.
        unsafe { drop(Box::from_raw(p.cast_mut().cast::<Instance>())) }
    })
}
extern "C" fn activate(p: P, rate: f64, min: u32, max: u32) -> bool {
    guarded(p, false, || activate_inner(p, rate, min, max))
}
fn activate_inner(p: P, rate: f64, min: u32, max: u32) -> bool {
    let s = instance(p);
    // SAFETY: activate and deactivate run exclusively while not processing.
    let a = unsafe { &mut *s.audio.get() };
    if !a.handle.is_null() || min == 0 || min > max {
        return false;
    }
    if ![44100., 48000., 88200., 96000.].contains(&rate) {
        s.state.store(2, Release);
        return false;
    }
    let cfg = LFConfig {
        rate: rate as u32,
        channels: s.channels.load(Acquire),
        max_frames: max,
        reserved: 0,
    };
    if !cfg.valid() || a.events.try_reserve_exact(max as usize * N).is_err() {
        return false;
    }
    // SAFETY: a owns both tokens until deactivation.
    if unsafe { lf_create(&cfg, &mut a.handle, &mut a.control) } != 0 {
        return false;
    }
    // SAFETY: before activation the main thread owns both handles.
    unsafe {
        lf_values(a.control, s.snapshot().as_ptr());
        lf_start(a.handle);
    }
    s.control.set(a.control);
    s.tail.store((cfg.rate * 32).div_ceil(1000), Release);
    a.rate = cfg.rate;
    a.max = max;
    a.quiet = 0;
    s.reset_count.fetch_add(1, Release);
    s.state.store(3, Release);
    true
}
extern "C" fn deactivate(p: P) {
    crate::boundary((), || deactivate_inner(p))
}
fn deactivate_inner(p: P) {
    let s = instance(p);
    // SAFETY: the host has joined all processing callbacks.
    unsafe {
        let a = &mut *s.audio.get();
        if !a.handle.is_null() {
            lf_stop(a.handle);
            let v = s.snapshot();
            s.control.set(null_mut());
            for (j, x) in v.into_iter().enumerate() {
                s.update(j, x)
            }
            lf_destroy(a.handle, a.control);
            *a = Audio::default();
            s.state.store(1, Release)
        }
    }
}
extern "C" fn start(p: P) -> bool {
    guarded(p, false, || start_inner(p))
}
fn start_inner(p: P) -> bool {
    let s = instance(p);
    // SAFETY: exclusive audio owner, control values supplied on the stack.
    unsafe {
        let a = &mut *s.audio.get();
        if a.handle.is_null() || a.running {
            return false;
        }

        a.running = lf_reset(a.handle) == 0;
        a.quiet = 0;
        if a.running {
            s.reset_count.fetch_add(1, Release);
            s.state.store(3, Release);
        }
        a.running
    }
}
extern "C" fn stop(p: P) {
    guarded(p, (), || {
        let s = instance(p);
        // SAFETY: serialized with process and reset.
        unsafe {
            let a = &mut *s.audio.get();
            if a.running {
                lf_reset(a.handle);
                a.running = false
            }
        }
        s.state.store(1, Release)
    })
}
extern "C" fn reset(p: P) {
    guarded(p, (), || reset_inner(p))
}
fn reset_inner(p: P) {
    let s = instance(p);
    // SAFETY: serialized by the host with audio calls.
    unsafe {
        let a = &mut *s.audio.get();
        if !a.handle.is_null() && lf_reset(a.handle) == 0 {
            a.quiet = 0;
            s.reset_count.fetch_add(1, Release);
            if a.running {
                s.state.store(3, Release)
            }
        }
    }
}

// The host serializes flush and process. CLAP lists are already ordered.
fn events(s: &Instance, a: &mut Audio, input: I, out: O, frames: u32) -> bool {
    a.events.clear();
    let mut first = [None; N];
    // Validate and compact the entire host list before sending any edit.
    // Offset zero uses stack storage, including during inactive flush.
    if let Some(list) = unsafe { input.as_ref() } {
        let (Some(size), Some(get)) = (list.size, list.get) else {
            return false;
        };
        let mut last = 0;
        for i in 0..unsafe { size(input) } {
            let event = unsafe { get(input, i) };
            if event.is_null() {
                return false;
            }
            let h = unsafe { event.read_unaligned() };
            let time = if frames == 0 { 0 } else { h.time };
            if h.size < size_of::<clap_event_header>() as u32
                || time >= frames.max(1)
                || time < last
            {
                return false;
            }
            last = time;
            if h.space_id != 0 || h.type_ as u32 != CLAP_EVENT_PARAM_VALUE {
                continue;
            }
            if h.size < (size_of::<clap_event_param_value>() as u32) {
                return false;
            }
            let ev = unsafe { event.cast::<clap_event_param_value>().read_unaligned() };
            if ev.note_id != -1 || ev.channel != -1 || ev.port_index != -1 || ev.key != -1 {
                continue;
            }
            let Some(j) = index(ev.param_id) else {
                continue;
            };
            if !ev.value.is_finite() {
                continue;
            }
            let v = REGISTRY[j].clamp(ev.value);
            if time == 0 {
                first[j] = Some(v);
                continue;
            }
            let e = LFEvent::step(time, j, v);
            if let Some(slot) = a
                .events
                .iter_mut()
                .rev()
                .take_while(|z| z.offset == time)
                .find(|z| z.id == e.id)
            {
                *slot = e;
            } else {
                a.events.push(e);
            }
        }
    }
    let end = s.edits.write.load(Acquire);
    if !a.handle.is_null() && !begin_clap_block(a.handle) {
        return false;
    }
    let mut edits = [None; N];
    s.edits.drain(end, out, |id, x| {
        if let Some(j) = index(id) {
            edits[j] = Some(x);
        }
    });
    let later = a.events.len();
    for j in 0..N {
        if let Some(v) = first[j].or(edits[j]) {
            if a.handle.is_null() {
                s.update(j, v);
            } else {
                a.events.push(LFEvent::step(0, j, v));
            }
        }
    }
    if later > 0 && later < a.events.len() {
        a.events.rotate_left(later);
    }
    true
}

// Only the declared output is needed on error. Audio samples may be in-place.
fn reject(b: &clap_process) -> i32 {
    // SAFETY: host-provided descriptors and writable sample extents are valid
    // for the declared counts. Never follow missing or misaligned pointers.
    unsafe {
        if b.audio_outputs_count != 0
            && b.audio_outputs.is_aligned()
            && let Some(out) = b.audio_outputs.as_mut()
            && (1..=2).contains(&out.channel_count)
            && !out.data32.is_null()
            && out.data32.is_aligned()
        {
            out.constant_mask = 0;
            for j in 0..out.channel_count as usize {
                let dest = *out.data32.add(j);
                if !dest.is_null() && dest.is_aligned() {
                    dest.write_bytes(0, b.frames_count as usize);
                    out.constant_mask |= 1 << j;
                }
            }
        }
    }
    CLAP_PROCESS_ERROR as i32
}

extern "C" fn process(p: P, data: *const clap_process) -> i32 {
    // SAFETY: the host keeps the descriptor and its planes alive through return.
    let Some(b) = (unsafe { data.as_ref() }) else {
        return CLAP_PROCESS_ERROR as i32;
    };
    let result = guarded(p, CLAP_PROCESS_ERROR as i32, || render(p, b));
    if result == CLAP_PROCESS_ERROR as i32 {
        reject(b)
    } else {
        result
    }
}

fn render(p: P, b: &clap_process) -> i32 {
    let s = instance(p);
    // SAFETY: process has exclusive access to Audio. The host supplies all
    // plane pointer arrays for the declared channel counts. The engine checks
    // their sample spans, including in-place pairs, before loading samples.
    unsafe {
        let a = &mut *s.audio.get();
        #[cfg(test)]
        if core::mem::take(&mut a.panic_on_process) {
            panic!("test processing failure");
        }
        if !a.running
            || b.frames_count > a.max
            || b.audio_inputs_count != 1
            || b.audio_outputs_count != 1
            || !b.audio_inputs.is_aligned()
            || !b.audio_outputs.is_aligned()
        {
            return CLAP_PROCESS_ERROR as i32;
        }
        let (Some(input), Some(output)) = (
            b.audio_inputs.as_ref().copied(),
            b.audio_outputs.as_ref().copied(),
        ) else {
            return CLAP_PROCESS_ERROR as i32;
        };
        let ch = s.channels.load(Acquire);
        if ch != input.channel_count
            || ch != output.channel_count
            || input.data32.is_null()
            || output.data32.is_null()
            || !input.data32.is_aligned()
            || !output.data32.is_aligned()
        {
            return CLAP_PROCESS_ERROR as i32;
        }
        let mut block = LFBlock {
            frames: b.frames_count,
            silent_in: 0,
            count: 0,
            reserved: 0,
            input: [null(); 2],
            output: [null_mut(); 2],
            events: null(),
        };
        for j in 0..ch as usize {
            block.input[j] = *input.data32.add(j);
            block.output[j] = *output.data32.add(j)
        }
        if plane_copies(&block, ch as usize).is_none() {
            return CLAP_PROCESS_ERROR as i32;
        }
        (*b.audio_outputs).constant_mask = 0;
        let mut display = LFDisplay::default();
        let result = if events(s, a, b.in_events, b.out_events, b.frames_count) {
            block.events = a.events.as_ptr();
            block.count = a.events.len() as u32;
            render_clap_block(a.handle, &block, &mut display)
        } else {
            -1
        };
        if result < 0 {
            return CLAP_PROCESS_ERROR as i32;
        }
        if block.frames > 0 {
            (*b.audio_outputs).constant_mask = display.silent_out as u64;
            if display.silent_out == (1 << ch) - 1 && display.flags & 1 != 0 && result == 0 {
                a.quiet = a.quiet.saturating_add(block.frames)
            } else {
                a.quiet = 0
            }
            if a.quiet >= s.tail.load(Relaxed)
                && s.edits.write.load(Acquire) == s.edits.read.load(Acquire)
            {
                s.state.store(1, Release);
                return CLAP_PROCESS_SLEEP as i32;
            }
            let _ = s.state.compare_exchange(1, 0, Release, Relaxed);
        }
        CLAP_PROCESS_CONTINUE as i32
    }
}
extern "C" fn flush(p: P, input: I, out: O) {
    guarded(p, (), || flush_inner(p, input, out))
}
fn flush_inner(p: P, input: I, out: O) {
    let s = instance(p);
    // SAFETY: flush is exclusive with process. An inactive instance runs on
    // the main thread. An active instance sends control-only blocks.
    unsafe {
        let a = &mut *s.audio.get();
        if events(s, a, input, out, 0) && !a.handle.is_null() {
            let b = LFBlock {
                frames: 0,
                silent_in: 0,
                count: a.events.len() as u32,
                reserved: 0,
                input: [null(); 2],
                output: [null_mut(); 2],
                events: a.events.as_ptr(),
            };
            render_clap_block(a.handle, &b, &mut LFDisplay::default());
        }
    }
}
fn string(dst: &mut [c_char], s: &str) -> bool {
    if dst.len() <= s.len() {
        return false;
    }
    for (to, b) in dst.iter_mut().zip(s.bytes()) {
        *to = b as c_char
    }
    dst[s.len()] = 0;
    true
}
extern "C" fn count(_: P) -> u32 {
    N as u32
}
extern "C" fn info(_: P, i: u32, out: *mut clap_param_info) -> bool {
    crate::boundary(false, || info_inner(i, out))
}
fn info_inner(i: u32, out: *mut clap_param_info) -> bool {
    let Some(param) = REGISTRY.get(i as usize) else {
        return false;
    };
    // SAFETY: host provides a writable parameter descriptor.
    unsafe {
        if out.is_null() {
            return false;
        }
        let mut v = clap_param_info {
            id: param.id,
            flags: CLAP_PARAM_IS_AUTOMATABLE
                | if param.unit == 0 {
                    CLAP_PARAM_IS_STEPPED | CLAP_PARAM_IS_BYPASS
                } else {
                    0
                },
            cookie: null_mut(),
            name: [0; 256],
            module: [0; 1024],
            min_value: param.minimum,
            max_value: param.maximum,
            default_value: param.initial,
        };
        string(&mut v.name, LABELS[i as usize]);
        out.write(v)
    }
    true
}
extern "C" fn value(p: P, id: u32, out: *mut f64) -> bool {
    guarded(p, false, || {
        let Some(j) = index(id) else { return false };
        if out.is_null() {
            return false;
        }
        // SAFETY: main-thread callback with caller-owned result.
        unsafe { out.write(instance(p).snapshot()[j]) };
        true
    })
}
extern "C" fn to_text(_: P, id: u32, v: f64, out: *mut c_char, len: u32) -> bool {
    crate::boundary(false, || to_text_inner(id, v, out, len))
}
fn to_text_inner(id: u32, v: f64, out: *mut c_char, len: u32) -> bool {
    let Some(j) = index(id) else { return false };
    if out.is_null() || !v.is_finite() {
        return false;
    }
    let text = if j == BYPASS {
        if v >= 0.5 { "On" } else { "Off" }.to_string()
    } else {
        format!("{v:.2} {}", if j < 2 { "st" } else { "dB" })
    };
    // SAFETY: host supplies len writable bytes.
    string(
        unsafe { std::slice::from_raw_parts_mut(out, len as usize) },
        &text,
    )
}
extern "C" fn from_text(_: P, id: u32, text: *const c_char, out: *mut f64) -> bool {
    crate::boundary(false, || from_text_inner(id, text, out))
}
fn from_text_inner(id: u32, text: *const c_char, out: *mut f64) -> bool {
    let Some(j) = index(id) else { return false };
    if text.is_null() || out.is_null() {
        return false;
    }
    // SAFETY: text is a CLAP string and out is a writable double.
    let Ok(t) = unsafe { CStr::from_ptr(text) }.to_str() else {
        return false;
    };
    let v = match t.trim() {
        "On" if j == BYPASS => 1.,
        "Off" if j == BYPASS => 0.,
        s => match s
            .trim_end_matches(if j < 2 { "st" } else { "dB" })
            .trim()
            .parse::<f64>()
        {
            Ok(x) if x.is_finite() => x,
            _ => return false,
        },
    };
    unsafe { out.write(REGISTRY[j].clamp(v)) };
    true
}
static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(count),
    get_info: Some(info),
    get_value: Some(value),
    value_to_text: Some(to_text),
    text_to_value: Some(from_text),
    flush: Some(flush),
};

extern "C" fn save(p: P, out: *const clap_ostream) -> bool {
    guarded(p, false, || save_inner(p, out))
}
fn save_inner(p: P, out: *const clap_ostream) -> bool {
    // SAFETY: CLAP streams and their methods are borrowed for this call only.
    unsafe {
        let Some(write) = out.as_ref().and_then(|o| o.write) else {
            return false;
        };
        let data = encode(instance(p).snapshot());
        let mut at = 0;
        while at < data.len() {
            let n = write(out, data[at..].as_ptr().cast(), (data.len() - at) as u64);
            if n <= 0 || n as usize > data.len() - at {
                return false;
            }
            at += n as usize
        }
    }
    true
}
extern "C" fn load(p: P, input: *const clap_istream) -> bool {
    guarded(p, false, || load_inner(p, input))
}
fn load_inner(p: P, input: *const clap_istream) -> bool {
    let s = instance(p);
    // SAFETY: read into a fixed bounded buffer. One extra byte detects a
    // trailing suffix without accepting any prefix of an oversized payload.
    unsafe {
        let Some(read) = input.as_ref().and_then(|v| v.read) else {
            return false;
        };
        let mut data = [0u8; MAX_STATE + 1];
        let mut n = 0;
        while n < data.len() {
            let size = data.len() - n;
            let k = read(input, data[n..].as_mut_ptr().cast(), size as u64);
            if k < 0 || k as usize > size {
                return false;
            }
            if k == 0 {
                break;
            }
            n += k as usize;
        }
        let Some(v) = decode(&data[..n]) else {
            #[cfg(feature = "native")]
            {
                let view = (*s.gui.get()).view;
                if !view.is_null() {
                    gui::lf_view_rejected(view);
                }
            }
            return false;
        };
        #[cfg(feature = "native")]
        {
            let view = (*s.gui.get()).view;
            if !view.is_null() {
                gui::lf_view_recall(view);
            }
        }
        s.edits.generation.fetch_add(1, Release);
        s.edits.deferred.set(None);
        if !s.control.get().is_null() && lf_values(s.control.get(), v.as_ptr()) != 0 {
            return false;
        }
        #[cfg(feature = "native")]
        {
            let view = (*s.gui.get()).view;
            if !view.is_null() {
                gui::lf_view_sync(view, v.as_ptr(), null());
            }
        }
        for (j, x) in v.into_iter().enumerate() {
            s.update(j, x)
        }
        if let Some(rescan) = s
            .host_ext::<clap_host_params>(CLAP_EXT_PARAMS)
            .and_then(|h| h.rescan)
        {
            rescan(s.host, CLAP_PARAM_RESCAN_VALUES)
        }
    }
    true
}
static STATE: clap_plugin_state = clap_plugin_state {
    save: Some(save),
    load: Some(load),
};

fn port_type(ch: u32) -> *const c_char {
    if ch == 1 {
        CLAP_PORT_MONO.as_ptr().cast()
    } else {
        CLAP_PORT_STEREO.as_ptr().cast()
    }
}
extern "C" fn port_count(_: P, _: bool) -> u32 {
    1
}
extern "C" fn port_get(p: P, i: u32, input: bool, out: *mut clap_audio_port_info) -> bool {
    guarded(p, false, || port_get_inner(p, i, input, out))
}
fn port_get_inner(p: P, i: u32, input: bool, out: *mut clap_audio_port_info) -> bool {
    if i != 0 || out.is_null() {
        return false;
    }
    let ch = instance(p).channels.load(Acquire);
    let mut v = clap_audio_port_info {
        id: 0,
        name: [0; 256],
        flags: CLAP_AUDIO_PORT_IS_MAIN,
        channel_count: ch,
        port_type: port_type(ch),
        in_place_pair: 0,
    };
    string(&mut v.name, if input { "Input" } else { "Output" });
    // SAFETY: valid host-owned descriptor.
    unsafe { out.write(v) };
    true
}
extern "C" fn config_count(_: P) -> u32 {
    2
}
extern "C" fn config_get(_: P, i: u32, out: *mut clap_audio_ports_config) -> bool {
    crate::boundary(false, || config_get_inner(i, out))
}
fn config_get_inner(i: u32, out: *mut clap_audio_ports_config) -> bool {
    if i >= 2 || out.is_null() {
        return false;
    }
    let ch = i + 1;
    let mut v = clap_audio_ports_config {
        id: ch,
        name: [0; 256],
        input_port_count: 1,
        output_port_count: 1,
        has_main_input: true,
        main_input_channel_count: ch,
        main_input_port_type: port_type(ch),
        has_main_output: true,
        main_output_channel_count: ch,
        main_output_port_type: port_type(ch),
    };
    string(&mut v.name, if ch == 1 { "Mono" } else { "Stereo" });
    // SAFETY: same caller-owned output contract as port_get.
    unsafe { out.write(v) };
    true
}
extern "C" fn config_select(p: P, id: u32) -> bool {
    guarded(p, false, || {
        let s = instance(p);
        if !s.control.get().is_null() || !(1..=2).contains(&id) {
            return false;
        }
        s.channels.store(id, Release);
        true
    })
}
extern "C" fn latency(_: P) -> u32 {
    0
}
extern "C" fn tail(p: P) -> u32 {
    guarded(p, 0, || instance(p).tail.load(Acquire))
}
static PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports {
    count: Some(port_count),
    get: Some(port_get),
};
static CONFIG: clap_plugin_audio_ports_config = clap_plugin_audio_ports_config {
    count: Some(config_count),
    get: Some(config_get),
    select: Some(config_select),
};
static LATENCY: clap_plugin_latency = clap_plugin_latency { get: Some(latency) };
static TAIL: clap_plugin_tail = clap_plugin_tail { get: Some(tail) };
fn address<T>(s: &'static T) -> *const c_void {
    (s as *const T).cast()
}
extern "C" fn extension(_: P, id: *const c_char) -> *const c_void {
    crate::boundary(null(), || extension_inner(id))
}
fn extension_inner(id: *const c_char) -> *const c_void {
    if matches_id(id, CLAP_EXT_PARAMS) {
        return address(&PARAMS);
    }
    if matches_id(id, CLAP_EXT_AUDIO_PORTS) {
        return address(&PORTS);
    }
    if matches_id(id, CLAP_EXT_AUDIO_PORTS_CONFIG) {
        return address(&CONFIG);
    }
    if matches_id(id, CLAP_EXT_STATE) {
        return address(&STATE);
    }
    if matches_id(id, CLAP_EXT_LATENCY) {
        return address(&LATENCY);
    }
    if matches_id(id, CLAP_EXT_TAIL) {
        return address(&TAIL);
    }
    #[cfg(feature = "native")]
    if matches_id(id, CLAP_EXT_GUI) {
        return address(&gui::GUI);
    }
    null()
}
#[cfg(feature = "native")]
use gui::gui_destroy;
#[cfg(not(feature = "native"))]
fn gui_destroy(_: P) {}
#[cfg(feature = "native")]
mod gui;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_panic_silences_and_disables_instance() {
        // SAFETY: the test host contains only null pointers, optional callbacks
        // and a version. No host extension is requested during this test.
        let host = clap_host {
            clap_version: VERSION,
            ..unsafe { core::mem::zeroed() }
        };
        let p = create(&FACTORY, &host, ID.as_ptr());
        assert!(!p.is_null() && init(p) && config_select(p, 1));
        assert!(activate(p, 48000., 1, 4) && start(p));
        let mut samples = [0.5f32; 4];
        let mut plane = samples.as_mut_ptr();
        let mut out = clap_audio_buffer {
            data32: &mut plane,
            data64: null_mut(),
            channel_count: 1,
            latency: 0,
            constant_mask: 0,
        };
        let input = out;
        let data = clap_process {
            steady_time: -1,
            frames_count: 4,
            audio_inputs_count: 1,
            audio_outputs_count: 1,
            audio_inputs: &input,
            audio_outputs: &mut out,
            transport: null(),
            in_events: null(),
            out_events: null(),
        };
        assert_eq!(process(p, &data), CLAP_PROCESS_CONTINUE as i32);
        assert_eq!(samples, [0.5; 4]);
        // SAFETY: the test is the audio owner between consecutive calls.
        unsafe {
            (*instance(p).audio.get()).panic_on_process = true;
        }
        assert_eq!(process(p, &data), CLAP_PROCESS_ERROR as i32);
        assert_eq!(samples, [0.; 4]);
        reset(p);
        samples.fill(0.5);
        assert_eq!(process(p, &data), CLAP_PROCESS_ERROR as i32);
        assert_eq!(samples, [0.; 4]);
        destroy(p);
    }
}
