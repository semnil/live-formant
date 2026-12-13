# Controls and saved state

[日本語](../ja/parameters.md) · [Basic design](../../README.md)

## Parameter registry

The keys identify controls internally. Level ratios use decibels (dB). A single registry supplies persistent identifiers, physical units, limits, defaults and conversions to every editor and adapter. Numeric identifiers stay stable across releases and retired values remain reserved.

| Key | Identifier | Range | Default | Meaning |
| --- | --- | --- | --- | --- |
| `formantOne` | 100 | −3…+3 semitones | 0 | Move the lower resonance |
| `formantTwo` | 101 | −3…+3 semitones | 0 | Move the higher resonance |
| `brightness` | 102 | −6…+6 dB | 0 | High shelf at 3 kHz, slope parameter 1 |
| `outputGain` | 103 | −24…+6 dB | 0 | Multiply amplitude by `10^(dB/20)` |
| `bypass` | 104 | 0 or 1 | 0 | At 1 pass the original input including its original level |

A semitone means a frequency ratio of `2^(1/12)` applied to one resonance. The shelf changes all frequencies above its transition gradually. Level above full scale is possible. Allow headroom in the host. No hidden limiter or automatic loudness correction changes the comparison.

## Event order and smoothing

- Convert normalized continuous controls `u` in the range 0 to 1 by `min + u × (max − min)`. Apply the inverse for host feedback. Map bypass to 1 at or above the midpoint and to 0 below it. Clamp finite automation values and discard non-finite events. Retain full precision independently of display rounding.
- Apply a recalled snapshot before the first frame of a block, then events in frame order. The last event for a key at one frame wins. A step takes effect at its frame. A ramp reaches its endpoint at the specified frame, even across blocks. Host-specific interpolation is in [formats](formats.md).
- Interpolate effective centers and filter gains over one analysis interval from their current values. Recompute filter coefficients at least every 8 audio frames on an absolute clock. Keep the same endpoints for matching inputs across block sizes. Smooth gain steps over 5 ms in decibels. For a scheduled gain ramp interpolate directly in decibels from the current audible gain to the scheduled endpoint. Round millisecond lengths up to whole frames. Do not restart a ramp on an identical target.
- Crossfade linearly between processed and direct samples over 5 ms for bypass. Reverse from the current blend when toggled during a fade. At the endpoints select the appropriate path directly. A bypass restored before audio starts is effective immediately. The host may also suspend the entire plug-in outside this control.

## Editor and host

The [editor](editor.md) sends one gesture per edit through its adapter. Use the same registry with a host-supplied editor. Resolve load and automation conflicts by the [generation and event rules](engine.md). Saved values are the accepted targets, independent of tracking quality or meter readings.

## Save and recall

Store only requested parameter values. Exclude audio, meters, filter histories, rate, device and window position. The host owns preset names. Use one common payload inside each format's state container.

- Begin with the 4 bytes `LFST`, followed by a little-endian unsigned 32-bit record count. Each record contains a little-endian unsigned 32-bit identifier and a little-endian binary64 floating-point value (64 bits) in physical units. Write in identifier order. The count includes unknown identifiers. Accept counts from 0 through 256. Reject the entire payload with status −3 when the count exceeds 256, even if the length matches. Check the count before size arithmetic, allocation or reading any records. Never load a prefix.
- Require an exact payload length of `8 + 12 × count` bytes, at most 3080 bytes. An empty list restores all defaults. Reject a bad marker, duplicates, malformed known values, fractions for bypass, non-finite numbers and out-of-range known values. Skip unknown identifiers and supply defaults for missing ones. A later save writes recognized fields only.
- Decode off the audio thread into a temporary snapshot. Commit all fields together or retain the previous settings and return an error. Update the editor and the host's view of the same values. An active stream transitions smoothly. A stopped instance starts from the restored settings with empty histories.
- The host's own bypass property maps to the same control. A separate host-level suspension is outside serialized plug-in state. Use [real-time processing](realtime.md) for publication and reset ordering.
