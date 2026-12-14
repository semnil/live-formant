# Build and try Live Formant

[日本語](../ja/build.md) · [Basic design](../../README.md)

## Build the effects

Use a native Apple silicon Mac with Xcode and its command line tools, or a Windows x64 development shell with Visual Studio 2022, MSVC and the Windows SDK. Install CMake 3.25 or newer and Rust through rustup. The repository selects Rust 1.96.0. The minimum macOS build target is 13.0. The build machine needs network access on the first run. The effect works offline.

Run these commands at the repository root. Use a separate build directory per platform. The default build produces release plug-ins and a small test host. CMake puts the bundles in `build/plugins` and leaves installed plug-ins untouched.

```sh
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build --config Release --parallel 2
ctest --test-dir build -C Release --output-on-failure -j 1
```

[Kit definitions](../../cmake/Kits.cmake) pin the VST3 SDK 3.8.1, AudioUnitSDK 1.4.0 and CLAP 1.2.11 by commit and archive digest. CMake populates `build/kits`. To use an existing unpacked set, supply `-DLF_SDK_DIR=<directory>` with the same layout. Use a fresh directory after changing revisions. [Cargo.lock](../../Cargo.lock) pins the Rust dependency versions. On macOS, maintainers with bindgen-cli 0.72.1 and cbindgen 0.29.2 can run `sh scripts/check-bindings.sh` to compare the generated interfaces with the checked-in ones.

## Load one format

Close the host before copying. Pick one format that the host supports. On macOS copy the whole bundle into the matching user directory. Create the directory if absent. On Windows copy the VST3 bundle or CLAP file to a matching plug-in directory that the host scans. Keep the supplied license notices. Local macOS builds use an ad hoc signature and have no notarization ticket.

| File | macOS user directory | Windows |
| --- | --- | --- |
| `Live Formant.vst3` | `~/Library/Audio/Plug-Ins/VST3/` | Bundle with `Contents/x86_64-win` |
| `Live Formant.component` | `~/Library/Audio/Plug-Ins/Components/` | — |
| `Live Formant.clap` | `~/Library/Audio/Plug-Ins/CLAP/` | Single file |

1. Start the host, rescan effects and insert **Live Formant** on one mono or stereo voice track. Set the session to 44.1, 48, 88.2 or 96 kHz. Start at 48 kHz with a 64-frame buffer if the audio device can sustain it.
2. Start with recorded speech. All controls start at zero, with bypass off. Set Formant 1 to +1.25 semitones and Formant 2 to −0.80. Leave brightness at 0 dB. Reduce output gain if the overload warning appears. Bypass restores the original level.
3. For a microphone use [one monitoring path](monitoring.md). The effect opens no audio device. The host supplies the input and routes the result. Some hosts offer only generic controls or omit meter data. A VST3 host without data exchange can still process audio and edit all five controls.

## Repeat the checks

```sh
cargo test --locked --release -j 2 -- --test-threads=2
cargo run --locked --release -j 2 --example verify
```

The [synthetic test](../../examples/verify.rs) generates the two families in the [verification plan](verification.md). It checks pitch by two methods, compares harmonic amplitudes to the target and prints all 48 transitions. The [host](../../tests/host.cpp) loads each packaged image in a separate process. It uses generated input without opening an audio device. Set `LF_BENCH=1` for `ctest --test-dir build -C Release -V -R "^clap$"` to time 1,000 calls after 100 warm-up calls per combination of rate, channel count and block length. These timings measure callback cost. Measure the complete monitor path separately.

On macOS the test host [monitors](../../tests/render_probe.cpp) calls during rendering in all three packaged formats. A positive control deliberately triggers allocation, release, locking, waiting and I/O. The test fails if any monitored call occurs during the measured render paths. Coverage is limited to the named functions on the calling thread.

## Scope of the measurements

A local Apple silicon build on macOS 27.2.1 passed the test host's audio, state, latency-reporting and editor checks for all three formats. The Steinberg validator passed 47 tests. The CLAP validator passed 33 tests, skipped 10 and failed `process-varying-sample-rates` at 8 kHz. [Stream negotiation](formats.md) rejects rates outside the four listed above. No result here establishes Windows host compatibility, Apple validation with `auval`, a live streaming session or subjective sound quality.

| 48 kHz synthetic check | Result |
| --- | --- |
| Broad peaks | 96/96 improved. Mean error fell from 9.40 to 4.48 dB. |
| Cascaded resonators | 60/64 improved. Mean error fell from 4.77 to 2.37 dB. At 225 Hz and above, 28/32 improved. |
| Maximum absolute F0 error across 160 cases | 0.00 Hz on the 0.01 Hz grid and 0.0029 Hz by waveform repetition |
| Settling across 48 changes | Middle pair 25 and 25 ms, median 25 ms, maximum 30 ms |
| Strongest sideband, broad peaks | −24.57 dB at 1130 Hz. Total −22.42 dB. F0 90 Hz, centers 730 and 1350 Hz, shifts +3 and −3 semitones. |
| Strongest sideband, cascaded resonators | −32.93 dB at 655 Hz. Total −29.61 dB. F0 105 Hz, centers 670 and 1590 Hz, shifts +2 and −2 semitones. |

The [sideband check](verification.md) compares the strongest nonharmonic component with the strongest harmonic. The total compares nonharmonic power with harmonic power in that same case. The largest input peak ratio was −166.05 dB. All 160 input peaks fell below the reporting floor, so their frequencies appear as `n/a`.

The multiple of F0 nearest the peak can differ from the one that explains its position. At F0 90 Hz, the 1130 Hz peak is 40 Hz below 1170 Hz and 500 Hz above 630 Hz. At F0 105 Hz, the 655 Hz peak is 25 Hz above 630 Hz and 500 Hz below 1155 Hz. A peak landed at `n × F0 ± 500 Hz` for a nonnegative integer `n` in 84/88 broad-peak cases and 50/62 resonator cases with a reported frequency. The floor excluded 8 of 96 and 2 of 64 cases respectively.

The main source of these sidebands was variation in filter coefficients during the [2 ms analysis and adjustment cycle](signal.md). In a temporary build with both intervals set to 2.5 ms, the most common separation moved to 400 Hz (77/80 and 57/62). The largest peak reached −20.61 dB. In a separate check, holding the filter targets fixed for the second half of the two peak cases in the table put both peaks below the reporting floor. These measurements do not establish audibility on speech or change the acceptance criteria.

Of the four cases without improvement, both 225 Hz cases with centers at 320 and 2350 Hz returned the original samples at shifts of −2 and +2 semitones. The other two had higher error at 315 Hz. With centers at 320 and 2350 Hz and a −2 semitone first shift, error rose from 2.944 to 2.975 dB. With centers at 560 and 1150 Hz and a +2 semitone first shift, it rose from 4.273 to 4.936 dB. Listen at the intended pitch and compare at matched loudness before using the effect on air.

---

VST is a registered trademark of Steinberg Media Technologies GmbH.
