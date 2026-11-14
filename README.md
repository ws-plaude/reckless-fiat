# Reckless fiat prices

Independent Rust price aggregation with a thin Qt/CXX `IPlugin/1.0` / `IFeed/1.0`
runtime plugin, distributed as one bundle file. No server, database, backfill, settings, UI or persistence.
All six currencies are advertised: USD, EUR, GBP, CAD, JPY and KRW.

**CAD is unavailable with current verified coverage.** Kraken and NDAX responded
to public candle requests; the documented VirgoCX endpoint returned HTTP 403
with a Cloudflare challenge. That is an ordinary source failure. The plugin
does not bypass challenges, lower quorum, or synthesize CAD through FX. CAD can
become available only when three distinct exchanges supply qualifying candles.

## Price contract

- Fetch immediately on enable, whether selected or not, then every 64 seconds.
  Missed ticks are skipped, not replayed in a burst.
- For each currency, wait for all its source requests to succeed or fail. Select
  the newest finalized one-minute candle with at least three distinct exchanges
  at exactly the same UTC start timestamp. Use all successful observations for
  that minute, sorted numerically; take the upper middle when the count is even.
  Completion order never decides which three sources count.
- Quotes are fiat units per BTC, not per satoshi. Prices must be finite and
  positive. Future, unfinalized, unaligned and five-minute-old candles are rejected.
  Conflicting duplicate observations disqualify that source for the minute.
- Only candles already closed at poll start qualify. OKX must also set `confirm=1`;
  Kraken's final, always-uncommitted row is excluded. Korean candle UTC start time
  is distinct from the last-trade timestamp. NDAX's current ten-field response
  carries end at index 0 and start at index 9; both must bound exactly 60 seconds.
  Older nine-field NDAX responses fail closed rather than guessing their start.
- Each currency updates independently. A failed quorum explicitly withdraws that
  currency with `conversionRate(..., 0)`. Later quorum restores it. An unavailable
  currency does not block other currencies or disappear from discovery.
- Expiry is 300 seconds from candle start, never from fetch time. A global lower
  bound accumulates monotonic elapsed time, including fractional seconds, and
  advances to wall time whenever wall time is later. It survives successful
  refetches, expired quotes and empty caches, so a stalled wall clock cannot renew
  or reinsert an expired candle. Wall time counts suspend and still rejects
  future/unfinalized candles. Observed clock rollback clears cached quotes and
  starts a new clock generation with a rebased freshness bound. Every poll is
  stamped at startup; results from older generations cannot publish or withdraw
  quotes. Newly fetched data can recover after a clock correction, while refetches
  within a generation cannot renew expired data. No clock history is retained.
  Reads and the 100 ms snapshot timer recheck expiry.
- The existing QThread schedules eight std fetch workers through bounded currency
  queues and a bounded result channel. Six workers are reserved, one per currency;
  two shared workers take queued jobs in round-robin currency order. Currencies
  publish independently after all their sources finish, including failures.
  Stop cancels in-flight work, explicitly joins
  every fetch worker and the QThread, releases Rust state, and withdraws rates
  before the host can unload the library. No worker is detached.

## Fixed source matrix

These are queried markets, not a guarantee that all endpoints respond everywhere
or that three exchanges trade in every minute. Zero-volume candles supplied by
an exchange are accepted as that exchange's minute close, not as new trades.

| Exchange | USD | EUR | GBP | CAD | JPY | KRW |
| --- | --- | --- | --- | --- | --- | --- |
| Bitstamp | btcusd | btceur | btcgbp | | | |
| Bitfinex | tBTCUSD | tBTCEUR | tBTCGBP | | | |
| Coinbase Exchange | BTC-USD | BTC-EUR | BTC-GBP | | | |
| KuCoin | BTC-USDT* | BTC-EUR | | | | |
| OKX | BTC-USDT* | BTC-EUR | | | | |
| Binance | BTCUSDT* | BTCEUR | | | BTCJPY | |
| Kraken | XBTUSD | XBTEUR | XBTGBP | XBTCAD | XBTJPY | |
| Bitbank | | | | | btc_jpy | |
| GMO Coin | | | | | BTC (spot) | |
| Upbit | | | | | | KRW-BTC |
| Bithumb | | | | | | KRW-BTC |
| Coinone | | | | | | KRW/BTC |
| NDAX | | | | BTCCAD (instrument 1) | | |
| VirgoCX | | | | BTC/CAD (candidate) | | |
| Configured sources | 7 | 7 | 4 | 3 | 4 | 3 |

