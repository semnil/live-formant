# Formats and builds

[日本語](../ja/formats.md) · [Basic design](../../README.md)

## Language boundaries

Rust owns the [engine and editor model](engine.md). The table allocates work by interface. C++ denotes the binding to the selected software development kit (SDK). No second implementation of the filters, parameter conversions, editor rules or state codec lives there.

| Target | Entry and ownership | Native boundary |
| --- | --- | --- |
| Virtual Studio Technology 3 (VST® 3) | SDK C++20 processor and edit controller | Bus and event readers, component streams, host gestures, embedded view |
| Audio Unit version 2 (AUv2) | AudioUnitSDK 1.4 with C++23 | Component, properties, scheduled events and Cocoa view factory |
| CLever Audio Plugin (CLAP) | Rust `cdylib` with the CLAP C calling convention | Bindings generated from the pinned C headers. Check table sizes, calling convention and exported data symbol. |
| Windows x64 | Rust with Windows bindings | A Win32 child window, Direct2D drawing, DirectWrite text and UI Automation accessibility |
| macOS on Apple silicon | Objective-C++ view bridge | AppKit view and event dispatch, Core Graphics drawing, native text and accessibility |

All editors run on the host's main thread. Each maps the same [logical scene and input actions](editor.md) to its parent. Native units are physical pixels for Windows and points for macOS. Multiply by the negotiated Windows scale exactly once. On macOS apply backing scale only to rasterization.

## Stream negotiation

Check the host rate against the [stream contract](realtime.md) before converting to integer hertz. Reject fractional, non-finite and unsupported rates without rounding or resampling. A rejected capability probe leaves a working stream intact. After a failed start the host controls routing outside the plug-in. Retry with a supported configuration and fresh histories.

| Format | Rejection point |
| --- | --- |
| VST3 | Return `kResultFalse` from `setupProcessing`. Invalidate the previous setup while stopped. A later `setActive(true)` can activate the component without creating an audio engine. Both `setProcessing(true)` and `process` fail until successful setup and activation. |
| AUv2 | Reject the rate in `ValidFormat` for both the stream format and sample rate properties. Check both buses again at initialization. Return `kAudioUnitErr_FormatNotSupported` for unsupported or mismatched rates. |
| CLAP | Return `false` from `activate`. Do not start processing. |

Relay confirmed stops, sleep eligibility, failed starts and restarts to the [view](engine.md) when the controller can observe them. Deliver local audio-side changes through a preallocated nonblocking status slot. An isolated controller without a notification path uses unavailable data. Never infer a stop from the host transport position.

## VST3

Produce a `.vst3` bundle. Expose a main audio effect bus in each direction. Support `kSample32` and negotiate the [stream layouts](realtime.md) before activation. Bind stable processor and controller class identities in the build metadata. Return zero from `getLatencySamples` and the decay limit in frames from `getTailSamples`.

Read `IParameterChanges` by parameter identifier. Interpolate continuous points from the previous block's final value at offset −1. Carry the last value through gaps. Treat bypass as a step with the bypass flag. Accept parameter-only calls without touching audio. Report channel silence from actual output. Persist the common payload through the component stream and use `setComponentState` to synchronize the controller.

Supply an embedded `IPlugView` for the native editor. Bracket user gestures with `beginEdit`, `performEdit` and `endEdit`. Keep processing valid with separate processor and controller instances and during editor detach and reattach.

Accept `kPlatformTypeHWND` or `kPlatformTypeNSView` on the respective systems. Report a fixed view size, implement `IPlugViewContentScaleSupport` on Windows and request a new frame size when scale changes. Commit an accepted host size on `onSize`. Release capture, the timer and child view on `removed`. Never pass a processor pointer to the controller.

Use a host `IDataExchangeHandler` queue when offered. Open after connection and before activation, use non-waiting block acquisition in processing and close after deactivation. Use the fixed [display record](engine.md) size. After `setProcessing(true)`, send an all-zero transport block before the next reading. Retry on the next nonempty call if the queue is full. Treat a zero sequence and frame count as a reset notification. Clear old warnings and readings. Forward the current stream state on every attachment. Deliver on the main thread. Retain accumulated peaks if a block is unavailable. A missing or stale feed gives the editor an explicit unavailable state. Parameters and gestures remain usable.

## AUv2

Produce a `.component` bundle of type `aufx`. Register a stable manufacturer, subtype and factory. Use one input and one output element. Negotiate separate float planes. Accept either interleaving flag for mono. Honor the maximum frames per slice. Keep pull, in-place, silence and reset behavior consistent with the shared engine.

If `RenderBus` fails, return the original error, including any error from the upstream unit. Zero the verified writable spans of the original output buffers and set `kAudioUnitRenderAction_OutputIsSilence`. A failed render must leave the host free to retry at the same timestamp.

Publish the five parameter names as both UTF-8 and `CFString`. Keep the current user preset name in the AU class-info dictionary. Use `Untitled`, the name of a new instance, if the name is missing on save or restore. Validate the common settings and any supplied name before applying either. After a successful restore, notify the host once through `kAudioUnitProperty_PresentPreset`.

