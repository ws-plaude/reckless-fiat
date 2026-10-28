# Silent plugin SDK snapshot

The public plugin SDK of Silent commit `18a8ffcdd0dcfd8078f70faf4d3cb8ae6aff1f4d`.
The fifteen Silent files are that commit's Git blobs, byte for byte: every public
header under `src/interfaces/`, `src/theme/Palette.h` and the host's implementation
of its declarations, `src/theme/Palette.cpp`. Unrelated host changes and working-tree
edits are not included. The sixteenth file, `lib/qontrol/src/common.h`, is from
qontrol commit `dfc65d17ddb7e04f242cc53cedc59c06f0a7700e`, pinned by that Silent
commit's `flake.lock`. Its source NAR hash is
`sha256-lJ1+DKEYTXCmJHDd/+5sZTmpaksXWeOZHbvlbgvOSXg=`.
Builds use only this vendored snapshot, never a live host checkout.

The public headers no longer include generated Rust/CXX headers, so `silent.h`, its
CXX license texts and the `lib/include` directory are gone. `Palette.cpp` is
compiled only into the Windows import-discovery objects, so palette functions
resolve against `silent.exe`. It is never linked into the plugin.

`SHA256SUMS` records the sixteen original paths and their content hashes. Verify
from `include/` with `sha256sum -c ../SHA256SUMS`. To check provenance, compare
each Silent file with `git show <commit>:<path>` and common.h with the locked
qontrol source's `src/common.h`.

The SHA-256 of `SHA256SUMS` itself identifies the complete ordered file set:
`745db58de7f9e5970f07992a6bd660d2e43bf5a9b85e07558d8bbe63e0e29c3d`.

`python3 -I scripts/verify-sdk.py /path/to/silent /path/to/qontrol-source`
checks all sixteen files against the committed Silent blobs and the qontrol
source NAR hash. It rejects changed checksums, missing or extra files and
sources from another revision. It does not compile or run the plugin.

`--worktree` compares a Silent working tree instead, for reviewing an uncommitted
host change only; it does not verify the pinned commit.

The snapshot targets IPlugin/10.0, IModule/3.0 and unchanged IFeed/3.0. Both
Q_PLUGIN_METADATA and Q_INTERFACES use the SDK's IPlugin declaration; no separate
IID override is used. Older hosts, including IPlugin/3.0 Silent
`fdb225a5e28a04d21321cc9ad800ec0316a1a071`, cannot load this plugin and must
upgrade. Do not downgrade the SDK. Match Qt, architecture and compiler ABI too.

The fifteen public SDK files and qontrol lock identity are byte-identical to
`c76760cf32d0accede9873335a1f7a2e5d4d1b94`, used for the earlier ABI10 builds
and source-based tests. No producer rebuild or broad-test repeat was needed
because the SDK bytes are identical. The retained rebuilt ABI10 local bundle
(Qt 6.8) was copied unchanged and passed import, enable and lifecycle retests
with the stable final host's `build/host_smoke`, using a fresh isolated HOME and
networking disabled. These are retained-binary results, not a rebuild from final
host source; see the [receipts](../README.md#abi10-refresh-verification).

The full interface closure, palette and qontrol connection constants are kept
without reducing declarations. No wallet or qontrol implementation is built.
Optional host integration requires matching sources; an absent ignored qontrol
checkout uses the pinned vendored common.h, still checked against SHA256SUMS.
When compiling the real coordinator, its Qontrol aggregate include also needs
the full locked framework source. Pass `-DQONTROL_SOURCE_DIR=/path/to/qontrol`
if the host fixture has no ignored qontrol checkout. No framework build is needed.

`nix/toolchains.nix` is adapted from Silent's Qt/toolchain definitions and pinned
independently by this repository's lock. Windows import discovery uses SDK moc
objects of every public QObject interface, the palette implementation, and
matching static Qt Core/Gui/Widgets/Svg exports, not a wallet binary.
Discovery objects and Qt archives are not linked into the production plugin.
Data imports are marked DATA for MinGW auto-import.