*The three USDT markets follow the reference's explicit USD approximation.
USDT is not USD and can depeg. No other synthetic currency conversion is used.

BitMEX is not queried: its documentation URL served an exchange shutdown notice
during verification. Its former XBTUSD/XBTEUR contracts are not counted toward
current quorum. Kraken adds direct fiat markets instead. CAD's third candidate
has documented parsing but no successful live response verified here.

Only the current five-minute window is requested where APIs support ranges.
Bitbank and GMO provide day partitions; only recent qualifying candles from those
bounded responses are retained. At a partition boundary both recent partitions
are requested. Bitbank uses UTC dates; GMO rolls at 06:00 JST. No pages are backfilled.

## Transport

`FiatInstance(proxy, username, password)` and the Rust backend constructor accept
runtime-only overrides. Empty proxy means direct. The default module uses direct
transport. No settings, environment variables or configuration storage are read.

SOCKS URLs must be `socks5://IP:port` or `socks5h://IP:port`, with a numeric proxy
address and an explicit port. Both use remote destination DNS. Optional username
and password must both be supplied, each 1 to 255 bytes. Credentials are not sent
to origins. Proxy failure never falls back to direct. System proxy environment
variables are ignored; direct DNS uses the system resolver inline on fetch workers.

The transport uses pinned ureq 3.3.0 with default features disabled, NativeTls
explicitly selected, platform certificate validation, and gzip decoding.
Production origins are fixed HTTPS URLs.
Redirects are refused. Each request has a 5-second connect and 15-second total
deadline and a 1 MiB decoded response limit, including streamed and gzip bodies.
Up to eight source requests run concurrently; partitioned sources fetch every
required URL and contribute no observations if any partition fails.
Test-only endpoint/clock injection is absent from the production build.

Each currency has a queue bounded to the 14-source matrix size and one dedicated
worker that never takes another currency's jobs. Stalled USD/EUR/GBP jobs cannot
consume CAD, JPY or KRW's dedicated execution capacity. Two shared workers rotate
among nonempty currency queues, allowing up to three parallel sources in one
currency. Queue locks cover selection only, never network calls or result sends.
Submission rejects overflow rather than blocking the scheduler. The result channel
holds at most 84 outcomes, enough for a complete source batch without workers
waiting for the scheduler to finish enqueueing. Closing the queues wakes idle
workers and explicitly joins every worker, including after partial startup.
Slow sources can still delay their own currency until all its outcomes are known;
the shared workers do not preempt in-flight calls or guarantee fresh data.

`src/transport/socket.rs` is a byte-identical local copy of silent-feerate's custom
transport, not a runtime or build dependency on that checkout. Its existing `Fee*`
type names are retained to keep the copies identical. Stock ureq SOCKS is not used:
the custom connector checks cancellation at socket waits, including connect,
SOCKS negotiation, TLS handshake I/O, headers and bodies, at 50 ms polling intervals.
Idle scheduling is woken directly. System DNS and platform certificate work cannot
be interrupted by this mechanism. They may delay joins beyond socket deadlines;
there is no universal subsecond shutdown guarantee. They still run on joined
workers, so plugin code cannot survive unload.

TCP attempts divide the remaining connect budget among the remaining resolved
addresses. A stalled IPv6 address therefore leaves time for IPv4; early failures
leave unused time available. All attempts still share the original five-second
deadline, including the subsequent SOCKS/TLS handshake. A single address keeps
the full budget. Attempts remain sequential, without extra threads.

The address-fallback follow-up copies seven regression test sources from feerate,
using an injected clock/connect operation and a real IPv4 loopback fixture. All
seven passed in both feature configurations during the IPlugin/1.0 refresh below.

## Build

