# Verification plan

[日本語](../ja/verification.md) · [Basic design](../../README.md)

These are engineering acceptance targets. No line in this plan certifies a shipped build. Record the input, settings, build identity and observed result for each run. A missing control or measurement leaves that check unqualified.

## Reproducible voiced inputs

Generate one second at 48 kHz. Denote the fundamental frequency by F0 and the first two formant centers by F1 and F2. Sum sine waves at `x = k × F0` below 6000 Hz for positive integers `k`, with phase `0.7 × k²` radians. Use the amplitudes below. Generate the target independently by multiplying the first center by `2^(s/12)` and the second by `2^(−s/12)`. Keep F0, the higher centers, bandwidths and phases unchanged. Use the matching opposite shifts on the plug-in. Leave brightness and gain neutral and bypass off.

| Family | F0 in Hz | First and second centers in Hz | Shift s in semitones |
| --- | --- | --- | --- |
| Broad peaks | 90 through 200 in steps of 10 | (600, 1800), (380, 2250), (730, 1350), (480, 1200) | −3, +3 |
| Cascaded resonators | 105 through 315 in steps of 30 | (470, 2050), (670, 1590), (320, 2350), (560, 1150) | −2, +2 |

For broad peaks use `G(c) = exp(−0.5 × ((x − c)/115)²)`. For the other family use the [resonance polynomial](signal.md) with bandwidth `B` and define `A(c,B) = abs(P(c,1)/P(c,exp(i × 2πx/R)))`. Here `i` is the imaginary unit and `R` is the sample rate.

```text
broad(k)   = 0.04 × (1 + 11G(F1) + 16G(F2) + 8G(3100) + 6G(3950)) / k
cascade(k) = 0.014 × A(F1,90) × A(F2,130) × A(2900,170) × A(4050,250) / k^1.12
```

## Signal criteria

- **Pitch.** Over the last 0.5 seconds, use a Hann window and search for the fundamental on a 0.01 Hz grid. Independently estimate the period from waveform repetition with sub-sample interpolation. Require both errors below 0.1 Hz for every steady input. Check the detector with a deliberately detuned input and an octave error. Include a wide search for octave errors. Report unexpected sidebands separately.
- **Sidebands.** [Measure](../../examples/verify/sidebands.rs) the last 0.4 seconds of each steady input and output separately. This gives whole cycles of every F0 in the table. Use a rectangular window and a 19,200-point Fourier transform at 48 kHz. Omit DC. Count positive frequencies up to 24 kHz once, doubling power except at 24 kHz. Classify multiples of F0, including F0 itself, as harmonics. Report the strongest other frequency relative to the strongest harmonic and the sum of other power relative to harmonic power, both in dB. Use half the spacing between 1 and the next larger `f32` value as a reporting floor, `20 log10(2⁻²⁴)` ≈ −144.49 dB. Below it, print `n/a` for the peak frequency and offset because rounding can move the peak. Keep both dB readings. This floor has no effect on acceptance.
  - `wet_offset_hz` is `wet_hz` minus the nearest nonnegative multiple of F0. Use the higher multiple for a tie. For each family, `sideband_offsets` also counts every absolute separation from a multiple in the range 0–24 kHz. Zero is a reference only. Count a separation at most once per case, omit missing frequencies and report the most frequent separation as `common_abs_hz` (the smaller one for a tie).
  - Check that pure 150 Hz and 190 Hz tones report `n/a`. The 190 Hz tone exposes rounding in the `f32` samples. With 10% amplitude modulation of the 150 Hz tone at 20 Hz, expect peaks at 130 and 170 Hz, each −26.02 dB, and −23.01 dB combined.
