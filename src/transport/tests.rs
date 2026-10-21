use crate::transport::{fetch, Transport, BODY_LIMIT, REQUEST_TIMEOUT};
use flate2::{write::GzEncoder, Compression};
use std::{
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
use ureq::{
    tls::{RootCerts, TlsProvider},
    Agent,
};

pub(crate) fn accept(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).expect("nonblocking fixture");
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket
                    .set_read_timeout(Some(REQUEST_TIMEOUT + Duration::from_secs(3)))
                    .expect("read deadline");
                socket
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .expect("write deadline");
                return socket;
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "fixture accept deadline");
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("fixture accept: {error}"),
        }
    }
}

fn read_byte(socket: &mut TcpStream) -> u8 {
    let mut byte = [0];
    socket.read_exact(&mut byte).expect("fixture byte");
    byte[0]
}

pub(crate) fn read_request(socket: &mut TcpStream) -> Vec<u8> {
    let mut request = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !request.ends_with(b"\r\n\r\n") {
        assert!(Instant::now() < deadline, "fixture request deadline");
        request.push(read_byte(socket));
        assert!(request.len() < 4096, "bounded fixture request");
    }
    request
}

pub(crate) fn reply(socket: &mut TcpStream, status: &str, body: &str) {
    socket
        .write_all(
            format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .expect("fixture response");
}

fn client() -> Agent {
    Transport::validate("", "", "")
        .expect("transport")
        .client(Arc::new(AtomicBool::new(false)))
}

fn exchange<T>(
    listener: &TcpListener,
    server: impl FnOnce(TcpStream) + Send,
    request: impl FnOnce() -> T,
) -> T {
    thread::scope(|scope| {
        let server = scope.spawn(|| server(accept(listener)));
        let result = request();
        server.join().expect("fixture joined");
        result
    })
}

#[test]
fn proxy_validation() {
    assert!(Transport::validate("", "", "").is_ok(), "direct transport");
    for proxy in [
        "http://127.0.0.1:9050",
        "socks5://localhost:9050",
        "socks5://127.0.0.1",
        "socks5://u:p@127.0.0.1:9050",
        "socks5://127.0.0.1:9050/path",
    ] {
        assert!(
            Transport::validate(proxy, "", "").is_err(),
            "invalid proxy {proxy}"
        );
    }
    assert!(
        Transport::validate("", "user", "secret").is_err(),
        "credentials require proxy"
    );
    assert!(
        Transport::validate("socks5://127.0.0.1:9050", "user", "").is_err(),
        "credentials must be paired"
    );
    assert!(
        Transport::validate("socks5://127.0.0.1:9050", &"x".repeat(256), "pass").is_err(),
        "RFC1929 length limit"
    );
    assert!(
        Transport::validate("socks5h://[::1]:9050", "user", "pass").is_ok(),
        "IPv6 with auth"
    );
    let client = client();
    assert!(
        client.config().proxy().is_none(),
        "environment proxies disabled"
    );
    assert_eq!(
        client.config().tls_config().provider(),
        TlsProvider::NativeTls,
        "explicit native TLS"
    );
    assert!(
        matches!(
            client.config().tls_config().root_certs(),
            RootCerts::PlatformVerifier
        ),
        "platform certificate validation"
    );
}

#[test]
fn http_failures_limits_redirects_and_recovery() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("HTTP bind");
    let endpoint = format!("http://{}/candles", listener.local_addr().expect("address"));
    let client = client();
    for (status, body, success) in [
        ("403 Forbidden", "challenge", false),
        ("503 Unavailable", "", false),
        (
            "302 Found\r\nLocation: http://must-not-resolve.invalid",
            "",
            false,
        ),
        ("200 OK", "[]", true),
    ] {
        let result = exchange(
            &listener,
            |mut socket| {
                read_request(&mut socket);
                reply(&mut socket, status, body);
            },
            || fetch(&client, &endpoint),
        );
        assert_eq!(result.is_ok(), success, "status {status} outcome");
    }
    for chunked in [false, true] {
        let result = exchange(
            &listener,
            |mut socket| {
                read_request(&mut socket);
                let response = if chunked {
                    format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n", BODY_LIMIT + 1, "x".repeat(BODY_LIMIT + 1))
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                        BODY_LIMIT + 1
                    )
                };
                // The client can close as soon as its limit is crossed.
                match socket.write_all(response.as_bytes()) {
                    Ok(()) => {}
                    Err(error) => assert!(
                        matches!(
                            error.kind(),
                            ErrorKind::BrokenPipe | ErrorKind::ConnectionReset
                        ),
                        "only early client close is expected: {error}"
                    ),
                }
            },
            || fetch(&client, &endpoint),
        );
        assert_eq!(
            result,
            Err("source response exceeds size limit"),
            "declared and streamed size limits"
        );
    }
}

