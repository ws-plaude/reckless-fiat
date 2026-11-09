# Silent plugin SDK snapshot

The public plugin SDK of Silent commit `288bdd9780d9d284e8aa1fe41feaf7f3f4da2257`.
The Silent files are that commit's Git blobs, byte for byte: every public header
under `src/interfaces/` (with `backend/`), `src/theme/Palette.h` and the host's
implementation of its declarations, `src/theme/Palette.cpp`. Unrelated host changes
and working-tree edits are not included. `lib/qontrol/src/common.h` is from qontrol
commit `dfc65d17ddb7e04f242cc53cedc59c06f0a7700e`, pinned by that Silent commit's
`flake.lock`. Its source NAR hash is
`sha256-lJ1+DKEYTXCmJHDd/+5sZTmpaksXWeOZHbvlbgvOSXg=`.
Builds use only this vendored snapshot, never a live host checkout.

The public headers no longer include generated Rust/CXX headers, so `silent.h`, its
CXX license texts and the `lib/include` directory are gone. `Palette.cpp` is
compiled only into the Windows import-discovery objects, so palette functions
resolve against `silent.exe`. It is never linked into the plugin.

`SHA256SUMS` records the 24 original paths and their content hashes. Verify
from `include/` with `sha256sum -c ../SHA256SUMS`. To check provenance, compare
each Silent file with `git show <commit>:<path>` and common.h with the locked
qontrol source's `src/common.h`.

The SHA-256 of `SHA256SUMS` itself identifies the complete ordered file set:
`1debd9b1dbc4c14bab7d83be6dc60b805c8ba1cb48be979107d982a8d5771092`.

`python3 -I scripts/verify-sdk.py /path/to/silent /path/to/qontrol-source`
checks every file against the committed Silent blobs and the qontrol source NAR
hash, and that the set is exactly that commit's public SDK files. It rejects
changed checksums, missing or extra files and sources from another revision. It
does not compile or run the plugin.

`--worktree` compares a Silent working tree instead, for reviewing an uncommitted
host change only; it does not verify the pinned commit.

The snapshot targets IPlugin/12.0, IModule/3.0 and unchanged IFeed/3.0. Both
Q_PLUGIN_METADATA and Q_INTERFACES use the SDK's IPlugin declaration; no separate
IID override is used. Older hosts, including IPlugin/11.0 Silent
`0f2e0799e95044b470b649fac208282cb643e76d`, cannot load this plugin and must
upgrade. Do not downgrade the SDK. Match Qt, architecture and compiler ABI too.

ABI 12 changes the backup and restore signatures of `backend::IAccountBackend`
(IAccountBackend/2.0): backups open with xpubs or a mnemonic instead of a password,
and a new `backupLocked` signal names the xpubs that may open one. The feed uses
none of it; its `IFeed/3.0` is unchanged.
Silent's `src/interfaces/abi_hashes.txt` records the layout of each header under
these IIDs.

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
