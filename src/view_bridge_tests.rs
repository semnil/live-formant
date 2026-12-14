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