Build and verify locally using Rust/Cargo 1.88+, CMake 3.22+, C++20, Qt6
Core/Gui/Widgets headers and Python 3 for packaging. Linux also needs OpenSSL
development files and pkg-config.
NativeTls uses Schannel on Windows and Security.framework on macOS. No Reckless checkout is needed. The plugin
resolves Qt and interface symbols from the host rather than linking another Qt
runtime. Match the host's Qt version, architecture and C++ ABI. A local build
loads its C++ runtime and OpenSSL from the system library paths; only Qt and
qontrol come from Reckless.

Cargo's incompatible-Rust-version fallback resolver is enabled. `Cargo.lock` is
kept for reproducible plugin releases. CMake uses `cargo build --locked`; update
the lock deliberately with the supported toolchain when changing dependencies.
Linux CMake discovers OpenSSL and supplies the same headers/library directory to
Cargo and the final plugin link. `FIAT_STATIC_OPENSSL` defaults to `OFF`; standalone
Nix Linux builds explicitly select nixpkgs' shared OpenSSL. Windows/macOS keep
their existing platform TLS libraries and standalone toolchains.

Every CMake build invokes Cargo for the required production/test Rust targets.
Cargo's incremental checks decide whether to rebuild, including after `cargo update`.
The checked-in lockfile must match the manifest.

### Bundle

Every build produces one importable ZIP bundle, `fiat.reckless`. Reckless detects the
format from the content, so the extension is only a convention and the file can be
renamed. The bundle holds exactly two entries and no directory records:

- `manifest.json`: `format_version` 1, the `id`, `name`, `version`, `description`,
  `author` and `capabilities` of `cpp/fiat.json`, the native `entry` and an empty
  `translations` list. The plugin ships no catalogs. `capabilities` is `["feed"]`:
  its instance implements the existing IFeed price interface. This is metadata
  only; it selects nothing in Reckless.
- `payload/<library>`: `libfiat.so`, `libfiat.dll` or `libfiat.dylib`.

`scripts/bundle.py` rejects duplicate or unknown metadata keys, missing or empty
strings, an invalid id and a version other than the CMake project version.

`entry.compatibility` declares `iid`, `target_os`, `target_arch`, `qt_major`,
`qt_minor` and `arch_requirements`. They are read from the Qt metadata record of the
linked library itself (the ELF note, PE section or Mach-O section), and `target_os`
and `target_arch` from the library's format and machine. Packaging fails unless
exactly one record exists, its IID equals the SDK's `RECKLESS_IPlugin_IID`, its Qt
major/minor equal the Qt Core version CMake found, and its format matches the CMake
target system. Reckless refuses a bundle whose manifest disagrees with its library. Packaging reads
the library and never loads it. Entries carry a fixed timestamp, so identical
inputs give an identical bundle.

### Nix builds from Linux x86_64

`just build`, `just build-win`, `just build-apple-arm` and `just build-apple-x86`
build Linux x86_64, Windows x86_64, macOS ARM64 and macOS x86_64 respectively.
`just build-apple` builds both Apple targets; `just build-all` builds all four
sequentially. Nix, Cargo and CMake are limited to one job.
Local `build-local`, `test`, `lint` and `clean` recipes remain available.

The bundles are `result-linux/fiat.reckless`, `result-windows/fiat.reckless`,
`result-apple-arm/fiat.reckless` and `result-apple-x86/fiat.reckless`. No loose library
or JSON is installed. Nothing is installed into a wallet.

The bundle is not standalone. Qt and qontrol come from the Reckless process: the
plugin compiles against the host's static Qt 6.6.3 headers and links neither. The
library brings its own runtime dependencies:

- Linux: libstdc++, libgcc_s, glibc and the shared OpenSSL, loaded through the
  library's RUNPATH, which a Nix build points into `/nix/store`.
- Windows: libstdc++-6.dll, libgcc_s_seh-1.dll and libmcfgthread-1.dll from the
  MinGW toolchain, any DLL of a build input, and Windows system DLLs. The bundle
  does not carry the toolchain DLLs: Windows finds them by name among the modules
  already loaded in Reckless or next to `reckless.exe`, never in the store, so the
  bundle alone is not portable. Nothing here checks that a Reckless release ships
  matching versions. The build fails on any other import that is not `reckless.exe`
  or a known Windows system DLL.
- macOS: the system libc++ and frameworks only. The build fails if the library
  loads anything else or carries an rpath.