fn socks_exchange(auth: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("proxy bind");
    let proxy = format!("socks5://{}", listener.local_addr().expect("address"));
    let (user, pass) = if auth { ("alice", "secret") } else { ("", "") };
    let client = Transport::validate(&proxy, user, pass)
        .expect("proxy")
        .client(Arc::new(AtomicBool::new(false)));
    let result = exchange(
        &listener,
        |mut socket| {
            assert_eq!(read_byte(&mut socket), 5, "SOCKS5");
            let count = read_byte(&mut socket);
            let mut methods = vec![0; count as usize];
            socket.read_exact(&mut methods).expect("methods");
            let method = if auth { 2 } else { 0 };
            assert!(methods.contains(&method), "requested auth offered");
            socket.write_all(&[5, method]).expect("auth selection");
            if auth {
                assert_eq!(read_byte(&mut socket), 1, "RFC1929");
                let count = read_byte(&mut socket);
                let mut username = vec![0; count as usize];
                socket.read_exact(&mut username).expect("username");
                let count = read_byte(&mut socket);
                let mut password = vec![0; count as usize];
                socket.read_exact(&mut password).expect("password");
                assert_eq!(username, b"alice", "proxy username");
                assert_eq!(password, b"secret", "proxy password");
                socket.write_all(&[1, 0]).expect("auth accepted");
            }
            let mut header = [0; 4];
            socket.read_exact(&mut header).expect("connect header");
            assert_eq!(
                header,
                [5, 1, 0, 3],
                "destination must remain a domain for remote DNS"
            );
            let count = read_byte(&mut socket);
            let mut domain = vec![0; count as usize];
            socket.read_exact(&mut domain).expect("domain");
            assert_eq!(domain, b"prices.invalid", "no local resolution");
            assert_eq!(
                u16::from_be_bytes([read_byte(&mut socket), read_byte(&mut socket)]),
                8123,
                "destination port"
            );
            socket
                .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
                .expect("connect success");
            let request = read_request(&mut socket);
            assert!(
                !String::from_utf8_lossy(&request)
                    .to_lowercase()
                    .contains("authorization:"),
                "proxy credentials never reach origin"
            );
            reply(&mut socket, "200 OK", "[]");
        },
        || fetch(&client, "http://prices.invalid:8123/candles"),
    );
    assert_eq!(
        result.expect("proxied body"),
        b"[]",
        "response through SOCKS tunnel"
    );
}

#[test]
fn socks_remote_dns_and_optional_auth() {
    socks_exchange(false);
    socks_exchange(true);
}

#[test]
fn proxy_failure_has_no_direct_fallback() {
    let origin = TcpListener::bind("127.0.0.1:0").expect("origin sentinel");
    origin.set_nonblocking(true).expect("nonblocking sentinel");
    let listener = TcpListener::bind("127.0.0.1:0").expect("proxy sentinel");
    let proxy = format!(
        "socks5h://{}",
        listener.local_addr().expect("proxy address")
    );
    let endpoint = format!(
        "http://{}/private",
        origin.local_addr().expect("origin address")
    );
    let client = Transport::validate(&proxy, "alice", "secret")
        .expect("proxy")
        .client(Arc::new(AtomicBool::new(false)));
    let result = exchange(
        &listener,
        |mut socket| {
            let mut greeting = [0; 2];
            socket.read_exact(&mut greeting).expect("greeting");
            let mut methods = vec![0; greeting[1] as usize];
            socket.read_exact(&mut methods).expect("methods");
            socket.write_all(&[5, 255]).expect("reject auth");
        },
        || fetch(&client, &endpoint),
    );
    assert_eq!(result, Err("source request failed"), "redacted failure");
    assert_eq!(
        origin.accept().expect_err("no direct connection").kind(),
        ErrorKind::WouldBlock,
        "proxy failure cannot fall back"
    );
}