- **Tone.** For each harmonic at 250–2700 Hz, measure `20 log10(Aout / Atarget)`. Here `Aout` and `Atarget` are the output and target amplitudes. Remove the mean difference and take the root mean square over harmonics. A missing required harmonic fails the case. Compare against dry input using the same metric. Require lower mean error in each family and improvement in at least 80% of each family's cases. Report cases at or above 225 Hz separately. Check zero shift and each band in isolation as controls.
- **Tracking.** Switch broad profiles in listed order, wrapping to the first, after 0.5 seconds with continuous phase. Test F0 of 100, 120, 150, 180, 200 and 250 Hz and both shift directions. Compare with the same processor fed only the second profile. In 5 ms windows over 400 ms, locate the earliest boundary after which the root mean square difference stays within 10% of the reference level. Target a median at most 30 ms and maximum at most 50 ms. A non-settling case fails. Use consecutive, non-overlapping windows starting at the switch. Score the start of the first passing suffix. Require at least one window. Report all 48 cases, including the two middle values used for the median. The analysis window, filter history and smoothing overlap. Their sum does not measure output settling.
- **Smoothing control.** At each 2 ms update with a fixed valid target, the remaining fraction of a step is `0.6^n` after `n` updates. Verify 12.96% after 4 and 7.776% after 5. Use this check only for the estimator. Keep the output test independent.
- **Listening.** Randomize level-matched dry and processed recordings of consenting speakers. Include low and high voices, fast vowels, breath, sibilants, sudden starts, room noise and natural pitch glides. Check listener recognition of changed tone, intelligibility, pitch drift, flutter, clicks and harsh consonants. Keep the phrase and setting for each reproducible defect. A repeatable pitch jump, missing syllable or audible processing glitch fails the listening check. Synthetic scores alone cannot pass it.

The [filter tests](../../src/signal_tests.rs) measure the implemented kernel and impulse responses at all four rates. They also check every decimation phase, the smoothing curve for a fixed observation and the pole radii while controls move. The [streaming tests](../../tests/core.rs) render separate input changes at samples 31231 and 31232 across a block boundary and at samples 31271 and 31272 within a block. On a constant input, move a −6 dB gain step from sample 63 to 64 across two 64-frame blocks. In each run the first output difference must occur at the changed sample.

## Streaming and monitoring criteria

| Check | Method and target |
| --- | --- |
| Fixed delay | Warm up identical instances. Add 0.02 to input sample 31271 of one stream, counting from zero. First output difference above 0.000001 must be at the same index. Repeat across block boundaries. Verify a one-frame delayed control fails. Check the host report too. |
| Callback cost | Time each call including adapters. Exercise 32, 64, 128, 256 and 512 frames at each rate and layout. Record median, 99th percentile, maximum and overruns. For each claimed live setup require zero dropouts and zero deadline misses over 30 minutes under streaming load. |
| Monitor path | Use the [electrical measurement](monitoring.md) with at least 100 bursts per configuration. Target a 95th percentile onset delay at or below 10 ms for the 48 kHz, 64-frame reference setup. Require the known-delay control to recover its added delay within one frame. Record the correlation result separately. |
| Partitions | Re-render the same sample and event timeline in fixed and irregular blocks, including empty calls. Require maximum absolute difference at most 0.000001 for the same build. Stable neutral and bypass must copy finite samples exactly. |
| Stability | Test silence, impulses, full-scale sweeps, rapid extreme edits, bypass reversal, noise, resets and rate changes. Require finite output, no cross-channel audio leakage, bounded decay, silence flags matching output and no stale audio on restart. Inject each [fault](realtime.md) and verify its distinct response. |

## Rust and integration criteria

| Check | Evidence required |
| --- | --- |
| [Binary records](engine.md) | Compare Rust and native size, alignment and every offset on each target. Cross-call with sentinel values in each field. A changed field order must fail the comparison. |
| Buffer ownership | Check separate and in-place buffers, shared read-only input, null silent input, empty and maximum blocks, undersized state storage, invalid indices, misalignment and partial overlap. Verify guard bytes and untouched state on rejection. Use allocated test memory for all cases. |
| Scheduled values | Compare physical controls at every frame for duplicate points, adjacent steps, interrupted ramps, boundary endpoints, inactive flush, restored settings and same-block overrides. Force a full host event sink and verify gesture order on recovery. |
| Concurrency | Run delayed readers, rapid recalls and isolated instances. Require coherent generations, no overwritten pending slot, preserved transient warnings and no processor dependence on a live editor. Detect races and invalid borrows in separate instrumented builds. |
| Render restrictions | Instrument allocations, frees, locks, waits and system calls in Rust and native callbacks. The counter must detect a deliberately instrumented violation in a test process. Require zero violations in the normal path. Force unwinding in isolation and check containment, silence and instance disposal. |
| Filter response | Sweep the [analysis and audio filters](signal.md) at all stream rates. Require passband deviation ≤ 0.05 dB and the specified stopband attenuation. Check bell center gain, shelf endpoints and half gain in decibels at its corner to 0.01 dB. Check resonance pole radii against `exp(−πB/R)` for F1 (B = 150 Hz) and F2 (B = 190 Hz). Sweep bell centers from 100 to 3600 Hz in 100 Hz steps at ±3 and ±9 dB. Include 600 Hz as a low-frequency reference where the width is close to the nominal 210 Hz. Use the impulse response to locate both half-gain points in dB between DC and Nyquist. Require the measured width to match `R × atan(α) / π` within 0.00002 Hz. Check time-varying stability separately. |

