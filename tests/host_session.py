"""Render through the Pedalboard VST3 host in two independent processes."""

from pathlib import Path
import platform
import subprocess
import sys
import tempfile

import numpy as np
import pedalboard


def render(bundle, session, phase):
    # Match the path used by the Windows SDK host for a packaged module.
    if sys.platform == "win32":
        bundle = bundle / "Contents" / "x86_64-win" / bundle.name
    plugin = pedalboard.load_plugin(str(bundle))
    assert plugin.name == "Live Formant" and plugin.is_effect
    assert plugin.reported_latency_samples == 0
    tone = 0.08 * np.sin(np.arange(4096) * (2 * np.pi * 180 / 48000))
    stereo = np.stack([tone, np.zeros_like(tone)]).astype("float32")
    source = [stereo[:1], stereo]
    state = session / "settings.bin"
    settings = {"formant_1_semitones": 0.75, "formant_2_semitones": -1.5,
                "brightness_db": 3.0, "output_gain_db": -6.0, "bypass": False}
    if phase == "save":
        for audio in source:
            np.testing.assert_array_equal(
                plugin.process(audio.copy(), 48000, buffer_size=64), audio)
        for name, value in settings.items():
            setattr(plugin, name, value)
    else:
        plugin.raw_state = state.read_bytes()
    for name, value in settings.items():
        if name == "bypass":
            assert bool(plugin.bypass) == value
        else:
            np.testing.assert_allclose(float(getattr(plugin, name)), value, atol=0.02)
    # Deliver host edits before comparing two resets with settled controls.
    plugin.process(stereo.copy(), 48000, buffer_size=64)
    for audio in source:
        channels = len(audio)
        output = plugin.process(audio.copy(), 48000, buffer_size=64)
        assert output.shape == audio.shape and np.isfinite(output).all()
        assert np.max(np.abs(output[0])) > 0.001
        assert np.max(np.abs(output[0] - audio[0])) > 0.001
        if channels == 2:
            assert not output[1].any()
        reference = session / f"{channels}.npy"
        if phase == "save":
            np.save(reference, output)
        else:
            np.testing.assert_allclose(output, np.load(reference), atol=1e-6, rtol=0)
        print(phase, platform.platform(), platform.machine(), "Pedalboard",
              pedalboard.__version__, plugin.name, plugin.version, channels,
              "channels, 48000 Hz, requested block size 64")

    if phase == "save":
        # The host delivers pending edits to the processor on its next call.
        state.write_bytes(plugin.raw_state)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Enable Python assertions for these checks")
    if len(sys.argv) == 2:
        with tempfile.TemporaryDirectory() as tmp:
            for mode in ("save", "restore"):
                subprocess.run([sys.executable, __file__, sys.argv[1], tmp, mode],
                               check=True, timeout=60)
    else:
        render(Path(sys.argv[1]).resolve(), Path(sys.argv[2]), sys.argv[3])
