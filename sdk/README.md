# Silent feed SDK snapshot

Ten headers are exact Git blobs from Silent commit
`fdb225a5e28a04d21321cc9ad800ec0316a1a071`. The eleventh,
`lib/qontrol/src/common.h`, is from qontrol commit
`dfc65d17ddb7e04f242cc53cedc59c06f0a7700e`, pinned by that Silent commit's
`flake.lock`. Its source NAR hash is
`sha256-lJ1+DKEYTXCmJHDd/+5sZTmpaksXWeOZHbvlbgvOSXg=`.
No header comes from a mutable checkout.

`SHA256SUMS` records the eleven original paths and their content hashes. Verify
from `include/` with `sha256sum -c ../SHA256SUMS`. To check provenance, compare
each Silent header with `git show <commit>:<path>` and common.h with the locked
qontrol source's `src/common.h`.

`python3 -I scripts/verify-sdk.py /path/to/silent /path/to/qontrol-source`
checks all eleven headers against the committed Silent blobs and the qontrol
source NAR hash. It rejects changed checksums, missing or extra headers and
sources from another revision. It does not compile or run the plugin.

The preserved declarations target IPlugin/3.0, IFeed/3.0 and IInstance/1.0,
including the exact Host virtual-method order. They do not include the newer
Host::transactions slot. Both Q_PLUGIN_METADATA and Q_INTERFACES use the SDK's
IPlugin declaration; no separate IID override is used. Newer IPlugin/4.0 hosts
are not supported by this snapshot. Match Qt, architecture and compiler ABI too.

The full interface closure, palette and qontrol connection constants are kept
without reducing declarations. The committed generated `lib/include/silent.h`
is retained for snapshot completeness, but these feed interfaces do not include
it. No wallet or qontrol implementation is built. Optional host integration
requires matching headers; an absent ignored qontrol checkout uses the pinned
vendored common.h, still checked against SHA256SUMS.
When compiling the real coordinator, its Qontrol aggregate include also needs
the full locked framework source. Pass `-DQONTROL_SOURCE_DIR=/path/to/qontrol`
if the host fixture has no ignored qontrol checkout. No framework build is needed.

The target Silent lock records CXX 1.0.194 (crates.io checksum
`747d8437319e3a2f43d93b341c137927ca70c0f5dabeea7a005a73665e247c7e`).
The unmodified MIT and Apache-2.0 license texts from CXX 1.0.194 are in
`licenses/`; CXX permits either license. Existing header notices are preserved.
No new license is assigned to Silent or qontrol by this snapshot.

`nix/toolchains.nix` is adapted from Silent's Qt/toolchain definitions and pinned
independently by this repository's lock. Windows import discovery uses SDK moc
objects and matching static Qt Core/Gui/Widgets/Svg exports, not a wallet binary.
Discovery objects and Qt archives are not linked into the production plugin.
Data imports are marked DATA for MinGW auto-import.
