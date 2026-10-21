use crate::{
    aggregate::tests::observations,
    backend::{Backend, ClockReading, State, POLL_INTERVAL},
    sources::{Candle, Currency},
};
use std::time::{Duration, Instant};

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
