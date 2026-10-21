use crate::transport::{fetch, Transport, BODY_LIMIT, REQUEST_TIMEOUT};
use std::{
    io::ErrorKind,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

async fn read_request(socket: &mut TcpStream) -> Vec<u8> {
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        request.push(socket.read_u8().await.expect("fixture request byte"));
        assert!(request.len() < 4096, "bounded fixture request");
    }
    request
}

async fn reply(socket: &mut TcpStream, status: &str, body: &str) {
    socket
        .write_all(
            format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await
        .expect("fixture response");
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
}

#[tokio::test]
async fn http_failures_limits_redirects_and_recovery() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("HTTP bind");
    let endpoint = format!("http://{}/candles", listener.local_addr().expect("address"));
    let client = Transport::validate("", "", "")
        .expect("transport")
        .client()
        .expect("client");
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
        let server = async {
            let (mut socket, _) = listener.accept().await.expect("accept");
            read_request(&mut socket).await;
            reply(&mut socket, status, body).await;
        };
        let (result, ()) = timeout(Duration::from_secs(3), async {
            tokio::join!(fetch(&client, &endpoint), server)
        })
        .await
        .expect("bounded HTTP fixture");
        assert_eq!(result.is_ok(), success, "status {status} outcome");
    }
    for chunked in [false, true] {
        let server = async {
            let (mut socket, _) = listener.accept().await.expect("accept oversized");
            read_request(&mut socket).await;
            let response = if chunked {
                format!(
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                    BODY_LIMIT + 1,
                    "x".repeat(BODY_LIMIT + 1)
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                    BODY_LIMIT + 1
                )
            };
            // The client can close as soon as its limit is crossed.
            match socket.write_all(response.as_bytes()).await {
                Ok(()) => {}
                Err(error) => assert!(
                    matches!(
                        error.kind(),
                        ErrorKind::BrokenPipe | ErrorKind::ConnectionReset
                    ),
                    "only early client close is expected: {error}"
                ),
            }
        };
        let (result, ()) = timeout(Duration::from_secs(3), async {
            tokio::join!(fetch(&client, &endpoint), server)
        })
        .await
        .expect("bounded oversized response");
        assert_eq!(
            result,
            Err("source response exceeds size limit"),
            "declared and streamed size limits"
        );
    }
}

async fn socks_exchange(auth: bool) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("proxy bind");
    let proxy = format!("socks5://{}", listener.local_addr().expect("address"));
    let (user, pass) = if auth { ("alice", "secret") } else { ("", "") };
    let client = Transport::validate(&proxy, user, pass)
        .expect("proxy")
        .client()
        .expect("client");
    let server = async {
        let (mut socket, _) = listener.accept().await.expect("accept SOCKS");
        assert_eq!(socket.read_u8().await.expect("version"), 5, "SOCKS5");
        let count = socket.read_u8().await.expect("method count");
        let mut methods = vec![0; count as usize];
        socket.read_exact(&mut methods).await.expect("methods");
        let method = if auth { 2 } else { 0 };
        assert!(methods.contains(&method), "requested auth offered");
        socket
            .write_all(&[5, method])
            .await
            .expect("auth selection");
        if auth {
            assert_eq!(socket.read_u8().await.expect("auth version"), 1, "RFC1929");
            let count = socket.read_u8().await.expect("username length");
            let mut username = vec![0; count as usize];
            socket.read_exact(&mut username).await.expect("username");
            let count = socket.read_u8().await.expect("password length");
            let mut password = vec![0; count as usize];
            socket.read_exact(&mut password).await.expect("password");
            assert_eq!(username, b"alice", "proxy username");
            assert_eq!(password, b"secret", "proxy password");
            socket.write_all(&[1, 0]).await.expect("auth accepted");
        }
        let mut header = [0; 4];
        socket
            .read_exact(&mut header)
            .await
            .expect("connect header");
        assert_eq!(
            header,
            [5, 1, 0, 3],
            "destination must remain a domain for remote DNS"
        );
        let count = socket.read_u8().await.expect("domain length");
        let mut domain = vec![0; count as usize];
        socket.read_exact(&mut domain).await.expect("domain");
        assert_eq!(domain, b"prices.invalid", "no local resolution");
        assert_eq!(
            socket.read_u16().await.expect("port"),
            8123,
            "destination port"
        );
        socket
            .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
            .await
            .expect("connect success");
        let request = read_request(&mut socket).await;
        assert!(
            !String::from_utf8_lossy(&request)
                .to_lowercase()
                .contains("authorization:"),
            "proxy credentials never reach origin"
        );
        reply(&mut socket, "200 OK", "[]").await;
    };
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(fetch(&client, "http://prices.invalid:8123/candles"), server)
    })
    .await
    .expect("bounded SOCKS fixture");
    assert_eq!(
        result.expect("proxied body"),
        b"[]",
        "response through SOCKS tunnel"
    );
}

#[tokio::test]
async fn socks_remote_dns_and_optional_auth() {
    socks_exchange(false).await;
    socks_exchange(true).await;
}

#[tokio::test]
async fn proxy_failure_has_no_direct_fallback() {
    let origin = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("origin sentinel");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("proxy sentinel");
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
        .client()
        .expect("client");
    let server = async {
        let (mut socket, _) = listener.accept().await.expect("proxy accept");
        let mut greeting = [0; 2];
        socket.read_exact(&mut greeting).await.expect("greeting");
        let mut methods = vec![0; greeting[1] as usize];
        socket.read_exact(&mut methods).await.expect("methods");
        socket.write_all(&[5, 255]).await.expect("reject auth");
    };
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(fetch(&client, &endpoint), server)
    })
    .await
    .expect("bounded rejection");
    assert_eq!(result, Err("source request failed"), "redacted failure");
    assert_eq!(
        origin
            .into_std()
            .expect("std listener")
            .accept()
            .expect_err("no direct connection")
            .kind(),
        ErrorKind::WouldBlock,
        "proxy failure cannot fall back"
    );
}

#[tokio::test]
async fn stalled_response_obeys_total_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("stall bind");
    let endpoint = format!("http://{}/candles", listener.local_addr().expect("address"));
    let client = Transport::validate("", "", "")
        .expect("transport")
        .client()
        .expect("client");
    let started = Instant::now();
    let server = async {
        let (mut socket, _) = listener.accept().await.expect("accept stalled");
        read_request(&mut socket).await;
        let mut byte = [0];
        assert_eq!(
            socket.read(&mut byte).await.expect("EOF"),
            0,
            "timed out client closes connection"
        );
    };
    let (result, ()) = timeout(REQUEST_TIMEOUT + Duration::from_secs(3), async {
        tokio::join!(fetch(&client, &endpoint), server)
    })
    .await
    .expect("transport deadline");
    assert!(result.is_err(), "stalled request fails");
    assert!(
        started.elapsed() >= REQUEST_TIMEOUT,
        "real total timeout exercised"
    );
}