The Nix build installs the library loose, lets the stdenv fixups (strip, RPATH
shrinking, tmpdir audit, DLL linking) process it, and packs the bundle last. Before
packing it fails if the library needs a Qt library of its own or names the host Qt
store path. The ZIP hides the library's store paths from Nix, so `nix-support/runtime-dependencies`
lists the store paths that hold the library's runtime dependencies (the RUNPATH
directory and, for a symlink, its target), or on Windows the store providers of
those DLLs. They live as long as the build output: Reckless imports an encrypted
copy of the bundle and holds no garbage-collector root, so keep `result-linux` (or
another root) while the imported plugin is in use. Without it, a garbage collection
deletes those libraries and the plugin no longer loads. `nix/bundle-hook-test.sh`
runs the packaging hook under a mock fixup phase on a real ELF fixture; it needs a
C++ compiler, `patchelf`, `strip` and Python 3.

The repository owns its toolchains in `nix/`: pinned Qt 6.6.3, Rust, MinGW and
LLVM 18 with the Xcode 12.2 SDK (macOS 11 deployment target). Cargo dependencies
are vendored from `Cargo.lock`. No Reckless, bwk, spdk or qontrol build is involved.
Only nixpkgs, rust-overlay, qt_static, qtbase and qtsvg are flake inputs.
Just and Nix are required; Nix supplies the remaining build tools.

The SDK targets Reckless commit
`20867c815c5badeb8306dbfc285046cb4f963bde`, with immutable provenance in
[`sdk/README.md`](sdk/README.md). It uses IPlugin/1.0, IModule/1.0 and
IFeed/1.0. Older hosts,
including IPlugin/12.0 `288bdd9`, cannot load this plugin and must upgrade. Reckless
refuses an IPlugin/1.0 mismatch before loading the library. The SDK is not
downgraded to support older hosts. The bundle declares Qt and architecture
requirements, but nothing can check the compiler ABI: match the host's toolchain
as well.

`stop()` requests cancellation without joining on the request path. The module
retains already-closing instances and acknowledges `shutdown(req_id)` only after
worker completion, join and backend destruction. The host must await that public
completion before unloading. Cancellation of an HTTP request is not completion.

Windows generates a `reckless.exe` import archive from target-compiled SDK moc
discovery objects and matching static Qt exports. No wallet executable is built
or fetched. Discovery objects and Qt archives are not linked into the plugin.
Linux and macOS resolve the host's exported symbols at load time.

Bare `nix build .#linux` works with flakes enabled. New source files must be
tracked by Git for Git-flake evaluation. For evaluation without building:
`nix eval .#packages.x86_64-linux.linux.drvPath --raw --offline --option allow-import-from-derivation false --max-jobs 0`.

Linux x86_64 was built and packaged locally against system Qt; no Nix build has
been run. Windows import resolution, PE/Mach-O packaging and macOS loading remain
unverified.

Checked without building: SDK hashes, Python/Nix syntax, recipe dry runs, and all
four Nix derivations evaluated offline with IFD disabled and max-jobs zero. The
evaluation and a mock `just build` ran in isolated copies with empty HOME and no
adjacent wallet. The recursive derivation graph has no wallet build dependency.

### Local build

`just build-local` uses the vendored SDK and installed Qt. Extra arguments are
passed to CMake. It does not search for a wallet checkout.

Before each build or test, check available memory, memory pressure and active
compilers. Wait for other project builds to finish. Run all commands sequentially.

```sh
export CARGO_BUILD_JOBS=1 CMAKE_BUILD_PARALLEL_LEVEL=1
cmake -S . -B build
cmake --build build --parallel 1
```

The bundle is `build/fiat.reckless`, or `build/<configuration>/fiat.reckless` with
multi-configuration generators. Import it through Reckless's plugin import.
`cmake --install` installs only the bundle. No live-wallet installation is
performed by these build commands.

`RUST_PROFILE` accepts `dev` (default) or `release`. Windows requires matching
static Qt Core/Gui/Widgets/Svg, MinGW, Python 3 and dlltool. Cross builds require `RUST_TARGET`
and a matching CMake toolchain, compiler and sysroot for native Rust dependencies.
macOS requires exactly one explicit architecture/target pair:

