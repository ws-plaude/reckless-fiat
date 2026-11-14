"""Describe reckless.exe imports using target objects, without building the wallet."""

import argparse
from pathlib import Path
import subprocess


def symbols(nm, files):
    result = subprocess.run(
        [nm, "-g", "--defined-only", "--format=posix", *files],
        check=True, capture_output=True, text=True,
    )
    exports = {}
    for line in result.stdout.splitlines():
        fields = line.split()
        if len(fields) < 3:
            continue
        name, kind = fields[:2]
        # Match Reckless's gen_host_exports.sh exclusions.
        if name.startswith((".", "DW.ref.", "__emutls_")):
            continue
        if kind.upper() not in {"T", "W", "B", "D", "R", "S", "G", "V"}:
            raise ValueError(f"Unsupported symbol type {kind}: {name}")
        data = kind.upper() not in {"T", "W"}
        if name in exports and exports[name] != data:
            raise ValueError(f"Conflicting symbol types: {name}")
        exports[name] = data
    if not exports:
        raise ValueError("No host exports found")
    return exports


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nm", required=True)
    parser.add_argument("--dlltool", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("files", nargs="+")
    args = parser.parse_args()
    exports = symbols(args.nm, args.files)
    definition = args.output.with_suffix(".def")
    definition.write_text("LIBRARY reckless.exe\nEXPORTS\n" + "".join(
        f"{name}{' DATA' if exports[name] else ''}\n" for name in sorted(exports)
    ))
    subprocess.run([
        args.dlltool, "--dllname", "reckless.exe", "--def", str(definition),
        "--output-lib", str(args.output),
    ], check=True)


if __name__ == "__main__":
    main()
