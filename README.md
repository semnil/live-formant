# Live Formant

[![Test coverage on macOS](https://codecov.io/gh/semnil/live-formant/branch/main/graph/badge.svg)](https://codecov.io/gh/semnil/live-formant)

[日本語](README.ja.md)

Live Formant is an audio effect for changing the tone of a speaking voice during a live broadcast. The speaker hears the processed microphone feed while talking. The fundamental frequency (F0) carries the pitch and intonation. The effect changes the relative strength of harmonics around vocal tract resonances, called formants.

**Working prototype.** [Build, load and test Live Formant](docs/en/build.md). The default sound is neutral. Choose a supported rate and move one of the two formant controls to hear the effect.

## What the speaker controls

- Move the lowest two formants independently. Each control shifts a resonance, leaving the cadence of the voice intact.
- Adjust brightness and output level. Start with a neutral sound and compare with bypass, which passes the input through.
- Use the full effect locally at no charge, without an account, a voice model or a reference recording. The effect does not disguise identity. Unvoiced or uncertain passages can sound like the input.

## Signal path

```mermaid
flowchart LR
    Mic["Host input"] --> Bank["Resonance filters"]
    Mic --> Track["Past audio only"]
    Track --> Target["Positions and strengths"]
    Target --> Bank
    Bank --> Tone["Brightness and level"]
    Tone --> Out["Host output"]
    Mic --> Direct["Bypass"]
    Direct --> Out
```

The audio path consumes one frame and produces one frame. A frame holds the simultaneous samples of all channels. The analysis path estimates the current resonances from recent input. It never holds the audio until the analysis is ready. A new syllable can arrive before the estimates settle.

The target is zero added samples of fixed delay. Filters can still change phase. The host and audio device determine the remaining monitoring delay. The host sends the processed signal to the headphones and the broadcast.

## Delivery targets

| Interface | Windows x64 | macOS on Apple silicon |
| --- | --- | --- |
| Virtual Studio Technology 3 (VST® 3) | Yes | Yes |
| Audio Unit version 2 (AUv2) | — | Yes |
| CLever Audio Plugin (CLAP) | Yes | Yes |

Rust owns digital signal processing (DSP), controls, saved state and the editor model. CLAP uses a Rust entry point. VST3 and AUv2 use small C++ adapters for their development kits. The views embed into native windows. Editor changes and automation share the same parameter definitions. Closing the window leaves audio running.

Use 44.1, 48, 88.2 or 96 kHz. After a rejected setup, choose a supported rate and restart processing. Your settings are retained. If AUv2 rendering fails, the plug-in silences valid output buffers even in bypass. Check routing before going live. The host decides what listeners hear if it disconnects the effect.

The [coverage check](.github/workflows/coverage.yml) counts lines in `src/` and `native/` built into the macOS plug-ins. It combines Rust tests and synthetic signals with host tests for all three formats. Separate builds measure the Rust and C++ sides of VST3 and AUv2. Test-only code, Windows-only code and external development kits are excluded.

## Editor

[Open the interactive design](docs/editor.html#en) to move the formants, adjust tone and level, compare bypass states and inspect simulated signal conditions. Open the local file in a browser. It uses no microphone and plays no audio. The controls outside the panel belong to the design preview.

## Detailed design

| Document | Question it answers |
| --- | --- |
| [Rust engine and interface](docs/en/engine.md) | Who owns each object, and which operations cross the language boundary? |
| [Editor](docs/en/editor.md) | What appears on screen and what happens during a live edit or a fault? |
| [Monitoring](docs/en/monitoring.md) | How does the speaker hear one processed feed and measure the total delay? |
| [Signal processing](docs/en/signal.md) | How are formants shifted while preserving the source pitch? |
| [Real-time processing](docs/en/realtime.md) | What happens at block boundaries, during silence and on faults? |
| [Parameters and state](docs/en/parameters.md) | What do the controls mean and how does a session reopen? |
| [Formats and builds](docs/en/formats.md) | Which parts are shared and what does each host load? |
| [Verification](docs/en/verification.md) | Which tests establish pitch, sound quality, latency and compatibility? |

## License

The [MIT License](LICENSE) covers the original source, design documents, editor preview and screenshots. External kits and dependencies retain their own licenses. The build copies the kit notices to `build/plugins/Licenses`.

VST is a registered trademark of Steinberg Media Technologies GmbH.