The [ownership workflow](../../.github/workflows/ownership.yml) runs Miri on the in-place buffer check and [concurrency tests](../../tests/ownership.rs). A separate ThreadSanitizer build checks the Rust handoffs with the standard library instrumented. The native ThreadSanitizer build covers the [AUv2 scheduling test](../../tests/au_errors.mm) and its C++ and Objective-C++ code. These checks exercise specific interleavings on Apple silicon. They do not cover every host, schedule or native adapter.

## Editor and host criteria

Use the [editor acceptance conditions](editor.md) for every packaged target. Capture both locales at 100%, 125%, 150% and 200% where available. Inspect actual text bounds, pointer coordinates, visible focus, accessibility roles and values. Include a host that refuses resizing and a host with no display transport. Test with keyboard only and reduced motion. Confirm that control bounds and displayed values survive a refresh without overwriting an edit.

- Compare the [control reference](../editor.html#en) with the registry and the native view. Inspect silence, weak tracking, overload, bypass, startup, stale telemetry, rejected changes, bad input and latched mute. For the meter use amplitude 0, 0.5, 1 and 2. Require silence, −6.0, 0.0 and +6.0 dBFS respectively, and overload on the last two. Test warning expiry before and after the hold time.
- Count begin, change and end events for a click, held key, drag, cancellation and a detach during editing. Each effective edit gets one begin and one end. Read-only updates generate none. Switch instances during an outstanding notification and verify the other instance is untouched.
- Focus every control in both languages with bypass off and on. Sample the ring and the underlying surface. Require at least 3 to 1 in each case. Check meter boundaries at −36, −24, −12, −6 and 0 dBFS against the segment grid.
- At 499 ms retain the latest record. At 500 ms without a new sequence show unavailable data, even if the old record was read again. Confirm standby on explicit stop or sleep, including immediate wake. Deliver a delayed old record and then a new one. Only the new one may restore numbers. Stop and wake while muted and check that only a confirmed reset or new start clears the fault.
- Stop the display consumer while audio continues. On resume discard stale records. Inject a fault with bypass active and check for silent output, visible status when delivery resumes and no recovery until a valid restart. Test failed restoration during automation. Compare output and event order with and without a view.

## Format and session criteria

For the [plug-in formats](formats.md), validate VST® 3 with its software development kit validator, AUv2 with `auval` and CLAP with `clap-validator`. For each [target](formats.md) also exercise a native host. Record host version, architecture, actual rate and block distribution. Load the packaged build, use both channel layouts, edit without an open window, open and close the editor, automate a ramp across calls and restore a saved session after a host restart.

- Request 32 and 192 kHz, 48000.5 Hz and a non-finite rate before activation and after stopping a valid stream. Check each [format error](formats.md), the visible rejection where delivered and an out-of-order render with bypass on and off. Verify silence only in valid output spans, intact guard bytes and unchanged settings. Reopen at 48 kHz with clean histories. Probe an unsupported rate during a valid stream and verify no change.
- Build [state payloads](parameters.md) with distinct identifiers and finite valid values. Accept 0, 255 and 256 records of exactly 8, 3068 and 3080 bytes respectively. Check defaults at 0. Reject 257 records even at exactly 3092 bytes, a count of `0xffffffff` with only a header, and either length error of 1 byte at 256 records. Require −3 and no partial changes. Include a known changed value in the first record of every nonempty list.

Compare decoded controls and the rendered test phrase against the common engine. Test missing and unknown fields, repeated keys, invalid numbers, short streams and oversized data. Check that rejected loads preserve all prior values. Run two instances with distinct settings and remove one during playback. A validator pass alone does not establish a working live route.

---

VST is a registered trademark of Steinberg Media Technologies GmbH.
