use crate::transport::{socket::FeeConnector, CONNECT_TIMEOUT};
use std::{
    cell::Cell,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use ureq::unversioned::transport::NativeTlsConnector;

fn connector() -> FeeConnector {
    FeeConnector {
        proxy: None,
        cancel: Arc::new(AtomicBool::new(false)),
        tls: NativeTlsConnector::default(),
    }
}

#[test]
fn stalled_ipv6_leaves_time_for_real_ipv4_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind IPv4 fallback fixture");
    listener.set_nonblocking(true).expect("nonblocking accept");
    let ipv4 = listener.local_addr().expect("fixture address");
    let ipv6 = "[2001:db8::1]:80".parse().expect("simulated stalled IPv6");
    let connector = connector();
    let start = Instant::now();
    let deadline = start + CONNECT_TIMEOUT;
    let now = Cell::new(start);
    let mut attempts = Vec::new();
    let mut stream = connector
        .connect_tcp_with(
            &[ipv6, ipv4],
            deadline,
            || now.get(),
            |address, attempt_deadline| {
                attempts.push(address);
                if address == ipv6 {
                    assert_eq!(
                        attempt_deadline,
                        start + CONNECT_TIMEOUT / 2,
                        "first address gets half the shared budget"
                    );
                    now.set(attempt_deadline);
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "injected IPv6 stall",
                    ));
                }
                assert_eq!(address, ipv4, "fallback uses the reachable IPv4 address");
                assert_eq!(
                    attempt_deadline, deadline,
                    "fallback keeps the original shared deadline"
                );
                connector.connect_address(address, attempt_deadline)
            },
        )
        .expect("IPv4 must connect after the simulated IPv6 stall");
    assert_eq!(
        attempts,
        [ipv6, ipv4],
        "both addresses attempted in resolver order"
    );
    let accept_deadline = Instant::now() + Duration::from_secs(1);
    let mut accepted = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < accept_deadline, "fallback accept deadline");
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("fallback accept: {error}"),
        }
    };
    stream
        .set_write_timeout(Some(Duration::from_secs(1)))
        .expect("fixture write deadline");
    accepted
        .set_read_timeout(Some(Duration::from_secs(1)))
        .expect("fixture read deadline");
    stream
        .write_all(b"fallback")
        .expect("send over real fallback socket");
    let mut response = [0; 8];
    accepted
        .read_exact(&mut response)
        .expect("receive over real fallback socket");
    assert_eq!(
        &response, b"fallback",
        "fallback is a working TCP connection"
    );
}

#[test]
fn early_failure_preserves_unused_time_for_next_address() {
    let connector = connector();
    let addresses: [SocketAddr; 2] = [
        "[2001:db8::1]:80".parse().expect("first address"),
        "192.0.2.1:80".parse().expect("second address"),
    ];
    let start = Instant::now();
    let deadline = start + CONNECT_TIMEOUT;
    let now = Cell::new(start);
    let mut attempts = 0;
    let error = connector
        .connect_tcp_with(
            &addresses,
            deadline,
            || now.get(),
            |address, attempt_deadline| {
                attempts += 1;
                if address == addresses[0] {
                    assert_eq!(attempt_deadline, start + CONNECT_TIMEOUT / 2, "first share");
                    now.set(start + Duration::from_millis(100));
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionRefused,
                        "injected refusal",
                    ));
                }
                assert_eq!(
                    attempt_deadline, deadline,
                    "unused first share is available to the last address"
                );
                Err(io::Error::new(
                    io::ErrorKind::AddrNotAvailable,
                    "injected final failure",
                ))
            },
        )
        .expect_err("both addresses fail");
    assert_eq!(attempts, 2, "early failures do not stop fallback");
    assert_eq!(
        error.kind(),
        io::ErrorKind::AddrNotAvailable,
        "last address error propagates"
    );
}

