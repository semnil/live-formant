# Rust engine and native interface

[日本語](../ja/engine.md) · [Basic design](../../README.md)

## Responsibilities

```mermaid
flowchart LR
    Host["Host"] --> Adapter["Format adapter"]
    Adapter --> Guard["Validated calls"]
    Guard --> Engine["Rust engine"]
    Engine --> Signal["Filters and tracker"]
    Engine --> Report["Display records"]
    Report --> View["Rust editor model"]
    View --> Platform["Native view"]
    Platform --> View
    View --> Adapter
    Registry["Parameters and codec"] --> Engine
    Registry --> View
```

| Rust unit | Inputs and outputs | Restriction |
| --- | --- | --- |
| `signal` | One frame of input, smoothed controls and private histories produce one output frame | Safe Rust, binary64 arithmetic, binary32 audio ports. No host types. |
| `parameters` | Registry, physical values, ramps, snapshots and [state bytes](parameters.md) | One definition for both host and editor. Serialization runs on the control side. |
| `engine` | Validated configuration, stream data and events produce output and status | Single audio owner per instance. No global mutable processing state. |
| `editor` | Requested settings, [display records](editor.md) and input actions produce a logical scene and gesture requests | No direct reference to the engine or microphone. Can exist in a different process. |
| `bridge` | C-compatible records, handles, queues and native callbacks | Confine `unsafe` to audited pointer, synchronization and system bindings. Document the lifetime and exclusion proof at each use. |

Use Rust edition 2024. Forbid unsafe code in the safe units. [Format adapters](formats.md) own SDK objects, negotiate layouts, translate the host's time convention and call the same Rust operations. A Rust adapter calls the safe surface after validating its host pointers.

## Binary records

The record prefix `LF` stands for Live Formant. Use the C application binary interface (ABI) on the [target architectures](formats.md). Export functions with `extern "C"`. Shared records use `repr(C)` and natural alignment. Do not pass a Rust reference, slice, string, enum, C++ object or allocator over this boundary. Unsigned integers and IEEE floating-point values have the bit widths shown. The leading size is in bytes. Pointers are 8 bytes. Align `LFConfig` to 4 bytes and other records to 8. These are in-memory layouts. The codec only produces or consumes bytes. Storage belongs to the host.

```text
LFParameter 32 id:u32  unit:u32  minimum:f64  maximum:f64  initial:f64
LFConfig  16   rate:u32  max_frames:u32  channels:u32  reserved:u32
LFEvent   32   offset:u32  id:u32  kind:u32  duration:u32  start:f64  target:f64
LFBlock   56   frames:u32  silent_in:u32  count:u32  reserved:u32
               input:[*const f32;2]  output:[*mut f32;2]  events:*const LFEvent
LFDisplay 48   sequence:u64  flags:u32  silent_out:u32  applied:[f64;2]  peak:f64
               rate:u32  frames:u32
```

CTest runs [the layout check](../../examples/check_abi.rs) against the [native executable](../../tests/abi.cpp) before exchanging data. The comparison covers size, alignment and each field offset in these five records and the editor records `LFSink`, `LFAccess` and `LFDraw`. A same-size control swaps the first two `LFConfig` fields. Only the original records reach the engine.

- In `LFParameter` the identifier also selects the localized name. Unit codes 0, 1 and 2 denote a switch, semitones and decibels respectively. Registry order is ascending identifier order.
- Reserved fields are zero. Silence masks use the low bit for the first channel and the next bit for the second. Set only active bits. An unused plane is null. Sample count is per plane. The output mask describes this call alone.
- `applied` holds signed semitones for the lower and upper bands after confidence and separation limits, before bypass blending. `peak` is the linear absolute maximum across final output channels. The final fields report the active rate and the most recent nonempty frame count. The sequence advances once per nonempty block. A new activation starts a new sequence and invalidates old reports.
- Display flag bits 0–6 mean quiet input, lower or upper band limited respectively, invalid input, latched internal fault, completed bypass and overload respectively. Set a limited bit when the corresponding requested nonzero shift is reduced by tracking or separation. Set overload at peak ≥ 1. Bit 7 indicates an incomplete analysis window. Clear reserved bits. Transport absence and rejected edits are local view states. Keep stream notifications separate from meter readings. Deliver them outside render when the host permits it. For a render-only transport, send pending resets before the next reading. Discard superseded notifications and old display records on transitions. Send the current state before new data. Preserve confirmed resets even if followed immediately by standby.

