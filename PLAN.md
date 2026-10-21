# Silent fiat plugin

## Status

Clock-correction follow-up completed and reverified: rollback rebases freshness
and rejects in-flight observations from the previous clock generation. Fiat only;
no settings. Both Rust feature configurations pass 22 tests and all 8 CTests pass.
CAD remains in the backend currency list. VirgoCX HTTP failures are ordinary
source failures, not a reason to bypass its challenge or weaken quorum.
Repository initialized on `develop`. No commits, installation or publication.

## Final-review fixes

- Replace per-fetch age anchors with a bounded, global effective time: accumulated
  monotonic elapsed time, advanced by wall time when it is later. Keep fractional
  elapsed time so frequent snapshots cannot stop clock progress. Never reset this
  lower bound when quotes expire or polling succeeds within one clock generation.
  Rollback clears cached quotes, rebases the bound and advances the generation.
  Stamp each poll at startup and reject its results after a generation change.
  Continue checking actual wall time for future/unfinalized candles.
- Add regressions for repeated successful refetches, expiry and same-candle
  reinsertion, fresh-candle recovery, and subsecond observations. Also cover a
  forward wall jump followed by correction and normal-time recovery, and old
  in-flight completions both before and after new-generation recovery.
- Make production and test Cargo builds always-run CMake targets with declared
  byproducts in both plugins. Cargo decides whether lockfile/source changes need
  compilation, including the first build without a generated lockfile.
- The Cargo build fixes were already verified in both plugins, including second
  incremental CMake builds. For the clock-correction follow-up, reverify fiat only
  with one-job Rust/CMake builds and serial tests. Check memory/pressure and active
  compilers before each command.

## Scope

- Independent Rust fiat-price backend and thin Qt/CXX runtime plugin.
- USD, EUR, GBP, CAD, JPY and KRW, in fiat units per BTC.
- Fixed exchange sources, immediate fetch on enable, independent of selection,
  then fixed 64-second cadence. No server, database or history backfill.
- Pick the newest finalized one-minute candle with at least three distinct
  exchanges at exactly the same timestamp. Median of all successful sources
  for that candle, upper middle for even counts. Never first-three completion.
- Reject nonfinite, nonpositive, future, unfinalized and five-minute-old candles.
  Expiry is measured from candle time, not fetch time, including suspend.
  Invalidate and recover each currency independently.
- Constructor-only direct/SOCKS5 transport override, optional proxy credentials,
  remote DNS, no direct fallback, no environment proxy discovery.
- Bounded responses, connect/request deadlines and cancellation before unload.
- No settings UI, storage, settings API, Silent edits, installation or publication.

## Source coverage

Reference baseline supplied for fiat-oracle
`438185b581d9cd5c70fbf01df54ba830d88175ad`:

| Currency | Reference source count | Additional candidates checked | Result |
| --- | ---: | --- | --- |
| USD | 7 | Kraken | Baseline coverage; not revalidated in this investigation |
| EUR | 7 | Kraken | Baseline coverage; not revalidated in this investigation |
| GBP | 3 | Kraken | Kraken lists XBT/GBP online; candles not checked here |
| CAD | 0 | Kraken, NDAX, VirgoCX | Two responding candle sources; third blocked by HTTP challenge |
| JPY | 2 (Binance, Bitbank) | Kraken, GMO Coin spot | Both return minute candles; Kraken sample contains only zero-trade candles |
| KRW | 1 (Upbit) | Bithumb, Coinone | All three return matching minute timestamps |

Source availability is not a guarantee of a quorum in every minute. Do not
count multiple endpoints, markets or quote variants from one exchange twice.
The reference uses USDT for some USD sources; preserve that distinction in
the source matrix instead of presenting those markets as direct USD markets.

### CAD evidence

