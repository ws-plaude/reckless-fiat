# Reckless plugin SDK snapshot

The public plugin SDK of Reckless commit `598d36e42995c455a907812fe5eed4528076f80e`.
The Reckless files are that commit's Git blobs, byte for byte: every public header
under `src/interfaces/` (with `backend/`), `src/theme/Palette.h` and the host's
implementation of its declarations, `src/theme/Palette.cpp`. Unrelated host changes
and working-tree edits are not included. `lib/qontrol/src/common.h` is from qontrol
commit `dfc65d17ddb7e04f242cc53cedc59c06f0a7700e`, pinned by that Reckless commit's
`flake.lock`. Its source NAR hash is
`sha256-lJ1+DKEYTXCmJHDd/+5sZTmpaksXWeOZHbvlbgvOSXg=`.
Builds use only this vendored snapshot, never a live host checkout.

This snapshot is the Reckless rename (ws-plaude/silent#113): every interface IID is
now `dev.reckless.*`, the SDK macros are `RECKLESS_IPlugin_IID`, `RECKLESS_IModule_IID`,
`RECKLESS_PLUGIN_ID` and `RECKLESS_PLUGIN_TR_PREFIX`, and plugin catalogs are named
`reckless_<locale>.lang`. The host refuses a library built against an older snapshot
and asks for a rebuild against this one.

The public headers no longer include generated Rust/CXX headers, so `reckless.h`, its
CXX license texts and the `lib/include` directory are gone. `Palette.cpp` is
compiled only into the Windows import-discovery objects, so palette functions
resolve against `reckless.exe`. It is never linked into the plugin.

`SHA256SUMS` records the 24 original paths and their content hashes. Verify
from `include/` with `sha256sum -c ../SHA256SUMS`. To check provenance, compare
each Reckless file with `git show <commit>:<path>` and common.h with the locked
qontrol source's `src/common.h`.

The SHA-256 of `SHA256SUMS` itself identifies the complete ordered file set:
`41b689bc0f0339504224c3c85f2028f9d19143d2de78d9ff7ce62ab7c58d7891`.

`python3 -I scripts/verify-sdk.py /path/to/reckless /path/to/qontrol-source`
checks every file against the committed Reckless blobs and the qontrol source NAR
hash, and that the set is exactly that commit's public SDK files. It rejects
changed checksums, missing or extra files and sources from another revision. It
does not compile or run the plugin.

`--worktree` compares a Reckless working tree instead, for reviewing an uncommitted
host change only; it does not verify the pinned commit.

The snapshot targets `dev.reckless.IPlugin/1.0`, `IModule/1.0` and `IFeed/1.0`. Both
Q_PLUGIN_METADATA and Q_INTERFACES use the SDK's IPlugin declaration; no separate
IID override is used. Older hosts, including every host before the Reckless rename and IPlugin/12.0
`288bdd9780d9d284e8aa1fe41feaf7f3f4da2257`, cannot load this plugin and must
upgrade. Do not downgrade the SDK. Match Qt, architecture and compiler ABI too.

Reckless reset every interface IID to 1.0 for prototype development and raises none
until that stage ends, so header changes keep their IIDs. Since then the backend
headers changed under `/1.0`: `IAccountBackend::backupDescription()` and
`BackupDescription`, `AccountWatch`, `OwnedOutput` and `UsedIndex` in `types.h`, the
`watch` argument of `IServiceProvider::service()` and the `WATCH_META` and
`WATCH_DESCRIPTORS` meta constants in `provider.h`, and `IBlockchain::ownedOutputs()`,
`usedIndexes()` and `reveal()`. A plugin implementing those interfaces must adopt them
and rebuild against this snapshot; this plugin implements none of them.

The full interface closure, palette and qontrol connection constants are kept
without reducing declarations. No wallet or qontrol implementation is built.
Optional host integration requires matching sources; an absent ignored qontrol
checkout uses the pinned vendored common.h, still checked against SHA256SUMS.
When compiling the real coordinator, its Qontrol aggregate include also needs
the full locked framework source. Pass `-DQONTROL_SOURCE_DIR=/path/to/qontrol`
if the host fixture has no ignored qontrol checkout. No framework build is needed.

`nix/toolchains.nix` is adapted from Reckless's Qt/toolchain definitions and pinned
independently by this repository's lock. Windows import discovery uses SDK moc
objects of every public QObject interface, the palette implementation, and
matching static Qt Core/Gui/Widgets/Svg exports, not a wallet binary.
Discovery objects and Qt archives are not linked into the production plugin.
Data imports are marked DATA for MinGW auto-import.

Since `89321a7` the snapshot also has `interfaces/widgets.h` and `Host::createQrDisplay()`, `createScanProgress()` and `createStepTrail()`: Reckless's own QR display, scan progress and step trail for a plugin's views (ws-plaude/silent#121). The new `Host` methods are appended after the existing ones.

Since `d4d107c` `SignError::DeviceRefused` and the `device_code` argument of `IKeys::error()` carry a signing device's own refusal with its bipqr code, and `plugin::musigSessionLost()` tells a lost MuSig2 session (ws-plaude/silent#126). The enum value is appended.

Since `be4ae24` `Host::createConfirmModal()` and `plugin::Confirmation` give a plugin Reckless's own confirmation modal, a `QDialog` window-modal over its tab answering through `accepted` and `rejected` (ws-plaude/silent#127). The new `Host` method is appended.

Since `20867c8` `IStepTrailWidget::setStepState()` and `plugin::StepState` give a step trail's steps their own outcome, passed, failed with a red cross or skipped (ws-plaude/silent#133). The method and the enum are appended.

Since `f5eca6a` the `IKeys::exchange()` signal and `plugin::KeyExchange` give a caller each bipqr request and reply of its keys calls over QR (ws-plaude/silent#134). The signal, the struct and `plugin::ExchangeDirection` are appended.

Since `0915982` `IKeys::unregisterDescriptor()` and its `descriptorUnregistered` signal ask a key's QR device to forget a wallet it keeps, and `plugin::DEVICE_ALIAS_UNKNOWN` (0x04) and `plugin::DEVICE_UNSUPPORTED_OPERATION` (0x0F) name its refusals (ws-plaude/silent#130). The method and the signal are appended; a plugin implementing `IKeys` (a test fake) adds the override. `Palette.h` gains `metric::ACCOUNT_QR_ACTIONS_COLUMN`.
