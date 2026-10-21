use crate::{aggregate::EXPIRY, transport::BODY_LIMIT};
use chrono::{DateTime, NaiveDateTime, Utc};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Currency {
    Usd,
    Eur,
    Gbp,
    Cad,
    Jpy,
    Krw,
}

impl Currency {
    pub(crate) const ALL: [Self; 6] = [
        Self::Usd,
        Self::Eur,
        Self::Gbp,
        Self::Cad,
        Self::Jpy,
        Self::Krw,
    ];
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Usd => "USD",
            Self::Eur => "EUR",
            Self::Gbp => "GBP",
            Self::Cad => "CAD",
            Self::Jpy => "JPY",
            Self::Krw => "KRW",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    Bitstamp,
    Bitfinex,
    Coinbase,
    Kucoin,
    Okx,
    Binance,
    Bitbank,
    Upbit,
    Kraken,
    Gmo,
    Bithumb,
    Coinone,
    Ndax,
    Virgo,
}

impl Source {
    pub(crate) const ALL: [Self; 14] = [
        Self::Bitstamp,
        Self::Bitfinex,
        Self::Coinbase,
        Self::Kucoin,
        Self::Okx,
        Self::Binance,
        Self::Bitbank,
        Self::Upbit,
        Self::Kraken,
        Self::Gmo,
        Self::Bithumb,
        Self::Coinone,
        Self::Ndax,
        Self::Virgo,
    ];

    pub(crate) fn supports(self, currency: Currency) -> bool {
        match self {
            Self::Bitstamp | Self::Bitfinex | Self::Coinbase => {
                matches!(currency, Currency::Usd | Currency::Eur | Currency::Gbp)
            }
            Self::Kucoin | Self::Okx => matches!(currency, Currency::Usd | Currency::Eur),
            Self::Binance => matches!(currency, Currency::Usd | Currency::Eur | Currency::Jpy),
            Self::Kraken => !matches!(currency, Currency::Krw),
            Self::Bitbank | Self::Gmo => currency == Currency::Jpy,
            Self::Upbit | Self::Bithumb | Self::Coinone => currency == Currency::Krw,
            Self::Ndax | Self::Virgo => currency == Currency::Cad,
        }
    }