## Calls and ownership

The [generated interface](../../native/live_formant.h) uses prefix `lf_`. Operations on audio and control handles return a signed 32-bit status. Conversion helpers return a binary64 value. Native drawing helpers and view notifications are internal to each image. Outputs are caller-owned storage. A handle is an opaque pointer released only by its creator. Each processor owns one audio token and one control token with distinct mutable storage and shared bounded mailboxes. The editor owns neither token.

| Operation after prefix | Context | Contract |
| --- | --- | --- |
| `create(config, audioOut, controlOut)` | Control | Validate [stream limits](realtime.md), positive maximum and checked allocation sizes. Return both tokens or neither. Prepare all tables, scratch and mailboxes. |
| `start(audio)`, `reset(audio)`, `stop(audio)` | Exclusive audio owner | Serialize with processing. Clear transient state as defined by the lifecycle. Never allocate. Start from stopped. Reset retains the active or stopped mode. |
| `process(audio, block, reportOut)` | Audio | One invocation per accepted host block including parameter-only calls. Borrow all spans through return only. Write the immediate display record. |
| `process_host(audio, block, reportOut)` | Audio | Same processing with input staging for overlapping buffers. CLAP uses the same internal staging after checking events and adopting pending settings. |
| `load(control, bytes, length)`, `save(control, bytes, capacity, writtenOut)` | Serialized control | Read or write the exact [payload](parameters.md). Byte counts are unsigned 32-bit. A null buffer with zero capacity queries the required length for save. Never write a prefix on insufficient space. |
| `read(control, valuesOut, displayOut)` | Serialized control | Return requested binary64 values in registry order and the last complete local display record. A remote controller receives copies by the format transport. |
| `values(control, values)` | Serialized control | Validate and publish a complete five-value snapshot with the same generation rules as load. |
| `audio_values(audio, out)` | Audio owner | Adopt pending recall and copy five requested values for automation interpolation or feedback. |
| `encode(values, bytes, capacity)`, `decode(bytes, length, values)` | Serialized control | Convert the complete snapshot for adapters with an independent controller or host state container. |
| `destroy(audio, control)` | Control after stop | Disconnect consumers, finish outstanding calls and release both tokens together exactly once. On reconfiguration save requested values, replace the pair and restore before start. |

Configuration, block, output and record arguments use pointers. A nonempty array requires a properly aligned, initialized readable or writable extent, as applicable. The native caller guarantees provenance, extent, lifetime, exclusive writable access and valid handle pairs. The bridge checks nulls, alignment, checked byte counts, mask, overlap, state and indices before constructing Rust borrows. A forged pointer cannot be validated by a null check.

For zero frames do not dereference channel pointers or advance audio time. A zero event count permits a null event pointer. An explicitly silent input may be null. The direct `process` entry accepts disjoint planes, shared read-only inputs and exact same-channel in-place pairs. Reject partial and cross-channel input/output overlap there. The host adapter copies affected inputs to private scratch before the first output store. Reserve one maximum block per channel during creation. Both paths reject overlapping outputs. Load each frame into locals before writing either channel. Use raw sample pointers without borrowing aliased slices or reading uninitialized output.

## Native editor boundary

The controller has its own Rust model and a main-thread-only view token. Use the same Rust methods directly in the Rust adapter. No raw window or callback pointer is serialized.

