# Match the committed Silent plugin ABI

Scope: apply the feerate ABI fix to fiat on master with a separate commit. Do not
edit Silent, settings, transport, dependencies or active plugin installations.

1. Copy the verified eleven-header SDK from feerate, byte-for-byte. Its sources
   are Silent fdb225a5e28a04d21321cc9ad800ec0316a1a071 and locked qontrol
   dfc65d17ddb7e04f242cc53cedc59c06f0a7700e, not either mutable checkout.
2. Remove the newer transactions fixture override and use IPlugin/3.0 from the
   exact SDK declaration. Keep host validation strict, with vendored common.h
   available when the matching host fixture lacks its ignored qontrol checkout.
3. Copy immutable provenance and the source verification script. Verify all
   hashes, exact source bytes, locked offline metadata and formatting. Run
   single-job clippy_rebase if memory permits. Do not run builds, tests or CI.

Runtime loading and platform linkage remain pending explicit build/test approval.
