# Standalone plugin builds

Scope: independently build this plugin without finding, fetching or building
Silent or silent-feerate. Work on master without commits. No settings changes.

1. Apply the standalone build design to silent-feerate first.
2. Vendor the same exact eleven-header IPlugin/4.0 SDK snapshot, with working-tree
   provenance, per-file SHA256 hashes and preserved notices.
3. Own the same pinned native Qt, MinGW and LLVM 18 Darwin build definitions.
   Provide real Linux, Windows and both macOS derivations with locked vendored
   Cargo, serial builds and separate outputs, without wallet dependencies.
4. Generate Windows imports from SDK discovery objects and static Qt archives,
   without linking discovery objects or Qt into the production plugin.
5. Remove checkout resolvers. Default local CMake to the SDK. Keep host integration
   tests explicit through SILENT_TEST_SOURCE_DIR, ordinary tests Rust-only.
6. Check provenance, syntax, recipe dry runs and isolated offline evaluation.
   No builds, tests, CI, commits or Silent edits. Runtime compatibility remains
   unverified until separately authorized builds and loading checks are run.

## Result

Standalone build definitions and SDK are implemented independently of the other
plugin. Eleven header hashes, Python/Nix parsing and recipe dry runs pass. Normal
`just build` invokes mock nix successfully in an isolated copy with empty HOME.
Real offline Nix evaluation passes for all four distinct target derivations with
IFD disabled and max-jobs zero. The recursive derivation graph contains no wallet,
bwk, spdk or qontrol build. No compilation, tests or runtime loading were run.
