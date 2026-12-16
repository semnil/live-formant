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

If files in `build/plugins` are missing or older than their inputs, repeat `cmake --build build --config Release --parallel 2`. The default build restores the affected plug-ins and license files. On macOS, Ninja rebuilds the bundle as a unit. The default Unix Makefiles generator checks the executable, `Info.plist` and `_CodeSignature/CodeResources` separately. Both generators sign the affected bundle after copying the required files. An unchanged build can still check Rust dependencies and SDK sources, but skips copying and signing.

[Kit definitions](../../cmake/Kits.cmake) pin the VST3 SDK 3.8.1, AudioUnitSDK 1.4.0 and CLAP 1.2.11 by commit and archive digest. CMake populates `build/kits`. To use an existing unpacked set, supply `-DLF_SDK_DIR=<directory>` with the same layout. Use a fresh directory after changing revisions. [Cargo.lock](../../Cargo.lock) pins the Rust dependency versions. On macOS, maintainers with bindgen-cli 0.72.1 and cbindgen 0.29.2 can run `sh scripts/check-bindings.sh` to compare the generated interfaces with the checked-in ones.

## Verify a distribution archive

Use Python 3.11 or later and a fresh output directory. The [packaging tool](../../scripts/package.py) compares each notice with the source used for the build, checks the file list and reopens every plug-in from an extracted copy. It inspects architecture, dependencies and entry points on each platform, plus macOS registration and signatures. Cargo.toml supplies the version for every format. The [archive workflow](../../.github/workflows/packages.yml) keeps each ZIP and its SHA-256 checksum for seven days. The Apple silicon ZIP has an ad hoc signature for tests. The Windows x64 ZIP has no Authenticode signature.

On both platforms, CTest and the packaging tool use the test host to compare the `PClassInfo2.version` values for the VST3 processor and controller with `Cargo.toml`.

Before packaging, the [recovery check](../../scripts/check_rebuild.py) moves `build/plugins` aside and rebuilds it. Every relative path and SHA-256 digest must match the first build. Another build must preserve the contents and modification times. On macOS it must also skip `codesign`. The check then replaces the AUv2 `Info.plist` and VST3 `_CodeSignature/CodeResources` on macOS with backdated files of different contents. A rebuild must restore all original digests. The packaging tool checks the rebuilt files.

To repeat the archive workflow locally, run the [checker tests](../../scripts/test_check_rebuild.py) and the recovery check after building.

```sh
python3 -B scripts/test_check_rebuild.py
python3 -B scripts/check_rebuild.py build
```

The command below uses `build/kits`. If you configured CMake with `-DLF_SDK_DIR=<directory>`, pass the same directory to the packaging tool by appending `--kits <directory>`.

```sh
python3 scripts/package.py build dist
```

## Dependency updates

[Dependabot](../../.github/dependabot.yml) checks Cargo, GitHub Actions and the [Python host packages](../../tests/host-requirements.txt) daily at midnight in Tokyo. The [auto-merge job](../../.github/workflows/dependabot-auto-merge.yml) enables automatic merging only for a patch or minor update in a single verified Dependabot commit. Major updates and unclassified changes need manual review.

Group version updates to `windows` and `windows-numerics` in one pull request when both are available. The editor and Direct2D must use the same `Vector2` type.

Require `native (macos-15)`, `native (windows-2025)`, `codecov/project` and `auto-merge` for pull requests to `main`. The first two jobs build and test the plug-ins. A merge made with `GITHUB_TOKEN` does not start the push workflows. Prepare a release from a subsequent `main` commit that passes the push checks below.

## Prepare a draft release

Use [Prepare a draft release](../../.github/workflows/release.yml) on `main`. Enter the exact tag for the version in `Cargo.toml`, for example `v0.1.0`. Leave `create_draft` off for a rehearsal. The selected commit must still be the tip of `main`, with successful push runs for the build, memory, measurement and archive workflows and no existing tag or release for that version. Pull requests that change the release scripts run a rehearsal with generated test inputs and freshly built archives.

