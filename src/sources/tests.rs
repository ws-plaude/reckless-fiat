use crate::sources::{Currency, Source};
use serde_json::{json, Value};

pub(crate) const MINUTE: u64 = 1792515840;

pub(crate) fn fixture(source: Source, currency: Currency) -> Value {
    match source {
        Source::Bitstamp => {
            json!({"data":{"pair":format!("BTC/{}",currency.code()),"ohlc":[{"timestamp":"1792515840","open":"100","high":"120","low":"90","close":"110.25","volume":"2"}]}})
        }
        Source::Bitfinex => json!([[1792515840000_u64, 100, 110.25, 120, 90, 2]]),
        Source::Coinbase => json!([[1792515840, 90, 120, 100, 110.25, 2]]),
        Source::Kucoin => {
            json!({"code":"200000","data":[["1792515840","100","110.25","120","90","2","220.5"]]})
        }
        Source::Okx => {
            json!({"code":"0","data":[["1792515840000","100","120","90","110.25","2","2","220.5","1"]]})
        }
        Source::Binance => json!([[
            1792515840000_u64,
            "100",
            "120",
            "90",
            "110.25",
            "2",
            1792515899999_u64,
            "220.5",
            2,
            "1",
            "110.25",
            "0"
        ]]),
        Source::Bitbank => {
            json!({"success":1,"data":{"candlestick":[{"type":"1min","ohlcv":[["100","120","90","110.25","2",1792515840000_u64]]}]}})
        }
        Source::Upbit | Source::Bithumb => {
            json!([{"market":"KRW-BTC","unit":1,"candle_date_time_utc":"2026-10-20T17:04:00","timestamp":1792515896648_u64,"trade_price":110.25,"opening_price":100,"high_price":120,"low_price":90}])
        }
        Source::Kraken => {
            json!({"error":[],"result":{format!("XXBTZ{}",currency.code()):[[1792515840,"100","120","90","110.25","105","2",2],[1792515900,"100","120","90","111","105","2",2]],"last":1792515840}})
        }
        Source::Gmo => {
            json!({"status":0,"data":[{"openTime":"1792515840000","open":"100","high":"120","low":"90","close":"110.25","volume":"2"}]})
        }
        Source::Coinone => {
            json!({"result":"success","error_code":"0","chart":[{"timestamp":1792515840000_u64,"open":"100","high":"120","low":"90","close":"110.25","target_volume":"2"}]})
        }
        Source::Ndax => json!([[
            1792515900000_u64,
            120,
            90,
            100,
            110.25,
            2,
            109,
            111,
            1,
            1792515840000_u64
        ]]),
        Source::Virgo => {
            json!({"code":0,"success":true,"data":[{"createTime":1792515840000_u64,"open":100,"high":120,"low":90,"close":110.25}]})
        }
    }
}

#[test]
fn every_source_currency_fixture_has_exact_units_close_and_start() {
    for source in Source::ALL {
        for currency in Currency::ALL {
            let body = fixture(source, currency).to_string();
            let parsed = source.parse(currency, body.as_bytes(), MINUTE + 90);
            if source.supports(currency) {
                let candles = parsed.expect("supported fixture must parse");
                assert_eq!(candles.len(), 1, "{source:?}/{currency:?} count");
                assert_eq!(
                    candles[0].close, 110.25,
                    "{source:?} must use close, not open/high/low/VWAP"
                );
                assert_eq!(
                    candles[0].start, MINUTE,
                    "{source:?} must normalize candle start, not last trade"
                );
                assert_eq!(
                    candles[0].source, source,
                    "source identity must survive parsing"
                );
                assert_eq!(
                    candles[0].currency, currency,
                    "currency identity must survive parsing"
                );
                for now in [MINUTE - 1, MINUTE, MINUTE + 59, MINUTE + 300] {
                    assert!(
                        source
                            .parse(currency, body.as_bytes(), now)
                            .expect("valid JSON")
                            .is_empty(),
                        "{source:?}: no future/open/stale candle at {now}"
                    );
                }
            } else {
                assert!(
                    parsed.is_err(),
                    "unsupported {source:?}/{currency:?} must fail"
                );
            }
        }
    }
}

#[test]
fn matrix_and_urls_are_fixed_and_no_synthetic_fx_is_added() {
    let counts: Vec<usize> = Currency::ALL
        .iter()
        .map(|currency| {
            Source::ALL
                .iter()
                .filter(|source| source.supports(*currency))
                .count()
        })
        .collect();
    assert_eq!(
        counts,
        vec![7, 7, 4, 3, 4, 3],
        "fixed exchange coverage including unverified VirgoCX"
    );
    for source in Source::ALL {
        for currency in Currency::ALL {
            if source.supports(currency) {
                let urls = source.urls(currency, MINUTE).expect("supported URL");
                assert!(!urls.is_empty() && urls.len() <= 2, "bounded source URLs");
                assert!(
                    urls.iter().all(|url| url.starts_with("https://")),
                    "production endpoints use TLS"
                );
                let uses_usdt = matches!(source, Source::Kucoin | Source::Okx | Source::Binance)
                    && currency == Currency::Usd;
                assert_eq!(
                    urls.iter().any(|url| url.contains("USDT")),
                    uses_usdt,
                    "only explicit reference USD proxies use USDT"
                );
            }
        }
    }
    assert!(
        Source::Gmo.urls(Currency::Jpy, MINUTE).expect("GMO URL")[0].contains("symbol=BTC&"),
        "GMO must use spot, not margin BTC_JPY"
    );
}

