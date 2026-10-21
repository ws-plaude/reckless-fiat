# Independent fiat currency execution

Scope: silent-fiat only, on master without commits. Fix shared-queue starvation.
Do not change transport sources/tests, dependencies, settings, host or SDK.

1. Replace the single FIFO with six bounded currency queues. Reserve one fetch
   worker for each currency; two shared workers take queued tasks in round-robin
   currency order. Keep eight workers total. A dedicated worker never takes work
   from another currency, so stalled USD/EUR/GBP requests cannot consume KRW,
   CAD or JPY's reserved capacity. Shared workers still allow parallel sources
   within a currency without waiting for its dedicated worker's network call.
2. Protect only queue selection with a mutex and condition variable. Run network
   calls and result sends outside the lock. Bound each queue to the source count,
   reject overflow rather than blocking the scheduler, and retain bounded result
   mpsc and all-source per-currency aggregation. Wake and explicitly join every
   worker on shutdown or partial construction failure.
3. Add a bounded std mocked-job regression for the original eight early jobs
   (three Bitstamp, three Bitfinex, two Coinbase). Keep them stalled until healthy
   unrelated currencies, including KRW, have completed their source accounting
   and published. Do not require all eight stalled jobs to run simultaneously:
   the fix deliberately prevents them occupying all eight workers. Cover shared
   round-robin selection and queue bounds as well.
4. Update README and this plan with actual source counts and checks. Run only
   source formatting, locked offline metadata and static diffs/hash checks.
   Do not run builds, tests, Clippy or CI. Preserve the fixed socket transport
   and its regression tests byte-for-byte with feerate.

## Verification status

Implemented six dedicated currency workers and two round-robin shared workers,
with 14 queued tasks per currency, a maximum of eight active tasks and the
existing 84-outcome result channel. Queue overflow returns an error without
blocking. Shutdown closes all lanes, wakes idle workers and joins every handle.
All-source aggregation, clocks, cancellation and transport code are unchanged.

Added the saturation regression and two queue-selection/bounds tests. Updated
the existing pool cleanup test to submit typed currency jobs. The static source
inventory is 38 test functions, up from 35 before this fix; all 22 original test
names remain. These counts are not execution results.

Static checks performed:

- Formatting only the edited Rust files with child traversal disabled, followed
  by `cargo fmt --all -- --check`.
- `git diff --check`.
- `cargo metadata --offline --locked --format-version 1`, with default features
  and with `--all-features`: 110 resolved packages in each graph, no async stack
  or sibling checkout dependency. The unchanged lockfile has 116 entries.
- SHA256 checks confirm Cargo.toml, Cargo.lock, socket.rs, socket/tests.rs and
  transport/tests.rs are unchanged from task startup. The socket source and
  its regression tests remain byte-identical to feerate.
- Static test-name inventory and master branch check.

No builds, tests, Clippy, CI or runtime unload checks were run. The saturation
regression, worker scheduling and cleanup have not been compiled or executed.
