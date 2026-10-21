use crate::{
    aggregate::tests::observations,
    backend::{
        pool::{Pool, WORKERS},
        Backend, ClockReading, CurrencyPoll, SourceResult, State, POLL_INTERVAL, QUEUE_CAPACITY,
    },
    sources::{
        tests::{fixture, MINUTE},
        Candle, Currency, Source,
    },
    transport::tests::{accept, read_request, reply},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    net::TcpListener,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

fn update(state: &mut State, currency: Currency, candles: &[Candle], now: ClockReading) {
    let start = state.begin_poll(now);
    state.update(currency, candles, start, now);
}

#[test]
fn candle_age_not_fetch_age_suspend_rollback_and_recovery() {
    let start = ClockReading {
        wall: 690,
        monotonic: Instant::now(),
    };
    let mut state = State::default();
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 600),
        start,
    );
    update(
        &mut state,
        Currency::Eur,
        &observations(Currency::Eur, 660),
        ClockReading { wall: 730, ..start },
    );
    let suspended = ClockReading { wall: 900, ..start };
    let snap = state.snapshot(suspended);
    assert_eq!(
        snap.rates[0].value, 0.0,
        "USD expires at candle+300 despite no monotonic progress"
    );
    assert_eq!(
        snap.rates[1].value, 120.0,
        "EUR remains fresh independently"
    );
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 600),
        suspended,
    );
    assert_eq!(
        state.snapshot(suspended).rates[0].value,
        0.0,
        "refetch cannot renew an old candle"
    );
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 840),
        suspended,
    );
    assert_eq!(
        state.snapshot(suspended).rates[0].value,
        120.0,
        "fresh quorum recovers USD"
    );
    let rollback = ClockReading { wall: 899, ..start };
    assert!(
        state
            .snapshot(rollback)
            .rates
            .iter()
            .all(|rate| rate.value == 0.0),
        "wall rollback withdraws all prior observations"
    );
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 840),
        suspended,
    );
    let elapsed = ClockReading {
        monotonic: start.monotonic + Duration::from_secs(240),
        ..suspended
    };
    assert_eq!(
        state.snapshot(elapsed).rates[0].value,
        0.0,
        "monotonic age prevents a stalled wall clock extending freshness"
    );
}

#[test]
fn repeated_successful_refetches_cannot_renew_a_candle() {
    let start = ClockReading {
        wall: 690,
        monotonic: Instant::now(),
    };
    let mut state = State::default();
    for seconds in [0, 64, 128, 192, 256] {
        let now = ClockReading {
            monotonic: start.monotonic + Duration::from_secs(seconds),
            ..start
        };
        update(
            &mut state,
            Currency::Usd,
            &observations(Currency::Usd, 600),
            now,
        );
        assert_eq!(
            state.snapshot(now).rates[0].value,
            if seconds < 210 { 120.0 } else { 0.0 },
            "candle 600 expires at monotonic 210 despite successful refetch at {seconds}"
        );
    }
    let now = ClockReading {
        monotonic: start.monotonic + Duration::from_secs(300),
        ..start
    };
    assert_eq!(
        state.snapshot(now).rates[0].value,
        0.0,
        "wall 690 and repeated successes must not keep candle 600 alive at monotonic 300"
    );
}

