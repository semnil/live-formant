//! Compare both compilers' layouts before exercising the linked C interface.
use live_formant::{
    bridge::LFBlock,
    editor::LFDraw,
    engine::{LFConfig, LFDisplay, LFEvent},
    parameters::LFParameter,
    view_bridge::{LFAccess, LFSink},
};
use std::{
    fmt::Write,
    mem::{align_of, offset_of, size_of},
    process::Command,
};

fn main() {
    let path = std::env::args_os().nth(1).expect("path to lf_abi");
    let native = Command::new(&path).arg("layout").output().unwrap();
    assert!(native.status.success());
    let actual = String::from_utf8(native.stdout)
        .unwrap()
        .replace("\r\n", "\n");
    let mut expected = String::new();
    macro_rules! record {
        ($ty:ident, $($field:ident),+ $(,)?) => {{
            write!(expected, "{} {} {}", stringify!($ty), size_of::<$ty>(), align_of::<$ty>()).unwrap();
            $(write!(expected, " {}={}", stringify!($field), offset_of!($ty, $field)).unwrap();)+
            expected.push('\n');
        }}
    }
    record!(LFConfig, rate, max_frames, channels, reserved);
    record!(LFEvent, offset, id, kind, duration, start, target);
    record!(
        LFBlock, frames, silent_in, count, reserved, input, output, events
    );
    record!(
        LFDisplay, sequence, flags, silent_out, applied, peak, rate, frames
    );
    record!(LFParameter, id, unit, minimum, maximum, initial);
    record!(LFSink, context, begin, change, end);
    record!(LFAccess, bounds, value, minimum, maximum, name, description);
    record!(
        LFDraw, kind, color, end_color, style, x, y, w, h, r, size, text
    );
    assert_eq!(actual, expected, "C++ and Rust layouts differ");
    let reordered = Command::new(&path).arg("swapped").output().unwrap();
    assert!(reordered.status.success());
    let control = String::from_utf8(reordered.stdout)
        .unwrap()
        .replace("\r\n", "\n");
    assert_ne!(actual, control);
    assert_eq!(
        control,
        expected.replace("rate=0 max_frames=4", "rate=4 max_frames=0")
    );
    assert!(
        Command::new(path)
            .arg("exercise")
            .status()
            .unwrap()
            .success()
    );
}