Expose global controls in physical units. Feed immediate and scheduled parameter events into one timeline. Carry ramp progress through render slices. Route `kAudioUnitProperty_BypassEffect` to the common bypass transition and prevent a second abrupt bypass in the wrapper. Place the common payload in the class-info property list, preserving component identification. Expose the editor through the Cocoa view factory.

Route `kAudioUnitResetSelect` to an atomic request. Only the render thread resets the SDK timestamp and engine in `RenderBus`. Validate an entire scheduled batch before writing it. Use `AUParameterListenerNotify` for host bypass changes. A state restore ends a drag only on success. Reset and initialization leave gestures intact.

Keep `kAudioUnitProperty_CocoaUI` and `AudioUnitCocoaViewInfo` on the global scope. Bind an editor to the supplied audio unit, without assuming it shares the processor address space. Use host parameter notifications and edit gestures. Read one vendor display property on the view thread only. A refused property yields unavailable telemetry. Detach listeners before releasing the view. Keep the audio unit alive independently. Make one bypass owner by handling the property in the adapter and routing even bypassed buffers through the shared engine.

Report zero seconds in `kAudioUnitProperty_Latency`. Advertise tail support and convert the frame bound to seconds at the active rate. This target is a macOS AUv2 component. An AUv3 app extension has a different package and lifecycle and is outside this target.

## CLAP

Produce a `.clap` module on Windows and bundle on macOS. Export `clap_entry` and expose a stable plug-in identifier through the factory. Implement audio ports and configuration, parameters, state, latency, tail and embedded editor extensions. Offer the native `win32` or `cocoa` window interface.

Validate the complete host list before sending queued edits from `process` or `flush`. Apply editor values at frame zero, then host events at their offsets. After a successful restore discard older unsent edits while completing gestures the host saw begin. Signal a successful reset even when the stream stays active.

Use frame offsets on global parameter value events. Set the bypass attribute on the common switch. Do not advertise per-note control or modulation. Use `process` for timed events and `flush` for parameter exchange without a timeline. Return queued editor gestures to the host through the output event list. Handle short reads and writes on the state stream. Report latency and tail in frames. Return `CLAP_PROCESS_SLEEP` only after the tail is empty and no events need delivery. Mark standby until processing resumes. The host may call again immediately.

Embed with `create`, `set_parent`, `show`, `hide` and `destroy`. Reject floating views and report a fixed size. Apply `set_scale` on Windows. Read local display snapshots on the main thread. From that thread request a parameter flush for pending edits. Reserve space for gesture end before beginning a gesture. If host output refuses an event, retain the unaccepted suffix in order and request another exchange from the main thread. Keep the last unsent value per active gesture when capacity is tight. Reject a new gesture visibly if its boundaries cannot be reserved. Do not discard the final value or duplicate accepted events.

## Build and distribution checks

Cargo builds and tests the Rust workspace with the locked dependency graph. The core has no plug-in SDK, window toolkit or third-party signal dependency. Pin the Rust toolchain, generated bindings, SDK revisions and target architecture in the build inputs. Generate C declarations from the interface definitions and compare layouts on both platforms. The native host build uses CMake to invoke Cargo for the matching target and profile.

- For VST3 and AUv2 link one Rust `staticlib` with all required Rust modules per final image. Link the target's native runtime libraries once. Export only the required host entry points.
- For CLAP build the Rust `cdylib` with the platform view bridge where needed. Package the actual library in the target form and check `clap_entry` in the shipped image.
- Build with `x86_64-pc-windows-msvc` or `aarch64-apple-darwin`. A missing kit fails its requested target. Avoid installing to a global plug-in folder during tests. Keep dependency caches and outputs separate from source.

| Platform | Build inputs | Package check |
| --- | --- | --- |
| Windows x64 | Rust, Microsoft C++ tools, Windows SDK and requested format headers | Inspect imports and architecture, scan the packaged module and open the view in a matching host |
| macOS on Apple silicon | Rust, Xcode tools, frameworks and requested format kits | Inspect bundle architecture, registration, embedded code and signature, then scan in a native host |

Keep format identities consistent between builds. Include applicable notices from the exact distribution inputs. For direct macOS distribution, sign nested code first, sign the outer package, submit for notarization, attach the ticket to a supported container and check the distributed copy. The [verification plan](verification.md) applies to the packaged artifact.

The [build workflow](../../.github/workflows/build.yml) runs the [VST3 session test](../../tests/host_session.py) in two processes using the [pinned Pedalboard version](../../tests/host-requirements.txt) at 48 kHz with a requested buffer of 64 frames. It compares all settled mono and stereo samples after the host has delivered edits. It checks the [CLAP validator report](../../tests/validate_clap.py) against the exact rejection at 8 kHz and the skipped tests for each system. [AU validation](../../tests/validate-au.sh) uses a fresh GitHub-hosted macOS runner. These checks do not exercise a physical monitoring route. See the [end-to-end measurement procedure](monitoring.md#end-to-end-check).

---

VST is a registered trademark of Steinberg Media Technologies GmbH.