#[test]
fn expired_candle_cannot_be_reinserted_but_a_fresh_candle_recovers() {
    let start = ClockReading {
        wall: 690,
        monotonic: Instant::now(),
    };
    let mut state = State::default();
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 600),
        start,
    );
    let expired = ClockReading {
        monotonic: start.monotonic + Duration::from_secs(210),
        ..start
    };
    assert_eq!(
        state.snapshot(expired).rates[0].value,
        0.0,
        "initial deadline reached"
    );
    update(&mut state, Currency::Usd, &[], expired);
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 600),
        expired,
    );
    assert_eq!(
        state.snapshot(expired).rates[0].value,
        0.0,
        "empty cache and intervening quorum failure must not allow expired candle reinsertion"
    );
    let newer = ClockReading {
        wall: 720,
        ..expired
    };
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 660),
        newer,
    );
    assert_eq!(
        state.snapshot(newer).rates[0].candle,
        660,
        "a newer finalized candle still below effective age 300 can recover"
    );
    let later = ClockReading {
        monotonic: start.monotonic + Duration::from_secs(300),
        ..newer
    };
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 600),
        later,
    );
    assert_eq!(
        state.snapshot(later).rates[0].value,
        0.0,
        "old candle remains rejected later"
    );
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 900),
        later,
    );
    assert_eq!(
        state.snapshot(later).rates[0].value,
        0.0,
        "effective time must not authorize a candle that is future relative to wall time"
    );
    let recovered = ClockReading {
        wall: 1050,
        ..later
    };
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 960),
        recovered,
    );
    assert_eq!(
        state.snapshot(recovered).rates[0].candle,
        960,
        "fresh candle recovers after wall time catches up"
    );
    assert_eq!(
        state.snapshot(recovered).rates[0].value,
        120.0,
        "recovered quorum price"
    );
    let rollback = ClockReading { wall: 690, ..later };
    let old_poll = state.begin_poll(recovered);
    assert_eq!(
        state.snapshot(rollback).rates[0].value,
        0.0,
        "rollback withdraws recovered quote"
    );
    state.update(
        Currency::Usd,
        &observations(Currency::Usd, 600),
        old_poll,
        rollback,
    );
    assert_eq!(
        state.snapshot(rollback).rates[0].value,
        0.0,
        "rollback must not allow an old-generation observation to resurrect a quote"
    );
}

#[test]
fn subsecond_snapshots_preserve_monotonic_progress() {
    let start = ClockReading {
        wall: 690,
        monotonic: Instant::now(),
    };
    let mut state = State::default();
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 600),
        start,
    );
    for tick in 1..=2100 {
        let now = ClockReading {
            monotonic: start.monotonic + Duration::from_millis(tick * 100),
            ..start
        };
        assert_eq!(
            state.snapshot(now).rates[0].value,
            if tick < 2100 { 120.0 } else { 0.0 },
            "100 ms snapshot tick {tick} must not discard fractional elapsed time"
        );
    }
}

#[test]
fn quorum_outage_withdraws_one_currency_only() {
    let now = ClockReading {
        wall: 690,
        monotonic: Instant::now(),
    };
    let mut state = State::default();
    for currency in Currency::ALL {
        update(&mut state, currency, &observations(currency, 600), now);
    }
    update(&mut state, Currency::Cad, &[], now);
    let snapshot = state.snapshot(now);
    assert_eq!(snapshot.rates[3].value, 0.0, "CAD outage withdraws CAD");
    assert_eq!(
        snapshot
            .rates
            .iter()
            .filter(|rate| rate.value > 0.0)
            .count(),
        5,
        "other currencies survive CAD outage"
    );
    assert_eq!(
        POLL_INTERVAL,
        Duration::from_secs(64),
        "fixed production cadence"
    );
}

#[test]
fn forward_jump_then_correction_allows_normal_clock_recovery() {
    let jumped = ClockReading {
        wall: 3600,
        monotonic: Instant::now(),
    };
    let mut state = State::default();
    update(
        &mut state,
        Currency::Usd,
        &observations(Currency::Usd, 3540),
        jumped,
    );
    assert_eq!(
        state.snapshot(jumped).rates[0].value,
        120.0,
        "quote before clock correction"
    );
    let corrected = ClockReading {
        wall: 600,
        monotonic: jumped.monotonic + Duration::from_secs(1),
    };
    assert_eq!(
        state.snapshot(corrected).rates[0].value,
        0.0,
        "correction withdraws cached quotes"
    );
    for seconds in [0, 64, 128, 192, 256, 320] {
        let now = ClockReading {
            wall: corrected.wall + seconds,
            monotonic: corrected.monotonic + Duration::from_secs(seconds),
        };
        let minute = now.wall / 60 * 60 - 60;
        update(
            &mut state,
            Currency::Usd,
            &observations(Currency::Usd, minute),
            now,
        );
        let snapshot = state.snapshot(now);
        assert_eq!(
            snapshot.rates[0].candle, minute,
            "fresh candle at corrected clock offset {seconds}"
        );
        assert_eq!(
            snapshot.rates[0].value, 120.0,
            "old forward jump must not keep new quotes stale at {seconds}"
        );
    }
    // A second wall-clock stall must still expire refetched data in the new generation.
    let recovered = ClockReading {
        wall: 920,
        monotonic: corrected.monotonic + Duration::from_secs(320),
    };
    for seconds in [64, 128, 192, 256, 320] {
        let now = ClockReading {
            monotonic: recovered.monotonic + Duration::from_secs(seconds),
            ..recovered
        };
        update(
            &mut state,
            Currency::Usd,
            &observations(Currency::Usd, 840),
            now,
        );
        assert_eq!(
            state.snapshot(now).rates[0].value,
            if seconds < 220 { 120.0 } else { 0.0 },
            "refetch protection remains active after rebasing, offset {seconds}"
        );
    }
}

