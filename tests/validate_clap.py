"""Run the pinned CLAP checker and account for its 8 kHz request."""

from collections import Counter
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import zipfile


ARCHIVES = {
    "darwin": ("macos-15-aarch64",
               "719a0248ea431718bb7c92c8a0b9a78afa0bb23d692cf452e80973fe8b89282d"),
    "win32": ("windows",
              "d935c3af0a45c3911ea2e900f4aa5d6709dac82bb485f0c4ce28648ab2cd0c10"),
}
SKIPS = {
    "preset-discovery-crawl", "preset-discovery-descriptor-consistency",
    "preset-discovery-load", "process-audio-double-out-of-place",
    "process-audio-double-in-place", "process-note-out-of-place-basic",
    "process-note-inconsistent", "process-note-wildcard",
    "layout-audio-ports-activation", "layout-configurable-audio-ports",
}


def unpack(data, platform):
    if hashlib.sha256(data).hexdigest() != ARCHIVES[platform][1]:
        raise ValueError("Unknown CLAP validator archive")
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        if platform == "win32":
            return archive.read("clap-validator.exe")
        inner, = archive.namelist()
        with tarfile.open(fileobj=io.BytesIO(archive.read(inner)), mode="r:gz") as tar:
            return tar.extractfile("clap-validator").read()


def check(rows, rc, platform=sys.platform):
    skips = SKIPS | ({"scan-rtld-now"} if platform == "win32" else set())
    counts = Counter()
    seen = set()
    for row in rows:
        test, = row["test"].values()
        name = test["test"]
        if name in seen:
            raise ValueError(f"Duplicate test: {name}")
        seen.add(name)
        status = row["status"]
        code = status["code"]
        counts[code] += 1
        if name == "process-varying-sample-rates":
            if (test.get("plugin_id") != "com.semnil.live-formant"
                    or code != "failed" or status["details"] !=
                    "Error while processing with 8000.00hz sample rate\n"
                    "'clap_plugin::activate()' returned false."):
                raise ValueError(row)
        elif code != ("skipped" if name in skips else "success"):
            raise ValueError(row)
    print("CLAP validation:", dict(counts))
    if rc != 1 or counts != {"success": 43 - len(skips), "skipped": len(skips), "failed": 1}:
        raise ValueError(f"Unexpected report or exit code {rc}")
    print("Expected failure: process-varying-sample-rates requests 8000 Hz")


def main(plugin):
    target, _ = ARCHIVES[sys.platform]
    url = ("https://github.com/free-audio/clap-validator/releases/download/"
           f"0.4.1/clap-validator-0.4.1-127-g152b982-{target}.zip")
    with tempfile.TemporaryDirectory() as folder:
        data = subprocess.check_output(
            ["curl", "-fsSL", "--retry", "2", "--max-time", "45", url], timeout=145)
        exe = Path(folder) / ("validator.exe" if sys.platform == "win32" else "validator")
        exe.write_bytes(unpack(data, sys.platform))
        exe.chmod(0o755)
        result = subprocess.run(
            [exe, "validate", "-j", "2", "--json", plugin.resolve()],
            stdout=subprocess.PIPE, timeout=150)
        check(json.loads(result.stdout)["results"], result.returncode)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