#[test]
fn daily_partitions_cover_rollover_without_backfill() {
    // 2026-10-21 00:00:00 UTC and 2026-10-20 21:00:00 UTC.
    assert_eq!(
        Source::Bitbank
            .urls(Currency::Jpy, 1792540800)
            .expect("UTC rollover")
            .len(),
        2,
        "Bitbank needs both recent-day partitions"
    );
    assert_eq!(
        Source::Gmo
            .urls(Currency::Jpy, 1792530000)
            .expect("JST rollover")
            .len(),
        2,
        "GMO rolls at 06:00 JST"
    );
    assert_eq!(
        Source::Gmo
            .urls(Currency::Jpy, MINUTE)
            .expect("ordinary minute")
            .len(),
        1,
        "no extra day in normal polls"
    );
}

#[test]
fn metadata_finality_and_malformed_responses_are_rejected() {
    for source in Source::ALL {
        let currency = Currency::ALL
            .into_iter()
            .find(|currency| source.supports(*currency))
            .expect("source has currency");
        for body in ["null", "{}", "not JSON", "{\"error\":\"unavailable\"}"] {
            assert!(
                source
                    .parse(currency, body.as_bytes(), MINUTE + 90)
                    .is_err(),
                "{source:?} invalid body {body}"
            );
        }
    }
    let mut okx = fixture(Source::Okx, Currency::Usd);
    okx["data"][0][8] = json!("0");
    assert!(
        Source::Okx
            .parse(Currency::Usd, okx.to_string().as_bytes(), MINUTE + 90)
            .expect("open OKX candle")
            .is_empty(),
        "explicit unconfirmed flag takes precedence over age"
    );
    let mut ndax = fixture(Source::Ndax, Currency::Cad);
    ndax[0][0] = json!(1792515960000_u64);
    assert!(
        Source::Ndax
            .parse(Currency::Cad, ndax.to_string().as_bytes(), MINUTE + 180)
            .is_err(),
        "NDAX interval must be exactly one minute"
    );
    let mut binance = fixture(Source::Binance, Currency::Usd);
    binance[0][6] = json!(1792515959999_u64);
    assert!(
        Source::Binance
            .parse(Currency::Usd, binance.to_string().as_bytes(), MINUTE + 180)
            .is_err(),
        "Binance interval must be exactly one minute"
    );
    for bad in ["NaN", "inf", "-1", "0"] {
        let mut stamp = fixture(Source::Bitstamp, Currency::Usd);
        stamp["data"]["ohlc"][0]["close"] = json!(bad);
        assert!(
            Source::Bitstamp
                .parse(Currency::Usd, stamp.to_string().as_bytes(), MINUTE + 90)
                .expect("numeric string")
                .is_empty(),
            "invalid price {bad} must not become an observation"
        );
    }
}

#[test]
fn source_error_codes_wrong_markets_and_kraken_uncommitted_tail() {
    for (source, currency, path, replacement) in [
        (
            Source::Bitstamp,
            Currency::Usd,
            "/data/pair",
            json!("ETH/USD"),
        ),
        (Source::Kucoin, Currency::Usd, "/code", json!("400000")),
        (Source::Okx, Currency::Usd, "/code", json!("500")),
        (Source::Bitbank, Currency::Jpy, "/success", json!(0)),
        (Source::Gmo, Currency::Jpy, "/status", json!(1)),
        (Source::Coinone, Currency::Krw, "/error_code", json!("1")),
        (Source::Virgo, Currency::Cad, "/success", json!(false)),
        (
            Source::Kraken,
            Currency::Cad,
            "/error",
            json!(["unavailable"]),
        ),
        (Source::Upbit, Currency::Krw, "/0/market", json!("KRW-ETH")),
        (Source::Bithumb, Currency::Krw, "/0/unit", json!(5)),
        (Source::Ndax, Currency::Cad, "/0/8", json!(2)),
    ] {
        let mut body = fixture(source, currency);
        *body.pointer_mut(path).expect("fixture field exists") = replacement;
        assert!(
            source
                .parse(currency, body.to_string().as_bytes(), MINUTE + 90)
                .is_err(),
            "{source:?} must reject status or market mismatch"
        );
    }
    let body = fixture(Source::Kraken, Currency::Usd).to_string();
    let candles = Source::Kraken
        .parse(Currency::Usd, body.as_bytes(), MINUTE + 180)
        .expect("lagging Kraken clock");
    assert_eq!(
        candles.len(),
        1,
        "uncommitted tail rejected even after its nominal end time"
    );
    assert_eq!(
        candles[0].start, MINUTE,
        "only committed Kraken entry survives"
    );
}
