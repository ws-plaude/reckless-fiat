# Silent feed SDK snapshot

These eleven headers are byte-for-byte copies of the user's Silent working tree
on branch `musig`, based on commit
`fdb225a5e28a04d21321cc9ad800ec0316a1a071`. This is a **working-tree snapshot**,
not the contents of that immutable commit. In particular, it includes the new
`Host::transactions` virtual method and current generated bridge types.
`SHA256SUMS` records each source path and its content hash. Verify from `include/`
with `sha256sum -c ../SHA256SUMS`.

Snapshot refreshed at 2026-10-21 01:29:29 UTC. Each host header was read once;
both plugin repositories use the same captured bytes. The SHA256 of the exact
`SHA256SUMS` file is
`c5d87c27fea1f1a01cec230c100f4af3fd21ec74a810f7ba1eb9b0b606a1d899`.
This identifies the header snapshot, not the entire host working tree. It includes
the current `cancelRequest` formatting, `SpendAvailability`, signing stages and
coordination session identifiers. The host was not locked; concurrent edits can
invalidate a later strict host check, which requires another snapshot refresh.

The preserved paths contain the full header closure for these feed plugins:
IPlugin/4.0, IFeed/3.0, their instance/account/signer/theme declarations, palette,
types, generated self-contained CXX header and qontrol connection constants.
No declarations were reduced or recreated. No wallet or qontrol implementation
is built. The host must match this snapshot's layouts, Qt and compiler ABI;
the IPlugin version string alone does not prove compatibility with older hosts.

`lib/include/silent.h` embeds CXX runtime declarations. The Silent lock records
CXX 1.0.194 (crates.io checksum
`747d8437319e3a2f43d93b341c137927ca70c0f5dabeea7a005a73665e247c7e`).
The unmodified MIT and Apache-2.0 license texts from the installed CXX 1.0.194
crate are in `licenses/`; CXX permits either license. Existing header notices
are preserved. No new license is assigned to Silent or qontrol by this snapshot.

`nix/toolchains.nix` in the repository is adapted from the Qt/toolchain portions
of the same Silent working-tree flake. Its inputs are pinned independently in
this repository's lock. The Windows import generator follows the exclusions in
Silent's `scripts/gen_host_exports.sh`, using the same Core/Gui/Widgets/Svg static
archives. It uses target-compiled SDK moc objects and a discovery-only Host::get
definition to obtain symbol names, not guessed decorations or a wallet binary.
Neither those objects nor Qt archives are linked into the production plugin.
Data imports are marked DATA in the generated definition for MinGW auto-import.
