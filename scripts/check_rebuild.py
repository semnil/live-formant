"""Check that incremental builds restore the plug-ins used for packaging."""

import argparse
from dataclasses import dataclass
from hashlib import file_digest
import os
from pathlib import Path
import shutil
from subprocess import run
import sys
from tempfile import mkdtemp
from time import perf_counter


STALE = (
    "Live Formant.component/Contents/Info.plist",
    "Live Formant.vst3/Contents/_CodeSignature/CodeResources",
)


@dataclass(frozen=True)
class File:
    sha256: str
    mtime_ns: int


def snapshot(root):
    if root.is_symlink():
        raise ValueError(f"Unexpected symbolic link: {root}")
    files = {}
    for path in root.rglob("*"):
        if path.is_symlink():
            raise ValueError(f"Unexpected symbolic link: {path}")
        if path.is_file():
            with path.open("rb") as stream:
                digest = file_digest(stream, "sha256").hexdigest()
            files[path.relative_to(root).as_posix()] = File(digest, path.stat().st_mtime_ns)
    return files


def differences(expected, actual, unchanged):
    for name in sorted(expected.keys() | actual.keys()):
        if name not in actual:
            yield f"{name}: missing"
        elif name not in expected:
            yield f"{name}: unexpected"
        else:
            before, after = expected[name], actual[name]
            if before.sha256 != after.sha256:
                yield f"{name}: content changed (SHA-256 {before.sha256} -> {after.sha256})"
            if unchanged and before.mtime_ns != after.mtime_ns:
                yield f"{name}: modification time changed ({before.mtime_ns} -> {after.mtime_ns} ns)"


def rebuild(build, stage, expected, *, unchanged=False, guard=None):
    start = perf_counter()
    env = os.environ.copy()
    if guard:
        # CMake invokes codesign through PATH. Record even a call whose error is ignored.
        signer = guard / "codesign"
        signer.write_text('#!/bin/sh\necho "$@" >> "$LF_SIGN_LOG"\nexit 1\n')
        signer.chmod(0o755)
        log = guard / "sign.log"
        env["LF_SIGN_LOG"] = str(log)
        env["PATH"] = str(guard) + os.pathsep + env["PATH"]

    print(f"Checking {stage}", flush=True)
    result = run(["cmake", "--build", str(build), "--config", "Release", "--parallel", "2"], env=env)
    actual = snapshot(build / "plugins")
    errors = list(differences(expected, actual, unchanged))
    if guard and log.exists():
        errors.append(f"Unexpected codesign during unchanged build: {log.read_text().strip()}")
    if result.returncode:
        errors.append(f"cmake exited with status {result.returncode}")
    if errors:
        raise ValueError(f"{stage} failed\n" + "\n".join(errors))
    print(f"{stage} passed ({len(actual)} files, {perf_counter() - start:.3f} s)", flush=True)
    return actual


def check(build, mac):
    start = perf_counter()
    plugins = build / "plugins"
    original = snapshot(plugins)
    if not original:
        raise ValueError(f"No files in {plugins}. Build the plug-ins first.")
    if mac:
        for name in STALE:
            if name not in original:
                raise ValueError(f"{name}: missing before rebuild")

    # Keep the backup on the same volume. Only discard it once all checks pass.
    work = Path(mkdtemp(dir=build, prefix="rebuild-")).resolve()
    backup = plugins.rename(work / "original")
    try:
        restored = rebuild(build, "Directory recovery", original)
        rebuild(build, "Unchanged build", restored, unchanged=True, guard=work if mac else None)
        if mac:
            for name in STALE:
                path = plugins / name
                path.rename(work / path.name)
                path.write_bytes(b"Stale bundle metadata\n")
                os.utime(path, (946684800, 946684800))  # 2000-01-01 UTC
            rebuild(build, "Stale metadata recovery", original)
    except BaseException:
        if plugins.exists() or plugins.is_symlink():
            plugins.rename(work / "failed")
        backup.rename(plugins)
        shutil.rmtree(work)
        raise
    shutil.rmtree(work)
    print(f"Recovery checks passed in {perf_counter() - start:.3f} s")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    try:
        check(parser.parse_args().build, sys.platform == "darwin")
    except (OSError, ValueError) as error:
        sys.exit(str(error))
