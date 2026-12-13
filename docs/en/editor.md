# Live editor

[日本語](../ja/editor.md) · [Basic design](../../README.md)

## One panel for a broadcast

[Open the English control reference](../editor.html#en) in a local browser. The panel is the view to embed. The surrounding language selector, signal cases, explanation and preview reset are test controls. The example opens on a non-neutral voice. A fresh plug-in uses the [registry defaults](parameters.md) and an empty meter. The example has no audio connection. Its simulated peaks and shifts demonstrate display states only.

The two horizontal scales share a zero line. The colored handle and large number show the requested change. The white triangle and smaller number show how far the resonance actually moves. An absent estimate has a dash and no triangle. A real zero has a triangle at the center. The operator can see a reduced change without mistaking it for a lost setting.

![English reference with the applied shift limited](editor.png)

## Layout and text

Use a fixed 760 × 488 logical panel. Rectangles below are `x, y, width, height` from the upper left. The [reference source](../editor.html) owns the exact bilingual wording in `catalog`, hit boxes in `control` and drawing geometry in `draw` and its helpers. The table mirrors its interactive geometry. Change both together. The native renderer consumes the equivalent Rust scene, with no browser dependency.

| Surface | Hit box or extent | Display |
| --- | --- | --- |
| Header | `0,0,760,68` | Product mark on the left. The bypass switch at `550,12,188,44` shows its requested state in words and by position. |
| Lower resonance | `232,79,448,84` | Amber handle, reset at `686,100,44,44` |
| Higher resonance | `232,186,448,84` | Mint handle, reset at `686,207,44,44` |
| Brightness | `22,296,114,123` | Dial centered at `79,355`, reset at `143,371,44,44` |
| Output gain | `256,296,114,123` | Dial centered at `313,355`, reset at `377,371,44,44` |
| Output peak | `505,345,220,29` | Segments, peak number above and overload text below. Read only. |
| Status | `0,437,760,51` | One status on the left. Actual sample rate and last nonempty block length on the right. |

The reference mirrors the parameter registry for standalone use. The pictured state selects the weak-tracking example without changing its starting controls. Regenerate `editor.png` from the same canvas at double scale for each language when the panel changes.

Use the operating system's language when creating the editor. Select Japanese for `ja` and its variants, English otherwise. The host's identifiers and saved values never depend on the language. Set text in Avenir Next or Segoe UI with Hiragino Sans or Meiryo for Japanese, using a system sans-serif fallback. Use tabular figures in Menlo or Consolas. The product name is 25 logical units, resonance values 27, dial values 19, primary labels 15 and supporting text 11–14. Keep the sign, decimal point and unit together.

Use ink `#172527` on the light surface and `#edf0e8` for primary text on the dark surface. Resonance accents are `#ffba76` and `#75dfcf`. Reserve `#ff9d88` for faults on ink and white on `#802913` for overload. Position, numbers and words carry the same meaning as color. Draw the focus ring inside the active rectangle. Use white on the resonance panel and on the engaged bypass switch, `#004f50` on light surfaces including disengaged bypass. Keep native hit testing and accessibility bounds in the same logical coordinate system. Apply [host scaling](formats.md) once. If a resize is refused, keep the accepted frame and offer native scrolling for any hidden area, including automatic reveal on focus. Do not shrink the hit targets.

## Editing a value

1. Tab order is bypass, then each continuous control followed by its own reset in registry order. Shift+Tab reverses it. Return focus to the host outside the ends. Use a toggle button, range controls and individually named reset buttons. A screen reader gets each name, unit, value, bounds and any applied shift. Expose a read-only peak and a separate status. Announce changes of condition once, without reading successive meter ticks.
2. A primary press on the scale maps `(x − 456) / 68` to semitones. Dragging the handle moves by the horizontal distance divided by 68. A dial uses upward distance divided by 180 times its full physical range. Its pointer travels clockwise through 270 degrees from 135 degrees on a downward-positive screen. The output gain's zero is at 80% of travel. Clicking the dial without moving leaves the value intact.
3. The handle has a capture tolerance of 10 units to either side of its horizontal center. Shift during a drag gives 1/10 sensitivity. Shift at press suppresses the scale jump. Accumulate fractional motion, discard overshoot at an endpoint and quantize manual edits to 0.01 in the displayed unit. Never quantize automation or recalled values for display. Show signed continuous values to two decimals and suppress negative zero.
4. Right or Up adds 0.1, Left or Down subtracts it. Shift uses 0.01. Page Up and Page Down change by 1. Home and End select the two limits. Enter or Space activates a focused button. Leave unrelated host shortcuts, input-method composition and the scroll wheel alone. Only a completed button activation toggles bypass.
5. A drag or held adjustment key opens one gesture at its first change. Preview the requested value, send changes and close on release. Escape during a captured drag restores the initial value as the last event. Capture loss, focus loss or detach commits the last submitted value and ends the gesture once. Ignore secondary pointers. A reset sends one gesture for its key only. Bypass leaves the other keys editable for the return to processing.

## Host synchronization

The host is authoritative. Apply notifications to controls by event, including when there is no editor. Echoes of local requests do not begin another edit. During a drag, a different host value becomes the new anchor on the next pointer delta. On recall, close all gestures before displaying the new generation. A rejected edit restores the accepted value. A failed recall preserves the complete previous snapshot. Reopening constructs the scene from accepted values without sending an edit.

Create and detach on the main thread. Acquire only the display subscription and native resources on attach. Stop refresh and release pointer capture, listeners and the child view on detach. A repeated detach is harmless. Each instance has separate state. Do not feed native drawing, accessibility, text formatting or window calls back into audio processing.

## Display and faults

Publish [display records](engine.md) without waiting. On the view thread sample only read-only telemetry at up to 30 Hz, or 10 Hz with reduced motion. Merge peaks by maximum and transient warnings by logical OR until delivery. Keep the latest level of sustained flags. Do not use this clock to rewrite interactive controls. Use the last active stream rate and block size, independent of editor refresh. Only a new nonempty block refreshes the 500 ms deadline. On expiry, a confirmed stop, a sleep indication or a failed start, clear the applied markers and numeric telemetry immediately. Show dashes and expose the missing peak as “No data” to assistive technology. Keep controls editable. Retain a latched mute until a confirmed reset or restart.

| Condition in descending priority | Visible response and exit |
| --- | --- |
| Internal fault | Show mute and host restart guidance. No applied markers. Mute wins even with bypass requested. The editor cannot clear a processing fault. |
| Unsupported rate | Show “Unsupported sample rate” when [setup](formats.md) reports that failure. Clear on successful setup. A host may decline to open a view. |
| Invalid input | Show the input warning for 2 seconds after the latest repaired frame. Normal frames resume automatically. |
| Rejected edit or state load | Show the most recent rejection for 2 seconds and keep accepted values. Repeat only on a new rejection. |
| Confirmed stop or sleep indication | Show “Standby” without a warning. Leave on restart or renewed processing. Wait for a fresh record before showing numbers. |
| Missing or stale data | Show “No display data” without a warning. An unexplained gap proves neither a fault, a stop nor silence. Resume on fresh data. |
| Completed bypass | Show direct monitoring at the original level and hide applied markers. The output meter continues. |
| Quiet or starting | Indicate quiet input or incomplete analysis. Hide the markers. Display any residual output until silence. |
| Tracking | Show limited tracking if either requested shift is attenuated. With neither shift requested indicate tone/level only or neutral according to the other controls. Otherwise indicate tracking. |

Overload has its own region independent of status priority. Display `20 log10(peak)` in decibels relative to full scale (dBFS) to one decimal for positive peaks. Zero gives explicit silence. The bar runs from −36 to 0 dBFS in 1 dB segments. Center each segment in its interval. Place labels at the same interval boundaries from x = 510 to 720. Above the scale keep the number and hold the text warning for 2 seconds from the most recent overload. Do not clamp audio to the scale. Clear transient displays on stream reset. The preview freezes each chosen condition to allow inspection.

## Acceptance

Check exact wording and all states against the reference. Test both languages, extreme values, keyboard traversal, focus recovery, bypass while muted, simultaneous conditions and repeated attach/detach. Require at least 4.5 to 1 contrast for text and 3 to 1 for controls and focus, and targets at least 44 × 44 logical units. The [host checks](verification.md) cover native rendering and automation.
