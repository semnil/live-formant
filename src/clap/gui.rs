use super::*;
use crate::view_bridge::LFSink;
#[cfg(target_os = "macos")]
const API: &[u8] = CLAP_WINDOW_API_COCOA;
#[cfg(target_os = "windows")]
const API: &[u8] = CLAP_WINDOW_API_WIN32;
unsafe extern "C" {
    fn lf_view_create(
        parent: *mut c_void,
        scale: f64,
        locale: u32,
        sink: *const LFSink,
        out: *mut *mut c_void,
    ) -> i32;
    pub(super) fn lf_view_rejected(view: *mut c_void);
    pub(super) fn lf_view_recall(view: *mut c_void);
    fn lf_view_destroy(view: *mut c_void) -> i32;
    fn lf_view_visible(view: *mut c_void, visible: bool) -> i32;
    fn lf_view_resize(view: *mut c_void, w: u32, h: u32, scale: f64) -> i32;
    pub(super) fn lf_view_sync(
        view: *mut c_void,
        values: *const f64,
        display: *const LFDisplay,
    ) -> i32;
    fn lf_view_stream(view: *mut c_void, state: u32) -> i32;
    fn lf_view_watch(view: *mut c_void, poll: extern "C" fn(*mut c_void));
    fn lf_locale() -> u32;
}
extern "C" fn supported(_: P, api: *const c_char, floating: bool) -> bool {
    crate::boundary(false, || !floating && matches_id(api, API))
}
extern "C" fn preferred(_: P, api: *mut *const c_char, f: *mut bool) -> bool {
    crate::boundary(false, || {
        if f.is_null() || api.is_null() {
            return false;
        }
        // SAFETY: host gives separate out parameters.
        unsafe {
            *api = API.as_ptr().cast();
            *f = false
        }
        true
    })
}
extern "C" fn gui_create(p: P, api: *const c_char, floating: bool) -> bool {
    guarded(p, false, || gui_create_inner(p, api, floating))
}
fn gui_create_inner(p: P, api: *const c_char, floating: bool) -> bool {
    if !supported(p, api, floating) {
        return false;
    }
    // SAFETY: all GUI callbacks run on the host main thread.
    let g = unsafe { &mut *instance(p).gui.get() };
    if g.created {
        return false;
    }
    *g = Gui {
        created: true,
        scale: 1.,
        prev: u32::MAX,
        ..Gui::default()
    };
    true
}
pub(super) extern "C" fn gui_destroy(p: P) {
    crate::boundary((), || {
        // SAFETY: detach before invoking callbacks to prevent double destruction.
        let g = unsafe { core::mem::take(&mut *instance(p).gui.get()) };
        if !g.view.is_null() {
            unsafe {
                lf_view_destroy(g.view);
            }
        }
    })
}
fn dimensions(scale: f64) -> (u32, u32) {
    ((760. * scale).round() as u32, (488. * scale).round() as u32)
}
extern "C" fn scale(p: P, v: f64) -> bool {
    guarded(p, false, || {
        if !cfg!(windows) || !(0.5..=8.).contains(&v) {
            return false;
        }
        // SAFETY: CLAP GUI lifecycle is serialized by the host.
        let g = unsafe { &mut *instance(p).gui.get() };
        let (w, h) = dimensions(v);
        if !g.view.is_null() && unsafe { lf_view_resize(g.view, w, h, v) } != 0 {
            return false;
        }
        g.scale = v;
        true
    })
}
extern "C" fn get_size(p: P, w: *mut u32, h: *mut u32) -> bool {
    guarded(p, false, || {
        if w.is_null() || h.is_null() {
            return false;
        }
        // SAFETY: caller owns both dimensions.
        unsafe { (*w, *h) = dimensions((*instance(p).gui.get()).scale) }
        true
    })
}
extern "C" fn set_size(p: P, w: u32, h: u32) -> bool {
    guarded(p, false, || {
        // SAFETY: main-thread read only.
        unsafe { dimensions((*instance(p).gui.get()).scale) == (w, h) }
    })
}
extern "C" fn fixed(_: P) -> bool {
    false
}
extern "C" fn hints(_: P, _: *mut clap_gui_resize_hints) -> bool {
    false
}
extern "C" fn transient(_: P, _: *const clap_window) -> bool {
    false
}
extern "C" fn suggest(_: P, _: *const c_char) {}
extern "C" fn begin(c: *mut c_void, id: u32) -> i32 {
    guarded(c.cast(), -1, || {
        send(c, id, CLAP_EVENT_PARAM_GESTURE_BEGIN, 0.)
    })
}
extern "C" fn change(c: *mut c_void, id: u32, v: f64) -> i32 {
    guarded(c.cast(), -1, || send(c, id, CLAP_EVENT_PARAM_VALUE, v))
}
extern "C" fn end(c: *mut c_void, id: u32) -> i32 {
    guarded(c.cast(), -1, || {
        send(c, id, CLAP_EVENT_PARAM_GESTURE_END, 0.)
    })
}
fn send(c: *mut c_void, id: u32, kind: u32, value: f64) -> i32 {
    let s = instance(c.cast());
    if !s.edits.push(Message {
        generation: s.edits.generation.load(Relaxed),
        kind: kind as u16,
        id,
        value,
    }) {
        return -1;
    }
    s.notify();
    0
}
extern "C" fn poll(c: *mut c_void) {
    guarded(c.cast(), (), || poll_inner(c))
}
fn poll_inner(c: *mut c_void) {
    let s = instance(c.cast());
    // SAFETY: poll is installed only for the life of the attached main-thread view.
    unsafe {
        let g = &mut *s.gui.get();
        let state = s.state.load(Acquire);
        if g.view.is_null() {
            return;
        }
        let first = g.prev == u32::MAX;
        let reset = s.reset_count.load(Acquire);
        if reset != g.reset_count {
            lf_view_stream(g.view, 3);
            g.prev = 3;
            g.reset_count = reset;
            g.seq = 0;
        }
        if state != g.prev {
            lf_view_stream(g.view, state);
            g.prev = state;
        }
        let mut d = LFDisplay::default();
        if !s.control.get().is_null() {
            lf_read(s.control.get(), null_mut(), &mut d);
        }
        if first && d.flags & 16 == 0 {
            g.seq = d.sequence;
        }
        let display = if d.sequence != 0 && d.sequence != g.seq && state != 1 && state != 2 {
            g.seq = d.sequence;
            &d as *const _
        } else {
            null()
        };
        let pending = s.edits.write.load(Acquire) != s.edits.read.load(Acquire);
        let v = s.snapshot();
        let values = if pending {
            g.last = None;
            null()
        } else if g.last == Some(v) {
            null()
        } else {
            g.last = Some(v);
            v.as_ptr()
        };
        lf_view_sync(g.view, values, display);
        if pending {
            s.notify()
        }
    }
}
extern "C" fn parent(p: P, window: *const clap_window) -> bool {
    guarded(p, false, || parent_inner(p, window))
}
fn parent_inner(p: P, window: *const clap_window) -> bool {
    // SAFETY: a nonfloating CLAP parent exposes a pointer through the matching
    // platform member. The native view copies the sink and holds no stack data.
    unsafe {
        let Some(w) = window.as_ref() else {
            return false;
        };
        if !matches_id(w.api, API) {
            return false;
        }
        let g = &mut *instance(p).gui.get();
        if !g.created || !g.view.is_null() {
            return false;
        }
        let sink = LFSink {
            context: p.cast_mut().cast(),
            begin: Some(begin),
            change: Some(change),
            end: Some(end),
        };
        if lf_view_create(
            w.__bindgen_anon_1.ptr,
            g.scale,
            lf_locale(),
            &sink,
            &mut g.view,
        ) != 0
        {
            return false;
        }
        lf_view_watch(g.view, poll);
        poll(sink.context);
        true
    }
}
fn visible(p: P, v: bool) -> bool {
    // SAFETY: showing or hiding does not release the child.
    unsafe {
        let view = (*instance(p).gui.get()).view;
        !view.is_null() && lf_view_visible(view, v) == 0
    }
}
extern "C" fn show(p: P) -> bool {
    guarded(p, false, || visible(p, true))
}
extern "C" fn hide(p: P) -> bool {
    guarded(p, false, || visible(p, false))
}
pub static GUI: clap_plugin_gui = clap_plugin_gui {
    is_api_supported: Some(supported),
    get_preferred_api: Some(preferred),
    create: Some(gui_create),
    destroy: Some(gui_destroy),
    set_scale: Some(scale),
    get_size: Some(get_size),
    can_resize: Some(fixed),
    get_resize_hints: Some(hints),
    adjust_size: Some(get_size),
    set_size: Some(set_size),
    set_parent: Some(parent),
    set_transient: Some(transient),
    suggest_title: Some(suggest),
    show: Some(show),
    hide: Some(hide),
};
