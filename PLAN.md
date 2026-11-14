# Distribute fiat as one Reckless bundle (ws-plaude/silent#69)

Scope: producer side only. Do not edit Reckless, the price
contract, transport, dependencies or active plugin installations.

1. Refresh the SDK to Reckless `53a5b96` (IPlugin/8.0): every public interface header,
   the palette header and its host implementation, and the locked qontrol
   `common.h`. Drop the generated `reckless.h`. Update checksums and `verify-sdk.py`.
2. Package one ZIP bundle, `fiat.reckless`: root `manifest.json` (format 1, metadata
   from `cpp/fiat.json`, native entry, compatibility, empty translations) and
   `payload/<library>`. CMake supplies IID, OS, architecture and Qt version; the
   script checks them against the library's embedded Qt metadata and copies its
   architecture requirements. CMake installs only the bundle; Nix also retains
   runtime reference records in `nix-support`, after native fixups and packing.
3. Port the optional host harness to ABI 8 and the host's Rust-backed admission.
4. Check SDK provenance, Linux build and bundle, symbol resolution, Rust tests and
   lint, host harness, C++ format/tidy and Nix syntax. No Nix build.
