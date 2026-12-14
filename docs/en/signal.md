# Signal processing

[日本語](../ja/signal.md) · [Basic design](../../README.md)

## Preserve the source

For a periodic voice with fundamental frequency F0, harmonics occur at integer multiples of F0. A formant describes a broad peak in their amplitude envelope. Moving a peak through a gap between harmonics changes their relative levels. It need not create a spectral line at the target frequency.

The main path filters the original samples in order. It does not change the read rate, repeat or delete periods, synthesize a carrier or estimate a target pitch. A time-varying filter can produce sidebands. Measure pitch and modulation artifacts separately under [verification](verification.md).

## Estimate the envelope

1. Feed a separate history for each input channel. Low-pass before decimation to prevent higher frequencies folding into the analysis. Preserve through 3.6 kHz and attenuate by at least 60 decibels (dB) from half the analysis rate upwards. Divide 44.1 and 48 kHz by 4, and 88.2 and 96 kHz by 8. Keep all output processing at the host rate.
2. Subtract the previous analysis sample to reduce the natural downward slope of voice spectra. Use a trailing 16 ms Hann window. Update on an absolute 2 ms clock, rounding each boundary to the nearest analysis frame. Carry fractions across blocks.
3. Sum channel autocorrelations (similarity to delayed copies of the signal). This retains energy for opposite-polarity channels. Use lags through 4.67 ms, capped at the window length minus one. If the window is quiet or its zero-lag energy is at most `10⁻⁶⁰`, set confidence to zero, discard the correlation history and skip peak detection.
4. For each lag, average the current autocorrelation and the previous four with symmetric Dolph–Chebyshev weights. From newest to oldest the weights are `[0.1782471155327182, 0.2047063699153595, 0.2340930291038445, 0.2047063699153595, 0.1782471155327182]`. After startup, reset or a gap in the history, fill all five positions with the first usable observation. A gap alone preserves the previous center and log-power estimates.
5. Multiply the averaged autocorrelation at lag `t` seconds by `exp(−0.5 × (2π × 95 × t)²)`. Evaluate the real cosine transform on a 25 Hz grid through 3.6 kHz. Include positive lags twice. Floor power at `10⁻⁷` times the averaged zero-lag energy before taking the logarithm.
6. Interpolate the strongest interior peak in each search interval using its two neighbors. Use 250–950 Hz for the first formant (F1) and 1000–2500 Hz for the second (F2). Reject a flat or non-concave fit. Smooth accepted positions and log power with 40% new data per update. Initialize from the first valid observation. For a fixed observation, the fraction of the initial smoothing error left after `n` updates is `0.6^n`.

As the window moves across a steady harmonic signal, the estimated peaks can move enough to change confidence and shift targets every 2 ms. Averaging before peak detection attenuates fluctuations from 90 to 250 Hz on the 500 Hz update clock. The maximum gain over that band is −14.84 dB. The five observations span 8 ms and have a mean age of 4 ms. This slows tracking without buffering the audio. The per-sample ramps and the update clock stay the same.

## Analysis clock and low-pass filter

Let `D` be the input-to-analysis rate ratio and `R` the input rate in hertz. Use a symmetric finite impulse response filter with a Blackman window. During preparation compute the following coefficients for integer `j` from `−M` through `M`, then divide every coefficient by their sum.

```text
M = 24D
cut = (3600 + R/(2D)) / 2
w(j) = 0.42 + 0.5 cos(πj/M) + 0.08 cos(2πj/M)
h(0) = 2 cut / R
h(j) = w(j) sin(2π cut j/R) / (πj)     0 < abs(j) ≤ M
```

Apply them to the last `2M+1` samples at each decimation tick. Start with zero history and emit the first analysis value after `D` input frames. The delay of `M/R` seconds affects tracking only. Round the analysis window length to the nearest sample, using `0.5 − 0.5 cos(2π(i+0.5)/N)` for indices `0 ≤ i < N`. Round lags down. Evaluate the peak with a parabola through the adjacent power samples. Resolve ties at the lower frequency. Use the unweighted channel mean square for the quiet test. On the first full window after a reset, initialize from valid bands only.

## Decide when to shift

Test the latest complete window for quiet input before averaging. Before a valid observation, set the resonance change to zero. Treat zero energy and input below −70 decibels relative to full scale in root mean square as quiet. Measure across all original input channels before pre-emphasis. Skip envelope updates for quiet input.

