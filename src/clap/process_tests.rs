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