- `CMAKE_OSX_ARCHITECTURES=arm64`, `RUST_TARGET=aarch64-apple-darwin`
- `CMAKE_OSX_ARCHITECTURES=x86_64`, `RUST_TARGET=x86_64-apple-darwin`

Missing, mismatched and universal architecture combinations are rejected.
Windows and macOS builds are not verified by a Linux build.

## Tests

`just test` runs only standalone Rust tests. `just test-host /path/to/reckless`
explicitly opts into real host integration tests in `build-host-tests/`.
Manual CMake invocation needs `-DFIAT_TESTS=ON` and
`-DRECKLESS_TEST_SOURCE_DIR=/path/to/reckless`. The host headers must match the SDK.
That checkout must also hold its built `lib/include/reckless.h`, `lib/libreckless.a`
and `lib/qontrol` (Reckless's `./build.sh`), from the same commit.

Rust fixtures independently encode every supported source/currency response shape.
They cover close-price selection, timestamp units, finality, currency identity,
source status errors, quorum, all-success upper median, duplicates, outages,
stale/future/nonfinite prices, suspend, rollback and recovery. Local HTTP/SOCKS5
fixtures cover remote DNS with/without authentication, no direct fallback, body
limits including decoded gzip expansion, redirects, HTTP failures and the real
total request deadline. New blocking fixtures also cover late-source accounting,
independent currency completion, network quorum outage/recovery, cancellation at
stalled proxy/TLS/header/body sockets, idle wakeup and joined worker cleanup.
Clock regressions also cover repeated successful 64-second refetches with frozen
wall time, expired-candle reinsertion after an empty cache, newer-candle recovery,
and preservation of elapsed time across 100 ms snapshot ticks. Clock-correction
tests cover recovery after a forward jump and rollback, refetch protection in the
new generation, and rejection of old in-flight successes/failures before and
after new-generation recovery.

The optional Linux wrapper test links the real Reckless `PriceFeedCoordinator` and
`PluginLibrary`. They call Reckless's Rust library, so they are built into a shared
fixture that exports only those host classes. The two CXX runtimes cannot clash.
Each loaded library passes Reckless's native admission before it is loaded. A minimal Host supports registration/removal and price caching;
unexpected non-price host calls fail. Local fake APIs exercise immediate fetch
without selection, upper median, CAD quorum failure, expiry, independent currency
outage/recovery, and active cancellation/unload/reload. The production library is
loaded for ABI/metadata checks without starting public network requests. A separate
fixture library runs the same module and worker with test-only local transport.
The harness does not instantiate the full Reckless application or HostImpl.

```sh
CARGO_TARGET_DIR=build/cargo-test CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic \
  cargo test -j 1 --all-features -- --test-threads=1
CARGO_TARGET_DIR=build/cargo-test CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic \
  cargo clippy -j 1 --all-targets --all-features -- -D warnings
cargo fmt -- --check
```

Production and test CXX headers use separate Cargo target directories. CMake
serializes Rust builds, and its tests include macOS target-input validation only,
not macOS compilation.

Historical async implementation results on Linux x86_64 with Rust 1.88.0,
GCC 14.2.0 and Qt 6.8.2, before the blocking transport migration. These numbers
have not been rerun for ureq/std workers:

- CMake build completed, producing the production bundle and local test harness.
- 22 Rust tests passed with default features and 22 with all features, one test
  thread. None ignored. Both doc-test runs contained zero tests.
- Clippy passed with `-D warnings` for all targets, both default and all features.
- All 8 CTest cases passed, including active worker cancellation/unload/reload.
- Rust formatting and C++ clang-format checks passed.
- ELF inspection confirms the production library exports only the two Qt plugin
  entry points and does not link a separate Qt runtime.
- A second, unchanged CMake build invoked both Cargo targets and completed
  incrementally, confirming CMake no longer skips Cargo based on archive timestamps.

The earlier corresponding CMake-only fix in silent-feerate was reverified separately:
11 Rust tests passed in each feature configuration, Clippy passed for both, both
CMake builds completed with Cargo invoked on the unchanged second build, and all
8 CTest cases passed. No fee runtime code was changed.

Checks were launched sequentially with one job after checking memory/pressure and
active compilers. Other project compilation caused waits before several checks.
Windows/macOS builds and sustained public-network operation remain unverified.
No commits, publication or live-wallet installation were performed.

### Reckless rename refresh verification

Verified locally on Linux x86_64 with Rust 1.88.0, GCC 14.2.0 and Qt 6.8.2, against
the SDK of Reckless commit `20867c815c5badeb8306dbfc285046cb4f963bde`
(the Reckless rename, ws-plaude/silent#113: every interface IID is now
`dev.reckless.*`). No pricing or transport code changed for this refresh.

```sh
cmake -S . -B build-host-tests -DFIAT_TESTS=ON \
  -DRECKLESS_TEST_SOURCE_DIR=/path/to/reckless \
  -DQONTROL_SOURCE_DIR=/path/to/locked-qontrol -DCMAKE_EXPORT_COMPILE_COMMANDS=ON
cmake --build build-host-tests
ctest --test-dir build-host-tests --parallel 1 --output-on-failure
```

- All 9 configured CTests passed, including bundle validation/refusals and the
  real host wrapper/loader fixture.
- `just test` passed 38 tests with default features and 38 with all features.
- `just lint` (rustfmt and strict Clippy in both feature configurations) passed.
- `nix/bundle-hook-test.sh` passed; its synthetic ELF note, exported IID and
  asserted manifest encode `dev.reckless.IPlugin/1.0`.
- `scripts/verify-sdk.py` matched all 24 SDK files against the Reckless commit and
  the locked qontrol NAR hash; `sha256sum -c` passed every entry.

`just build-local` wrote `build/fiat.reckless`. Binary-derived compatibility is
`dev.reckless.IPlugin/1.0`, Linux x86_64, Qt 6.8, architecture requirements 1. It
imported and enabled through Reckless's `host_smoke --plugin-bundle` with a fresh
HOME, including the price feed check.

SHA-256:

- Bundle: `53be57d5d54d66a025c4e49310c77f06bf72443ba8e708ec65b4749c3f4b7f14`
- SDK checksum manifest: `41b689bc0f0339504224c3c85f2028f9d19143d2de78d9ff7ce62ab7c58d7891`

Receipts: `/home/pyth/scratch/silent-113/plugins/silent-fiat/`. This is a local development build, not
a Nix output. Windows/macOS builds, devices and live quotes were not tested.

## Adapter references

No fiat-oracle code or unlicensed dependency is used. The aggregation contract and
baseline markets were compared with reference revision
`438185b581d9cd5c70fbf01df54ba830d88175ad`; adapters were independently authored
from public API specifications and read-only responses:

- [Bitstamp OHLC](https://www.bitstamp.net/api/#tag/Market-info/operation/GetOHLCData)
- [Bitfinex candles](https://docs.bitfinex.com/reference/rest-public-candles)
- [Coinbase Exchange candles](https://docs.cdp.coinbase.com/api-reference/exchange-api/rest-api/products/get-product-candles)
- [KuCoin klines](https://www.kucoin.com/docs-new/rest/spot-trading/market-data/get-klines)
- [OKX market candles](https://www.okx.com/docs-v5/en/#order-book-trading-market-data-get-candlesticks)
- [Binance market data](https://developers.binance.com/docs/binance-spot-api-docs/rest-api/market-data-endpoints)
- [Kraken OHLC](https://docs.kraken.com/api/docs/rest-api/get-ohlc-data/)
- [Bitbank public API](https://github.com/bitbankinc/bitbank-api-docs)
- [GMO Coin klines](https://api.coin.z.com/docs/en/#klines)
- [Upbit minute candles](https://global-docs.upbit.com/reference/minute-candle)
- [Bithumb minute candles](https://apidocs.bithumb.com/reference/분minute-캔들-조회.md)
- [Coinone chart](https://docs.coinone.co.kr/reference/chart)
- [NDAX ticker history](https://apidoc.ndax.io/#gettickerhistory)
- [VirgoCX specification, pinned](https://github.com/VirgocxDev/VirgocxApiDoc/blob/dd9a01a929b4cba8542433d22a303ab7ac41f4b3/README_CA.md)

Public endpoint access, market availability and exchange data-use terms can change.
This plugin does not guarantee uninterrupted quorum or suitability for trading.
