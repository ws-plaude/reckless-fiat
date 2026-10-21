use crate::{
    aggregate::{aggregate, Quote, EXPIRY},
    ffi::{Rate, Snapshot},
    sources::{Candle, Currency, Source},
    transport::{fetch, Transport},
};
use futures_util::{future::join_all, stream::FuturesUnordered, StreamExt};
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[cfg(feature = "test-clock")]
use tokio::sync::Notify;
#[cfg(not(feature = "test-clock"))]
use tokio::time::{interval, MissedTickBehavior};
use tokio::{runtime::Builder, sync::watch};

#[cfg(any(not(feature = "test-clock"), test))]
pub(crate) const POLL_INTERVAL: Duration = Duration::from_secs(64);

#[derive(Clone, Copy)]
pub(crate) struct ClockReading {
    pub wall: u64,
    pub monotonic: Instant,
}

impl ClockReading {
    fn now() -> Self {
        Self {
            wall: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_secs()),
            monotonic: Instant::now(),
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    quotes: BTreeMap<Currency, Quote>,
    last_clock: Option<ClockReading>,
    effective_time: Duration,
    generation: u64,
    revision: u64,
    error: String,
    #[cfg(feature = "test-clock")]
    offset: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct PollStart {
    wall: u64,
    generation: u64,
}

impl State {
    fn now(&self) -> ClockReading {
        let now = ClockReading::now();
        #[cfg(feature = "test-clock")]
        let now = ClockReading {
            wall: now.wall.saturating_add(self.offset),
            monotonic: now.monotonic + Duration::from_secs(self.offset),
        };
        now
    }

    pub(crate) fn expire(&mut self, now: ClockReading) -> u64 {
        let count = self.quotes.len();
        if self
            .last_clock
            .is_some_and(|previous| now.wall < previous.wall || now.monotonic < previous.monotonic)
        {
            self.quotes.clear();
            self.generation = self.generation.wrapping_add(1);
            self.effective_time = Duration::from_secs(now.wall);
            self.last_clock = None;
        }
        let elapsed = self
            .last_clock
            .and_then(|previous| now.monotonic.checked_duration_since(previous.monotonic))
            .unwrap_or_default();
        // Refetches cannot renew this lower bound within a clock generation.
        self.effective_time = self
            .effective_time
            .saturating_add(elapsed)
            .max(Duration::from_secs(now.wall));
        self.last_clock = Some(now);
        let effective = self.effective_time.as_secs();
        self.quotes.retain(|_, quote| {
            effective
                .checked_sub(quote.candle)
                .is_some_and(|age| age < EXPIRY)
        });
        if count != self.quotes.len() {
            self.revision = self.revision.wrapping_add(1);
        }
        effective
    }

    fn begin_poll(&mut self, now: ClockReading) -> PollStart {
        self.expire(now);
        PollStart {
            wall: now.wall,
            generation: self.generation,
        }
    }

    pub(crate) fn update(
        &mut self,
        currency: Currency,
        candles: &[Candle],
        start: PollStart,
        now: ClockReading,
    ) {
        let effective = self.expire(now);
        if start.generation != self.generation {
            return;
        }
        // Wall time still rejects future/open candles; effective time can only age them.
        match aggregate(currency, candles, now.wall).filter(|quote| {
            effective
                .checked_sub(quote.candle)
                .is_some_and(|age| age < EXPIRY)
        }) {
            Some(quote) => {
                self.quotes.insert(currency, quote);
            }
            None => {
                self.quotes.remove(&currency);
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn snapshot(&mut self, now: ClockReading) -> Snapshot {
        self.expire(now);
        Snapshot {
            revision: self.revision,
            error: self.error.clone(),
            rates: Currency::ALL
                .iter()
                .map(|currency| {
                    let quote = self.quotes.get(currency);
                    Rate {
                        currency: currency.code().to_owned(),
                        value: quote.map_or(0.0, |quote| quote.value),
                        candle: quote.map_or(0, |quote| quote.candle),
                    }
                })
                .collect(),
        }
    }
}

pub struct Backend {
    transport: Result<Transport, &'static str>,
    state: Mutex<State>,
    cancel: watch::Sender<bool>,
    #[cfg(feature = "test-transport")]
    endpoint: Option<String>,
    #[cfg(feature = "test-clock")]
    test_poll: Notify,
}

impl Backend {
    pub(crate) fn new(proxy: &str, username: &str, password: &str) -> Self {
        let (cancel, _) = watch::channel(false);
        #[cfg(feature = "test-clock")]
        let test_poll = {
            let poll = Notify::new();
            poll.notify_one();
            poll
        };
        Self {
            transport: Transport::validate(proxy, username, password),
            state: Mutex::new(State::default()),
            cancel,
            #[cfg(feature = "test-transport")]
            endpoint: None,
            #[cfg(feature = "test-clock")]
            test_poll,
        }
    }

    #[cfg(feature = "test-transport")]
    pub(crate) fn test_new(endpoint: String) -> Self {
        let mut backend = Self::new("", "", "");
        backend.endpoint = Some(endpoint);
        backend
    }

    pub fn is_ok(&self) -> bool {
        self.transport.is_ok()
    }
    pub fn get_error(&self) -> String {
        self.transport
            .as_ref()
            .err()
            .copied()
            .unwrap_or_default()
            .to_owned()
    }
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn run(&self) {
        let result = match &self.transport {
            Ok(transport) => match Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime.block_on(self.poll(transport)),
                Err(_) => Err("could not initialize fiat worker"),
            },
            Err(error) => Err(*error),
        };
        if let Err(error) = result {
            let mut state = self.state();
            state.quotes.clear();
            state.error = error.to_owned();
            state.revision = state.revision.wrapping_add(1);
        }
    }

    async fn poll(&self, transport: &Transport) -> Result<(), &'static str> {
        let mut cancel = self.cancel.subscribe();
        if *cancel.borrow() {
            return Ok(());
        }
        let client = transport.client()?;
        #[cfg(not(feature = "test-clock"))]
        let mut timer = {
            let mut timer = interval(POLL_INTERVAL);
            timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
            timer
        };
        loop {
            #[cfg(not(feature = "test-clock"))]
            let tick = timer.tick();
            #[cfg(feature = "test-clock")]
            let tick = self.test_poll.notified();
            tokio::select! { biased; _ = cancel.changed() => return Ok(()), _ = tick => {} }
            let start = {
                let mut state = self.state();
                let now = state.now();
                state.begin_poll(now)
            };
            let mut currencies: FuturesUnordered<_> = Currency::ALL
                .into_iter()
                .map(|currency| self.fetch_currency(&client, currency, start.wall))
                .collect();
            loop {
                let next = tokio::select! { biased; _ = cancel.changed() => return Ok(()), result = currencies.next() => result };
                let Some((currency, candles)) = next else {
                    break;
                };
                let mut state = self.state();
                let now = state.now();
                state.update(currency, &candles, start, now);
            }
        }
    }

    async fn fetch_currency(
        &self,
        client: &reqwest::Client,
        currency: Currency,
        now: u64,
    ) -> (Currency, Vec<Candle>) {
        let requests = Source::ALL
            .into_iter()
            .filter(|source| source.supports(currency))
            .map(|source| self.fetch_source(client, source, currency, now));
        let mut candles = Vec::new();
        // Wait for every source, including failures, before choosing this currency's median.
        for result in join_all(requests).await {
            match result {
                Ok(observations) => candles.extend(observations),
                Err(_error) => { /* A failed exchange contributes no observation. */ }
            }
        }
        (currency, candles)
    }

    async fn fetch_source(
        &self,
        client: &reqwest::Client,
        source: Source,
        currency: Currency,
        now: u64,
    ) -> Result<Vec<Candle>, &'static str> {
        let urls = source.urls(currency, now)?;
        #[cfg(feature = "test-transport")]
        let urls = match &self.endpoint {
            Some(endpoint) => vec![format!("{endpoint}/{source:?}/{}", currency.code())],
            None => urls,
        };
        let requests = urls.iter().map(|url| async {
            let body = fetch(client, url).await?;
            let observed = {
                let mut state = self.state();
                let reading = state.now();
                state.expire(reading);
                reading.wall
            };
            source.parse(currency, &body, now.min(observed))
        });
        let mut candles = Vec::new();
        for result in join_all(requests).await {
            candles.extend(result?);
        }
        Ok(candles)
    }

    pub fn cancel(&self) {
        self.cancel.send_replace(true);
    }
    pub fn snapshot(&self) -> Snapshot {
        let mut state = self.state();
        let now = state.now();
        state.snapshot(now)
    }

    #[cfg(feature = "test-clock")]
    pub fn test_advance_clock(&self, seconds: u64) -> bool {
        let mut state = self.state();
        match state
            .offset
            .checked_add(seconds)
            .filter(|offset| *offset < 1_000_000)
        {
            Some(offset) => {
                state.offset = offset;
                true
            }
            None => false,
        }
    }
    #[cfg(feature = "test-clock")]
    pub fn test_request_poll(&self) {
        self.test_poll.notify_one();
    }
}

#[cfg(test)]
mod tests;
