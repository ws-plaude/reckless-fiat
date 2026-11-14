#!/usr/bin/env python3
"""Compare the SDK with immutable upstream sources without compiling."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess


RECKLESS_COMMIT = "89321a76063fd2de5a9d819ab5bb0b6ccbd4f771"
QONTROL_HEADER = "lib/qontrol/src/common.h"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reckless_repo", type=Path)
    parser.add_argument("qontrol_source", type=Path)
    parser.add_argument("--worktree", action="store_true", help="review only: compare the Reckless working tree, not the pinned commit")
    args = parser.parse_args()
    sdk = Path(__file__).resolve().parent.parent / "sdk"
    git = ["git", "-C", str(args.reckless_repo.resolve())]
    lock_source = (args.reckless_repo / "flake.lock").read_bytes() if args.worktree else subprocess.check_output(
        [*git, "show", f"{RECKLESS_COMMIT}:flake.lock"]
    )
    lock = json.loads(lock_source)
    locked_qontrol = lock["nodes"]["qontrol"]["locked"]
    qontrol_hash = subprocess.check_output(
        ["nix", "--extra-experimental-features", "nix-command", "hash", "path",
         str(args.qontrol_source.resolve())], text=True
    ).strip()
    if qontrol_hash != locked_qontrol["narHash"]:
        raise SystemExit("qontrol source differs from the target Reckless flake.lock")

    tree = ["ls-files"] if args.worktree else ["ls-tree", "-r", "--name-only", RECKLESS_COMMIT]
    interface_paths = subprocess.check_output([*git, *tree, "src/interfaces/"], text=True).splitlines()
    expected_paths = {path for path in interface_paths if path.endswith(".h")} | {
        "src/theme/Palette.h", "src/theme/Palette.cpp", QONTROL_HEADER,
    }

    paths = set()
    for entry in (sdk / "SHA256SUMS").read_text().splitlines():
        expected_hash, path = entry.split("  ", 1)
        if path in paths:
            raise SystemExit(f"Duplicate SDK path: {path}")
        paths.add(path)
        if path == QONTROL_HEADER:
            source = (args.qontrol_source / "src/common.h").read_bytes()
        else:
            source = (args.reckless_repo / path).read_bytes() if args.worktree else subprocess.check_output(
                [*git, "show", f"{RECKLESS_COMMIT}:{path}"]
            )
        if hashlib.sha256(source).hexdigest() != expected_hash:
            raise SystemExit(f"Checksum differs from immutable source: {path}")
        if (sdk / "include" / path).read_bytes() != source:
            raise SystemExit(f"Vendored file differs from immutable source: {path}")

    actual_paths = {
        str(path.relative_to(sdk / "include"))
        for path in (sdk / "include").rglob("*") if path.is_file()
    }
    if paths != actual_paths or paths != expected_paths:
        raise SystemExit("SDK must contain exactly the checksummed public SDK files of the Reckless tree")
    print(f"All {len(paths)} SDK files match Reckless {'working tree' if args.worktree else RECKLESS_COMMIT} "
          f"and locked qontrol {locked_qontrol['rev']} ({qontrol_hash})")


if __name__ == "__main__":
    main()