    pub(crate) fn urls(self, currency: Currency, now: u64) -> Result<Vec<String>, &'static str> {
        if !self.supports(currency) {
            return Err("unsupported source currency");
        }
        let code = currency.code();
        let quote = if currency == Currency::Usd {
            "USDT"
        } else {
            code
        };
        let start = now.saturating_sub(EXPIRY);
        let url = match self {
            Self::Bitstamp => format!("https://www.bitstamp.net/api/v2/ohlc/btc{}/?step=60&limit=6&exclude_current_candle=true", code.to_lowercase()),
            Self::Bitfinex => format!("https://api-pub.bitfinex.com/v2/candles/trade:1m:tBTC{code}/hist?limit=6"),
            Self::Coinbase => format!("https://api.exchange.coinbase.com/products/BTC-{code}/candles?granularity=60&start={start}&end={now}"),
            Self::Kucoin => format!("https://api.kucoin.com/api/v1/market/candles?type=1min&symbol=BTC-{quote}&startAt={start}&endAt={now}"),
            Self::Okx => format!("https://www.okx.com/api/v5/market/candles?instId=BTC-{quote}&bar=1m&limit=6"),
            Self::Binance => format!("https://api.binance.com/api/v3/klines?symbol=BTC{quote}&interval=1m&limit=6"),
            Self::Kraken => format!("https://api.kraken.com/0/public/OHLC?pair=XBT{code}&interval=1&since={start}"),
            Self::Upbit => "https://api.upbit.com/v1/candles/minutes/1?market=KRW-BTC&count=6".to_owned(),
            Self::Bithumb => "https://api.bithumb.com/v1/candles/minutes/1?market=KRW-BTC&count=6".to_owned(),
            Self::Coinone => "https://api.coinone.co.kr/public/v2/chart/KRW/BTC?interval=1m&size=6".to_owned(),
            Self::Ndax => format!("https://api.ndax.io:8443/AP/GetTickerHistory?OMSId=1&InstrumentId=1&Interval=60&FromDate={}&ToDate={}", iso(start)?, iso(now)?),
            Self::Virgo => "https://virgocx.ca/api/market/history/kline?country=CA&symbol=BTC%2FCAD&period=1".to_owned(),
            Self::Bitbank | Self::Gmo => return self.daily_urls(start, now),
        };
        Ok(vec![url])
    }

    fn daily_urls(self, start: u64, now: u64) -> Result<Vec<String>, &'static str> {
        // GMO rolls at 06:00 JST (21:00 UTC); request both partitions at rollover.
        let offset = if self == Self::Gmo { 3 * 3600 } else { 0 };
        let mut dates = vec![date(start + offset)?, date(now + offset)?];
        dates.dedup();
        Ok(dates
            .into_iter()
            .map(|date| match self {
                Self::Gmo => format!(
                    "https://api.coin.z.com/public/v1/klines?symbol=BTC&interval=1min&date={date}"
                ),
                _ => format!("https://public.bitbank.cc/btc_jpy/candlestick/1min/{date}"),
            })
            .collect())
    }

    pub(crate) fn parse(
        self,
        currency: Currency,
        body: &[u8],
        observed: u64,
    ) -> Result<Vec<Candle>, &'static str> {
        if !self.supports(currency) || body.len() > BODY_LIMIT {
            return Err("invalid source response");
        }
        let value: Value = serde_json::from_slice(body).map_err(|_| "invalid source JSON")?;
        let rows = self.rows(currency, &value)?;
        let mut candles = Vec::new();
        let committed = if self == Self::Kraken {
            // Kraken's final entry is always uncommitted, even if its clock lags ours.
            rows.len().saturating_sub(1)
        } else {
            rows.len()
        };
        for row in rows.iter().take(committed) {
            let candle = self.candle(currency, row)?;
            // Validate at receipt, not later when an open candle might look finalized.
            if candle.valid(observed) {
                candles.push(candle);
            }
        }
        Ok(candles)
    }

    fn rows(self, currency: Currency, value: &Value) -> Result<&Vec<Value>, &'static str> {
        let rows = match self {
            Self::Bitstamp => {
                if value["data"]["pair"] != format!("BTC/{}", currency.code()) {
                    return Err("wrong Bitstamp market");
                }
                &value["data"]["ohlc"]
            }
            Self::Bitfinex
            | Self::Coinbase
            | Self::Binance
            | Self::Upbit
            | Self::Bithumb
            | Self::Ndax => value,
            Self::Kucoin => {
                check(&value["code"], "200000")?;
                &value["data"]
            }
            Self::Okx => {
                check(&value["code"], "0")?;
                &value["data"]
            }
            Self::Kraken => {
                if !value["error"].as_array().is_some_and(Vec::is_empty) {
                    return Err("Kraken source error");
                }
                &value["result"][format!("XXBTZ{}", currency.code())]
            }
            Self::Bitbank => {
                if value["success"] != 1 || value["data"]["candlestick"][0]["type"] != "1min" {
                    return Err("invalid Bitbank response");
                }
                &value["data"]["candlestick"][0]["ohlcv"]
            }
            Self::Gmo => {
                if value["status"] != 0 {
                    return Err("GMO source error");
                }
                &value["data"]
            }
            Self::Coinone => {
                check(&value["result"], "success")?;
                check(&value["error_code"], "0")?;
                &value["chart"]
            }
            Self::Virgo => {
                if value["code"] != 0 || value["success"] != true {
                    return Err("VirgoCX source error");
                }
                &value["data"]
            }
        };
        rows.as_array().ok_or("missing source candle array")
    }

    fn candle(self, currency: Currency, row: &Value) -> Result<Candle, &'static str> {
        let mut candle = Candle {
            source: self,
            currency,
            start: 0,
            close: 0.0,
            finalized: true,
        };
        match self {
            Self::Bitstamp => {
                candle.start = integer(&row["timestamp"])?;
                candle.close = number(&row["close"])?;
            }
            Self::Bitfinex => {
                candle.start = milliseconds(&row[0])?;
                candle.close = number(&row[2])?;
            }
            Self::Coinbase | Self::Kraken => {
                candle.start = integer(&row[0])?;
                candle.close = number(&row[4])?;
            }
            Self::Kucoin => {
                candle.start = integer(&row[0])?;
                candle.close = number(&row[2])?;
            }
            Self::Okx => {
                candle.start = milliseconds(&row[0])?;
                candle.close = number(&row[4])?;
                candle.finalized = row[8] == "1";
            }
            Self::Binance => {
                candle.start = milliseconds(&row[0])?;
                candle.close = number(&row[4])?;
                if integer(&row[6])?
                    != candle
                        .start
                        .checked_mul(1000)
                        .and_then(|start| start.checked_add(59999))
                        .ok_or("candle time overflow")?
                {
                    return Err("wrong Binance interval");
                }
            }
            Self::Bitbank => {
                candle.start = milliseconds(&row[5])?;
                candle.close = number(&row[3])?;
            }
            Self::Gmo => {
                candle.start = milliseconds(&row["openTime"])?;
                candle.close = number(&row["close"])?;
            }
            Self::Upbit | Self::Bithumb => {
                if row["market"] != "KRW-BTC" || row["unit"] != 1 {
                    return Err("wrong Korean candle market or interval");
                }
                candle.start = utc(&row["candle_date_time_utc"])?;
                candle.close = number(&row["trade_price"])?;
            }
            Self::Coinone => {
                candle.start = milliseconds(&row["timestamp"])?;
                candle.close = number(&row["close"])?;
            }
            Self::Ndax => {
                if row[8] != 1 {
                    return Err("wrong NDAX instrument");
                }
                // Current NDAX responses include interval start at index 9 and end at 0.
                candle.start = milliseconds(&row[9])?;
                if milliseconds(&row[0])?.checked_sub(candle.start) != Some(60) {
                    return Err("wrong NDAX interval");
                }
                candle.close = number(&row[4])?;
            }
            Self::Virgo => {
                candle.start = milliseconds(&row["createTime"])?;
                candle.close = number(&row["close"])?;
            }
        }
        Ok(candle)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Candle {
    pub source: Source,
    pub currency: Currency,
    pub start: u64,
    pub close: f64,
    pub finalized: bool,
}