#[test]
fn stalled_addresses_share_one_connect_timeout() {
    let connector = connector();
    let addresses: Vec<SocketAddr> = (1..=4)
        .map(|last| SocketAddr::from(([192, 0, 2, last], 80)))
        .collect();
    let start = Instant::now();
    let deadline = start + CONNECT_TIMEOUT;
    let now = Cell::new(start);
    let mut attempts = 0;
    let error = connector
        .connect_tcp_with(
            &addresses,
            deadline,
            || now.get(),
            |address, attempt_deadline| {
                assert_eq!(address, addresses[attempts], "resolver order");
                attempts += 1;
                assert_eq!(
                    attempt_deadline,
                    start + CONNECT_TIMEOUT / 4 * attempts as u32,
                    "each stalled address gets a quarter of the original budget"
                );
                assert!(
                    attempt_deadline <= deadline,
                    "no attempt extends the shared timeout"
                );
                now.set(attempt_deadline);
                Err(io::Error::new(io::ErrorKind::TimedOut, "injected stall"))
            },
        )
        .expect_err("every address stalls");
    assert_eq!(attempts, 4, "every address receives a share");
    assert_eq!(
        now.get(),
        deadline,
        "total budget is five seconds, not five seconds per address"
    );
    assert_eq!(
        error.kind(),
        io::ErrorKind::TimedOut,
        "stalls return timeout"
    );
}

#[test]
fn single_address_retains_full_connect_budget() {
    let connector = connector();
    let address = "127.0.0.1:80".parse().expect("single address");
    let start = Instant::now();
    let deadline = start + CONNECT_TIMEOUT;
    let mut attempts = 0;
    let error = connector
        .connect_tcp_with(
            &[address],
            deadline,
            || start,
            |actual, attempt_deadline| {
                attempts += 1;
                assert_eq!(actual, address, "single proxy or origin address");
                assert_eq!(
                    attempt_deadline, deadline,
                    "single address receives all five seconds"
                );
                Err(io::Error::new(io::ErrorKind::TimedOut, "injected stall"))
            },
        )
        .expect_err("single address stalls");
    assert_eq!(attempts, 1, "single attempt");
    assert_eq!(error.kind(), io::ErrorKind::TimedOut, "timeout propagates");
}

#[test]
fn exhausted_shared_deadline_prevents_further_attempts() {
    let connector = connector();
    let address = "127.0.0.1:80".parse().expect("address");
    let start = Instant::now();
    let deadline = start + CONNECT_TIMEOUT;
    let now = Cell::new(start);
    let mut attempts = 0;
    let error = connector
        .connect_tcp_with(
            &[address, address],
            deadline,
            || now.get(),
            |_, attempt_deadline| {
                attempts += 1;
                assert_eq!(
                    attempt_deadline,
                    start + CONNECT_TIMEOUT / 2,
                    "first attempt has a bounded share"
                );
                now.set(deadline);
                Err(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    "injected late failure",
                ))
            },
        )
        .expect_err("shared deadline elapsed during the first attempt");
    assert_eq!(attempts, 1, "fallback cannot extend the original timeout");
    assert_eq!(
        error.kind(),
        io::ErrorKind::TimedOut,
        "shared timeout supersedes the previous failure"
    );
}

#[test]
fn expired_or_empty_address_list_does_not_connect() {
    let connector = connector();
    let address = "127.0.0.1:80".parse().expect("address");
    let start = Instant::now();
    let error = connector
        .connect_tcp_with(
            &[address],
            start,
            || start,
            |_, _| panic!("expired budget must not connect"),
        )
        .expect_err("deadline already reached");
    assert_eq!(
        error.kind(),
        io::ErrorKind::TimedOut,
        "expired budget is explicit"
    );
    let error = connector
        .connect_tcp_with(
            &[],
            start + CONNECT_TIMEOUT,
            || start,
            |_, _| panic!("empty list must not connect"),
        )
        .expect_err("no addresses");
    assert_eq!(
        error.kind(),
        io::ErrorKind::NotFound,
        "empty list is explicit"
    );
}

#[test]
fn cancellation_prevents_startup_and_fallback_attempts() {
    for cancelled_before_start in [true, false] {
        let connector = connector();
        connector
            .cancel
            .store(cancelled_before_start, Ordering::Relaxed);
        let address = "127.0.0.1:80".parse().expect("address");
        let start = Instant::now();
        let mut attempts = 0;
        let error = connector
            .connect_tcp_with(
                &[address, address],
                start + CONNECT_TIMEOUT,
                || start,
                |_, _| {
                    attempts += 1;
                    connector.cancel.store(true, Ordering::Relaxed);
                    Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "injected stall before cancellation",
                    ))
                },
            )
            .expect_err("cancelled connection");
        assert_eq!(
            attempts,
            usize::from(!cancelled_before_start),
            "cancellation prevents any subsequent attempt"
        );
        assert_eq!(
            error.to_string(),
            "fee request cancelled",
            "cancellation is not replaced by the previous timeout"
        );
    }
}