- [Kraken OHLC documentation](https://docs.kraken.com/api/docs/rest-api/get-ohlc-data/)
  supports `interval=1`; the final entry is explicitly uncommitted.
- `GET https://api.kraken.com/0/public/AssetPairs?pair=XBTCAD,XBTJPY,XBTGBP`
  returns online XBT/CAD, XBT/JPY and XBT/GBP markets.
- `GET https://api.kraken.com/0/public/OHLC?pair=XBTCAD&interval=1&since=1792515600`
  returned minute candles, including timestamp `1792515900`, close `116260.3`,
  trade count `46`.
- `GET https://api.ndax.io:8443/AP/GetInstruments?OMSId=1` identifies instrument
  `1` as `BTCCAD`, base BTC, quote CAD, enabled, session Running.
- `GET https://api.ndax.io:8443/AP/GetTickerHistory?OMSId=1&InstrumentId=1&Interval=60&FromDate=2026-10-20T17%3A00%3A00Z&ToDate=2026-10-20T17%3A05%3A00Z`
  returned six candle arrays. The response includes both interval-end and
  interval-start timestamps. Confirm field semantics from the
  [official NDAX API documentation](https://apidoc.ndax.io/) before implementing.
- [VirgoCX public API specification, pinned revision](https://github.com/VirgocxDev/VirgocxApiDoc/blob/dd9a01a929b4cba8542433d22a303ab7ac41f4b3/README_CA.md)
  documents unsigned `GET /api/market/history/kline`, `symbol=BTC/CAD`,
  `country=CA`, `period=1`, with `close` and millisecond `createTime` fields.
- `GET https://virgocx.ca/api/market/history/kline?country=CA&symbol=BTC%2FCAD&period=1`
  returned HTTP 403, `cf-mitigated: challenge`, HTML requesting JavaScript and
  cookies. Confirmed with both fetch and curl. No challenge bypass attempted.
  This is a documented candidate, not evidence that CAD is unsupported.
  Its live candle semantics, freshness and independence remain unverified.
- Coinbase Exchange `/products/BTC-CAD` and Advanced Trade public
  `/api/v3/brokerage/market/products/BTC-CAD` both returned HTTP 404.
- [Coinsquare](https://www.coinsquare.com/en-ca/api) requires approved clients
  to request API documentation. No public minute-candle endpoint verified.
- [Netcoins](https://netcoins.com/crypto-api-trading) describes account/API-key
  access. No public minute-candle endpoint verified.
- Bitbuy documentation/endpoint probes did not establish a public candle API.
  Failed probes alone do not prove that no such endpoint exists.

### JPY and KRW evidence

- [GMO Coin public specification](https://api.coin.z.com/docs/en/#klines):
  `GET /public/v1/klines?symbol=BTC&interval=1min&date=20261020`
  returned status 0 and spot candles at `1792515840000`, `1792515900000`,
  `1792515960000`. Use spot `BTC`, not margin `BTC_JPY`.
- Kraken XBT/JPY minute candles responded but had zero trades throughout the
  sampled window. Do not mistake carried-forward prices for fresh trades.
- [Bithumb minute-candle specification](https://apidocs.bithumb.com/reference/분minute-캔들-조회.md)
  distinguishes candle UTC time from last-trade `timestamp`.
  `GET https://api.bithumb.com/v1/candles/minutes/1?market=KRW-BTC&count=3`
  returned candles including `2026-10-20T17:04:00`, close `110291000`.
- [Coinone chart specification](https://docs.coinone.co.kr/reference/chart)
  documents `interval=1m`, millisecond candle timestamps and string close prices.
  `GET https://api.coinone.co.kr/public/v2/chart/KRW/BTC?interval=1m&size=3`
  returned success, including `1792515840000`, close `110310000.0`.
- `GET https://api.upbit.com/v1/candles/minutes/1?market=KRW-BTC&count=3`
  returned `2026-10-20T17:04:00`, close `110273000`.
  The three responses therefore contain the same finalized minute.

Checks used read-only public requests, not a running many-source poller. The
machine and responses reported 2026-10-20 during this investigation. No response
content was installed or executed. No fiat-oracle implementation was copied.

## Implementation

1. Independently author parsers from each exchange's public specification.
   Record explicit currency/market mappings and candle timestamp semantics.
   Keep the reference's available exchanges and add sources needed for quorum.
   BitMEX is excluded because its documentation endpoint now serves a shutdown
   notice. The implemented matrix is recorded in README.
2. Implement deterministic aggregation and per-currency state, including expiry
   at reads after suspend, backwards-clock invalidation and recovery.
3. Reuse the inspected silent-feerate transport and lifecycle pattern: Rust
   cancellation-aware async worker owned by a QThread, nonblocking snapshots,
   stop timer, cancel, join, then release the backend before library unload.
   FFI surface lives in `src/lib.rs`, without Result crossing CXX.
4. Wrap actual `IFeed/3.0`: `currencies`, `requestRates`, pushed
   `conversionRate`, zero-valued explicit withdrawal. Register through Host
   and the existing IModule/IPlugin lifecycle. No settings integration.
5. Use the feerate cross-platform CMake pattern: host Qt/interface symbols,
   matching ABI/toolchain, Windows host import library, macOS architecture and
   Rust-target validation, Linux export map. Rust 1.88 resolver fallback.

## Verification

Feature implementation precedes tests. All builds and tests are sequential,
one job. Before each build/test command inspect free/available memory, swap,
memory pressure and active cargo/rustc/C++ compilers; wait under pressure.
Never overlap cargo and CMake builds. No full Silent build.

- Deterministic parser fixtures for every source/currency mapping and failures.
- Aggregation: three distinct exchanges, exact minute, newest qualifying minute,
  all-success upper median, arrival-order independence, duplicates and outages.
- Reject NaN, infinity, zero, negative, future, unfinalized and stale prices.
- Per-currency invalidation/recovery; delayed fetch cannot renew an old candle;
  suspend and backwards wall-clock changes cannot extend freshness.
- Local fake HTTP/SOCKS5 endpoints: authentication, remote DNS, no fallback,
  deadlines, oversized bodies, redirects, cancellation and unload.
- Thin-wrapper tests with the real PriceFeedCoordinator and PluginLibrary,
  local APIs and feature-gated clock injection, based on feerate's harness.
- `cargo test -j 1 --all-features -- --test-threads=1`
- `cargo clippy -j 1 --all-targets --all-features -- -D warnings`
- `cargo fmt -- --check`
- Linux CMake configure/build with tests enabled, `cmake --build build --parallel 1`,
  then `ctest --test-dir build --parallel 1 --output-on-failure`.
- Report actual artifacts and results. Windows/macOS definitions alone are not
  cross-platform build verification.

Record actual verification results in README after implementation.