#[test]
fn old_generation_inflight_results_cannot_publish_or_withdraw_recovery() {
    for snapshot_detects_rollback in [false, true] {
        let initial = ClockReading {
            wall: 600,
            monotonic: Instant::now(),
        };
        let mut state = State::default();
        let old_poll = state.begin_poll(initial);
        let jumped = ClockReading {
            wall: 3600,
            monotonic: initial.monotonic + Duration::from_secs(1),
        };
        state.snapshot(jumped);
        let corrected = ClockReading {
            wall: 600,
            monotonic: initial.monotonic + Duration::from_secs(2),
        };
        if snapshot_detects_rollback {
            state.snapshot(corrected);
        }
        // This result is valid at both poll-start and corrected wall time, but crossed a rollback.
        state.update(
            Currency::Usd,
            &observations(Currency::Usd, 540),
            old_poll,
            corrected,
        );
        assert_eq!(
            state.snapshot(corrected).rates[0].value,
            0.0,
            "old in-flight result rejected whether rollback is observed by snapshot or completion"
        );
        let new_poll = state.begin_poll(corrected);
        state.update(
            Currency::Usd,
            &observations(Currency::Usd, 540),
            new_poll,
            corrected,
        );
        assert_eq!(
            state.snapshot(corrected).rates[0].value,
            120.0,
            "newly fetched data can recover"
        );
        let mut old_result = observations(Currency::Usd, 540);
        for candle in &mut old_result {
            candle.close += 500.0;
        }
        state.update(Currency::Usd, &old_result, old_poll, corrected);
        assert_eq!(
            state.snapshot(corrected).rates[0].value,
            120.0,
            "old success cannot overwrite recovery"
        );
        state.update(Currency::Usd, &[], old_poll, corrected);
        assert_eq!(
            state.snapshot(corrected).rates[0].value,
            120.0,
            "old failure cannot withdraw recovery"
        );
        state.update(
            Currency::Eur,
            &observations(Currency::Eur, 540),
            old_poll,
            corrected,
        );
        assert_eq!(
            state.snapshot(corrected).rates[1].value,
            0.0,
            "generation invalidates the entire old poll, not only one currency"
        );
    }
}

#[test]
fn cancellation_before_worker_start_is_terminal() {
    let backend = Backend::new("", "", "");
    backend.cancel();
    backend.run();
    assert!(
        backend
            .snapshot()
            .rates
            .iter()
            .all(|rate| rate.value == 0.0),
        "pre-cancelled worker cannot publish"
    );
    let invalid = Backend::new("http://127.0.0.1:9050", "", "");
    assert!(!invalid.is_ok(), "non-SOCKS proxy rejected");
    invalid.run();
    assert!(
        !invalid.snapshot().error.is_empty(),
        "construction failure is reported without throwing over FFI"
    );
}

struct CancelOnDrop<'a>(&'a Backend);

impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