1. The rehearsal checks the two archives, builds a disk image on a disposable Mac, mounts it read-only, compares files and verifies the bundle signatures. It has no signing credentials and creates no release.
2. For a signed run, provide repository secrets `MACOS_SIGNING_CERT` (Base64 Developer ID Application PKCS#12), `MACOS_SIGNING_CERT_PASSWORD`, `MACOS_NOTARIZATION_USERNAME`, `MACOS_NOTARIZATION_PASSWORD` (app-specific) and `MACOS_NOTARIZATION_TEAM_ID`. Use GitHub's secret settings. Keep credentials out of issues, logs and the repository. Require one matching signing identity.
3. Enable `create_draft` only to prepare a real draft. The [Mac script](../../scripts/release-mac.sh) signs all three bundles and the disk image, waits for Apple to accept the image, staples the ticket and checks the mounted copy. The [draft script](../../scripts/release.py) rechecks the revision, uploads the DMG, Windows ZIP and `SHA256SUMS`, then verifies the draft status, commit and remote hashes. Windows has no Authenticode signature.
4. A failure during upload can leave a partial draft. Inspect it before retrying. The workflow never publishes a release or replaces an existing one. Review the three assets, release notes and [live measurements](verification.md) before manual publication.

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

The [synthetic test](../../examples/verify.rs) generates the two families in the [verification plan](verification.md). It checks pitch by two methods, compares harmonic amplitudes to the target and prints all 48 transitions. The [host](../../tests/host.cpp) loads each packaged image in a separate process. It uses generated input without opening an audio device. Set `LF_BENCH=1` in the environment and run `ctest --test-dir build -C Release -V -j 1 -R "^(clap|vst3|au)$"` to time the packaged effects. Each packaged format processes 100 warm-up and 1,000 timed blocks per combination of rate, channel count and block length. The host checks for finite, non-silent output and a change from the input. It reports the median, 99th percentile, maximum, block budget in microseconds and overrun count. CI checks the [timing matrix](../../scripts/check-timings.py) and reports overruns on shared runners. Measure the complete monitor path separately.

The test host monitors calls during rendering in each packaged format on [macOS](../../tests/render_probe.cpp) and [Windows](../../tests/windows_probe.cpp). On Windows only the test host links Microsoft Detours, pinned by revision and archive digest in [Tests.cmake](../../cmake/Tests.cmake). The probe runs inside that process and records only categories on the calling thread. It covers the functions named in each source file. Positive controls trigger allocation, release, locking, waiting and I/O, then check for allocations during plug-in preparation. A monitored call during a measured render fails the test.

## Scope of the measurements

A local Apple silicon build on macOS 27.2.1 passed the test host's audio, state, latency-reporting and editor checks for all three formats. The Steinberg validator passed 47 tests. The CLAP validator passed 33 tests, skipped 10 and failed `process-varying-sample-rates` at 8 kHz. [Stream negotiation](formats.md) rejects rates outside the four listed above. No result here establishes Windows host compatibility, Apple validation with `auval`, a live streaming session or subjective sound quality.

| 48 kHz synthetic check | Result |
| --- | --- |
| Broad peaks | 96/96 improved. Mean error fell from 9.40 to 4.30 dB. |
| Cascaded resonators | 60/64 improved. Mean error fell from 4.77 to 2.29 dB. At 225 Hz and above, 28/32 improved. |
| Maximum absolute F0 error across 160 cases | 0.00 Hz on the 0.01 Hz grid and 0.0017 Hz by waveform repetition |
| Settling across 48 changes | Middle pair 30 and 30 ms, median 30 ms, maximum 40 ms |
| Strongest sideband, broad peaks | −49.92 dB at 1140 Hz. Total −50.59 dB. F0 160 Hz, centers 730 and 1350 Hz, shifts +3 and −3 semitones. |
| Strongest sideband, cascaded resonators | −56.80 dB at 1445 Hz. Total −56.97 dB. F0 135 Hz, centers 670 and 1590 Hz, shifts +2 and −2 semitones. |

The [sideband check](verification.md) compares the strongest nonharmonic component with the strongest harmonic. The total compares nonharmonic power with harmonic power in that same case. The largest input peak ratio was −166.05 dB. All 160 input peaks fell below the reporting floor, so their frequencies appear as `n/a`.

The strongest peak was at `n × F0 ± 500 Hz` for a nonnegative integer `n` in 83/88 broad-peak cases and 43/62 resonator cases with a reported frequency. The floor excluded 8 of 96 and 2 of 64 cases respectively. The nearest harmonic can differ from the one that explains the 500 Hz offset. At F0 160 Hz, 1140 Hz is 20 Hz above 1120 Hz and 500 Hz above 640 Hz. At F0 135 Hz, 1445 Hz is 40 Hz below 1485 Hz and 500 Hz above 945 Hz.

Before averaging, the strongest peaks reached −24.57 dB at F0 90 Hz (centers 730 and 1350 Hz, shifts +3 and −3 semitones) and −32.93 dB at F0 105 Hz (centers 670 and 1590 Hz, shifts +2 and −2 semitones). Moving the analysis and adjustment interval from 2 to 2.5 ms shifted the most common offset to 400 Hz (77/80 and 57/62). The largest peak reached −20.61 dB. Holding the filter targets fixed in the second half of the original two cases put both peaks below the reporting floor.

The [2 ms updates](signal.md) turned fluctuations in the estimated centers and confidence into changes in the filter targets. Averaging five autocorrelations before finding peaks reduced the strongest sideband in those same two cases to −64.15 and −70.87 dB. The median settling time rose from 25 to 30 ms and the maximum from 30 to 40 ms. The sideband measurements do not establish audibility on speech or affect pass or fail.

The four `timbre` lines describe the resonator cases that did not improve. Each line summarizes the second half of the signal. `max_abs_applied` gives the largest absolute shift in semitones for each band. `flags` combines the display flags from all blocks in that interval using bitwise OR.

The engine [scales each shift by peak confidence and checks the spacing between the two peaks](signal.md). In these four cases, zero confidence held one or both bands in place. The spacing check made no further adjustment. The [editor](editor.md) indicates limited tracking with “Reduced shift”.

- At 225 Hz with centers at 320 and 2350 Hz, we requested −2 or +2 semitones for the first band and the opposite shift for the second. Both bands stayed at zero (`max_abs_applied=[0, 0]`, `flags=0x6`). Every output sample matched the input.
- At 315 Hz, only the first band moved by the requested two semitones (`max_abs_applied=[2, 0]`, `flags=0x4`). With the second band fixed, error rose from 2.944 to 2.975 dB for centers at 320 and 2350 Hz (−2 semitones on the first band) and from 4.273 to 4.936 dB for centers at 560 and 1150 Hz (+2 semitones on the first band).

Listen at the intended pitch and compare at matched loudness before using the effect on air.

---

VST is a registered trademark of Steinberg Media Technologies GmbH.