For each candidate, compare fitted power in decibels with the higher of the two shoulders 200 Hz away. Use linear interpolation on the analysis grid. Fade confidence from zero at 1 dB of prominence to one at 4 dB. Set confidence to zero for a missing peak, quiet input or a noise-like window. Define noise-like as a geometric-to-arithmetic mean power ratio above 0.6 over 250–3500 Hz in the spectrum from the averaged autocorrelations. This is a heuristic. A single strong harmonic can still be mistaken for a resonance, especially at high F0.

Apply confidence to each requested shift in semitones. A missing peak returns that band toward neutral at its last valid center. If the two target centers cross or come within 100 Hz, scale both shifts toward zero by the same factor until the gap reaches 100 Hz. Use 8 bounded bisection steps and keep the safe endpoint. If the source gap is already smaller, neutralize both bands. Apply the [control transitions](parameters.md) and preserve ordering during interpolation.

## Move each resonance

Let `R` be the host rate, `f` a fitted center, `s` its effective shift and `g = f × 2^(s/12)` the destination in hertz. Set bandwidth `B` to 150 Hz for F1 and 190 Hz for F2. With `r = exp(−πB/R)`, define the second-order polynomial

```text
P(f,z) = 1 − 2r cos(2πf/R) z⁻¹ + r² z⁻²
H(z)   = P(f,z) / P(g,z)
```

Here `z⁻¹` is one sample of memory. For the coefficient calculation, use the same bandwidth in both polynomials. The numerator weakens the original resonance and the denominator strengthens the destination. Cascade the two sections. Keep separate sample histories per channel and share the coefficients. Smooth physical frequencies and gains before computing coefficients. Check that every pole remains inside the unit circle.

## Correct the surrounding harmonics

Let `L` denote smoothed envelope power in decibels and `Htotal` the combined response of both resonance sections. For each moving band set `d = g − f`. Evaluate a bell filter on each outside shoulder, at `f − 100 × sign(d)` and `g + 100 × sign(d)` in hertz. Here `sign(d)` gives the direction and `q` is the probe frequency. Bound the probes and envelope reads to 100–3600 Hz.

```text
correction(q) = L(q − d) − L(q) − 20 log10(abs(Htotal(q)))
```

At the source shoulder limit the correction to −9…0 dB. At the destination limit it to 0…+9 dB. Use 210 Hz as the nominal bandwidth that sets the bell's quality factor `Q = fc / 210` with `fc` in hertz. Fade the correction to zero as `abs(d)` falls from 25 Hz to zero to avoid a jump when direction changes. With zero shift remove that band's correction altogether. Recompute targets from the input only. Feeding the processed output back into the tracker would change this control loop.

For nonzero gain, measure the digital bandwidth between the two frequencies at half the center gain in decibels. With the coefficients below, the edge angles `θ` satisfy `abs(cos(θ) − cos(w)) = α sin(θ)`. Their separation is `2 atan(α)` radians per sample, giving a width of `R × atan(α) / π` Hz. For a fixed sample rate `R`, this width narrows as the center rises from 100 to 3600 Hz. At 44.1 kHz it falls from about 209.98 to 200.90 Hz.

## Filter coefficients

Use the following numerator `b` and denominator `a` arrays in increasing delay order. Let `fc` be the section frequency in hertz. For a bell use the probe `q`. For the high shelf use the brightness corner from the [registry](parameters.md). Recompute `w` and `c` for each section and use its own gain in decibels.

```text
A = 10^(gain/40)    w = 2πfc/R    c = cos(w)
α = sin(w) × 210 / (2fc)
bell.b  = [1+αA, −2c, 1−αA]
bell.a  = [1+α/A, −2c, 1−α/A]
p = A+1    n = A−1    t = sqrt(2A) sin(w)
shelf.b = A × [p+nc+t, −2(n+pc), p+nc−t]
shelf.a = [p−nc+t, 2(n−pc), p−nc−t]
```

Divide both arrays by `a[0]`. Compute the sum of the three input terms minus the two delayed output terms. Validate all coefficients and pole radii at each update. Process resonance sections in band order, then bells in band order with source before destination. Run the shelf before output gain. For a section that settles at unity, copy input and seed its two input and output histories identically. The first non-unity update starts from these consistent histories.

## Finish the output

Apply the [brightness and output controls](parameters.md) after the resonance sections and bells. Track both channels with one set of settings. The channels never exchange audio samples. Equal inputs must give equal outputs. The neutral and bypass paths, silence limit and failure response are defined in [real-time processing](realtime.md).
