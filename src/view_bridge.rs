//! Main-thread C bridge. Native callers serialize access, provide live handles
//! and copy scene data before the next call. A synchronous echo may call sync.
#![allow(clippy::missing_safety_doc)]
use crate::{editor::*, engine::LFDisplay, parameters::*};
use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    time::Instant,
};
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LFSink {
    pub context: *mut c_void,
    pub begin: Option<extern "C" fn(*mut c_void, u32) -> i32>,
    pub change: Option<extern "C" fn(*mut c_void, u32, f64) -> i32>,
    pub end: Option<extern "C" fn(*mut c_void, u32) -> i32>,
}
#[repr(C)]
pub struct LFAccess {
    pub bounds: [f64; 4],
    pub value: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub name: [u8; 128],
    pub description: [u8; 128],
}
struct Model {
    editor: Editor,
    sink: LFSink,
    scene: Scene,
    poisoned: bool,
    dispatch: bool,
    pending: Option<Values>,
}
fn guarded(ptr: *mut c_void, f: impl FnOnce() -> i32) -> i32 {
    if ptr.is_null() {
        return -1;
    }
    // SAFETY: the main thread owns the model through the call. No borrow
    // survives a sink callback or unwinding of the operation.
    let model = ptr.cast::<Model>();
    if unsafe { (*model).poisoned } {
        return -6;
    }
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        unsafe { (*model).poisoned = true };
        -6
    })
}
fn call(ptr: *mut c_void, f: impl FnOnce(&mut Model) -> i32) -> i32 {
    // SAFETY: guarded checks the token and these operations do not call the sink.
    guarded(ptr, || f(unsafe { &mut *ptr.cast::<Model>() }))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_model_create(locale: u32, sink: *const LFSink) -> *mut c_void {
    crate::boundary(std::ptr::null_mut(), || {
        if sink.is_null() || locale > 1 {
            return std::ptr::null_mut();
        }
        // SAFETY: the owner guarantees the callback context until destroy.
        let sink = unsafe { sink.read() };
        if sink.begin.is_none() || sink.change.is_none() || sink.end.is_none() {
            return std::ptr::null_mut();
        }
        let mut editor = Editor::default();
        editor.ja = locale == 1;
        Box::into_raw(Box::new(Model {
            editor,
            sink,
            scene: Scene::default(),
            poisoned: false,
            dispatch: false,
            pending: None,
        }))
        .cast()
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_model_destroy(ptr: *mut c_void) {
    crate::boundary((), || {
        if !ptr.is_null() {
            // SAFETY: called once after detaching and cancelling timers.
            unsafe {
                lf_model_input(ptr, 4, -1, 0., 0., false);
                drop(Box::from_raw(ptr.cast::<Model>()))
            }
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn lf_model_hit(x: f64, y: f64) -> i32 {
    crate::boundary(-1, || hit(x, y))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_model_input(
    ptr: *mut c_void,
    kind: u32,
    index: i32,
    x: f64,
    y: f64,
    fine: bool,
) -> i32 {
    if !x.is_finite() || !y.is_finite() || ptr.is_null() {
        return -1;
    }
    guarded(ptr, || {
        let model = ptr.cast::<Model>();
        // SAFETY: limit the model borrow to action collection. Host calls may echo values.
        let (sink, old, actions) = unsafe {
            let m = &mut *model;
            if m.dispatch {
                return -2;
            }
            m.dispatch = true;
            (
                m.sink,
                m.editor.values,
                m.editor.action(kind, index, x, y, fine),
            )
        };
        let mut failed = false;
        for action in actions {
            let c = sink.context;
            let result = match action {
                Action::Begin(j) => sink.begin.map_or(-1, |f| f(c, REGISTRY[j].id)),
                Action::Value(j, v) => sink.change.map_or(-1, |f| f(c, REGISTRY[j].id, v)),
                Action::End(j) => sink.end.map_or(-1, |f| f(c, REGISTRY[j].id)),
            };
            if result != 0 {
                if let Action::Value(j, _) = action
                    && let Some(end) = sink.end
                {
                    end(c, REGISTRY[j].id);
                }
                failed = true;
                break;
            }
        }
        // SAFETY: the callbacks have returned, so there is no live echo borrow.
        let m = unsafe { &mut *model };
        m.dispatch = false;
        if failed {
            m.editor.values = old;
            m.editor.gesture = None;
            m.editor.drag = None;
            m.editor.reject(false)
        }
        if let Some(v) = m.pending.take() {
            m.editor.update(Some(v), None, Instant::now())
        }
        if failed { -1 } else { 0 }
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_model_sync(
    ptr: *mut c_void,
    v: *const f64,
    d: *const LFDisplay,
) -> i32 {
    call(ptr, |m| {
        // SAFETY: optional borrows are valid for this call only.
        let mut values = unsafe { v.cast::<Values>().as_ref().copied() };
        if let Some(a) = values
            && a.iter().zip(REGISTRY).any(|(&x, p)| !p.valid(x))
        {
            return -1;
        }
        if m.dispatch && values.is_some() {
            m.pending = values.take()
        }
        m.editor
            .update(values, unsafe { d.as_ref().copied() }, Instant::now());
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_model_stream(ptr: *mut c_void, state: u32) -> i32 {
    call(ptr, |m| {
        match state {
            0..=3 => m.editor.stream(state),
            4 => m.editor.reject(true),
            _ => return -1,
        }
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_model_access(ptr: *mut c_void, index: u32, out: *mut LFAccess) -> i32 {
    call(ptr, |m| {
        let i = index as usize;
        if i >= BOXES.len() || out.is_null() {
            return -1;
        }
        let e = &m.editor;
        let (name, value) = e.labels(i, &e.info(Instant::now()));
        let j = parameter(i.min(8));
        let p = REGISTRY[j];
        // SAFETY: writable, separate caller-provided record.
        unsafe {
            out.write(LFAccess {
                bounds: BOXES[i],
                value: e.values[j],
                minimum: p.minimum,
                maximum: p.maximum,
                name: string_bytes(&name),
                description: string_bytes(&value),
            })
        }
        0
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lf_model_scene(ptr: *mut c_void, out: *mut *const LFDraw) -> i32 {
    if out.is_null() {
        return -1;
    }
    call(ptr, |m| {
        m.scene.draw(&m.editor, &m.editor.info(Instant::now()));
        // SAFETY: the view consumes the slice synchronously.
        unsafe { out.write(m.scene.0.as_ptr()) }
        m.scene.0.len() as i32
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_view_only_allows_disposal() {
        extern "C" fn gesture(_: *mut c_void, _: u32) -> i32 {
            0
        }
        extern "C" fn value(_: *mut c_void, _: u32, _: f64) -> i32 {
            0
        }
        let sink = LFSink {
            context: std::ptr::null_mut(),
            begin: Some(gesture),
            change: Some(value),
            end: Some(gesture),
        };
        // SAFETY: create and destroy a single local model on its owner thread.
        unsafe {
            let view = lf_model_create(0, &sink);
            assert_eq!(lf_model_stream(view, 3), 0);
            assert_eq!(call(view, |_| panic!("test view failure")), -6);
            assert_eq!(lf_model_stream(view, 3), -6);
            assert_eq!(lf_model_input(view, 4, -1, 0., 0., false), -6);
            lf_model_destroy(view);
        }
    }
}
