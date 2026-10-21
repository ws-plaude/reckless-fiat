use crate::{
    aggregate::aggregate,
    sources::{Candle, Currency, Source},
};

pub(crate) fn observations(currency: Currency, minute: u64) -> Vec<Candle> {
    [
        Source::Bitstamp,
        Source::Bitfinex,
        Source::Coinbase,
        Source::Kraken,
    ]
    .into_iter()
    .zip([100.0, 120.0, 110.0, 1000.0])
    .map(|(source, close)| Candle {
        source,
        currency,
        start: minute,
        close,
        finalized: true,
    })
    .collect()
}

#[test]
fn median_uses_all_distinct_sources_independent_of_order() {
    let mut candles = observations(Currency::Usd, 600);
    for _ in 0..4 {
        assert_eq!(
            aggregate(Currency::Usd, &candles, 690)
                .expect("quorum")
                .value,
            120.0,
            "four successes use upper middle, not first three"
        );
        candles.rotate_left(1);
    }
    candles.reverse();
    assert_eq!(
        aggregate(Currency::Usd, &candles, 690)
            .expect("quorum")
            .value,
        120.0,
        "reverse arrival order"
    );
    let mut duplicates = vec![candles[0]; 5];
    assert!(
        aggregate(Currency::Usd, &duplicates, 690).is_none(),
        "five records from one exchange are not quorum"
    );
    duplicates.extend(candles);
    assert_eq!(
        aggregate(Currency::Usd, &duplicates, 690)
            .expect("unique quorum")
            .value,
        120.0,
        "duplicate source has no extra weight"
    );
}

#[test]
fn exact_timestamp_newest_qualifying_and_conflicting_duplicates() {
    let mut candles = observations(Currency::Usd, 600);
    let newer = observations(Currency::Usd, 660);
    candles.extend_from_slice(&newer[..2]);
    assert_eq!(
        aggregate(Currency::Usd, &candles, 730)
            .expect("older quorum")
            .candle,
        600,
        "two newer sources cannot mix with old minute"
    );
    candles.push(newer[2]);
    assert_eq!(
        aggregate(Currency::Usd, &candles, 730)
            .expect("new quorum")
            .candle,
        660,
        "newest qualifying finalized minute wins"
    );
    let mut conflict = newer[2];
    conflict.close = 999.0;
    candles.push(conflict);
    assert_eq!(
        aggregate(Currency::Usd, &candles, 730)
            .expect("old quorum")
            .candle,
        600,
        "conflicting duplicate disqualifies source"
    );
    candles.reverse();
    assert_eq!(
        aggregate(Currency::Usd, &candles, 730)
            .expect("old quorum")
            .candle,
        600,
        "conflict rejection independent of arrival"
    );
}

#[test]
fn invalid_prices_time_and_currency_never_contribute() {
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0] {
        let mut candles = observations(Currency::Usd, 600);
        candles.truncate(3);
        candles[0].close = invalid;
        assert!(
            aggregate(Currency::Usd, &candles, 690).is_none(),
            "invalid price {invalid}"
        );
    }
    for time in [0, 599, 600, 659, 900] {
        assert!(
            aggregate(Currency::Usd, &observations(Currency::Usd, 600), time).is_none(),
            "future/open/stale at {time}"
        );
    }
    assert!(
        aggregate(Currency::Eur, &observations(Currency::Usd, 600), 690).is_none(),
        "currencies must not mix"
    );
    let mut candles = observations(Currency::Usd, 601);
    assert!(
        aggregate(Currency::Usd, &candles, 690).is_none(),
        "unaligned minute rejected"
    );
    for candle in &mut candles {
        candle.start = 600;
        candle.finalized = false;
    }
    assert!(
        aggregate(Currency::Usd, &candles, 690).is_none(),
        "unfinalized observations rejected"
    );
}

#[test]
fn current_cad_coverage_fails_quorum_and_third_source_can_recover() {
    let mut candles: Vec<Candle> = [Source::Kraken, Source::Ndax]
        .into_iter()
        .map(|source| Candle {
            source,
            currency: Currency::Cad,
            start: 600,
            close: 110.0,
            finalized: true,
        })
        .collect();
    assert!(
        aggregate(Currency::Cad, &candles, 690).is_none(),
        "two verified CAD sources are insufficient"
    );
    candles.push(Candle {
        source: Source::Virgo,
        currency: Currency::Cad,
        start: 540,
        close: 120.0,
        finalized: true,
    });
    assert!(
        aggregate(Currency::Cad, &candles, 690).is_none(),
        "third source at different minute is insufficient"
    );
    candles[2].start = 600;
    assert_eq!(
        aggregate(Currency::Cad, &candles, 690)
            .expect("three aligned CAD sources")
            .value,
        110.0,
        "CAD may recover only with three fresh same-minute sources"
    );
}
