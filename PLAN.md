# Match the latest Silent plugin ABI

Scope: apply the feerate ABI fix to fiat on master with a separate commit. Do not
edit Silent, settings, transport, dependencies or active plugin installations.

1. Use the same frozen eleven-header capture as feerate, byte-for-byte. The ten
   Silent headers match base commit c5375cd47a1410d57fd433b3e511e4f36bd9f50b
   with no working-tree header differences. Use locked qontrol
   dfc65d17ddb7e04f242cc53cedc59c06f0a7700e for common.h, never live build headers.
2. Use the captured IPlugin/4.0 declaration and full interface closure, including
   the generated silent.h required by types.h. Restore Host::transactions in the
   optional host fixture. Keep host validation strict.
3. Document that older incompatible hosts must upgrade, not downgrade the SDK.
   This does not establish that the reported crash is resolved. Verify all
   hashes, exact source bytes, locked offline metadata and formatting. Run
   single-job clippy_rebase if memory permits. Do not run builds, tests or CI.

Runtime loading and platform linkage remain pending explicit build/test approval.
