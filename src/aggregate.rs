use crate::sources::{Candle, Currency, Source};
use std::collections::BTreeMap;

pub(crate) const EXPIRY: u64 = 300;
pub(crate) const MIN_SOURCES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Quote {
    pub candle: u64,
    pub value: f64,
}

pub(crate) fn aggregate(currency: Currency, candles: &[Candle], now: u64) -> Option<Quote> {
    let mut minutes: BTreeMap<u64, BTreeMap<Source, Option<f64>>> = BTreeMap::new();
    for candle in candles
        .iter()
        .filter(|candle| candle.currency == currency && candle.valid(now))
    {
        let sources = minutes.entry(candle.start).or_default();
        // Conflicting duplicate observations disqualify this exchange for the minute.
        sources
            .entry(candle.source)
            .and_modify(|value| {
                if *value != Some(candle.close) {
                    *value = None;
                }
            })
            .or_insert(Some(candle.close));
    }
    for (candle, sources) in minutes.into_iter().rev() {
        let mut values: Vec<f64> = sources.into_values().flatten().collect();
        if values.len() >= MIN_SOURCES {
            values.sort_by(f64::total_cmp);
            return Some(Quote {
                candle,
                value: values[values.len() / 2],
            });
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests;
