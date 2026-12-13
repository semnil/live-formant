# Real-time processing

[日本語](../ja/realtime.md) · [Basic design](../../README.md)

## Stream contract

| Input | Contract |
| --- | --- |
| Rate | 44.1, 48, 88.2 or 96 kHz throughout one activation |
| Layout | One main input and one main output. Mono to mono or stereo to stereo. No side input. |
| Samples | Separate 32-bit floating-point planes per channel. Permit in-place processing. |
| Block | From zero to the negotiated maximum. Reject an invalid layout or unsupported precision at setup. |
| Time | Advance by frames actually processed. An empty block can change parameters without advancing the clock. |
| Delay | Zero queued audio frames, independent of mode and settings. No lookahead. |

Adapters convert their buffer descriptions to non-owning spans. Read both input samples before writing either output. Treat a host-declared silent input plane as zeros. A missing active plane without a silence indication is an error. Do not mark an output silent while an audible tail remains.

## Lifecycle

| Event | Action |
| --- | --- |
| Prepare with valid configuration | Allocate bounded arrays, compute constants, verify lock-free transfers and clear all transient state outside rendering. |
| Start or reset | Clear histories, counters, filters, fault and meter state. Seed the controls from the latest valid settings. |
| Render | Consume a complete snapshot if present. Apply events by offset. Read input, update analysis and process the same frame. Keep all histories across calls. |
| Stop | Clear transient state. Preserve requested controls. No delayed block is waiting to drain. |
| Unsupported rate at preparation | Reject before activating the audio engine. Remain stopped, retain requested controls and report the error to the host. No audio is due. If called anyway, return an error, zero only verified writable output spans and never copy input, even in bypass. |
| Change rate or layout | Stop and prepare again before the next start. Reject unsupported changes before using the new buffers. |
| Release | Wait for active calls to finish on the control side, then free storage. Never destroy from a callback. |

The processing object belongs to one instance. Use the sample clock for timing, including when the host transport is stopped. No editor, system clock or worker completion is needed for progress.

## Ownership across threads

The rendering thread alone owns filter histories and live transitions. Control-side writers serialize changes away from the callback. Publish full recalls through a preallocated single-writer, single-reader triple buffer with an atomic index and a pending flag in the same word. Producer and consumer each own a private slot. Exchange ownership with acquire-release ordering. An unpublished slot cannot be read. Multiple unconsumed recalls collapse to the latest complete recall.

The adapter merges host queues directly into the preallocated [event timeline](engine.md). Separate editor edits from host echoes in the adapter. Publish requested values for saving and meter data for display through separate bounded snapshots. One control-side reader distributes each snapshot. Keep the last coherent copy if no new data exists. Meter updates may coalesce. Never coalesce timed host events.

The callback performs no heap allocation or release, locks, waits, unbounded retries, file operations, logging, network calls or interaction with window or managed runtimes. Avoid subnormal slowdowns by zeroing negligible filter state. Return any diagnostic as a small status value. Format the message outside rendering.

## Transport and priority

Use separate channels per instance. Recall and accepted-value feedback use independent triple buffers. Publish summaries through a single pending display slot in shared memory when local. The audio writer accumulates the maximum peak and transient warning bits until the slot is free. Write the full record before publishing readiness with release ordering. A single consumer acquires readiness, copies the record and releases the slot. The writer never alters a published record or waits for the reader. With remote transport, successful enqueue transfers ownership. The receiver combines pending records before display. On attach discard stale records and require a fresh sequence before showing telemetry.

A reset clears signal state without clearing accepted values. If the host can request a reset during render, publish it atomically. The audio owner applies it before the next block. Keep events scheduled after the request and discard earlier pending events. Reject invalid buffer descriptions before reading any samples. For valid calls, consume host requests even if the internal mute is latched. Output priority is internal mute, invalid input repair, completed bypass, neutral copy, then filtered or fading audio. Track actual output for the meter and silence mask in every path. Invalid input has priority over any direct copy, including bypass. A latched mute survives state recall and edits.

## Direct signal and decay

At rest, neutral controls and completed bypass copy valid finite input exactly. Keep the tracker current during a plug-in bypass. Do not leak old filter history when leaving a neutral state. Continue processing the wet path while bypassed or clear it and fade in from zero effect after a host suspension.

After the last nonzero frame, let the filter decay for up to 32 ms. Fade residual output to zero over the final 4 ms. At the limit clear the signal history and return exact zeros. Count silence across calls and restart on a nonzero frame. Round the limit up to a whole frame. Report this bound as the tail, separately from latency.

## Failure containment

- Before touching audio, validate frame count, negotiated channels and writable outputs. On invalid calls return the format error where available. Silence only spans known to be valid. Never write beyond their bounds.
- On a non-finite input sample, replace the affected frame with silence, clear signal history for both channels and report an input fault. Begin tracking again from clean data.
- On invalid coefficients, unstable poles or non-finite internal output, mute the affected frame and remaining output. Latch a processing fault until reset or a new start. Do not route the original microphone around an internal fault.
- Weak tracking is normal signal behavior governed by [signal processing](signal.md). Invalid saved data follows [state recall](parameters.md) and cannot partly change an active voice.
