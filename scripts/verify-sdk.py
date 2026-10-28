#!/usr/bin/env python3
"""Compare the SDK with immutable upstream sources without compiling."""

import argparse
import hashlib
from pathlib import Path
import subprocess


SILENT_COMMIT = "8041d1a63f3e5489c374629aa7c59ac5a5326a82"
QONTROL_HASH = "sha256-lJ1+DKEYTXCmJHDd/+5sZTmpaksXWeOZHbvlbgvOSXg="
QONTROL_HEADER = "lib/qontrol/src/common.h"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("silent_repo", type=Path)
    parser.add_argument("qontrol_source", type=Path)
    parser.add_argument("--worktree", action="store_true", help="review only: compare the Silent working tree, not the pinned commit")
    args = parser.parse_args()
    sdk = Path(__file__).resolve().parent.parent / "sdk"
    qontrol_hash = subprocess.check_output(
        ["nix", "--extra-experimental-features", "nix-command", "hash", "path",
         str(args.qontrol_source.resolve())], text=True
    ).strip()
    if qontrol_hash != QONTROL_HASH:
        raise SystemExit("qontrol source differs from the target Silent flake.lock")

    paths = set()
    for entry in (sdk / "SHA256SUMS").read_text().splitlines():
        expected_hash, path = entry.split("  ", 1)
        if path in paths:
            raise SystemExit(f"Duplicate SDK path: {path}")
        paths.add(path)
        if path == QONTROL_HEADER:
            source = (args.qontrol_source / "src/common.h").read_bytes()
        else:
            source = (args.silent_repo / path).read_bytes() if args.worktree else subprocess.check_output(
                ["git", "-C", str(args.silent_repo.resolve()), "show",
                 f"{SILENT_COMMIT}:{path}"]
            )
        if hashlib.sha256(source).hexdigest() != expected_hash:
            raise SystemExit(f"Checksum differs from immutable source: {path}")
        if (sdk / "include" / path).read_bytes() != source:
            raise SystemExit(f"Vendored file differs from immutable source: {path}")

    actual_paths = {
        str(path.relative_to(sdk / "include"))
        for path in (sdk / "include").rglob("*") if path.is_file()
    }
    if len(paths) != 16 or paths != actual_paths:
        raise SystemExit("SDK must contain exactly the sixteen checksummed files")
    print(f"All sixteen SDK files match Silent {'working tree' if args.worktree else SILENT_COMMIT} and locked qontrol")


if __name__ == "__main__":
    main()
