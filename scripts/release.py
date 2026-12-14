"""Validate release inputs and create a draft only on explicit main dispatch."""

from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from package import VERSION, require


TAG = "v" + VERSION
PREFIX = "Live-Formant-" + VERSION + "-"
WIN = PREFIX + "windows-x64.zip"
MAC = PREFIX + "macos-arm64.dmg"
TEST = PREFIX + "macos-arm64-test.zip"


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def assemble(inputs, stage):
    stage.mkdir()
    for target, name in [("windows-x64", WIN), ("macos-arm64-test", TEST)]:
        root = inputs / target
        archive = root / name
        require({p.name for p in root.iterdir()} == {name, name + ".sha256"},
                f"Unexpected files in {root}")
        actual = digest(archive)
        expected = (root / (name + ".sha256")).read_text(encoding="ascii")
        require(expected == f"{actual}  {name}\n", f"Checksum mismatch: {name}")
        if name == WIN:
            shutil.copyfile(archive, stage / name)
        else:
            subprocess.run(["ditto", "-x", "-k", archive, "plugins"], check=True)
    print("Verified both package digests")


def assets(root):
    return {p.name: digest(p) for p in root.iterdir()}


def checksums(root):
    files = assets(root)
    require(set(files) == {MAC, WIN}, "Expected one disk image and one Windows ZIP")
    with (root / "SHA256SUMS").open("x", encoding="ascii", newline="\n") as out:
        for name in sorted(files):
            print(f"{files[name]}  {name}", file=out)


def api(path):
    return json.loads(subprocess.check_output(
        ["gh", "api", "repos/" + os.environ["GITHUB_REPOSITORY"] + "/" + path],
        timeout=45))


def preflight():
    env = os.environ
    require(env["GITHUB_EVENT_NAME"] == "workflow_dispatch" and
            env["GITHUB_REPOSITORY"] == "semnil/live-formant" and
            env["GITHUB_REF"] == "refs/heads/main" and env["REQUESTED_TAG"] == TAG,
            "Use a manual main run with the exact Cargo tag")
    sha = env["GITHUB_SHA"]
    require(re.fullmatch("[0-9a-f]{40}", sha) and api("commits/main")["sha"] == sha,
            "The selected revision is no longer main")
    require(not any(t["ref"] == "refs/tags/" + TAG for t in
                    api("git/matching-refs/tags/" + TAG)), "Tag already exists")
    require(not any(r["tag_name"] == TAG for r in api("releases?per_page=100")),
            "Release already exists")
    for workflow in ("build", "ownership", "measurements", "packages"):
        runs = api(f"actions/workflows/{workflow}.yml/runs?branch=main&event=push&head_sha={sha}")["workflow_runs"]
        require(runs and runs[0]["head_sha"] == sha and runs[0]["conclusion"] == "success",
                f"Missing green main run for {workflow}")
    return sha


def draft(root):
    require(os.environ["CREATE_DRAFT"] == "true", "Draft creation was not requested")
    sha = preflight()
    local = assets(root)
    require(set(local) == {WIN, MAC, "SHA256SUMS"}, "Unexpected assets")
    expected = "".join(f"{local[name]}  {name}\n" for name in sorted([WIN, MAC]))
    require((root / "SHA256SUMS").read_text(encoding="ascii") == expected,
            "Release checksums changed")
    subprocess.run(["gh", "release", "create", TAG, "--draft", "--target", sha,
                    "--title", f"Live Formant {VERSION}", "--generate-notes",
                    *(root / name for name in sorted(local))], check=True, timeout=240)
    result = json.loads(subprocess.check_output(
        ["gh", "release", "view", TAG, "--json", "isDraft,targetCommitish,tagName,assets"],
        timeout=45))
    require(result["isDraft"] and result["targetCommitish"] == sha and result["tagName"] == TAG,
            "Unexpected draft target")
    remote = {a["name"]: a["digest"] for a in result["assets"]}
    require(remote == {k: "sha256:" + v for k, v in local.items()}, "Uploaded assets differ")
    print(f"Verified three assets in draft {TAG}")


if __name__ == "__main__":
    stage = Path("release")
    match sys.argv[1:]:
        case ["preflight"]:
            preflight()
        case ["assemble"]:
            assemble(Path("inputs"), stage)
        case ["checksums"]:
            checksums(stage)
        case ["draft"]:
            draft(stage)
        case _:
            raise SystemExit("Expected preflight, assemble, checksums or draft")
