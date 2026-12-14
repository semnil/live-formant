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

#[test]
fn synchronous_echo_and_failed_change() {
    use std::cell::{Cell, RefCell};
    use std::ptr::{null, null_mut};

    #[derive(Default)]
    struct Host {
        view: Cell<*mut c_void>,
        reject: Cell<bool>,
        nested: Cell<Option<(i32, i32)>>,
        events: RefCell<Vec<(u32, Option<f64>)>>,
    }
    extern "C" fn gesture(ctx: *mut c_void, id: u32) -> i32 {
        // SAFETY: the test owns this context until after model destruction.
        unsafe {
            (*ctx.cast::<Host>()).events.borrow_mut().push((id, None));
        }
        0
    }
    extern "C" fn change(ctx: *mut c_void, id: u32, value: f64) -> i32 {
        // SAFETY: the host and model stay live. No event log borrow
        // crosses a nested call.
        unsafe {
            let host = &*ctx.cast::<Host>();
            host.events.borrow_mut().push((id, Some(value)));
            if host.reject.get() {
                return -1;
            }
            // The host quantizes a value and echoes it before returning.
            let reply = [value.round(), 0., 0., 0., 0.];
            let sync = lf_model_sync(host.view.get(), reply.as_ptr(), null());
            let input = lf_model_input(host.view.get(), 4, -1, 0., 0., false);
            host.nested.set(Some((sync, input)));
        }
        0
    }
    let host = Host::default();
    let sink = LFSink {
        context: std::ptr::from_ref(&host).cast_mut().cast(),
        begin: Some(gesture),
        change: Some(change),
        end: Some(gesture),
    };
    // SAFETY: every callback runs on this thread with a live model and host.
    unsafe {
        assert!(lf_model_create(2, &sink).is_null());
        assert!(lf_model_create(0, &LFSink { end: None, ..sink }).is_null());
        let view = lf_model_create(0, &sink);
        assert!(!view.is_null());
        host.view.set(view);
        let mut record = std::mem::MaybeUninit::uninit();
        let read = || {
            let mut out = std::mem::MaybeUninit::uninit();
            assert_eq!(lf_model_access(view, 1, out.as_mut_ptr()), 0);
            // The success return guarantees a fully initialized record.
            out.assume_init().value
        };
        assert_eq!(lf_model_stream(null_mut(), 0), -1);
        assert_eq!(lf_model_stream(view, 5), -1);
        assert_eq!(lf_model_scene(view, null_mut()), -1);
        assert_eq!(lf_model_access(view, 11, record.as_mut_ptr()), -1);
        assert_eq!(lf_model_sync(view, [f64::NAN; N].as_ptr(), null()), -1);
        assert_eq!(lf_model_input(view, 12, 1, f64::INFINITY, 0., false), -1);
        assert_eq!(read(), 0.);
        assert!(host.events.borrow().is_empty());

        let slider = lf_model_hit(456., 120.);
        assert_eq!(slider, 1);
        assert_eq!(lf_model_input(view, 12, slider, 1.75, 0., false), 0);
        assert_eq!(host.nested.get(), Some((0, -2)));
        assert_eq!(read(), 2.);
        assert_eq!(lf_model_input(view, 4, slider, 0., 0., false), 0);
        assert_eq!(
            host.events.take(),
            [(100, None), (100, Some(1.75)), (100, None)]
        );
        host.reject.set(true);
        assert_eq!(lf_model_input(view, 12, slider, 1., 0., false), -1);
        assert_eq!(read(), 2.);
        lf_model_destroy(view);
        assert_eq!(
            host.events.take(),
            [(100, None), (100, Some(1.)), (100, None)]
        );
    }
}
