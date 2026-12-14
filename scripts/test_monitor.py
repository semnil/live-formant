from array import array
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from monitor import ROUTES, evaluate, listening, measure, onsets, read, stimulus, write


class Measurement(unittest.TestCase):
    def test_skew_delay_and_deadline(self):
        signal = stimulus()
        reports = {}
        for name, delay in zip(ROUTES, (0, 200, 220, 480, 544), strict=True):
            # Left and right arrival times include seven frames of recorder skew.
            stereo = array("h", [0]) * (2 * len(signal))
            stereo[::2] = array("h", signal)
            lag = delay + 7
            stereo[1::2] = array("h", [0] * lag + [-x // 2 for x in signal[:-lag]])
            reports[name] = measure(stereo)
        result = evaluate(reports, 64)
        for method in ("onset", "correlation"):
            self.assertEqual(result[method]["recorder_skew_frames"], 7)
            self.assertEqual(result[method]["added_frames"], 64)
            self.assertEqual(result[method]["engaged"]["p95_ms"], 10)
        self.assertTrue(result["within_10_ms"]["engaged"])
        with self.assertRaises(ValueError):
            evaluate(reports, 66)
        reports["engaged"]["onset"][-6:] = [488] * 6
        self.assertFalse(evaluate(reports, 64)["within_10_ms"]["engaged"])
        with self.assertRaises(ValueError):
            onsets(signal[:-4800])

    def test_listening_assignment(self):
        with TemporaryDirectory() as tmp:
            d = Path(tmp)
            dry, wet = d / "dry.wav", d / "wet.wav"
            write(dry, 1, [300, -400])
            write(wet, 1, [-800, 600])
            for index, processed, original in ((0, "A", "B"), (1, "B", "A")):
                dest = d / f"pair-{processed}"
                with patch("monitor.random.SystemRandom.randrange", return_value=index) as draw:
                    listening(dry, wet, dest)
                self.assertEqual((dest / "answer.txt").read_text(), f"Processed: {processed}\n")
                self.assertEqual(list(read(dest / f"{processed}.wav", 1)), [-400, 300])
                self.assertEqual(list(read(dest / f"{original}.wav", 1)), [300, -400])
                draw.assert_called_once_with(2)

    def test_private_listening_pair(self):
        with TemporaryDirectory() as tmp:
            d = Path(tmp)
            x, y = d / "dry.wav", d / "wet.wav"
            write(x, 1, [500, -500] * 256)
            write(y, 1, [-1000, 1000] * 256)
            with self.assertRaises(FileExistsError):
                write(x, 1, [0])
            dest = d / "pair"
            listening(x, y, dest)
            wet = (dest / "answer.txt").read_text().split()[-1]
            self.assertEqual(read(dest / f"{wet}.wav", 1)[0], -500)
            self.assertEqual({read(dest / f"{k}.wav", 1)[0] for k in "AB"}, {-500, 500})
            with self.assertRaises(FileExistsError):
                listening(x, y, dest)
            with self.assertRaises(ValueError):
                listening(x, x, d / "same")


if __name__ == "__main__":
    unittest.main()