| Operation after prefix | Inputs and result |
| --- | --- |
| `parameter(index, descriptorOut)` | Read the [registry](parameters.md) by ordinal before activation. Return identifier, unit kind, bounds, default and name key. The adapter supplies host-specific strings and flags. |
| `normalized(id, value)`, `physical(id, value)` | Convert finite parameter values between normalized and physical ranges. |
| `view_recall(view)`, `view_rejected(view)` | End gestures on successful recall or signal a failed recall while keeping values. |
| `view_create(parent, scale, locale, sink, viewOut)` | Borrow the native parent until detach. Copy the language choice and a table of edit callbacks with an opaque context. Return an owned child-view token only after a successful attachment. |
| `view_sync(view, values, display)` | Copy a complete requested snapshot on host change, a new display record on delivery, or both. A null field leaves that part unchanged. Do not invoke edit callbacks during synchronization. |
| `view_stream(view, state)` | On attach and on transitions copy the adapter state on the main thread. Use 0 for awaiting fresh data, 1 for standby, 2 for an unsupported rate and 3 for a confirmed reset or new start. Reject other codes with −1. Only 3 clears a latched mute. |
| `view_resize(view, width, height, scale)` | Apply the accepted native size and a finite positive factor. Invalid sizes retain the existing geometry. |
| `view_destroy(view)` | Finish the active gesture while the sink is alive. Detach the native child, cancel pending messages and free the token. The adapter clears its reference before allowing another detach. |

Use zero-based unsigned 32-bit ordinals, keys, identifiers and dimensions, binary64 values and scale. `parameter` rejects out-of-range indices. The sink layout is a context pointer followed by begin, change and end function pointers in that order, all using the C calling convention with signed 32-bit status. Return 0 for acceptance. A rejected begin leaves no open gesture. A rejected change closes an accepted begin once. Map locale 0 to English and 1 to Japanese. The sink carries `begin(id)`, `change(id, value)` and `end(id)` returning success or rejection. Pass the context first on each call. Queue synchronous host echoes on the view side until the current callback has returned. Keep no mutable model borrow across a foreign call. Invalidate pending notifications by attachment generation. Use owned copies for all delayed work.

## Event timeline

Reserve space outside rendering for one record per registered key per frame, with one slot per key for an empty block. Adapters merge queues in time order and collapse duplicate coordinates to the last valid value before writing. No truncation. Reject invalid offsets or counts. Require nondecreasing offsets below the frame count for nonempty blocks. Check finite in-range endpoints and valid kinds. Replace a step’s unused start field with its target. Reject a ramp for bypass. Ignore unknown host keys and non-finite host values before translation. Place the last control-only value at offset 0 of an empty block.

`kind = 0` sets the target at the offset with duration zero. Empty blocks take steps only. `kind = 1` starts a ramp with positive duration in frames. At age `k`, request `start + (target − start) × min(k / duration, 1)` using floating-point division. A later event on that key replaces the remaining ramp. For VST® 3 translate the segment from the previous point at −1 so frame 0 contains its first interpolated value. A single-frame segment becomes a step. A bypass event is always a step. Host timing defines requested values. [Smoothing](parameters.md) acts only on their audible effect.

## Faults and publication

Status 0 means success. Positive 1 reports repaired input and positive 2 a latched mute. Negative −1 means invalid argument, −2 invalid lifecycle, −3 invalid state bytes, −4 insufficient space, −5 preparation failure and −6 a poisoned instance. Only destruction is allowed after −6. On a rejected block leave counters and settings untouched. The adapter silences only validated output spans and returns the host error where available. Internal mute takes priority over bypass.

Use fallible preparation, explicit error returns and checked sizes. Exclude indexing that can panic on host data, unchecked unwraps and throwing callbacks. Keep C++ exceptions inside their adapters. At Rust exports contain unwinding panics before return, invalidate the failed instance and report failure without resuming its processing. Do not rely on unwinding for routine audio faults. An abort cannot be caught. Use `panic = "unwind"` for release builds. Verify exported entry points and test boundary failures in an isolated process.

A control-side recall immediately becomes the requested snapshot for save and view. Tag it with a monotonically increasing generation. At block start the audio owner adopts the latest complete generation, cancels older ramps, then applies host events. It tags its feedback internally with the adopted generation. Ignore older feedback on the control side. Keep generation metadata outside serialized state and outside the display record. Use the [mailbox protocol](realtime.md) for publication.

---

VST is a registered trademark of Steinberg Media Technologies GmbH.