fn wait_for_revision(backend: &Backend, revision: u64) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while backend.snapshot().revision < revision {
        assert!(Instant::now() < deadline, "currency completion deadline");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn all_source_outcomes_precede_currency_publication_outage_and_recovery() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("source fixture bind");
    let backend = Backend::test_new(format!(
        "http://{}",
        listener.local_addr().expect("fixture address")
    ));
    backend.state().test_now = Some(ClockReading {
        wall: MINUTE + 90,
        monotonic: Instant::now(),
    });
    let expected: BTreeSet<_> = Source::ALL
        .into_iter()
        .flat_map(|source| {
            Currency::ALL
                .into_iter()
                .filter(move |currency| source.supports(*currency))
                .map(move |currency| format!("/{source:?}/{}", currency.code()))
        })
        .collect();
    thread::scope(|scope| {
        let runner = scope.spawn(|| backend.run());
        let _stop = CancelOnDrop(&backend);
        for round in 0..3 {
            let mut seen = BTreeSet::new();
            let mut late = None;
            for _ in 0..expected.len() {
                let mut socket = accept(&listener);
                let request = read_request(&mut socket);
                let request = String::from_utf8(request).expect("request UTF8");
                let path = request.split_whitespace().nth(1).expect("request path");
                assert!(
                    expected.contains(path),
                    "only configured source/currency pairs"
                );
                assert!(
                    seen.insert(path.to_owned()),
                    "each source requested once per round"
                );
                if path == "/Kraken/USD" {
                    late = Some(socket);
                    continue;
                }
                let source = Source::ALL
                    .into_iter()
                    .find(|source| path.starts_with(&format!("/{source:?}/")))
                    .expect("known source");
                let currency = Currency::ALL
                    .into_iter()
                    .find(|currency| path.ends_with(currency.code()))
                    .expect("known currency");
                let price = match source {
                    Source::Bitstamp => Some("100"),
                    Source::Bitfinex => Some("200"),
                    Source::Coinbase if round != 1 || currency != Currency::Usd => Some("300"),
                    _ => None,
                };
                match price {
                    Some(price) => reply(
                        &mut socket,
                        "200 OK",
                        &fixture(source, currency)
                            .to_string()
                            .replace("110.25", price),
                    ),
                    None => reply(&mut socket, "503 Unavailable", "outage"),
                }
            }
            assert_eq!(
                seen, expected,
                "every configured source outcome is requested"
            );
            // All currencies except USD can complete while its final source remains stalled.
            wait_for_revision(&backend, round * 6 + 5);
            let before = backend.snapshot();
            assert_eq!(
                before.rates[1].value, 200.0,
                "EUR publishes independently of stalled USD"
            );
            assert_eq!(
                before.rates[0].value,
                if round == 1 { 300.0 } else { 0.0 },
                "USD waits for all seven source outcomes"
            );
            let mut late = late.expect("last USD source socket");
            if round == 1 {
                reply(&mut late, "503 Unavailable", "outage");
            } else {
                reply(
                    &mut late,
                    "200 OK",
                    &fixture(Source::Kraken, Currency::Usd)
                        .to_string()
                        .replace("110.25", "1000"),
                );
            }
            wait_for_revision(&backend, (round + 1) * 6);
            let after = backend.snapshot();
            assert_eq!(after.rates[0].value, if round == 1 { 0.0 } else { 300.0 }, "late success participates in all-observation upper median; outage withdraws; recovery restores");
            assert_eq!(
                after.rates[1].value, 200.0,
                "USD outage does not withdraw EUR"
            );
            if round < 2 {
                backend.test_request_poll();
            }
        }
        let started = Instant::now();
        backend.cancel();
        runner
            .join()
            .expect("scheduler and all pool workers joined");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "idle polling is woken on cancellation"
        );
    });
}

