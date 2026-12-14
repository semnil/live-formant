# Live monitoring

[日本語](../ja/monitoring.md) · [Basic design](../../README.md)

## Route one processed signal

A host is the application that loads the plug-in. Use a microphone channel with one instance of the effect before the mix. Split that channel after processing. The headphone send is local and the program send feeds the stream.

```mermaid
flowchart LR
    Mic["Microphone"] --> Input["Host input"]
    Input --> Effect["Live Formant"]
    Effect --> Send["Processed channel"]
    Send --> Phones["Local headphones"]
    Send --> Mix["Program mix"]
    Music["Other sources"] --> Mix
    Mix --> Stream["Broadcast"]
```

- Disable the parallel dry monitor on the interface and any second microphone capture in the mix. The broadcast return stays out of the local monitor. Keep the monitor output out of the microphone input.
- In a compatible streaming host, place the effect on the microphone source. In a separate audio host, send its processed output to the streaming host once. Monitor in the audio host. Count the additional routing buffers on the program path separately.
- If a host cannot load the artifact, choose a host that can. The effect owns no audio device, virtual driver or network connection. An application that lists a different plug-in generation does not establish compatibility.
- Check a local recording before going live. With the effect engaged, mute the processed channel. Both voice destinations should fall silent while music continues. A remaining voice identifies another path. Check the local monitor and the program recording separately.

## Measure different kinds of delay

| Quantity | Observation | Meaning |
| --- | --- | --- |
| Fixed delay | Host query and change of the first affected sample | Samples held before output |
| Phase and ringing | Impulse and frequency sweep with fixed controls | Delay by frequency and decay after input stops |
| Tracking time | Sudden switch between two vowel spectra | Time until the output settles against the [reference signal](verification.md) |
| Processing cost | Elapsed callback time for each block | Whether processing meets its deadline |
| Monitor delay | Time difference between the input reference and the analog headphone output | What the speaker experiences through the electronic path |

At a rate of `R` frames per second a block of `B` frames spans `1000 × B / R` milliseconds. At 48 kHz, 64 frames span 1.333 ms. One such input block and one output block account for 2.667 ms **if** the route queues exactly those blocks. Converters, driver safety buffers, the host mixer and other effects can add time. The analysis window does not enter this sum as a fixed delay.

## End-to-end check

Use a low-level test burst and a two-channel recorder sharing one clock. Record a split reference of the source on one channel. Record a suitably attenuated electrical copy of the headphone output on the other. Keep this return out of the live mix. Calibrate the recorder channel offset with the same signal on both channels.

1. Capture the route with the effect removed, bypassed and engaged. Keep rate, block size and routing fixed. Repeat with a known sample delay as a positive control.
2. Measure the first reproducible onset above the recorded noise floor and the peak of cross-correlation. Subtract only the measured recorder skew. Save both estimates. Spectral changes can move the correlation peak.
3. Record host and driver versions, interface, rate, block size, other effects, event count, median, upper percentiles, maximum and dropouts. Apply the [monitoring criteria](verification.md) to each configuration separately. A software-only render cannot qualify this path.

## Offline measurement and listening

Use [monitor.py](../../scripts/monitor.py) with Python 3.10 or later. Create private `measurements` and `recordings` directories first. The tool never opens an audio device. Run each command separately once its inputs exist.

```sh
python3 scripts/monitor.py generate measurements/bursts.wav
python3 scripts/monitor.py analyze measurements --added-frames 64
python3 scripts/monitor.py listen recordings/dry.wav recordings/wet.wav measurements/pair
```

- Generate 100 bursts at 100 ms intervals. Capture the full sequence including at least 50 ms of initial silence. Use stereo 48 kHz, 16-bit PCM WAV with a shared clock and reference on the left. Name the five captures `calibration.wav`, `removed.wav`, `bypass.wav`, `engaged.wav` and `control.wav`. For the control add 64 frames to the engaged return only, or set the argument to the actual inserted delay.
- The onset requires three samples in four above eight times the initial noise RMS or eight PCM units, whichever is larger. The second estimate searches for maximum absolute correlation within 128 frames of that onset. The report includes raw frames and subtracts the median recorder skew for each estimator. Both median control differences must be within one frame of the inserted delay. The 95th onset percentile must be at most 10 ms for each of the three routes at the 64-frame reference setting. A nonzero exit means the analysis failed or a route missed the target. Keep the 30-minute streaming log and dropout counts separately.
- With the speaker's consent, export both recordings as 48 kHz, 16-bit PCM mono WAV files. Align their start times and keep them the same length. The tool attenuates the louder file to match root mean square level and randomly assigns A and B in a new directory. Score the [listening criteria](verification.md) before opening `answer.txt`. Retain the settings and phrase privately. Level matching alone cannot establish equal perceived loudness.
