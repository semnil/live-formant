"""Build and load a checked distribution archive on its target platform."""

import argparse
from hashlib import sha256
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile
import tomllib
from zipfile import ZIP_DEFLATED, ZipFile


ROOT = Path(__file__).resolve().parents[1]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
MAC = sys.platform == "darwin"
TARGET = "macos-arm64-test" if MAC else "windows-x64"
NAME = f"Live-Formant-{VERSION}-{TARGET}.zip"
ENTRY = {"vst3": "GetPluginFactory", "clap": "clap_entry"}
if MAC:
    ENTRY["component"] = "LiveFormantFactory"


def require(ok, description):
    if not ok:
        raise ValueError(description)


def output(*args):
    return subprocess.check_output(args, text=True, errors="replace", timeout=45)


def mac_check(bundle, ext):
    binary = bundle / "Contents/MacOS/Live Formant"
    info = plistlib.loads((bundle / "Contents/Info.plist").read_bytes())
    require(info["CFBundleVersion"] == info["CFBundleShortVersionString"] == VERSION,
            "Bundle version mismatch")
    require(info["CFBundleIdentifier"] == f"com.github.semnil.live-formant.{ext}",
            "Bundle identifier mismatch")
    if ext == "component":
        major, minor, patch = map(int, VERSION.split("."))
        au, = info["AudioComponents"]
        require(au["version"] == (major << 16 | minor << 8 | patch)
                and (au["type"], au["subtype"], au["manufacturer"]) == ("aufx", "LvFm", "Smnl")
                and au["factoryFunction"] == ENTRY[ext], "Incorrect AU registration")
    require(output("lipo", "-archs", binary).strip() == "arm64", "Wrong architecture")
    exports = set(output("nm", "-gjU", binary).splitlines())
    require("_" + ENTRY[ext] in exports, f"Missing {ext} entry")
    if ext != "clap":
        expected = ({"_GetPluginFactory", "_bundleEntry", "_bundleExit"}
                    if ext == "vst3" else {"_LiveFormantFactory"})
        require(exports == expected, f"Unexpected {ext} exports")
    for line in output("otool", "-L", binary).splitlines()[1:]:
        dep = line.strip().split(" (compatibility")[0]
        require(dep.startswith(("/System/Library/", "/usr/lib/")) or
                (ext == "clap" and dep == "@rpath/Live Formant.clap/Contents/MacOS/Live Formant"),
                f"Unexpected dependency {dep}")
    output("codesign", "--verify", "--strict", bundle)
    return bundle


def windows_check(bundle, ext):
    binary = (bundle / "Contents/x86_64-win/Live Formant.vst3" if ext == "vst3" else bundle)
    vswhere = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
    tools = output(vswhere, "-latest", "-products", "*", "-find",
                   r"VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe").splitlines()
    require(tools, "Missing MSVC dumpbin")
    dumpbin = tools[-1]
    header = output(dumpbin, "/headers", binary)
    require(re.search(r"(?im)^\s*8664 machine \(x64\)", header), "Wrong architecture")
    exports = output(dumpbin, "/exports", binary).split()
    require(ENTRY[ext] in exports, f"Missing {ext} entry")
    deps = output(dumpbin, "/dependents", binary)
    print(deps)
    require(not re.search(r"(?i)(ucrtbased|msvcp\d+d|vcruntime\d+d|lf_probe|detours)\.dll", deps),
            "Debug or test dependency")
    return binary


def inventory(root, kits):
    licenses = {"CLAP": kits / "clap/LICENSE", "VST3": kits / "vst3/LICENSE.txt"}
    if MAC:
        licenses["AudioUnitSDK"] = kits / "au/LICENSE.txt"
    for source in licenses.values():
        require(source.is_file(), f"Missing SDK file {source}. "
                "Pass --kits with the same directory used for -DLF_SDK_DIR.")
    licenses["Live-Formant"] = ROOT / "LICENSE"
    if not MAC:
        licenses["Windows-Rust"] = ROOT / "native/Windows-Rust.txt"
    wanted = set()
    for name, source in licenses.items():
        path = root / "Licenses" / (name + ".txt")
        require(path.read_bytes() == source.read_bytes() and path.stat().st_size,
                f"Notice does not match {source}")
        wanted.add(path)
    for ext in ENTRY:
        bundle = root / ("Live Formant." + ext)
        if MAC:
            for item in ("Info.plist", "MacOS/Live Formant", "_CodeSignature/CodeResources"):
                wanted.add(bundle / "Contents" / item)
        else:
            wanted.add(bundle / "Contents/x86_64-win/Live Formant.vst3" if ext == "vst3" else bundle)
    files = list(root.rglob("*"))
    require(not any(p.is_symlink() for p in files), "Unexpected symbolic link")
    require({p for p in files if not p.is_dir()} == wanted, "Package contents mismatch")
    return sorted(wanted)


def package(build, dest, kits):
    require(sys.platform in ("darwin", "win32"), "Must run on target OS")
    source = build / "plugins"
    files = inventory(source, kits)
    host = build / ("lf_host" if MAC else "Release/lf_host.exe")
    dest.mkdir(parents=True, exist_ok=True)
    path = dest / NAME
    require(not path.exists(), "Use a fresh output directory")
    with tempfile.TemporaryDirectory(dir=dest) as tmp:
        candidate = Path(tmp) / NAME
        with ZipFile(candidate, "x", ZIP_DEFLATED) as z:
            for file in files:
                z.write(file, file.relative_to(source).as_posix())
        restored = Path(tmp) / "restored"
        with ZipFile(candidate) as z:
            require(z.testzip() is None, "Damaged archive")
            if not MAC:
                z.extractall(restored)
        if MAC:
            output("ditto", "-x", "-k", candidate, restored)
        for copy in inventory(restored, kits):
            require(copy.read_bytes() == (source / copy.relative_to(restored)).read_bytes(),
                    f"Changed after extraction: {copy}")
        for ext in ENTRY:
            bundle = restored / ("Live Formant." + ext)
            module = (mac_check if MAC else windows_check)(bundle, ext)
            command = [host, ext, module]
            if ext == "vst3":
                command.append(VERSION)
            subprocess.run(command, check=True, timeout=90)
        # Publish only after all tests, without replacing an earlier run.
        os.link(candidate, path)
    digest = sha256(path.read_bytes()).hexdigest()
    with path.with_suffix(".zip.sha256").open("x", encoding="ascii", newline="\n") as out:
        print(f"{digest}  {path.name}", file=out)
    print(path.name, digest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path)
    parser.add_argument("dest", type=Path)
    parser.add_argument("--kits", type=Path,
                        help="SDK directory used for -DLF_SDK_DIR (default: BUILD/kits)")
    args = parser.parse_args()
    try:
        package(args.build.resolve(), args.dest.resolve(), args.kits or args.build / "kits")
    except ValueError as error:
        parser.error(str(error))