#[test]
fn bounded_pool_joins_every_worker_and_drains_tasks() {
    let active = AtomicUsize::new(0);
    let peak = AtomicUsize::new(0);
    let finished = AtomicUsize::new(0);
    thread::scope(|scope| {
        let mut pool = Pool::new(scope, Source::ALL.len()).expect("pool creation");
        assert_eq!(pool.worker_count(), WORKERS, "fixed worker count");
        for index in 0..WORKERS * 2 {
            let (active, peak, finished) = (&active, &peak, &finished);
            pool.execute(
                Currency::ALL[index % Currency::ALL.len()],
                Box::new(move || {
                    let count = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(count, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(10));
                    active.fetch_sub(1, Ordering::SeqCst);
                    finished.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .expect("bounded task submission");
        }
        pool.join().expect("all workers joined");
        assert_eq!(pool.worker_count(), 0, "no retained worker handles");
        assert!(
            pool.execute(Currency::Usd, Box::new(|| {})).is_err(),
            "joined pool rejects new work"
        );
    });
    assert_eq!(active.load(Ordering::SeqCst), 0, "no task survives join");
    assert_eq!(
        finished.load(Ordering::SeqCst),
        WORKERS * 2,
        "all tasks completed"
    );
    assert!(
        peak.load(Ordering::SeqCst) <= WORKERS,
        "concurrency stays bounded"
    );
}

#[test]
fn active_backend_cancellation_joins_pool_and_closes_proxy_sockets() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("proxy bind");
    let backend = Backend::new(
        &format!(
            "socks5h://{}",
            listener.local_addr().expect("proxy address")
        ),
        "",
        "",
    );
    thread::scope(|scope| {
        let runner = scope.spawn(|| backend.run());
        let _stop = CancelOnDrop(&backend);
        let mut sockets = Vec::new();
        for _ in 0..WORKERS {
            let mut socket = accept(&listener);
            let mut greeting = [0; 3];
            socket.read_exact(&mut greeting).expect("SOCKS greeting");
            assert_eq!(greeting, [5, 1, 0], "worker reached stalled proxy");
            sockets.push(socket);
        }
        let started = Instant::now();
        backend.cancel();
        runner.join().expect("active scheduler and workers joined");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "local proxy cancellation joins all workers"
        );
        for mut socket in sockets {
            let mut byte = [0];
            assert_eq!(
                socket.read(&mut byte).expect("cancelled socket EOF"),
                0,
                "all worker sockets closed"
            );
        }
        assert!(
            backend
                .snapshot()
                .rates
                .iter()
                .all(|rate| rate.value == 0.0),
            "cancelled jobs never publish"
        );
    });
}

#[test]
fn source_partitions_are_all_requested_and_one_failure_discards_the_source() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("partition bind");
    let address = listener.local_addr().expect("partition address");
    let backend = Backend::new("", "", "");
    backend.state().test_now = Some(ClockReading {
        wall: MINUTE + 150,
        monotonic: Instant::now(),
    });
    let client = backend
        .transport
        .as_ref()
        .expect("transport")
        .client(backend.cancel.clone());
    let urls = [
        format!("http://{address}/previous"),
        format!("http://{address}/current"),
    ];
    for failure in [false, true] {
        thread::scope(|scope| {
            let server = scope.spawn(|| {
                for (index, path) in ["/previous", "/current"].into_iter().enumerate() {
                    let mut socket = accept(&listener);
                    let request = read_request(&mut socket);
                    assert!(
                        String::from_utf8_lossy(&request)
                            .starts_with(&format!("GET {path} HTTP/1.1\r\n")),
                        "each partition requested even after first fails"
                    );
                    if failure && index == 0 {
                        reply(&mut socket, "503 Unavailable", "outage");
                    } else {
                        let body = fixture(Source::Bitbank, Currency::Jpy).to_string().replace(
                            &(MINUTE * 1000).to_string(),
                            &((MINUTE + index as u64 * 60) * 1000).to_string(),
                        );
                        reply(&mut socket, "200 OK", &body);
                    }
                }
            });
            let result = backend.fetch_source_urls(
                &client,
                &urls,
                Source::Bitbank,
                Currency::Jpy,
                MINUTE + 150,
            );
            server.join().expect("partition server joined");
            if failure {
                assert_eq!(
                    result.expect_err("whole source rejected"),
                    "source returned unsuccessful status",
                    "partial source success cannot contribute candles"
                );
            } else {
                let candles = result.expect("both partitions parsed");
                assert_eq!(candles.len(), 2, "both partition observations retained");
                assert_eq!(candles[0].start, MINUTE, "previous partition candle");
                assert_eq!(candles[1].start, MINUTE + 60, "current partition candle");
            }
        });
    }
}

#[derive(Default)]
struct JobGate {
    released: Mutex<bool>,
    ready: Condvar,
}

impl JobGate {
    fn wait(&self) {
        let released = self.released.lock().expect("gate lock");
        let (released, _) = self
            .ready
            .wait_timeout_while(released, Duration::from_secs(5), |released| !*released)
            .expect("bounded mock stall");
        assert!(*released, "stalled mock job release deadline");
    }

    fn release(&self) {
        *self.released.lock().expect("gate lock") = true;
        self.ready.notify_all();
    }
}

