mod pool;

use crate::{
    aggregate::{aggregate, Quote, EXPIRY},
    backend::pool::Pool,
    ffi::{Rate, Snapshot},
    sources::{Candle, Currency, Source},
    transport::{fetch, Transport},
};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CANCEL_POLL: Duration = Duration::from_millis(50);
const QUEUE_CAPACITY: usize = Currency::ALL.len() * Source::ALL.len();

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
    #[cfg(test)]
    test_now: Option<ClockReading>,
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

#[derive(Default)]
struct CurrencyPoll {
    remaining: usize,
    candles: Vec<Candle>,
}

impl CurrencyPoll {
    fn complete(&mut self, result: Result<Vec<Candle>, &'static str>) -> bool {
        if let Ok(candles) = result {
            self.candles.extend(candles);
        }
        self.remaining -= 1;
        self.remaining == 0
    }
}

struct SourceResult {
    currency: Currency,
    candles: Result<Vec<Candle>, &'static str>,
}

impl State {
    fn now(&self) -> ClockReading {
        #[cfg(test)]
        if let Some(now) = self.test_now {
            return now;
        }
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
    cancel: Arc<AtomicBool>,
    wake: SyncSender<()>,
    receiver: Mutex<Receiver<()>>,
    #[cfg(any(test, feature = "test-transport"))]
    endpoint: Option<String>,
}

impl Backend {
    pub(crate) fn new(proxy: &str, username: &str, password: &str) -> Self {
        let (wake, receiver) = mpsc::sync_channel(1);
        Self {
            transport: Transport::validate(proxy, username, password),
            state: Mutex::new(State::default()),
            cancel: Arc::new(AtomicBool::new(false)),
            wake,
            receiver: Mutex::new(receiver),
            #[cfg(any(test, feature = "test-transport"))]
            endpoint: None,
        }
    }

    #[cfg(any(test, feature = "test-transport"))]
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
            Ok(transport) => self.poll(transport),
            Err(error) => Err(*error),
        };
        if let Err(error) = result {
            let mut state = self.state();
            state.quotes.clear();
            state.error = error.to_owned();
            state.revision = state.revision.wrapping_add(1);
        }
    }

    fn poll(&self, transport: &Transport) -> Result<(), &'static str> {
        let receiver = self
            .receiver
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let client = transport.client(self.cancel.clone());
        thread::scope(|scope| {
            let mut pool = Pool::new(scope, Source::ALL.len())?;
            let result = self.poll_rounds(&pool, &client, &receiver);
            if result.is_err() {
                self.cancel.store(true, Ordering::Relaxed);
            }
            let joined = pool.join();
            result.and(joined)
        })
    }

    fn poll_rounds<'scope>(
        &'scope self,
        pool: &Pool<'scope>,
        client: &ureq::Agent,
        receiver: &Receiver<()>,
    ) -> Result<(), &'static str> {
        #[cfg(not(feature = "test-clock"))]
        let mut next = Instant::now();
        while !self.cancel.load(Ordering::Relaxed) {
            self.poll_once(pool, client)?;
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            #[cfg(not(feature = "test-clock"))]
            {
                next += POLL_INTERVAL;
                let now = Instant::now();
                while next < now {
                    next += POLL_INTERVAL;
                }
                match receiver.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            #[cfg(feature = "test-clock")]
            if receiver.recv().is_err() {
                break;
            }
        }
        Ok(())
    }

    fn poll_once<'scope>(
        &'scope self,
        pool: &Pool<'scope>,
        client: &ureq::Agent,
    ) -> Result<(), &'static str> {
        let start = {
            let mut state = self.state();
            let now = state.now();
            state.begin_poll(now)
        };
        let mut pending: BTreeMap<Currency, CurrencyPoll> = Currency::ALL
            .into_iter()
            .map(|currency| (currency, CurrencyPoll::default()))
            .collect();
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        for source in Source::ALL {
            for currency in Currency::ALL
                .into_iter()
                .filter(|currency| source.supports(*currency))
            {
                pending.entry(currency).or_default().remaining += 1;
                let sender = sender.clone();
                let client = client.clone();
                pool.execute(
                    currency,
                    Box::new(move || {
                        if !self.cancel.load(Ordering::Relaxed) {
                            let candles = self.fetch_source(&client, source, currency, start.wall);
                            let _ = sender.send(SourceResult { currency, candles });
                        }
                    }),
                )?;
            }
        }
        drop(sender);
        while !pending.is_empty() && !self.cancel.load(Ordering::Relaxed) {
            match receiver.recv_timeout(CANCEL_POLL) {
                Ok(result) => {
                    if self.cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(poll) = pending.get_mut(&result.currency) {
                        if poll.complete(result.candles) {
                            let mut state = self.state();
                            let now = state.now();
                            state.update(result.currency, &poll.candles, start, now);
                            pending.remove(&result.currency);
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("fiat source results disconnected")
                }
            }
        }
        Ok(())
    }

    fn fetch_source(
        &self,
        client: &ureq::Agent,
        source: Source,
        currency: Currency,
        now: u64,
    ) -> Result<Vec<Candle>, &'static str> {
        let urls = source.urls(currency, now)?;
        #[cfg(any(test, feature = "test-transport"))]
        let urls = match &self.endpoint {
            Some(endpoint) => vec![format!("{endpoint}/{source:?}/{}", currency.code())],
            None => urls,
        };
        self.fetch_source_urls(client, &urls, source, currency, now)
    }

    fn fetch_source_urls(
        &self,
        client: &ureq::Agent,
        urls: &[String],
        source: Source,
        currency: Currency,
        now: u64,
    ) -> Result<Vec<Candle>, &'static str> {
        let mut candles = Vec::new();
        let mut failure = None;
        for url in urls {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("fiat request cancelled");
            }
            match self.fetch_candles(client, url, source, currency, now) {
                Ok(observations) => candles.extend(observations),
                Err(error) => failure = Some(error),
            }
        }
        match failure {
            Some(error) => Err(error),
            None => Ok(candles),
        }
    }

    fn fetch_candles(
        &self,
        client: &ureq::Agent,
        url: &str,
        source: Source,
        currency: Currency,
        now: u64,
    ) -> Result<Vec<Candle>, &'static str> {
        let body = fetch(client, url)?;
        let observed = {
            let mut state = self.state();
            let reading = state.now();
            state.expire(reading);
            reading.wall
        };
        source.parse(currency, &body, now.min(observed))
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.wake.try_send(());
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
    #[cfg(any(test, feature = "test-clock"))]
    pub fn test_request_poll(&self) {
        let _ = self.wake.try_send(());
    }
}

#[cfg(test)]
mod tests;
