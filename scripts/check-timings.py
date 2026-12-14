"""Check and print the offline callback timings recorded by CTest."""

import itertools
import math
from pathlib import Path
import sys


def report(path, formats):
    pending = set(
        itertools.product(formats, (44100, 48000, 88200, 96000), (1, 2), (32, 64, 128, 256, 512))
    )
    print("format,rate,channels,frames,median_us,p99_us,max_us,budget_us,overruns")
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if not line.startswith(("au,", "clap,", "vst3,")):
            continue
        fmt, rate, ch, size, *times, overruns = line.split(",")
        key = (fmt, int(rate), int(ch), int(size))
        median, p99, worst, budget = map(float, times)
        late = int(overruns)
        if key not in pending:
            raise ValueError(f"Unexpected or duplicate measurement: {line}")
        pending.remove(key)
        if not 0 < median <= p99 <= worst < math.inf:
            raise ValueError(f"Invalid callback times: {line}")
        if abs(budget - 1e6 * int(size) / int(rate)) > 0.001 or not math.isfinite(budget):
            raise ValueError(f"Invalid block duration: {line}")
        if not 0 <= late <= 1000:
            raise ValueError(f"Invalid overrun count: {line}")
        if (late and worst < budget) or (not late and worst > budget):
            raise ValueError(f"Overrun count disagrees with maximum: {line}")
        print(line)
    if pending:
        raise ValueError(f"Missing measurements: {sorted(pending)}")


if __name__ == "__main__":
    report(Path(sys.argv[1]), ["clap", "vst3", "au"] if sys.platform == "darwin" else ["clap", "vst3"])