impl Candle {
    pub(crate) fn valid(self, now: u64) -> bool {
        self.finalized
            && self.start % 60 == 0
            && self.close.is_finite()
            && self.close > 0.0
            && now
                .checked_sub(self.start)
                .is_some_and(|age| (60..EXPIRY).contains(&age))
    }
}

fn check(value: &Value, expected: &str) -> Result<(), &'static str> {
    if value == expected {
        Ok(())
    } else {
        Err("source error status")
    }
}

fn integer(value: &Value) -> Result<u64, &'static str> {
    match value {
        Value::String(text) => text.parse().map_err(|_| "invalid integer"),
        _ => value.as_u64().ok_or("invalid integer"),
    }
}

fn milliseconds(value: &Value) -> Result<u64, &'static str> {
    let time = integer(value)?;
    if time % 1000 != 0 {
        return Err("unaligned candle timestamp");
    }
    Ok(time / 1000)
}

fn number(value: &Value) -> Result<f64, &'static str> {
    match value {
        Value::String(text) => text.parse().map_err(|_| "invalid price"),
        _ => value.as_f64().ok_or("invalid price"),
    }
}

fn utc(value: &Value) -> Result<u64, &'static str> {
    let date = NaiveDateTime::parse_from_str(
        value.as_str().ok_or("missing candle time")?,
        "%Y-%m-%dT%H:%M:%S",
    )
    .map_err(|_| "invalid UTC candle time")?;
    u64::try_from(date.and_utc().timestamp()).map_err(|_| "negative candle time")
}

fn datetime(time: u64) -> Result<DateTime<Utc>, &'static str> {
    DateTime::from_timestamp(i64::try_from(time).map_err(|_| "time overflow")?, 0)
        .ok_or("invalid time")
}

fn date(time: u64) -> Result<String, &'static str> {
    Ok(datetime(time)?.format("%Y%m%d").to_string())
}
fn iso(time: u64) -> Result<String, &'static str> {
    Ok(datetime(time)?.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

#[cfg(test)]
pub(crate) mod tests;
