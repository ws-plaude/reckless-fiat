# Silent fiat prices

Independent Rust price aggregation with a thin Qt/CXX `IPlugin/4.0` / `IFeed/3.0`
runtime plugin. No server, database, backfill, settings, UI or persistence.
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
- Network work runs on one QThread with a current-thread async Rust runtime.
  Stop cancels in-flight work, joins the thread, releases Rust state, and withdraws
  rates before the host can unload the library.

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
variables are ignored; direct DNS uses the async resolver.

Production origins are fixed HTTPS URLs with WebPKI certificate validation.
Redirects are refused. Each request has a 5-second connect and 15-second total
deadline and a 1 MiB response limit, including streamed bodies. All requests are
concurrent within the single async worker, with a fixed bounded source list.
Test-only endpoint/clock injection is absent from the production build.

## Build

Build and verify locally using Rust/Cargo 1.88+, CMake 3.22+, C++20, Qt6
Core/Gui/Widgets headers. No Silent checkout is needed. The plugin
resolves Qt and interface symbols from the host rather than linking another Qt
runtime. Match the host's Qt version, architecture and C++ ABI.

Cargo's incompatible-Rust-version fallback resolver is enabled. `Cargo.lock` is
kept for reproducible plugin releases. CMake uses `cargo build --locked`; update
the lock deliberately with the supported toolchain when changing dependencies.

Every CMake build invokes Cargo for the required production/test Rust targets.
Cargo's incremental checks decide whether to rebuild, including after `cargo update`.
The checked-in lockfile must match the manifest.

### Nix builds from Linux x86_64

`just build`, `just build-win`, `just build-apple-arm` and `just build-apple-x86`
build Linux x86_64, Windows x86_64, macOS ARM64 and macOS x86_64 respectively.
`just build-apple` builds both Apple targets; `just build-all` builds all four
sequentially. Nix, Cargo and CMake are limited to one job.
Local `build-local`, `test`, `lint` and `clean` recipes remain available.

Bundles are under `result-linux/fiat`, `result-windows/fiat`,
`result-apple-arm/fiat` and `result-apple-x86/fiat`. Each contains the JSON
manifest and a `.so`, `.dll` or `.dylib`. Nothing is installed into a wallet.

The repository owns its toolchains in `nix/`: pinned Qt 6.6.3, Rust, MinGW and
LLVM 18 with the Xcode 12.2 SDK (macOS 11 deployment target). Cargo dependencies
are vendored from `Cargo.lock`. No Silent, bwk, spdk or qontrol build is involved.
Only nixpkgs, rust-overlay, qt_static, qtbase and qtsvg are flake inputs.
Just and Nix are required; Nix supplies the remaining build tools.

The exact eleven-header SDK and its working-tree provenance are recorded in
[`sdk/README.md`](sdk/README.md). It advertises IPlugin/4.0 but includes interface
changes after the recorded base commit. Use a host matching these headers and
toolchain, not merely the same interface version string.

Windows generates a `silent.exe` import archive from target-compiled SDK moc
discovery objects and matching static Qt exports. No wallet executable is built
or fetched. Discovery objects and Qt archives are not linked into the plugin.
Linux and macOS resolve the host's exported symbols at load time.

Bare `nix build .#linux` works with flakes enabled. New source files must be
tracked by Git for Git-flake evaluation. For evaluation without building:
`nix eval .#packages.x86_64-linux.linux.drvPath --raw --offline --option allow-import-from-derivation false --max-jobs 0`.

The standalone build changes have not been compiled or runtime-tested on any
platform. Earlier Linux results below predate this SDK/build change. In particular,
Windows import resolution and macOS loading remain unverified.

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

The install bundle is `build/fiat/`: `libfiat.so` and `fiat.json` on Linux.
It can be imported with Silent's existing plugin importer. No live-wallet
installation is performed by these build commands. Multi-configuration generators
put the bundle under `build/fiat/<configuration>/`.

`RUST_PROFILE` accepts `dev` (default) or `release`. Windows requires matching
static Qt Core/Gui/Widgets/Svg, MinGW, Python 3 and dlltool. Cross builds require `RUST_TARGET`
and a matching CMake toolchain, compiler and sysroot for native Rust dependencies.
macOS requires exactly one explicit architecture/target pair:

- `CMAKE_OSX_ARCHITECTURES=arm64`, `RUST_TARGET=aarch64-apple-darwin`
- `CMAKE_OSX_ARCHITECTURES=x86_64`, `RUST_TARGET=x86_64-apple-darwin`

Missing, mismatched and universal architecture combinations are rejected.
Windows and macOS builds are not verified by a Linux build.

## Tests

`just test` runs only standalone Rust tests. `just test-host /path/to/silent`
explicitly opts into real host integration tests in `build-host-tests/`.
Manual CMake invocation needs `-DFIAT_TESTS=ON` and
`-DSILENT_TEST_SOURCE_DIR=/path/to/silent`. The host headers must match the SDK.

Rust fixtures independently encode every supported source/currency response shape.
They cover close-price selection, timestamp units, finality, currency identity,
source status errors, quorum, all-success upper median, duplicates, outages,
stale/future/nonfinite prices, suspend, rollback and recovery. Local HTTP/SOCKS5
fixtures cover remote DNS with/without authentication, no direct fallback, body
limits, redirects, HTTP failures and the real total request deadline.
Clock regressions also cover repeated successful 64-second refetches with frozen
wall time, expired-candle reinsertion after an empty cache, newer-candle recovery,
and preservation of elapsed time across 100 ms snapshot ticks. Clock-correction
tests cover recovery after a forward jump and rollback, refetch protection in the
new generation, and rejection of old in-flight successes/failures before and
after new-generation recovery.

The optional Linux wrapper test links the real Silent `PriceFeedCoordinator` and
`PluginLibrary`. A minimal Host supports registration/removal and price caching;
unexpected non-price host calls fail. Local fake APIs exercise immediate fetch
without selection, upper median, CAD quorum failure, expiry, independent currency
outage/recovery, and active cancellation/unload/reload. The production library is
loaded for ABI/metadata checks without starting public network requests. A separate
fixture library runs the same module and worker with test-only local transport.
The harness does not instantiate the full Silent application or HostImpl.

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

Verified on Linux x86_64 with Rust 1.88.0, GCC 14.2.0 and Qt 6.8.2:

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
