"""Offline measurement for a two-channel, 48 kHz electrical loopback."""

import argparse
from array import array
import json
from math import sqrt
from pathlib import Path
import random
from statistics import median
import sys
import wave

RATE, INTERVAL, COUNT = 48000, 4800, 100
ROUTES = ("calibration", "removed", "bypass", "engaged", "control")


def write(path, channels, samples):
    pcm = array("h", samples)
    if sys.byteorder == "big":
        pcm.byteswap()
    with path.open("xb") as dest, wave.open(dest, "wb") as w:
        w.setparams((channels, 2, RATE, 0, "NONE", "not compressed"))
        w.writeframes(pcm.tobytes())


def stimulus():
    rng = random.Random(1)
    burst = [rng.choice([-1024, 1024]) for _ in range(128)]
    return [0] * INTERVAL + (burst + [0] * (INTERVAL - len(burst))) * COUNT


def read(path, channels):
    with wave.open(str(path), "rb") as w:
        if (w.getnchannels(), w.getsampwidth(), w.getframerate()) != (channels, 2, RATE):
            raise ValueError(f"{path}: expected {channels} channels, 16-bit PCM, 48000 Hz")
        data = array("h", w.readframes(w.getnframes()))
        if len(data) != channels * w.getnframes() or not data:
            raise ValueError(f"{path}: missing samples")
    if sys.byteorder == "big":
        data.byteswap()
    if max(map(abs, data)) >= 32767:
        raise ValueError(f"{path}: clipped input")
    return data


def onsets(samples):
    noise = samples[:RATE // 20]
    threshold = max(8, 8 * sqrt(sum(x*x for x in noise) / len(noise)))
    hits = [i for i, x in enumerate(samples) if abs(x) > threshold]
    starts = []
    for index, i in enumerate(hits):
        if starts and i - starts[-1] < INTERVAL // 2:
            continue
        if index + 2 < len(hits) and hits[index + 2] <= i + 3:
            starts.append(i)
    if (len(starts) != COUNT or starts[0] < RATE // 20
            or any(abs(b - a - INTERVAL) > 480 for a, b in zip(starts, starts[1:]))):
        raise ValueError(f"Expected {COUNT} regularly spaced bursts, found {len(starts)}")
    return starts


def measure(stereo):
    a, b = stereo[::2], stereo[1::2]
    onset, correlation = [], []
    for i, j in zip(onsets(a), onsets(b), strict=True):
        if abs(i - j) >= INTERVAL // 2 or j + 256 > len(b) or i + 128 > len(a):
            raise ValueError("Truncated or ambiguous recording")
        ref = a[i:i + 128]
        def score(k):
            return abs(sum(x*y for x, y in zip(ref, b[k:k + 128])))
        peak = max(range(j - 128, j + 129), key=score)
        if abs(peak - j) == 128:
            raise ValueError("Correlation peak at search limit")
        onset.append(j - i)
        correlation.append(peak - i)
    return {"onset": onset, "correlation": correlation}


def evaluate(measures, added):
    if added < 4:
        raise ValueError("Use a control delay of at least four frames")
    result = {}
    for method in ("onset", "correlation"):
        skew = median(measures["calibration"][method])
        group = {"recorder_skew_frames": skew}
        for route in ROUTES[1:]:
            frames = sorted(x - skew for x in measures[route][method])
            if len(frames) != COUNT or frames[0] < -1:
                raise ValueError(f"{route}: check recorder routing and skew")
            group[route] = dict(count=len(frames), median_frames=median(frames),
                                p95_ms=frames[94] / 48, p99_ms=frames[98] / 48,
                                max_ms=frames[-1] / 48)
        recovered = group["control"]["median_frames"] - group["engaged"]["median_frames"]
        if abs(recovered - added) > 1:
            raise ValueError(f"{method}: recovered {recovered}, expected {added} frames")
        group["added_frames"] = recovered
        result[method] = group
    result["within_10_ms"] = {r: result["onset"][r]["p95_ms"] <= 10
                              for r in ROUTES[1:-1]}
    return result


def listening(dry, wet, dest):
    clips = [read(path, 1) for path in (dry, wet)]
    if len(clips[0]) != len(clips[1]) or clips[0] == clips[1]:
        raise ValueError("Use equal-length distinct takes of the same source")
    levels = [sqrt(sum(x*x for x in clip) / len(clip)) for clip in clips]
    if min(levels) < 1:
        raise ValueError("Silent recording")
    dest.mkdir(mode=0o700)
    wet_index = random.SystemRandom().randrange(2)
    for index, name in enumerate(("A", "B")):
        src = int(index == wet_index)
        gain = min(levels) / levels[src]
        write(dest / f"{name}.wav", 1, (round(x * gain) for x in clips[src]))
    with (dest / "answer.txt").open("x") as out:
        print("Processed:", "AB"[wet_index], file=out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True, dest="command")
    commands.add_parser("generate").add_argument("output", type=Path)
    analyze = commands.add_parser("analyze")
    analyze.add_argument("directory", type=Path)
    analyze.add_argument("--added-frames", type=int, required=True)
    pair = commands.add_parser("listen")
    for arg in ("dry", "wet", "destination"):
        pair.add_argument(arg, type=Path)
    args = parser.parse_args()
    if args.command == "generate":
        write(args.output, 1, stimulus())
    elif args.command == "listen":
        listening(args.dry, args.wet, args.destination)
    else:
        data = {r: measure(read(args.directory / f"{r}.wav", 2)) for r in ROUTES}
        summary = evaluate(data, args.added_frames)
        print(json.dumps({"summary": summary, "raw_frames": data}, indent=2))
        sys.exit(0 if all(summary["within_10_ms"].values()) else 1)
