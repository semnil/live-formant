"""Collect line coverage from an instrumented Apple silicon build.

Usage: python3 -B scripts/coverage.py BUILD_DIR RUST_LLVM_BIN_DIR
"""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def output(*args, **kwargs):
    result = subprocess.run(args, text=True, cwd=ROOT, capture_output=True, **kwargs)
    if result.stderr:
        print(result.stderr, end="", file=sys.stderr)
    result.check_returncode()
    if "functions have mismatched data" in result.stderr:
        raise ValueError(f"Coverage map does not match {args[0]}")
    return result.stdout.strip()


def collect(lines, work, command, binary, *, rust, required=()):
    # A function can have different counters in the test and plug-in builds.
    # Match each profile to its own binary before merging the source lines.
    with tempfile.TemporaryDirectory(dir=work) as temp:
        directory = Path(temp)
        env = dict(os.environ, LLVM_PROFILE_FILE=str(directory / "%m-%p.profraw"))
        subprocess.run(command, check=True, cwd=ROOT, env=env)
        profile = directory / "merged.profdata"
        tools = [str(rust / "llvm-profdata")] if rust else ["xcrun", "llvm-profdata"]
        subprocess.run([*tools, "merge", "-sparse", "-j", "2", directory, "-o", profile],
                       check=True)
        tools = [str(rust / "llvm-cov")] if rust else ["xcrun", "llvm-cov"]
        source = ROOT / ("src" if rust else "native")
        report = output(*tools, "export", "-j", "2", "-format=lcov",
                        f"-instr-profile={profile}", binary, "-sources", source)
    hits = 0
    calls = {}
    path = None
    for record in report.splitlines():
        if record.startswith("SF:"):
            path = Path(record[3:]).relative_to(ROOT)
            if not path.is_relative_to(source.relative_to(ROOT)):
                raise ValueError(f"Unexpected coverage path {path}")
        elif record.startswith("FNDA:"):
            count, name = record[5:].split(",", 1)
            if name in required:
                calls[name] = int(count)
        elif record == "end_of_record":
            path = None
        elif record.startswith("DA:"):
            if path is None:
                raise ValueError("Line record without a source path")
            if path.name.endswith("_tests.rs"):
                continue
            number, count = map(int, record[3:].split(",")[:2])
            file = lines.setdefault(path, {})
            file[number] = file.get(number, 0) + count
            hits += count > 0
    for name in required:
        if not calls.get(name):
            raise ValueError(f"{binary} did not exercise {name}")
        print(f"{binary.parent.parent.parent.name} {name} calls={calls[name]}")
    if not hits:
        raise ValueError(f"No source lines executed in {binary}")


def measure(build, work, llvm):
    lines = {}
    tests = {}
    # Thin LTO can discard a function's counters while retaining its coverage map.
    env = dict(os.environ, RUSTFLAGS="-C instrument-coverage", CARGO_PROFILE_RELEASE_LTO="off",
               LLVM_PROFILE_FILE=str(work / "compiler-%p.profraw"))
    for mode in (["test", "--tests", "--no-run"], ["build", "--example", "verify"]):
        messages = output("cargo", *mode, "--locked", "--offline", "--release", "-j", "2",
                          "--target-dir", work / "cargo", "--message-format=json", env=env)
        binaries = [msg["executable"] for msg in map(json.loads, messages.splitlines())
                    if msg["reason"] == "compiler-artifact" and msg["executable"]]
        if not binaries:
            raise ValueError(f"No binaries from cargo {mode}")
        for binary in binaries:
            command = [binary, "--test-threads=2"] if mode[0] == "test" else [binary]
            collect(tests, work, command, binary, rust=llvm)

    # Measure both sides of the bridge in separate builds. Each binary has a
    # single profiler runtime, read by the LLVM tools that match its compiler.
    common = ("lf_parameter", "lf_decode", "lf_encode", "lf_audio_values")
    required = {"au": common, "vst3": common + ("lf_normalized", "lf_physical")}
    formats = {"vst3": "vst3", "au": "component", "au_errors": None}
    for mode, tools in (("RUST", llvm), ("NATIVE", None)):
        tree = build / mode
        cases = {**formats, "clap": "clap"} if tools else formats
        for test, extension in cases.items():
            binary = (tree / "plugins" / f"Live Formant.{extension}" / "Contents/MacOS/Live Formant"
                      if extension else tree / "lf_au_errors")
            command = ["ctest", "--test-dir", tree, "-C", "Release", "--no-tests=error",
                       "--output-on-failure", "-j", "1", "-R", f"^{test}$"]
            collect(lines, work, command, binary, rust=tools,
                    required=required.get(test, ()) if tools else ())

    # Only plug-in builds define the set of product lines. Count hits from
    # tests and examples on those lines without importing test-only branches.
    for path, counts in lines.items():
        extra = tests.get(path, {})
        for number in counts:
            counts[number] += extra.get(number, 0)
    return lines


def write(lines, dest):
    for name in ("src/bridge.rs", "src/engine.rs", "src/signal.rs", "src/clap/mod.rs", "native/vst.cpp",
                 "native/au.mm", "native/editor.mm", "native/common.hpp"):
        if not any(lines.get(Path(name), {}).values()):
            raise ValueError(f"Missing coverage for {name}")
    total = covered = 0
    with dest.open("x", encoding="utf-8") as report:
        for path, file in sorted(lines.items()):
            print(f"SF:{path}", file=report)
            for number, count in sorted(file.items()):
                print(f"DA:{number},{count}", file=report)
            hits = sum(count > 0 for count in file.values())
            print(f"LF:{len(file)}\nLH:{hits}\nend_of_record", file=report)
            print(f"{path}  {hits}/{len(file)}")
            total += len(file)
            covered += hits
    print(f"Total  {covered}/{total} ({covered / total:.2%})")


if __name__ == "__main__":
    build = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(dir=build) as work:
        write(measure(build, Path(work), Path(sys.argv[2]).resolve()), build / "lcov.info")