#[test]
fn stalled_response_obeys_total_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("stall bind");
    let endpoint = format!("http://{}/candles", listener.local_addr().expect("address"));
    let client = client();
    let started = Instant::now();
    let result = exchange(
        &listener,
        |mut socket| {
            read_request(&mut socket);
            let mut byte = [0];
            assert_eq!(
                socket.read(&mut byte).expect("EOF"),
                0,
                "timed out client closes connection"
            );
        },
        || fetch(&client, &endpoint),
    );
    assert!(result.is_err(), "stalled request fails");
    assert!(
        started.elapsed() >= REQUEST_TIMEOUT,
        "real total timeout exercised"
    );
    assert!(
        started.elapsed() < REQUEST_TIMEOUT + Duration::from_secs(3),
        "finite request deadline"
    );
}

#[test]
fn gzip_limit_applies_to_decoded_bytes() {
    for length in [2, BODY_LIMIT, BODY_LIMIT + 1] {
        let mut body = b"[]".to_vec();
        body.resize(length, b' ');
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&body).expect("encode gzip fixture");
        let compressed = encoder.finish().expect("gzip bytes");
        assert!(compressed.len() < BODY_LIMIT, "compressed size fits");
        let listener = TcpListener::bind("127.0.0.1:0").expect("gzip bind");
        let endpoint = format!("http://{}/candles", listener.local_addr().expect("address"));
        let client = client();
        let result = exchange(
            &listener,
            |mut socket| {
                read_request(&mut socket);
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", compressed.len()).as_bytes()).expect("gzip header");
                socket.write_all(&compressed).expect("gzip body");
            },
            || fetch(&client, &endpoint),
        );
        if length <= BODY_LIMIT {
            assert_eq!(
                result.expect("decoded body"),
                body,
                "decoded response at limit"
            );
        } else {
            assert_eq!(
                result,
                Err("source response exceeds size limit"),
                "decoded expansion limit"
            );
        }
    }
}

#[test]
fn cancelled_proxy_tls_headers_and_body_close_sockets() {
    for stage in ["proxy", "tls", "headers", "body"] {
        let listener = TcpListener::bind("127.0.0.1:0").expect("cancel bind");
        let address = listener.local_addr().expect("address");
        let cancel = Arc::new(AtomicBool::new(false));
        let proxy = if stage == "proxy" {
            format!("socks5h://{address}")
        } else {
            String::new()
        };
        let scheme = if stage == "tls" { "https" } else { "http" };
        let endpoint = if stage == "proxy" {
            "http://prices.invalid/candles".to_owned()
        } else {
            format!("{scheme}://{address}/candles")
        };
        let client = Transport::validate(&proxy, "", "")
            .expect("transport")
            .client(cancel.clone());
        let (ready, wait) = mpsc::sync_channel(1);
        thread::scope(|scope| {
            let server = scope.spawn(|| {
                let mut socket = accept(&listener);
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .expect("cancel fixture deadline");
                match stage {
                    "proxy" => {
                        let mut greeting = [0; 3];
                        socket.read_exact(&mut greeting).expect("greeting");
                    }
                    "tls" => {
                        assert_eq!(read_byte(&mut socket), 22, "TLS handshake record");
                    }
                    _ => {
                        read_request(&mut socket);
                        if stage == "body" {
                            socket
                                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n[")
                                .expect("partial body");
                        }
                    }
                }
                ready.send(()).expect("stage ready");
                let mut bytes = [0; 4096];
                let deadline = Instant::now() + Duration::from_secs(3);
                loop {
                    assert!(Instant::now() < deadline, "cancelled socket closes");
                    match socket.read(&mut bytes) {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(error) if error.kind() == ErrorKind::ConnectionReset => break,
                        Err(error) => panic!("cancelled socket: {error}"),
                    }
                }
            });
            let request = scope.spawn(|| fetch(&client, &endpoint));
            wait.recv_timeout(Duration::from_secs(3))
                .expect("stalled stage reached");
            let started = Instant::now();
            cancel.store(true, Ordering::Relaxed);
            assert!(
                request.join().expect("request joined").is_err(),
                "cancelled {stage} fails"
            );
            assert!(
                started.elapsed() < Duration::from_secs(1),
                "local stalled socket cancellation at {stage}"
            );
            server.join().expect("server joined");
        });
    }
}