struct ReleaseJobsOnDrop<'a>(&'a JobGate);

impl Drop for ReleaseJobsOnDrop<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[test]
fn eight_early_stalled_jobs_cannot_starve_unrelated_currency_lanes() {
    let early = [
        (Source::Bitstamp, Currency::Usd),
        (Source::Bitstamp, Currency::Eur),
        (Source::Bitstamp, Currency::Gbp),
        (Source::Bitfinex, Currency::Usd),
        (Source::Bitfinex, Currency::Eur),
        (Source::Bitfinex, Currency::Gbp),
        (Source::Coinbase, Currency::Usd),
        (Source::Coinbase, Currency::Eur),
    ];
    let gate = JobGate::default();
    let stalled_finished = AtomicUsize::new(0);
    let (started, started_receiver) = mpsc::sync_channel(early.len());
    let (results, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
    let now = ClockReading {
        wall: MINUTE + 90,
        monotonic: Instant::now(),
    };
    thread::scope(|scope| {
        let mut pool = Pool::new(scope, Source::ALL.len()).expect("pool creation");
        let _release = ReleaseJobsOnDrop(&gate);
        assert_eq!(
            pool.worker_count(),
            8,
            "six reserved plus two shared workers"
        );
        for (source, currency) in early {
            assert!(
                source.supports(currency),
                "original early job is configured"
            );
            let started = started.clone();
            let (gate, stalled_finished) = (&gate, &stalled_finished);
            pool.execute(
                currency,
                Box::new(move || {
                    started.send(()).expect("stalled job started");
                    gate.wait();
                    stalled_finished.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .expect("early stalled job submission");
        }
        started_receiver
            .recv_timeout(Duration::from_secs(3))
            .expect("earlier jobs really are stalled");
        let mut pending = BTreeMap::new();
        for currency in [Currency::Cad, Currency::Jpy, Currency::Krw] {
            let sources: Vec<_> = Source::ALL
                .into_iter()
                .filter(|source| source.supports(currency))
                .collect();
            pending.insert(
                currency,
                CurrencyPoll {
                    remaining: sources.len(),
                    ..CurrencyPoll::default()
                },
            );
            for source in sources {
                let results = results.clone();
                pool.execute(
                    currency,
                    Box::new(move || {
                        let candles = source.parse(
                            currency,
                            fixture(source, currency).to_string().as_bytes(),
                            now.wall,
                        );
                        results
                            .send(SourceResult { currency, candles })
                            .expect("healthy mock outcome");
                    }),
                )
                .expect("unrelated job submission");
            }
        }
        let mut state = State::default();
        let start = state.begin_poll(now);
        let deadline = Instant::now() + Duration::from_secs(3);
        let outcomes: usize = pending.values().map(|poll| poll.remaining).sum();
        for _ in 0..outcomes {
            let result = receiver
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("healthy lanes complete before stalled jobs are released");
            let poll = pending.get_mut(&result.currency).expect("healthy currency");
            if poll.complete(result.candles) {
                state.update(result.currency, &poll.candles, start, now);
            }
        }
        let snapshot = state.snapshot(now);
        for currency in [Currency::Cad, Currency::Jpy, Currency::Krw] {
            assert_eq!(
                pending[&currency].remaining, 0,
                "all unrelated source outcomes considered"
            );
            let rate = snapshot
                .rates
                .iter()
                .find(|rate| rate.currency == currency.code())
                .expect("advertised currency");
            assert_eq!(
                rate.value, 110.25,
                "unrelated currency publishes its complete quorum before release"
            );
            assert_eq!(rate.candle, MINUTE, "exact timestamp quorum retained");
        }
        assert_eq!(
            stalled_finished.load(Ordering::SeqCst),
            0,
            "none of the eight early stalled jobs was released"
        );
        assert!(
            !*gate.released.lock().expect("gate lock"),
            "stall gate is still closed when KRW publishes"
        );
        gate.release();
        pool.join().expect("all eight workers joined");
        assert_eq!(
            stalled_finished.load(Ordering::SeqCst),
            early.len(),
            "all earlier jobs drain after explicit release"
        );
        assert_eq!(pool.worker_count(), 0, "no worker survives shutdown");
    });
}
