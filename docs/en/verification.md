# Verification plan

[日本語](../ja/verification.md) · [Basic design](../../README.md)

These are engineering acceptance targets. No line in this plan certifies a shipped build. Record the input, settings, build identity and observed result for each run. A missing control or measurement leaves that check unqualified.

## Reproducible voiced inputs

Generate one second at 48 kHz. Denote the fundamental frequency by F0 and the first two formant centers by F1 and F2. Sum sine waves at `x = k × F0` below 6000 Hz for positive integers `k`, with phase `0.7 × k²` radians. Use the amplitudes below. Generate the target independently by multiplying the first center by `2^(s/12)` and the second by `2^(−s/12)`. Keep F0, the higher centers, bandwidths and phases unchanged. Use the matching opposite shifts on the plug-in. Leave brightness and gain neutral and bypass off.

| Family | F0 in Hz | First and second centers in Hz | Shift s in semitones |
| --- | --- | --- | --- |
| Broad peaks | 90 through 200 in steps of 10 | (600, 1800), (380, 2250), (730, 1350), (480, 1200) | −3, +3 |
| Cascaded resonators | 105 through 315 in steps of 30 | (470, 2050), (670, 1590), (320, 2350), (560, 1150) | −2, +2 |

For broad peaks use `G(c) = exp(−0.5 × ((x − c)/115)²)`. For the other family use the [resonance polynomial](signal.md) with bandwidth `b` and define `A(c,b) = abs(P(c,1)/P(c,exp(i × 2πx/R)))`. Here `i` is the imaginary unit and `R` is the sample rate.

```text
broad(k)   = 0.04 × (1 + 11G(F1) + 16G(F2) + 8G(3100) + 6G(3950)) / k
cascade(k) = 0.014 × A(F1,90) × A(F2,130) × A(2900,170) × A(4050,250) / k^1.12
```

## Signal criteria

- **Pitch.** Over the last 0.5 seconds, use a Hann window and search for the fundamental on a 0.01 Hz grid. Independently estimate the period from waveform repetition with sub-sample interpolation. Require both errors below 0.1 Hz for every steady input. Check the detector with a deliberately detuned input and an octave error. Include a wide search for octave errors. Report unexpected sidebands separately.
- **Tone.** For each harmonic at 250–2700 Hz, measure `20 log10(Aout / Atarget)`. Here `Aout` and `Atarget` are the output and target amplitudes. Remove the mean difference and take the root mean square over harmonics. A missing required harmonic fails the case. Compare against dry input using the same metric. Require lower mean error in each family and improvement in at least 80% of each family's cases. Report cases at or above 225 Hz separately. Check zero shift and each band in isolation as controls.
- **Tracking.** Switch broad profiles in listed order, wrapping to the first, after 0.5 seconds with continuous phase. Test F0 of 100, 120, 150, 180, 200 and 250 Hz and both shift directions. Compare with the same processor fed only the second profile. In 5 ms windows over 400 ms, locate the earliest boundary after which the root mean square difference stays within 10% of the reference level. Target a median at most 30 ms and maximum at most 50 ms. A non-settling case fails.
- **Listening.** Randomize level-matched dry and processed recordings of consenting speakers. Include low and high voices, fast vowels, breath, sibilants, sudden starts, room noise and natural pitch glides. Check listener recognition of changed tone, intelligibility, pitch drift, flutter, clicks and harsh consonants. Keep the phrase and setting for each reproducible defect. A repeatable pitch jump, missing syllable or audible processing glitch fails the listening check. Synthetic scores alone cannot pass it.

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
| Filter response | Sweep the [analysis and audio filters](signal.md) at all stream rates. Require passband deviation ≤ 0.05 dB and the specified stopband attenuation. Check bell center gain, shelf endpoints and half gain in decibels at its corner to 0.01 dB. Check pole radii and time-varying stability separately. |

## Editor and host criteria

Use the [editor acceptance conditions](editor.md) for every packaged target. Capture both locales at 100%, 125%, 150% and 200% where available. Inspect actual text bounds, pointer coordinates, visible focus, accessibility roles and values. Include a host that refuses resizing and a host with no display transport. Test with keyboard only and reduced motion. Confirm that control bounds and displayed values survive a refresh without overwriting an edit.

- Compare the [control reference](../editor.html#en) with the registry and the native view. Inspect silence, weak tracking, overload, bypass, startup, stale telemetry, rejected changes, bad input and latched mute. For the meter use amplitude 0, 0.5, 1 and 2. Require silence, −6.0, 0.0 and +6.0 dBFS respectively, and overload on the last two. Test warning expiry before and after the hold time.
- Count begin, change and end events for a click, held key, drag, cancellation and a detach during editing. Each effective edit gets one begin and one end. Read-only updates generate none. Switch instances during an outstanding notification and verify the other instance is untouched.
- Stop the display consumer while audio continues. On resume discard stale records. Inject a fault with bypass active and check for silent output, visible status when delivery resumes and no recovery until a valid restart. Test failed restoration during automation. Compare output and event order with and without a view.

## Format and session criteria

For the [plug-in formats](formats.md), validate VST® 3 with its software development kit validator, AUv2 with `auval` and CLAP with `clap-validator`. For each [target](formats.md) also exercise a native host. Record host version, architecture, actual rate and block distribution. Load the packaged build, use both channel layouts, edit without an open window, open and close the editor, automate a ramp across calls and restore a saved session after a host restart.

Compare decoded controls and the rendered test phrase against the common engine. Test missing and unknown fields, repeated keys, invalid numbers, short streams and oversized data. Check that rejected loads preserve all prior values. Run two instances with distinct settings and remove one during playback. A validator pass alone does not establish a working live route.

---

VST is a registered trademark of Steinberg Media Technologies GmbH.
